//! End-to-end tests of the diagnosis against local servers and a fake
//! ICMP layer: every probe really runs, nothing leaves this machine.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::dns::tests::{echo_answer, serve};
use super::*;

#[derive(Default)]
struct FakeNet {
    adapters: Vec<Adapter>,
    gateway_answers: bool,
    internet_answers: bool,
    /// Hop addresses by TTL (index 0 = TTL 1); the last one is the target.
    route: Vec<Option<Ipv4Addr>>,
    /// Largest ICMP payload that fits the path.
    max_payload: u16,
    pings: AtomicUsize,
}

const GATEWAY: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);

impl NetProbe for FakeNet {
    fn adapters(&self) -> Result<Vec<Adapter>> {
        Ok(self.adapters.clone())
    }
    fn ping(&self, target: Ipv4Addr, _timeout: Duration) -> Option<f64> {
        self.pings.fetch_add(1, Ordering::Relaxed);
        let up = if target == GATEWAY {
            self.gateway_answers
        } else {
            self.internet_answers
        };
        up.then_some(if target == GATEWAY { 2.0 } else { 15.0 })
    }
    fn ping_ttl(&self, _target: Ipv4Addr, ttl: u8, _timeout: Duration) -> HopReply {
        let i = ttl as usize - 1;
        match self.route.get(i) {
            Some(Some(a)) if i + 1 == self.route.len() => HopReply::Reached {
                from: *a,
                rtt_ms: ttl as f64 * 3.0,
            },
            Some(Some(a)) => HopReply::Transit {
                from: *a,
                rtt_ms: ttl as f64 * 3.0,
            },
            Some(None) => HopReply::NoReply,
            // Past the target: the target answers again.
            None => self
                .route
                .last()
                .copied()
                .flatten()
                .map_or(HopReply::NoReply, |a| HopReply::Reached { from: a, rtt_ms: 40.0 }),
        }
    }
    fn ping_df(&self, _target: Ipv4Addr, payload: u16, _timeout: Duration) -> Option<bool> {
        self.internet_answers.then_some(payload <= self.max_payload)
    }
    fn reverse_name(&self, address: Ipv4Addr) -> Option<String> {
        (address == GATEWAY).then(|| "router.lan".into())
    }
}

fn wifi_adapter(ip: Ipv4Addr, gateway: Option<Ipv4Addr>) -> Adapter {
    Adapter {
        name: "Wi-Fi".into(),
        description: "Intel(R) Wi-Fi 6 AX201 160MHz".into(),
        id: "{0000}".into(),
        index: 7,
        kind: AdapterKind::WiFi,
        up: true,
        mac: "00-11-22-33-44-55".into(),
        ipv4: vec![ip],
        ipv6: vec![],
        gateways: gateway.map(IpAddr::V4).into_iter().collect(),
        dns_servers: vec![IpAddr::V4(GATEWAY)],
        dhcp: true,
        link_speed_bps: 866_000_000,
        mtu: 1500,
    }
}

fn healthy_net() -> FakeNet {
    FakeNet {
        adapters: vec![wifi_adapter(Ipv4Addr::new(192, 168, 1, 20), Some(GATEWAY))],
        gateway_answers: true,
        internet_answers: true,
        max_payload: 1472,
        ..Default::default()
    }
}

/// An HTTP server that answers every request with `reply`.
fn http_server(reply: &'static [u8]) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(reply);
        }
    });
    addr
}

/// A port that accepts TCP connections (the "internet" for TCP checks).
fn open_port() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || for _ in listener.incoming() {});
    addr
}

/// A port nothing listens on.
fn closed_port() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap()
}

