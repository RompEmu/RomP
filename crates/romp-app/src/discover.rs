use crate::romm::client::{check_version, Client};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use url::Url;

pub const NAMES: [&str; 4] = ["romm.local", "romm", "romm.lan", "romm.home"];
pub const SCAN_TIME: Duration = Duration::from_secs(5);
/// Addresses with nothing on them don't answer at all, so each try gives up quickly; a RomM
/// server on the same network answers in well under that.
const PROBE_TIMEOUT: Duration = Duration::from_millis(1000);
/// Enough at once to try four networks within the scan's five seconds.
const PARALLEL: usize = 256;
const VIRTUAL: [&str; 7] = [
    "docker", "br-", "veth", "vmnet", "vboxnet", "bridge", "utun",
];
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

/// Hosts of every network in turn, so a scan cut short has covered each one as far.
pub fn network_candidates(nets: &[[u8; 3]]) -> Vec<Url> {
    (1..=254u8)
        .flat_map(|d| {
            nets.iter()
                .map(move |[a, b, c]| format!("http://{a}.{b}.{c}.{d}:8080/"))
        })
        .filter_map(|s| Url::parse(&s).ok())
        .collect()
}

/// Networks made for containers, virtual machines and VPNs, where RomM's own server isn't.
pub fn is_virtual(interface: &str) -> bool {
    VIRTUAL.iter().any(|prefix| interface.starts_with(prefix))
}

/// Adds a server unless it's already listed; one reached both by name and by address keeps the name.
/// The same version at one address is one server, whichever port answered: often RomM's own
/// port and a proxy in front of it.
pub fn add(list: &mut Vec<Found>, found: Found) {
    if list.iter().any(|f| f.url == found.url) {
        return;
    }
    let same = found.addr.and_then(|addr| {
        list.iter().position(|f| {
            f.addr.is_some_and(|a| a.ip() == addr.ip()) && f.version == found.version
        })
    });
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
    let heartbeat = Client::for_probe(url.clone(), PROBE_TIMEOUT)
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
        .filter(|i| !i.is_loopback() && !is_virtual(&i.name))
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

    #[test]
    fn networks_are_scanned_side_by_side() {
        let urls = network_candidates(&[[192, 168, 1], [10, 0, 0]]);
        assert_eq!(urls[0].as_str(), "http://192.168.1.1:8080/");
        assert_eq!(urls[1].as_str(), "http://10.0.0.1:8080/");
        assert_eq!(urls[2].as_str(), "http://192.168.1.2:8080/");
        assert_eq!(urls.len(), 508);
    }

    #[test]
    fn virtual_machine_and_container_networks_are_skipped() {
        for name in [
            "docker0",
            "br-1a2b",
            "veth12",
            "vmnet8",
            "vboxnet0",
            "bridge100",
            "utun3",
        ] {
            assert!(is_virtual(name), "{name}");
        }
        for name in ["en0", "eth0", "wlan0", "wlp2s0", "Ethernet", "Wi-Fi"] {
            assert!(!is_virtual(name), "{name}");
        }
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

    #[test]
    fn a_server_behind_two_ports_of_one_address_is_listed_once() {
        let mut list = Vec::new();
        add(
            &mut list,
            found("http://192.168.1.5:8080/", "192.168.1.5:8080"),
        );
        add(&mut list, found("https://romm.local/", "192.168.1.5:443"));
        let urls: Vec<&str> = list.iter().map(|f| f.url.as_str()).collect();
        assert_eq!(urls, ["https://romm.local/"]);
        let mut other = found("http://192.168.1.5:9090/", "192.168.1.5:9090");
        other.version = "3.9.0".into();
        add(&mut list, other);
        assert_eq!(list.len(), 2, "another version is another server");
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
