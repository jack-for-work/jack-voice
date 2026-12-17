//! TURN host resolution.
//!
//! The Linux engine links glibc statically. glibc's `getaddrinfo` still loads the
//! host's NSS modules, which pull in the host's shared libc; when that libc differs
//! from the one linked into the engine the process can die with a signal. On Linux
//! TURN names are therefore resolved in Rust from /etc/hosts and /etc/resolv.conf.
//! Other platforms keep using the system resolver.

use anyhow::Result;
use std::net::{IpAddr, SocketAddr};

/// Resolves a TURN host to socket addresses. IP literals never reach a resolver.
pub(super) async fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    lookup(host, port).await
}

#[cfg(not(target_os = "linux"))]
async fn lookup(host: &str, port: u16) -> Result<Vec<SocketAddr>> {
    Ok(tokio::net::lookup_host((host, port)).await?.collect())
}

#[cfg(target_os = "linux")]
async fn lookup(host: &str, port: u16) -> Result<Vec<SocketAddr>> {
    linux::lookup(host, port, linux::Sources::system).await
}

#[cfg(target_os = "linux")]
mod linux {
    use anyhow::Result;
    use hickory_resolver::Resolver;
    use hickory_resolver::config::{LookupIpStrategy, ResolveHosts, ResolverConfig, ResolverOpts};
    use hickory_resolver::net::runtime::TokioRuntimeProvider;
    use hickory_resolver::system_conf::parse_resolv_conf;
    use std::net::{IpAddr, SocketAddr};

    // glibc queries the local machine when resolv.conf lists no name server.
    const DEFAULT_NAME_SERVER: &[u8] = b"\nnameserver 127.0.0.1\n";

    pub(super) struct Sources {
        pub resolv_conf: Vec<u8>,
        pub hosts: Vec<u8>,
        pub dns_port: u16,
    }

    impl Sources {
        /// Reads the system files. This blocks.
        pub(super) fn system() -> Self {
            Self {
                resolv_conf: std::fs::read("/etc/resolv.conf").unwrap_or_default(),
                hosts: std::fs::read("/etc/hosts").unwrap_or_default(),
                dns_port: 53,
            }
        }
    }

    enum Plan {
        Hosts(Vec<IpAddr>),
        Dns(Box<(ResolverConfig, ResolverOpts)>),
    }

    pub(super) async fn lookup(
        host: &str,
        port: u16,
        load: impl FnOnce() -> Sources + Send + 'static,
    ) -> Result<Vec<SocketAddr>> {
        let name = host.to_owned();
        // File reads can block for seconds; keep them off the engine's one-thread
        // runtime. The caller's TURN deadline still bounds the wait.
        let plan = tokio::task::spawn_blocking(move || plan(&name, &load())).await??;
        let addresses = match plan {
            Plan::Hosts(addresses) => addresses,
            Plan::Dns(dns) => {
                let (config, options) = *dns;
                Resolver::builder_with_config(config, TokioRuntimeProvider::default())
                    .with_options(options)
                    .build()?
                    .lookup_ip(host)
                    .await?
                    .iter()
                    .collect()
            }
        };
        Ok(addresses
            .into_iter()
            .map(|ip| SocketAddr::new(ip, port))
            .collect())
    }

    fn plan(host: &str, sources: &Sources) -> Result<Plan> {
        // Like glibc's files source: the name as given, both families, before any
        // search domain or name server.
        let addresses = hosts_lookup(&sources.hosts, host);
        if !addresses.is_empty() {
            return Ok(Plan::Hosts(addresses));
        }
        let (mut config, mut options) = parse_resolv_conf(&sources.resolv_conf).or_else(|_| {
            parse_resolv_conf([sources.resolv_conf.as_slice(), DEFAULT_NAME_SERVER].concat())
        })?;
        for server in &mut config.name_servers {
            for connection in &mut server.connections {
                connection.port = sources.dns_port;
            }
        }
        // Return both families like getaddrinfo; the TURN race tries each address.
        options.ip_strategy = LookupIpStrategy::Ipv4AndIpv6;
        // The hosts file was checked above and must not answer search-domain names.
        options.use_hosts_file = ResolveHosts::Never;
        Ok(Plan::Dns(Box::new((config, options))))
    }

