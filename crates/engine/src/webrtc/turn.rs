use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::{sleep_until, timeout, timeout_at};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs, pki_types::ServerName};
use turn_client_proto::api::{TurnClientApi, TurnConfig, TurnEvent, TurnPollRet, TurnRecvRet};
use turn_client_proto::stun::{Instant as TurnInstant, agent::Transmit};
use turn_client_proto::tcp::TurnClientTcp;
use turn_client_proto::types::{TransportType, TurnCredentials};
use turn_client_proto::udp::TurnClientUdp;
use url::{Host, Url};

pub(super) const GATHER_TIMEOUT: Duration = Duration::from_secs(3);
pub(super) const RELEASE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_SERVERS: usize = 8;

turn_client_proto::impl_client!(TurnClient, (Udp, TurnClientUdp), (Tcp, TurnClientTcp));

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Path {
    Udp,
    Tcp,
    Tls,
}

#[derive(Deserialize)]
pub(super) struct Server {
    pub urls: Vec<String>,
    pub username: String,
    pub credential: String,
}

pub(super) struct Endpoint {
    host: String,
    port: u16,
    path: Path,
    user: String,
    password: String,
}

impl Endpoint {
    pub fn from_servers(servers: &[Server]) -> Result<Vec<Self>> {
        let mut endpoints = Vec::new();
        for server in servers {
            ensure!(
                !server.username.is_empty() && !server.credential.is_empty(),
                "TURN credentials required"
            );
            for value in &server.urls {
                ensure!(endpoints.len() < 8, "too many TURN URLs");
                let (scheme, address) = value
                    .split_once(':')
                    .ok_or_else(|| anyhow::anyhow!("invalid TURN URL"))?;
                // TURN URIs do not include // and cannot carry a path or user info.
                ensure!(
                    !address.contains(['/', '\\', '@'])
                        && !address.bytes().any(|byte| byte.is_ascii_whitespace()),
                    "invalid TURN authority"
                );
                let url = Url::parse(&format!("https://{address}"))?;
                ensure!(
                    url.path() == "/" && url.fragment().is_none(),
                    "invalid TURN URL"
                );
                let path = match (scheme, url.query()) {
                    ("turn", None | Some("transport=udp")) => Path::Udp,
                    ("turn", Some("transport=tcp")) => Path::Tcp,
                    ("turns", None | Some("transport=tcp")) => Path::Tls,
                    _ => bail!("invalid TURN transport"),
                };
                // Parse the port on a scheme with no default port so explicit :443 survives.
                let port = Url::parse(&format!("turn://{address}"))?.port();
                let host = match url
                    .host()
                    .ok_or_else(|| anyhow::anyhow!("missing TURN host"))?
                {
                    Host::Domain(name) => name.to_owned(),
                    Host::Ipv4(ip) => ip.to_string(),
                    Host::Ipv6(ip) => ip.to_string(),
                };
                let port = port.unwrap_or(if path == Path::Tls { 5349 } else { 3478 });
                ensure!(port != 0, "invalid TURN port");
                endpoints.push(Self {
                    host,
                    port,
                    path,
                    user: server.username.clone(),
                    password: server.credential.clone(),
                });
            }
        }
        ensure!(!endpoints.is_empty(), "at least one TURN URL is required");
        Ok(endpoints)
    }
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

enum Wire {
    Udp(UdpSocket),
    Stream(Box<dyn Stream>),
}

impl Wire {
    async fn read(&mut self, data: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Udp(socket) => socket.recv(data).await,
            Self::Stream(socket) => socket.read(data).await,
        }
    }

    async fn write(&mut self, data: &[u8]) -> Result<()> {
        timeout(Duration::from_secs(1), async {
            match self {
                Self::Udp(socket) => {
                    socket.send(data).await?;
                    Ok(())
                }
                Self::Stream(socket) => socket.write_all(data).await,
            }
        })
        .await??;
        Ok(())
    }
}

pub(super) struct ReadyRelay {
    pub path: Path,
    pub base: SocketAddr,
    pub address: SocketAddr,
    pub sender: mpsc::Sender<Datagram>,
}

struct Relay {
    address: SocketAddr,
    clock: Instant,
    client: TurnClient,
    wire: Wire,
}

pub(super) struct Datagram {
    pub peer: SocketAddr,
    pub data: Vec<u8>,
}

