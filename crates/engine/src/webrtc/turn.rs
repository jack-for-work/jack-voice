use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket, lookup_host};
use tokio::sync::mpsc;
use tokio::time::{sleep_until, timeout};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs, pki_types::ServerName};
use turn_client_proto::api::{TurnClientApi, TurnConfig, TurnEvent, TurnPollRet, TurnRecvRet};
use turn_client_proto::stun::{Instant as TurnInstant, agent::Transmit};
use turn_client_proto::tcp::TurnClientTcp;
use turn_client_proto::types::{TransportType, TurnCredentials};
use turn_client_proto::udp::TurnClientUdp;
use url::{Host, Url};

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
                    !address.starts_with('/') && !address.contains('@'),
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
                let url = Url::parse(&format!("turn://{address}"))?;
                let host = match url
                    .host()
                    .ok_or_else(|| anyhow::anyhow!("missing TURN host"))?
                {
                    Host::Domain(name) => name.to_owned(),
                    Host::Ipv4(ip) => ip.to_string(),
                    Host::Ipv6(ip) => ip.to_string(),
                };
                let port = url
                    .port()
                    .unwrap_or(if path == Path::Tls { 5349 } else { 3478 });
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

pub(super) struct Relay {
    pub path: Path,
    pub base: SocketAddr,
    pub address: SocketAddr,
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

impl Relay {
    pub async fn allocate(endpoint: Endpoint) -> Result<Self> {
        let servers: Vec<_> = lookup_host((endpoint.host.as_str(), endpoint.port))
            .await?
            .collect();
        ensure!(!servers.is_empty(), "TURN host did not resolve");
        let mut attempts = tokio::task::JoinSet::new();
        let config = TurnConfig::new(TurnCredentials::new(&endpoint.user, &endpoint.password));
        for server in servers.into_iter().take(8) {
            attempts.spawn(Self::allocate_at(
                endpoint.host.clone(),
                endpoint.path,
                server,
                config.clone(),
            ));
        }
        while let Some(result) = attempts.join_next().await {
            if let Ok(Ok(relay)) = result {
                return Ok(relay);
            }
        }
        bail!("TURN allocation failed");
    }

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
            let deadline = flush(clock, &mut client, &mut wire).await?;
            if let Some(event) = client.poll_event() {
                match event {
                    TurnEvent::AllocationCreated(TransportType::Udp, address) => {
                        return Ok(Self {
                            path,
                            base: client.local_addr(),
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

    pub fn start(
        self,
        inbox: mpsc::Sender<Inbound>,
    ) -> (mpsc::Sender<Datagram>, tokio::task::JoinHandle<()>) {
        let address = self.address;
        let (sender, receiver) = mpsc::channel(64);
        let task = tokio::spawn(async move {
            let _ = self.drive(&inbox, receiver).await;
            let _ = inbox.send(Inbound::Closed(address)).await;
        });
        (sender, task)
    }

    async fn drive(
        mut self,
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
                        if self.client.delete(TurnInstant::from_std(self.clock)).is_ok() {
                            let _ = flush(self.clock, &mut self.client, &mut self.wire).await;
                        }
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
