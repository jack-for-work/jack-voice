//! TURN host resolution.

use anyhow::Result;
use std::net::SocketAddr;

/// Resolves a TURN host to socket addresses.
pub(super) async fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>> {
    Ok(tokio::net::lookup_host((host, port)).await?.collect())
}

#[cfg(all(test, target_os = "linux"))]
mod linux {
    use anyhow::{Result, bail};
    use std::net::SocketAddr;

    pub(super) struct Sources {
        pub resolv_conf: Vec<u8>,
        pub hosts: Vec<u8>,
        pub dns_port: u16,
    }

    pub(super) async fn lookup(
        host: &str,
        port: u16,
        sources: &Sources,
    ) -> Result<Vec<SocketAddr>> {
        let _ = (
            host,
            port,
            &sources.resolv_conf,
            &sources.hosts,
            sources.dns_port,
        );
        bail!("TURN hosts are not resolved in Rust yet")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ip_literals_resolve_without_a_lookup() {
        assert_eq!(
            resolve("192.0.2.9", 443).await.unwrap(),
            ["192.0.2.9:443".parse::<SocketAddr>().unwrap()]
        );
        assert_eq!(
            resolve("2001:db8::1", 5349).await.unwrap(),
            ["[2001:db8::1]:5349".parse::<SocketAddr>().unwrap()]
        );
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use super::super::linux::{Sources, lookup};
        use std::collections::BTreeSet;
        use std::net::{SocketAddr, UdpSocket};
        use std::time::Duration;

        const DEADLINE: Duration = Duration::from_secs(5);

        fn sources(hosts: &str, dns: &UdpSocket) -> Sources {
            Sources {
                resolv_conf: b"nameserver 127.0.0.1\noptions timeout:1 attempts:1\n".to_vec(),
                hosts: hosts.as_bytes().to_vec(),
                dns_port: dns.local_addr().unwrap().port(),
            }
        }

        async fn resolve(host: &str, sources: &Sources) -> BTreeSet<SocketAddr> {
            tokio::time::timeout(DEADLINE, lookup(host, 3478, sources))
                .await
                .expect("lookup timed out")
                .unwrap()
                .into_iter()
                .collect()
        }

        fn addresses(values: &[&str]) -> BTreeSet<SocketAddr> {
            values.iter().map(|value| value.parse().unwrap()).collect()
        }

        /// Answers every query on `socket` with `answer` for A queries and no
        /// records for anything else, counting the queries it saw.
        fn serve_dns(socket: UdpSocket, answer: [u8; 4]) -> std::thread::JoinHandle<usize> {
            socket
                .set_read_timeout(Some(Duration::from_millis(300)))
                .unwrap();
            std::thread::spawn(move || {
                let mut queries = 0;
                let mut buffer = [0; 512];
                while let Ok((length, peer)) = socket.recv_from(&mut buffer) {
                    queries += 1;
                    let query = &buffer[..length];
                    // Header, then QNAME labels, then QTYPE and QCLASS.
                    let mut end = 12;
                    while query[end] != 0 {
                        end += usize::from(query[end]) + 1;
                    }
                    let qtype = u16::from_be_bytes([query[end + 1], query[end + 2]]);
                    end += 5;
                    let a = qtype == 1;
                    let mut response = query[..end].to_vec();
                    response[2..4].copy_from_slice(&[0x81, 0x80]);
                    response[4..12].copy_from_slice(&[0, 1, 0, u8::from(a), 0, 0, 0, 0]);
                    if a {
                        response.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
                        response.extend_from_slice(&answer);
                    }
                    socket.send_to(&response, peer).unwrap();
                }
                queries
            })
        }

        #[tokio::test]
        async fn hosts_file_names_resolve_without_dns() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let sources = sources(
                "# comment\n192.0.2.7 turn.test relay\n2001:db8::7 turn.test\n",
                &dns,
            );
            let server = serve_dns(dns, [198, 51, 100, 1]);
            assert_eq!(
                resolve("turn.test", &sources).await,
                addresses(&["192.0.2.7:3478", "[2001:db8::7]:3478"])
            );
            assert_eq!(server.join().unwrap(), 0);
        }

        #[tokio::test]
        async fn localhost_resolves_to_loopback_without_dns() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let sources = sources("", &dns);
            let server = serve_dns(dns, [198, 51, 100, 1]);
            assert_eq!(
                resolve("localhost", &sources).await,
                addresses(&["127.0.0.1:3478", "[::1]:3478"])
            );
            assert_eq!(server.join().unwrap(), 0);
        }

        #[tokio::test]
        async fn other_names_are_queried_over_dns() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let sources = sources("192.0.2.7 turn.test\n", &dns);
            let server = serve_dns(dns, [198, 51, 100, 4]);
            assert_eq!(
                resolve("relay.example.", &sources).await,
                addresses(&["198.51.100.4:3478"])
            );
            assert!(server.join().unwrap() > 0);
        }

        #[tokio::test]
        async fn resolv_conf_without_name_servers_queries_the_local_machine() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let mut sources = sources("", &dns);
            sources.resolv_conf = b"# no name servers\n".to_vec();
            let server = serve_dns(dns, [198, 51, 100, 5]);
            assert_eq!(
                resolve("relay.example.", &sources).await,
                addresses(&["198.51.100.5:3478"])
            );
            assert!(server.join().unwrap() > 0);
        }
    }
}