pub(super) enum Inbound {
    Packet(SocketAddr, Datagram),
    Closed(SocketAddr),
}

pub(super) async fn gather(
    endpoint: Endpoint,
    ready: mpsc::UnboundedSender<ReadyRelay>,
    inbox: mpsc::Sender<Inbound>,
) {
    let deadline = tokio::time::Instant::now() + GATHER_TIMEOUT;
    let servers = tokio::select! {
        _ = ready.closed() => return,
        resolved = timeout_at(deadline, super::resolve::resolve(&endpoint.host, endpoint.port)) => {
            let Ok(Ok(servers)) = resolved else { return };
            select_servers(servers)
        }
    };
    let mut attempts = JoinSet::new();
    let selected = Arc::new(AtomicBool::new(false));
    let config = TurnConfig::new(TurnCredentials::new(&endpoint.user, &endpoint.password));
    for server in servers {
        let ready = ready.clone();
        let inbox = inbox.clone();
        let selected = Arc::clone(&selected);
        let host = endpoint.host.clone();
        let config = config.clone();
        // Keep the socket and TURN client owned by the same task, including losers of
        // the address race and allocations that arrive after the SDP answer.
        attempts.spawn(async move {
            if ready.is_closed() {
                return;
            }
            let Ok(Ok(mut relay)) = timeout_at(
                deadline,
                Relay::allocate_at(host, endpoint.path, server, config),
            )
            .await
            else {
                return;
            };
            if selected.swap(true, Ordering::Relaxed) {
                relay.release().await;
                return;
            }
            let (sender, receiver) = mpsc::channel(64);
            let address = relay.address;
            let announced = ready
                .send(ReadyRelay {
                    path: endpoint.path,
                    base: relay.client.local_addr(),
                    address,
                    sender,
                })
                .is_ok();
            drop(ready);
            if announced {
                let _ = relay.drive(&inbox, receiver).await;
            }
            relay.release().await;
            if announced {
                let _ = inbox.send(Inbound::Closed(address)).await;
            }
        });
    }
    drop(ready);
    while attempts.join_next().await.is_some() {}
}

/// Caps the address race at [`MAX_SERVERS`], keeping resolver order but always
/// trying the first address of each family.
fn select_servers(servers: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let first_v4 = servers.iter().position(SocketAddr::is_ipv4);
    let first_v6 = servers.iter().position(SocketAddr::is_ipv6);
    let reserved = [first_v4, first_v6].into_iter().flatten().count();
    let mut spare = MAX_SERVERS.saturating_sub(reserved);
    servers
        .into_iter()
        .enumerate()
        .filter(|(index, _)| {
            if Some(*index) == first_v4 || Some(*index) == first_v6 {
                return true;
            }
            let keep = spare > 0;
            spare = spare.saturating_sub(1);
            keep
        })
        .map(|(_, server)| server)
        .collect()
}

impl Relay {
    async fn allocate_at(
        host: String,
        path: Path,
        server: SocketAddr,
        config: TurnConfig,
    ) -> Result<Self> {
        let (mut wire, mut client) = match path {
            Path::Udp => {
                let bind = if server.is_ipv4() {
                    "0.0.0.0:0"
                } else {
                    "[::]:0"
                };
                let socket = UdpSocket::bind(bind).await?;
                socket.connect(server).await?;
                let client = TurnClientUdp::allocate(socket.local_addr()?, server, config);
                (Wire::Udp(socket), TurnClient::Udp(client))
            }
            Path::Tcp | Path::Tls => {
                let socket = TcpStream::connect(server).await?;
                socket.set_nodelay(true)?;
                let client = TurnClientTcp::allocate(socket.local_addr()?, server, config);
                let stream: Box<dyn Stream> = if path == Path::Tls {
                    let certificates = rustls_native_certs::load_native_certs();
                    let mut roots = RootCertStore::empty();
                    let (valid, _) = roots.add_parsable_certificates(certificates.certs);
                    ensure!(valid > 0, "no trusted TLS roots");
                    let mut tls = ClientConfig::builder_with_provider(Arc::new(
                        aws_lc_rs::default_provider(),
                    ))
                    .with_safe_default_protocol_versions()?
                    .with_root_certificates(roots)
                    .with_no_client_auth();
                    tls.alpn_protocols = vec![b"stun.turn".to_vec()];
                    let name = ServerName::try_from(host)?;
                    Box::new(
                        TlsConnector::from(Arc::new(tls))
                            .connect(name, socket)
                            .await?,
                    )
                } else {
                    Box::new(socket)
                };
                (Wire::Stream(stream), TurnClient::Tcp(client))
            }
        };
        let mut buffer = vec![0; 65_536];
        let clock = Instant::now();
        loop {
            if let Some(event) = client.poll_event() {
                match event {
                    TurnEvent::AllocationCreated(TransportType::Udp, address) => {
                        return Ok(Self {
                            address,
                            clock,
                            client,
                            wire,
                        });
                    }
                    TurnEvent::AllocationCreateFailed(_) => bail!("TURN allocation rejected"),
                    _ => continue,
                }
            }
            let deadline = flush(clock, &mut client, &mut wire).await?;
            tokio::select! {
                result = wire.read(&mut buffer) => {
                    let size = result?;
                    ensure!(size > 0, "TURN socket closed");
                    receive(clock, &mut client, &buffer[..size]);
                }
                () = sleep_until(deadline.into()) => {}
            }
        }
    }

