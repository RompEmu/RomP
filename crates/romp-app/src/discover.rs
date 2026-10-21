use crate::romm::client::{check_version, Client};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use url::Url;

pub const NAMES: [&str; 4] = ["romm.local", "romm", "romm.lan", "romm.home"];
pub const SCAN_TIME: Duration = Duration::from_secs(5);
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
const PARALLEL: usize = 128;
const MAX_NETWORKS: usize = 4;

/// A RomM server that answered, and the address it answered on.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub url: Url,
    pub version: String,
    pub addr: Option<SocketAddr>,
}

impl Found {
    pub fn by_name(&self) -> bool {
        self.url
            .host_str()
            .is_some_and(|h| h.parse::<IpAddr>().is_err())
    }
}

pub fn name_candidates() -> Vec<Url> {
    NAMES
        .iter()
        .flat_map(|name| {
            [
                format!("https://{name}/"),
                format!("http://{name}/"),
                format!("https://{name}:8080/"),
                format!("http://{name}:8080/"),
            ]
        })
        .filter_map(|s| Url::parse(&s).ok())
        .collect()
}

fn private(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 10 || (a == 172 && (16..32).contains(&b)) || (a == 192 && b == 168)
}

/// The /24 around each private address, so a scan stays on the networks this computer is on.
pub fn networks(addrs: &[Ipv4Addr]) -> Vec<[u8; 3]> {
    let mut nets = Vec::new();
    for ip in addrs.iter().copied().filter(|ip| private(*ip)) {
        let [a, b, c, _] = ip.octets();
        if !nets.contains(&[a, b, c]) && nets.len() < MAX_NETWORKS {
            nets.push([a, b, c]);
        }
    }
    nets
}

pub fn network_candidates(nets: &[[u8; 3]]) -> Vec<Url> {
    nets.iter()
        .flat_map(|[a, b, c]| (1..=254u8).map(move |d| format!("http://{a}.{b}.{c}.{d}:8080/")))
        .filter_map(|s| Url::parse(&s).ok())
        .collect()
}

/// Adds a server unless it's already listed; one reached both by name and by address keeps the name.
pub fn add(list: &mut Vec<Found>, found: Found) {
    if list.iter().any(|f| f.url == found.url) {
        return;
    }
    let same = found
        .addr
        .and_then(|addr| list.iter().position(|f| f.addr == Some(addr)));
    match same {
        Some(i) if found.by_name() && !list[i].by_name() => list[i] = found,
        Some(_) => {}
        None => list.push(found),
    }
}

pub async fn scan<F, Fut>(
    candidates: Vec<Url>,
    probe: F,
    within: Duration,
    mut found: impl FnMut(Found),
) where
    F: Fn(Url) -> Fut,
    Fut: Future<Output = Option<Found>> + Send + 'static,
{
    let deadline = tokio::time::Instant::now() + within;
    let mut pending = candidates.into_iter();
    let mut running = tokio::task::JoinSet::new();
    loop {
        while running.len() < PARALLEL {
            match pending.next() {
                Some(url) => {
                    running.spawn(probe(url));
                }
                None => break,
            }
        }
        match tokio::time::timeout_at(deadline, running.join_next()).await {
            Ok(Some(Ok(Some(f)))) => found(f),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
    running.abort_all();
}

pub async fn probe(url: Url) -> Option<Found> {
    let heartbeat = Client::with_request_timeout(url.clone(), PROBE_TIMEOUT)
        .heartbeat()
        .await
        .ok()?;
    check_version(&heartbeat.system.version).ok()?;
    let host = url.host_str()?.to_string();
    let port = url.port_or_known_default()?;
    let addr = tokio::net::lookup_host((host.as_str(), port))
        .await
        .ok()
        .and_then(|mut addrs| addrs.find(SocketAddr::is_ipv4));
    Some(Found {
        url,
        version: heartbeat.system.version,
        addr,
    })
}

pub fn local_addrs() -> Vec<Ipv4Addr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) => Some(ip),
            IpAddr::V6(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, SocketAddr};
    use std::time::{Duration, Instant};

    #[test]
    fn names_are_tried_on_both_schemes_and_both_ports() {
        let urls: Vec<String> = name_candidates().iter().map(Url::to_string).collect();
        assert_eq!(urls.len(), 16);
        assert!(urls.contains(&"https://romm.local/".to_string()));
        assert!(urls.contains(&"http://romm:8080/".to_string()));
    }

    #[test]
    fn only_private_networks_are_scanned_and_at_most_four() {
        let addrs = [
            Ipv4Addr::new(192, 168, 1, 20),
            Ipv4Addr::new(192, 168, 1, 21),
            Ipv4Addr::new(8, 8, 8, 8),
            Ipv4Addr::new(169, 254, 3, 4),
            Ipv4Addr::new(10, 0, 0, 5),
            Ipv4Addr::new(172, 16, 4, 1),
            Ipv4Addr::new(172, 32, 0, 1),
            Ipv4Addr::new(10, 1, 0, 5),
            Ipv4Addr::new(10, 2, 0, 5),
        ];
        assert_eq!(
            networks(&addrs),
            [[192, 168, 1], [10, 0, 0], [172, 16, 4], [10, 1, 0]]
        );
    }

    #[test]
    fn a_network_is_every_host_on_port_8080() {
        let urls = network_candidates(&[[192, 168, 1]]);
        assert_eq!(urls.len(), 254);
        assert_eq!(urls[0].as_str(), "http://192.168.1.1:8080/");
        assert_eq!(urls[253].as_str(), "http://192.168.1.254:8080/");
    }

    fn found(url: &str, addr: &str) -> Found {
        Found {
            url: url.parse().unwrap(),
            version: "4.0.0".into(),
            addr: addr.parse::<SocketAddr>().ok(),
        }
    }

    #[test]
    fn a_server_found_by_name_and_address_is_listed_once_by_name() {
        let mut list = Vec::new();
        add(
            &mut list,
            found("http://192.168.1.5:8080/", "192.168.1.5:8080"),
        );
        add(
            &mut list,
            found("http://romm.local:8080/", "192.168.1.5:8080"),
        );
        add(&mut list, found("http://romm:8080/", "192.168.1.5:8080"));
        add(
            &mut list,
            found("http://192.168.1.9:8080/", "192.168.1.9:8080"),
        );
        let urls: Vec<&str> = list.iter().map(|f| f.url.as_str()).collect();
        assert_eq!(
            urls,
            ["http://romm.local:8080/", "http://192.168.1.9:8080/"]
        );
    }

    #[tokio::test]
    async fn the_scan_reports_answers_and_gives_up_on_time() {
        let candidates = network_candidates(&[[10, 0, 0]]);
        let started = Instant::now();
        let mut seen = Vec::new();
        scan(
            candidates,
            |url: url::Url| async move {
                if url.host_str() == Some("10.0.0.7") {
                    Some(Found {
                        url,
                        version: "4.0.0".into(),
                        addr: None,
                    })
                } else {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    None
                }
            },
            Duration::from_millis(300),
            |f| seen.push(f.url.to_string()),
        )
        .await;
        assert_eq!(seen, ["http://10.0.0.7:8080/"]);
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