fn local_targets(web: &'static [u8]) -> Targets {
    Targets {
        internet_ping: vec![Ipv4Addr::new(1, 1, 1, 1)],
        internet_tcp: vec![open_port()],
        web_host: "www.msftconnecttest.com".into(),
        web_addr_override: Some(http_server(web)),
        ncsi_dns_name: "localhost".into(),
        ncsi_dns_expected: Ipv4Addr::LOCALHOST,
        public_dns: serve(|q| Some(echo_answer(q, &[[93, 184, 216, 34]], 0))),
        dns_test_names: vec!["localhost".into()],
        timeout: Duration::from_millis(1500),
        ..Targets::default()
    }
}

const NCSI_OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 22\r\nConnection: close\r\n\r\nMicrosoft Connect Test";
const PORTAL: &[u8] = b"HTTP/1.1 302 Found\r\nLocation: http://hotspot.example/login\r\nConnection: close\r\n\r\n";
const FILTER: &[u8] = b"HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n<html>Blocked by your administrator</html>";

#[test]
fn healthy_connection() {
    let net = healthy_net();
    let d = diagnose(&net, &local_targets(NCSI_OK));
    assert_eq!(d.verdict.layer, Layer::None, "{:#?}", d);
    assert!(d.verdict.healthy);
    assert!(d.verdict.notes.is_empty(), "{:?}", d.verdict.notes);
    assert_eq!(d.adapter.as_ref().unwrap().name, "Wi-Fi");
    assert!(d.checks.iter().all(|c| c.ok), "{:#?}", d.checks);
    assert!(d.duration_ms < 3000, "{} ms", d.duration_ms);
}

#[test]
fn captive_portal_and_filters_are_recognised() {
    let d = diagnose(&healthy_net(), &local_targets(PORTAL));
    assert_eq!(d.verdict.layer, Layer::SignIn);
    assert!(d.verdict.notes[0].contains("hotspot.example/login"));

    let d = diagnose(&healthy_net(), &local_targets(FILTER));
    assert_eq!(d.verdict.layer, Layer::Filter);
    assert!(d.verdict.advice.contains("403"));
}

#[test]
fn router_and_line_failures() {
    let mut targets = local_targets(NCSI_OK);
    targets.internet_tcp = vec![closed_port()];

    let mut net = healthy_net();
    net.gateway_answers = false;
    net.internet_answers = false;
    assert_eq!(diagnose(&net, &targets).verdict.layer, Layer::Router);

    let mut net = healthy_net();
    net.internet_answers = false;
    let d = diagnose(&net, &targets);
    assert_eq!(d.verdict.layer, Layer::Internet);
    assert!(d.verdict.title.contains("beyond your router"));
}

#[test]
fn router_that_ignores_pings_is_only_a_note() {
    let mut net = healthy_net();
    net.gateway_answers = false;
    let d = diagnose(&net, &local_targets(NCSI_OK));
    assert!(d.verdict.healthy);
    assert!(d.verdict.notes.iter().any(|n| n.contains("ignores pings")));
}

#[test]
fn no_adapter_and_dhcp_failure() {
    let mut net = healthy_net();
    net.adapters.clear();
    net.internet_answers = false;
    let mut targets = local_targets(NCSI_OK);
    targets.internet_tcp = vec![closed_port()];
    assert_eq!(diagnose(&net, &targets).verdict.title, "No network connection");

    net.adapters = vec![wifi_adapter(Ipv4Addr::new(169, 254, 10, 2), None)];
    let d = diagnose(&net, &targets);
    assert_eq!(d.verdict.layer, Layer::Adapter);
    assert!(d.verdict.title.contains("no address"));
    assert!(d.checks[0].detail.contains("169.254"));
}

#[test]
fn broken_dns_points_at_the_resolver() {
    let mut targets = local_targets(NCSI_OK);
    targets.dns_test_names = vec!["pctools-test.invalid".into()];
    let d = diagnose(&healthy_net(), &targets);
    assert_eq!(d.verdict.layer, Layer::Dns);
    assert!(d.verdict.title.contains("Your DNS server"), "{}", d.verdict.title);

    // And when the public server is silent as well.
    targets.public_dns = serve(|_| None);
    let d = diagnose(&healthy_net(), &targets);
    assert_eq!(d.verdict.title, "DNS is failing");
}