    /// Addresses listed for `name` in a hosts file, in file order.
    fn hosts_lookup(hosts: &[u8], name: &str) -> Vec<IpAddr> {
        let name = name.strip_suffix('.').unwrap_or(name);
        let mut addresses = Vec::new();
        for line in String::from_utf8_lossy(hosts).lines() {
            let mut fields = line
                .split('#')
                .next()
                .unwrap_or_default()
                .split_whitespace();
            let Some(Ok(address)) = fields.next().map(str::parse::<IpAddr>) else {
                continue;
            };
            if fields.any(|alias| alias.eq_ignore_ascii_case(name)) && !addresses.contains(&address)
            {
                addresses.push(address);
            }
        }
        addresses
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
        use std::time::{Duration, Instant};

        const DEADLINE: Duration = Duration::from_secs(5);
        const RESOLV_CONF: &str = "nameserver 127.0.0.1\noptions timeout:1 attempts:1\n";

        fn sources(resolv_conf: &str, hosts: &str, dns: &UdpSocket) -> Sources {
            Sources {
                resolv_conf: resolv_conf.as_bytes().to_vec(),
                hosts: hosts.as_bytes().to_vec(),
                dns_port: dns.local_addr().unwrap().port(),
            }
        }

        async fn resolve(host: &str, sources: Sources) -> BTreeSet<SocketAddr> {
            tokio::time::timeout(DEADLINE, lookup(host, 3478, move || sources))
                .await
                .expect("lookup timed out")
                .unwrap()
                .into_iter()
                .collect()
        }

        fn addresses(values: &[&str]) -> BTreeSet<SocketAddr> {
            values.iter().map(|value| value.parse().unwrap()).collect()
        }

        /// How the fake name server answers.
        #[derive(Clone, Copy)]
        enum Dns {
            /// Never replies.
            Silent,
            /// Answers every A query with this address.
            Always([u8; 4]),
            /// Answers A queries under `example.net.` and returns NXDOMAIN otherwise.
            ExampleNet([u8; 4]),
        }

        /// Serves `dns` on `socket` until it goes quiet, counting the queries it saw.
        /// Queries other than A get an empty answer.
        fn serve_dns(socket: UdpSocket, dns: Dns) -> std::thread::JoinHandle<usize> {
            socket
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            std::thread::spawn(move || {
                let mut queries = 0;
                let mut buffer = [0; 512];
                while let Ok((length, peer)) = socket.recv_from(&mut buffer) {
                    queries += 1;
                    let query = &buffer[..length];
                    // Header, then QNAME labels, then QTYPE and QCLASS.
                    let mut end = 12;
                    let mut name = String::new();
                    while query[end] != 0 {
                        let label = usize::from(query[end]);
                        name.push_str(&String::from_utf8_lossy(&query[end + 1..end + 1 + label]));
                        name.push('.');
                        end += label + 1;
                    }
                    let qtype = u16::from_be_bytes([query[end + 1], query[end + 2]]);
                    end += 5;
                    let answer = match dns {
                        Dns::Silent => continue,
                        Dns::Always(address) => Some(address),
                        Dns::ExampleNet(address) => name
                            .to_ascii_lowercase()
                            .ends_with(".example.net.")
                            .then_some(address),
                    };
                    let a = qtype == 1 && answer.is_some();
                    let nxdomain = answer.is_none();
                    let mut response = query[..end].to_vec();
                    response[2..4].copy_from_slice(&[0x81, if nxdomain { 0x83 } else { 0x80 }]);
                    response[4..12].copy_from_slice(&[0, 1, 0, u8::from(a), 0, 0, 0, 0]);
                    if let (true, Some(address)) = (a, answer) {
                        response.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
                        response.extend_from_slice(&address);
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
                RESOLV_CONF,
                "# comment\n192.0.2.7 turn.test relay\n2001:db8::7 turn.test\n",
                &dns,
            );
            let server = serve_dns(dns, Dns::Always([198, 51, 100, 1]));
            assert_eq!(
                resolve("turn.test", sources).await,
                addresses(&["192.0.2.7:3478", "[2001:db8::7]:3478"])
            );
            assert_eq!(server.join().unwrap(), 0);
        }

        #[tokio::test]
        async fn one_family_in_the_hosts_file_skips_dns_for_the_other() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let sources = sources(RESOLV_CONF, "192.0.2.7 turn.test\n", &dns);
            let server = serve_dns(dns, Dns::Silent);
            let start = Instant::now();
            assert_eq!(
                resolve("turn.test", sources).await,
                addresses(&["192.0.2.7:3478"])
            );
            let elapsed = start.elapsed();
            assert_eq!(server.join().unwrap(), 0);
            assert!(elapsed < Duration::from_millis(500), "{elapsed:?}");
        }

        #[tokio::test]
        async fn an_exact_hosts_name_wins_over_a_search_domain_match() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let sources = sources(
                "nameserver 127.0.0.1\nsearch example.net\noptions timeout:1 attempts:1\n",
                "192.0.2.7 relay\n",
                &dns,
            );
            let server = serve_dns(dns, Dns::Always([198, 51, 100, 2]));
            assert_eq!(
                resolve("relay", sources).await,
                addresses(&["192.0.2.7:3478"])
            );
            assert_eq!(server.join().unwrap(), 0);
        }

        #[tokio::test]
        async fn localhost_resolves_to_loopback_without_dns() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let sources = sources(RESOLV_CONF, "", &dns);
            let server = serve_dns(dns, Dns::Always([198, 51, 100, 1]));
            assert_eq!(
                resolve("localhost", sources).await,
                addresses(&["127.0.0.1:3478", "[::1]:3478"])
            );
            assert_eq!(server.join().unwrap(), 0);
        }

        #[tokio::test]
        async fn other_names_are_queried_over_dns() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let sources = sources(RESOLV_CONF, "192.0.2.7 turn.test\n", &dns);
            let server = serve_dns(dns, Dns::Always([198, 51, 100, 4]));
            assert_eq!(
                resolve("relay.example.", sources).await,
                addresses(&["198.51.100.4:3478"])
            );
            assert!(server.join().unwrap() > 0);
        }