    async fn release(&mut self) {
        if self
            .client
            .delete(TurnInstant::from_std(self.clock))
            .is_err()
        {
            return;
        }
        let _ = timeout(RELEASE_TIMEOUT, async {
            let mut buffer = vec![0; 65_536];
            // The client closes when the server acknowledges REFRESH with lifetime 0.
            // Keep reading until then so the client can retry or handle a stale nonce.
            while let Ok(deadline) = flush(self.clock, &mut self.client, &mut self.wire).await {
                while self.client.poll_event().is_some() {}
                tokio::select! {
                    result = self.wire.read(&mut buffer) => match result {
                        Ok(size) if size > 0 => { receive(self.clock, &mut self.client, &buffer[..size]); }
                        _ => break,
                    },
                    () = sleep_until(deadline.into()) => {}
                }
            }
        })
        .await;
    }

    async fn drive(
        &mut self,
        inbox: &mpsc::Sender<Inbound>,
        mut packets: mpsc::Receiver<Datagram>,
    ) -> Result<()> {
        let mut buffer = vec![0; 65_536];
        loop {
            let deadline = flush(self.clock, &mut self.client, &mut self.wire).await?;
            while self.client.poll_event().is_some() {}
            while let Some(packet) = self.client.poll_recv(TurnInstant::from_std(self.clock)) {
                self.forward(inbox, packet.peer, packet.data());
            }
            tokio::select! {
                result = self.wire.read(&mut buffer) => {
                    let size = result?;
                    ensure!(size > 0, "TURN socket closed");
                    if let TurnRecvRet::PeerData(packet) = receive(self.clock, &mut self.client, &buffer[..size]) {
                        self.forward(inbox, packet.peer, packet.data());
                    }
                }
                packet = packets.recv() => {
                    let Some(packet) = packet else {
                        return Ok(());
                    };
                    self.send(packet).await?;
                }
                () = sleep_until(deadline.into()) => {}
            }
        }
    }

    fn forward(&self, inbox: &mpsc::Sender<Inbound>, peer: SocketAddr, data: &[u8]) {
        let _ = inbox.try_send(Inbound::Packet(
            self.address,
            Datagram {
                peer,
                data: data.to_vec(),
            },
        ));
    }

    async fn send(&mut self, packet: Datagram) -> Result<()> {
        let now = TurnInstant::from_std(self.clock);
        let peer: IpAddr = packet.peer.ip();
        if !self.client.have_permission(TransportType::Udp, peer) {
            // ICE retransmits its check after the TURN permission is installed.
            let _ = self.client.create_permission(TransportType::Udp, peer, now);
        } else if let Ok(Some(send)) =
            self.client
                .send_to(TransportType::Udp, packet.peer, packet.data, now)
        {
            self.wire.write(send.build().data.as_ref()).await?;
        }
        Ok(())
    }
}

fn receive<'a>(clock: Instant, client: &mut TurnClient, bytes: &'a [u8]) -> TurnRecvRet<&'a [u8]> {
    let packet = Transmit::new(
        bytes,
        client.transport(),
        client.remote_addr(),
        client.local_addr(),
    );
    client.recv(packet, TurnInstant::from_std(clock))
}