#[test]
fn primary_adapter_prefers_wired_with_gateway() {
    let wifi = wifi_adapter(Ipv4Addr::new(192, 168, 1, 20), Some(GATEWAY));
    let mut wired = wifi.clone();
    wired.name = "Ethernet".into();
    wired.kind = AdapterKind::Ethernet;
    let mut vpn = wifi.clone();
    vpn.name = "WireGuard".into();
    vpn.kind = AdapterKind::from_if_type(53, "WireGuard Tunnel");
    let mut no_gw = wired.clone();
    no_gw.name = "Ethernet 2".into();
    no_gw.gateways.clear();
    let list = vec![vpn.clone(), no_gw, wifi.clone(), wired];
    assert_eq!(primary_adapter(&list).unwrap().name, "Ethernet");
    assert_eq!(primary_adapter(&list[..3]).unwrap().name, "Wi-Fi");
    // A VM's only connection is a Hyper-V adapter: it still counts.
    let mut hyperv = vpn;
    hyperv.kind = AdapterKind::from_if_type(6, "Microsoft Hyper-V Network Adapter");
    assert_eq!(hyperv.kind, AdapterKind::Virtual);
    assert_eq!(primary_adapter(&[hyperv]).unwrap().kind, AdapterKind::Virtual);
    assert_eq!(
        AdapterKind::from_if_type(6, "Hyper-V Virtual Ethernet Adapter"),
        AdapterKind::Virtual
    );
    assert_eq!(AdapterKind::from_if_type(6, "Realtek PCIe 2.5GbE"), AdapterKind::Ethernet);
    assert_eq!(AdapterKind::from_if_type(71, "Intel Wi-Fi"), AdapterKind::WiFi);
}

#[test]
fn traceroute_orders_names_and_stops() {
    let target = Ipv4Addr::new(1, 1, 1, 1);
    let mut net = healthy_net();
    net.route = vec![Some(GATEWAY), None, Some(Ipv4Addr::new(80, 110, 0, 1)), Some(target)];
    let hops = traceroute(&net, target, 30);
    assert_eq!(hops.len(), 4, "{hops:#?}");
    assert_eq!(hops[0].name.as_deref(), Some("router.lan"));
    assert!(hops[1].address.is_none());
    assert!(hops[3].reached);
    assert_eq!(hops.iter().map(|h| h.ttl).collect::<Vec<_>>(), vec![1, 2, 3, 4]);

    // Silence at the end is trimmed.
    let hops = assemble_hops(vec![
        (3, HopReply::NoReply),
        (
            1,
            HopReply::Transit {
                from: GATEWAY,
                rtt_ms: 1.0,
            },
        ),
        (2, HopReply::NoReply),
    ]);
    assert_eq!(hops.len(), 1);
}

#[test]
fn path_mtu_by_binary_search() {
    let target = Ipv4Addr::new(1, 1, 1, 1);
    let mut net = healthy_net();
    assert_eq!(path_mtu(&net, target).mtu, Some(1500));

    net.max_payload = 1464; // PPPoE
    let r = path_mtu(&net, target);
    assert_eq!(r.mtu, Some(1492));
    assert!(r.detail.contains("PPPoE"));

    net.max_payload = 1372;
    assert_eq!(path_mtu(&net, target).mtu, Some(1400));
    net.max_payload = 1172;
    assert!(path_mtu(&net, target).detail.contains("unusually small"));

    net.internet_answers = false;
    assert_eq!(path_mtu(&net, target).mtu, None);
}

#[test]
fn ping_series_counts_loss() {
    let net = healthy_net();
    let s = ping_series(&net, GATEWAY, 5, Duration::from_millis(1));
    assert_eq!(s.loss_percent, 0.0);
    let mut down = healthy_net();
    down.gateway_answers = false;
    assert_eq!(ping_series(&down, GATEWAY, 3, Duration::from_millis(1)).loss_percent, 100.0);
}