        #[tokio::test]
        async fn resolv_conf_without_name_servers_queries_the_local_machine() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let sources = sources("# no name servers\n", "", &dns);
            let server = serve_dns(dns, Dns::Always([198, 51, 100, 5]));
            assert_eq!(
                resolve("relay.example.", sources).await,
                addresses(&["198.51.100.5:3478"])
            );
            assert!(server.join().unwrap() > 0);
        }

        #[tokio::test]
        async fn resolv_conf_without_name_servers_keeps_its_search_domains() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let sources = sources(
                "search example.net\noptions timeout:1 attempts:1\n",
                "",
                &dns,
            );
            let server = serve_dns(dns, Dns::ExampleNet([198, 51, 100, 6]));
            assert_eq!(
                resolve("relay", sources).await,
                addresses(&["198.51.100.6:3478"])
            );
            assert!(server.join().unwrap() > 0);
        }

        #[tokio::test]
        async fn reading_the_system_files_does_not_stall_other_tasks() {
            let dns = UdpSocket::bind("127.0.0.1:0").unwrap();
            let sources = sources(RESOLV_CONF, "192.0.2.7 turn.test\n", &dns);
            let slow_read = move || {
                std::thread::sleep(Duration::from_millis(600));
                sources
            };
            let start = Instant::now();
            // The test runtime has one thread, like the WebRTC worker.
            let (resolved, ticked) = tokio::join!(lookup("turn.test", 3478, slow_read), async {
                tokio::time::sleep(Duration::from_millis(50)).await;
                start.elapsed()
            });
            assert_eq!(
                resolved.unwrap(),
                ["192.0.2.7:3478".parse::<SocketAddr>().unwrap()]
            );
            assert!(ticked < Duration::from_millis(400), "{ticked:?}");
        }
    }
}