async fn flush(clock: Instant, client: &mut TurnClient, wire: &mut Wire) -> Result<Instant> {
    let now = TurnInstant::from_std(clock);
    let deadline = match client.poll(now) {
        TurnPollRet::WaitUntil(deadline) => {
            clock + Duration::from_nanos(deadline.as_nanos().max(0) as u64)
        }
        _ => bail!("TURN allocation closed"),
    };
    while let Some(packet) = client.poll_transmit(now) {
        wire.write(packet.data.as_ref()).await?;
    }
    Ok(deadline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_selection_keeps_one_address_of_each_family() {
        let v4: Vec<SocketAddr> = (1..=9)
            .map(|n| format!("192.0.2.{n}:3478").parse().unwrap())
            .collect();
        let v6: SocketAddr = "[2001:db8::1]:3478".parse().unwrap();
        let mut servers = v4.clone();
        servers.push(v6);
        let mut expected = v4[..MAX_SERVERS - 1].to_vec();
        expected.push(v6);
        assert_eq!(select_servers(servers), expected);
        let mut v6_first = vec![v6];
        v6_first.extend(&v4);
        assert_eq!(select_servers(v6_first.clone()), v6_first[..MAX_SERVERS]);
        assert_eq!(select_servers(v4[..3].to_vec()), v4[..3]);
    }

    fn server(urls: &[&str]) -> Server {
        Server {
            urls: urls.iter().map(ToString::to_string).collect(),
            username: "test-user".into(),
            credential: "test-secret".into(),
        }
    }

    #[test]
    fn parses_turn_transports_default_ports_and_explicit_443() {
        let cases = [
            ("turn:relay.example", "relay.example", 3478, Path::Udp),
            (
                "turn:192.0.2.9:443?transport=udp",
                "192.0.2.9",
                443,
                Path::Udp,
            ),
            (
                "turn:relay.example:443?transport=tcp",
                "relay.example",
                443,
                Path::Tcp,
            ),
            ("turns:relay.example", "relay.example", 5349, Path::Tls),
            (
                "turns:[2001:db8::1]:443?transport=tcp",
                "2001:db8::1",
                443,
                Path::Tls,
            ),
        ];
        let urls: Vec<_> = cases.iter().map(|(url, ..)| *url).collect();
        for (endpoint, (_, host, port, path)) in Endpoint::from_servers(&[server(&urls)])
            .unwrap()
            .into_iter()
            .zip(cases)
        {
            assert_eq!(
                (endpoint.host.as_str(), endpoint.port, endpoint.path),
                (host, port, path)
            );
            assert_eq!(endpoint.user, "test-user");
            assert_eq!(endpoint.password, "test-secret");
        }
    }

    #[test]
    fn rejects_non_turn_urls_unsupported_transports_and_invalid_authorities() {
        for url in [
            "relay.example",
            "stun:relay.example",
            "https:relay.example",
            "turns:relay.example?transport=udp",
            "turn:relay.example?transport=dtls",
            "turn:relay.example?transport=udp&x=1",
            "turn://relay.example",
            "turn:relay.example/",
            "turn:relay.example\\extra",
            "turn:relay.example#fragment",
            "turn:user@relay.example",
            "turn:",
            "turn:relay.example:0",
            "turn:relay.example:65536",
            "turn:relay.example\n",
            "turn:2001:db8::1",
        ] {
            assert!(
                Endpoint::from_servers(&[server(&[url])]).is_err(),
                "{url:?}"
            );
        }
    }

    #[test]
    fn bounds_endpoint_count_and_requires_credentials() {
        assert!(Endpoint::from_servers(&[]).is_err());
        assert!(Endpoint::from_servers(&[server(&[])]).is_err());
        assert_eq!(
            Endpoint::from_servers(&[server(&["turn:relay.example"; 8])])
                .unwrap()
                .len(),
            8
        );
        assert!(
            Endpoint::from_servers(&[
                server(&["turn:relay.example"; 8]),
                server(&["turn:another.example"])
            ])
            .is_err()
        );
        let mut missing_user = server(&["turn:relay.example"]);
        missing_user.username.clear();
        assert!(Endpoint::from_servers(&[missing_user]).is_err());
        let mut missing_credential = server(&["turn:relay.example"]);
        missing_credential.credential.clear();
        assert!(Endpoint::from_servers(&[missing_credential]).is_err());
    }
}