/// A minimal stand-in for Cloudflare's speed endpoints.
fn speed_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || handle_speed(stream));
        }
    });
    addr
}

fn handle_speed(mut s: TcpStream) {
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if s.read(&mut b).unwrap_or(0) == 0 {
            return;
        }
        head.push(b[0]);
    }
    let head = String::from_utf8_lossy(&head).to_string();
    let line = head.lines().next().unwrap_or("").to_string();
    if let Some(rest) = line.strip_prefix("GET /__down?bytes=") {
        let n: u64 = rest.split(' ').next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {n}\r\nConnection: close\r\n\r\n");
        let chunk = [0u8; 64 * 1024];
        let mut left = n;
        while left > 0 {
            let k = left.min(chunk.len() as u64) as usize;
            if s.write_all(&chunk[..k]).is_err() {
                return;
            }
            left -= k as u64;
        }
    } else if line.starts_with("POST /__up") {
        // Like the real endpoint: a body with a length, never chunked.
        let Some(mut left) = head.lines().find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .and_then(|v| v.trim().parse::<u64>().ok())
        }) else {
            let _ = s.write_all(b"HTTP/1.1 411 Length Required\r\nContent-Length: 0\r\n\r\n");
            return;
        };
        let mut buf = [0u8; 64 * 1024];
        while left > 0 {
            match s.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => left = left.saturating_sub(n as u64),
            }
        }
        let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    } else {
        let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
    }
}

#[test]
fn speed_test_against_a_local_server() {
    let probe = healthy_net();
    let targets = speed::SpeedTargets {
        hosts: vec![speed_server().to_string()],
        scheme: "http".into(),
        streams: 2,
        phase_secs: 1.5,
        request_bytes: 20_000_000,
        ..Default::default()
    };
    if !speed::curl_available(&targets) {
        eprintln!("curl not installed; skipping");
        return;
    }
    let progress = speed::SpeedProgress::default();
    let r = speed::run(&probe, &targets, &progress);
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    // Localhost is fast, but a busy two-core CI runner can starve curl, so
    // only check that something was measured.
    assert!(r.download_mbps > 0.0, "download {:.1} Mbit/s", r.download_mbps);
    assert!(r.upload_mbps > 0.0, "upload {:.1} Mbit/s", r.upload_mbps);
    assert_eq!(r.grade, Some(speed::BloatGrade::APlus));
    assert!(r.bytes_used > 0);
    assert_eq!(progress.phase(), speed::Phase::Done);
    assert!(!progress.throughput.lock().unwrap().is_empty());
    assert!(
        progress
            .latency
            .lock()
            .unwrap()
            .iter()
            .any(|(_, _, p)| *p == speed::Phase::Download)
    );
}

#[test]
fn speed_test_cancels_quickly_and_reports_failures() {
    let probe = healthy_net();
    let targets = speed::SpeedTargets {
        hosts: vec![closed_port().to_string()],
        scheme: "http".into(),
        streams: 1,
        phase_secs: 1.0,
        ..Default::default()
    };
    if !speed::curl_available(&targets) {
        return;
    }
    let r = speed::run(&probe, &targets, &speed::SpeedProgress::default());
    assert_eq!(r.download_mbps, 0.0);
    assert!(r.notes.iter().any(|n| n.starts_with("Download failed")), "{:?}", r.notes);

    let progress = speed::SpeedProgress::default();
    progress.cancel.store(true, Ordering::Relaxed);
    let started = std::time::Instant::now();
    let r = speed::run(
        &probe,
        &speed::SpeedTargets {
            hosts: vec![speed_server().to_string()],
            scheme: "http".into(),
            ..Default::default()
        },
        &progress,
    );
    assert!(r.cancelled);
    assert!(started.elapsed() < Duration::from_secs(2));
}
