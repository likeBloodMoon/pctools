//! Network diagnostics: everything that can be decided without Windows.
//!
//! The diagnosis follows the layers a connection depends on, in order:
//! the adapter, the router, the internet, DNS, the web (where a hotel or
//! train "sign-in" page shows up), and finally whether traffic is filtered.
//! It names the first layer that fails rather than handing over a table of
//! pass/fail rows to interpret.
//!
//! The probes mirror Windows' own Network Connectivity Status Indicator: an
//! HTTP GET of `www.msftconnecttest.com/connecttest.txt` that must return
//! "Microsoft Connect Test", and a lookup of `dns.msftncsi.com` that must
//! return 131.107.255.255. A sign-in page answers the first with a redirect
//! or a page of its own, which is how it is recognised.

pub mod dns;
pub mod http;
pub mod speed;
pub mod stats;
pub mod verdict;
pub mod wifi;

use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::{Deserialize, Serialize};

pub use stats::PingStats;
pub use verdict::{ConnectivityInputs, Layer, Verdict, WebProbe};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AdapterKind {
    Ethernet,
    WiFi,
    Cellular,
    Virtual,
    Loopback,
    Other,
}

impl AdapterKind {
    /// From the IANA ifType Windows reports.
    pub fn from_if_type(if_type: u32, description: &str) -> Self {
        let d = description.to_ascii_lowercase();
        let virtual_hint = [
            "virtual",
            "hyper-v",
            "vmware",
            "virtualbox",
            "vpn",
            "tap-",
            "wireguard",
            "tailscale",
            "zerotier",
            "loopback",
            "bluetooth",
        ]
        .iter()
        .any(|h| d.contains(h));
        match if_type {
            24 => AdapterKind::Loopback,
            71 => AdapterKind::WiFi,
            243 | 244 => AdapterKind::Cellular,
            6 if !virtual_hint => AdapterKind::Ethernet,
            6 | 53 | 131 => AdapterKind::Virtual,
            _ if virtual_hint => AdapterKind::Virtual,
            _ => AdapterKind::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AdapterKind::Ethernet => "Ethernet",
            AdapterKind::WiFi => "Wi-Fi",
            AdapterKind::Cellular => "Mobile broadband",
            AdapterKind::Virtual => "Virtual",
            AdapterKind::Loopback => "Loopback",
            AdapterKind::Other => "Other",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Adapter {
    /// "Ethernet", "Wi-Fi": the name shown in Windows Settings.
    pub name: String,
    pub description: String,
    /// The adapter's GUID, used by netsh and the registry.
    pub id: String,
    pub index: u32,
    pub kind: AdapterKind,
    pub up: bool,
    pub mac: String,
    pub ipv4: Vec<Ipv4Addr>,
    pub ipv6: Vec<std::net::Ipv6Addr>,
    pub gateways: Vec<IpAddr>,
    pub dns_servers: Vec<IpAddr>,
    pub dhcp: bool,
    pub link_speed_bps: u64,
    pub mtu: u32,
}

impl Adapter {
    /// Up, not loopback, with an IPv4 address that is not link-local
    /// (169.254.x.x means DHCP failed). Virtual adapters count: in a VM or
    /// on Azure the only real connection is a Hyper-V adapter.
    pub fn is_usable(&self) -> bool {
        self.up && self.kind != AdapterKind::Loopback && self.ipv4.iter().any(|a| !a.is_link_local() && !a.is_loopback())
    }

    pub fn ipv4_gateway(&self) -> Option<Ipv4Addr> {
        self.gateways.iter().find_map(|g| match g {
            IpAddr::V4(v4) if !v4.is_unspecified() => Some(*v4),
            _ => None,
        })
    }

    pub fn has_apipa_only(&self) -> bool {
        self.up && !self.ipv4.is_empty() && self.ipv4.iter().all(|a| a.is_link_local())
    }
}

/// The primary connection: the usable adapter with a default gateway,
/// preferring wired over Wi-Fi over mobile over virtual.
pub fn primary_adapter(adapters: &[Adapter]) -> Option<&Adapter> {
    let rank = |a: &Adapter| match a.kind {
        AdapterKind::Ethernet => 0,
        AdapterKind::WiFi => 1,
        AdapterKind::Cellular => 2,
        _ => 3,
    };
    adapters
        .iter()
        .filter(|a| a.is_usable())
        .min_by_key(|a| (a.ipv4_gateway().is_none(), rank(a)))
}

/// An adapter's DNS servers per IP version; `None` means automatic (the
/// router hands them out through DHCP).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DnsConfig {
    pub ipv4: Option<Vec<IpAddr>>,
    pub ipv6: Option<Vec<IpAddr>>,
}

impl DnsConfig {
    pub fn describe(&self) -> String {
        let list = |v: &Option<Vec<IpAddr>>| match v {
            None => "automatic".to_string(),
            Some(a) => a.iter().map(IpAddr::to_string).collect::<Vec<_>>().join(", "),
        };
        if self.ipv4.is_none() && self.ipv6.is_none() {
            "automatic (from the router)".into()
        } else {
            format!("{} (IPv6: {})", list(&self.ipv4), list(&self.ipv6))
        }
    }
}

/// One traceroute hop.
#[derive(Debug, Clone, Serialize)]
pub struct Hop {
    pub ttl: u8,
    pub address: Option<Ipv4Addr>,
    pub name: Option<String>,
    /// Best round trip of the probes sent to this hop.
    pub rtt_ms: Option<f64>,
    pub reached: bool,
}

/// What a TTL-limited echo got back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HopReply {
    /// A router on the way answered "time exceeded".
    Transit {
        from: Ipv4Addr,
        rtt_ms: f64,
    },
    /// The destination itself answered.
    Reached {
        from: Ipv4Addr,
        rtt_ms: f64,
    },
    NoReply,
}

/// The parts of a diagnosis that need Windows. Everything else (TCP, HTTP,
/// direct DNS queries) uses the standard library.
pub trait NetProbe: Sync {
    fn adapters(&self) -> Result<Vec<Adapter>>;
    /// One ICMP echo; the round trip in milliseconds, or `None` if lost.
    fn ping(&self, target: Ipv4Addr, timeout: Duration) -> Option<f64>;
    fn ping_ttl(&self, target: Ipv4Addr, ttl: u8, timeout: Duration) -> HopReply;
    /// An echo with "don't fragment" set: `Some(true)` if `payload` bytes fit
    /// the path, `Some(false)` if they are too big, `None` if no answer.
    fn ping_df(&self, target: Ipv4Addr, payload: u16, timeout: Duration) -> Option<bool>;
    fn reverse_name(&self, address: Ipv4Addr) -> Option<String>;
}

/// Where the diagnosis sends its probes. Defaults are public, well-known
/// endpoints; tests point them at local servers.
#[derive(Debug, Clone)]
pub struct Targets {
    pub internet_ping: Vec<Ipv4Addr>,
    pub internet_tcp: Vec<SocketAddr>,
    pub web_host: String,
    pub web_path: String,
    pub web_expected: String,
    /// Used instead of resolving `web_host` when set (tests only).
    pub web_addr_override: Option<SocketAddr>,
    pub ncsi_dns_name: String,
    pub ncsi_dns_expected: Ipv4Addr,
    pub public_dns: SocketAddr,
    pub dns_test_names: Vec<String>,
    pub timeout: Duration,
}

impl Default for Targets {
    fn default() -> Self {
        Self {
            internet_ping: vec![Ipv4Addr::new(1, 1, 1, 1), Ipv4Addr::new(8, 8, 8, 8)],
            internet_tcp: vec![SocketAddr::from(([1, 1, 1, 1], 443)), SocketAddr::from(([8, 8, 8, 8], 443))],
            web_host: "www.msftconnecttest.com".into(),
            web_path: "/connecttest.txt".into(),
            web_expected: "Microsoft Connect Test".into(),
            web_addr_override: None,
            ncsi_dns_name: "dns.msftncsi.com".into(),
            ncsi_dns_expected: Ipv4Addr::new(131, 107, 255, 255),
            public_dns: SocketAddr::from(([1, 1, 1, 1], 53)),
            dns_test_names: vec!["www.microsoft.com".into(), "www.wikipedia.org".into()],
            timeout: Duration::from_millis(2500),
        }
    }
}

/// Resolves through Windows' own resolver (the configured DNS servers and
/// cache), with a timeout: a broken DNS setup can block for many seconds.
pub fn system_resolve(host: &str, timeout: Duration) -> Result<Vec<IpAddr>, String> {
    let (tx, rx) = mpsc::channel();
    let query = format!("{host}:80");
    std::thread::spawn(move || {
        let result = query.to_socket_addrs().map(|addrs| addrs.map(|a| a.ip()).collect::<Vec<_>>());
        let _ = tx.send(result);
    });
    match rx.recv_timeout(timeout) {
        Ok(Ok(addrs)) if !addrs.is_empty() => Ok(addrs),
        Ok(Ok(_)) => Err("no addresses".into()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("timed out".into()),
    }
}

/// TCP connect time in milliseconds.
pub fn tcp_connect(addr: SocketAddr, timeout: Duration) -> Option<f64> {
    let started = Instant::now();
    TcpStream::connect_timeout(&addr, timeout)
        .ok()
        .map(|_| started.elapsed().as_secs_f64() * 1000.0)
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub layer: Layer,
    pub label: String,
    pub ok: bool,
    pub detail: String,
    pub ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Diagnosis {
    pub verdict: Verdict,
    pub adapter: Option<Adapter>,
    pub adapters: Vec<Adapter>,
    pub checks: Vec<Check>,
    pub duration_ms: u64,
}

/// Runs every layer's probe at the same time and reduces them to a verdict.
/// Takes about as long as the slowest probe: a couple of seconds at most.
pub fn diagnose(probe: &dyn NetProbe, targets: &Targets) -> Diagnosis {
    let started = Instant::now();
    let adapters = probe.adapters().unwrap_or_default();
    let primary = primary_adapter(&adapters).cloned();
    let gateway = primary.as_ref().and_then(Adapter::ipv4_gateway);
    let t = targets.timeout;

    let (gateway_ms, internet_ping, internet_tcp, system_dns, public_dns, ncsi_dns, web) = std::thread::scope(|s| {
        let gw = s.spawn(move || gateway.map(|g| (0..3).find_map(|_| probe.ping(g, Duration::from_millis(800)))));
        let ping = s.spawn(|| {
            targets
                .internet_ping
                .iter()
                .find_map(|ip| probe.ping(*ip, Duration::from_millis(1200)).map(|ms| (*ip, ms)))
        });
        let tcp = s.spawn(|| targets.internet_tcp.iter().find_map(|a| tcp_connect(*a, t).map(|ms| (*a, ms))));
        let sys = s.spawn(|| {
            let started = Instant::now();
            let results: Vec<_> = targets.dns_test_names.iter().map(|n| (n.clone(), system_resolve(n, t))).collect();
            (results, started.elapsed().as_secs_f64() * 1000.0)
        });
        let public = s.spawn(|| {
            let name = targets
                .dns_test_names
                .first()
                .cloned()
                .unwrap_or_else(|| "www.microsoft.com".into());
            dns::lookup(targets.public_dns, &name, dns::QType::A, t)
        });
        let ncsi = s.spawn(|| system_resolve(&targets.ncsi_dns_name, t));
        let web = s.spawn(|| http::probe(targets, t));
        (
            gw.join().unwrap_or(None),
            ping.join().unwrap_or(None),
            tcp.join().unwrap_or(None),
            sys.join().unwrap_or((vec![], 0.0)),
            public.join().unwrap_or(Err("crashed".into())),
            ncsi.join().unwrap_or(Err("crashed".into())),
            web.join().unwrap_or(WebProbe::Failed("crashed".into())),
        )
    });

    let mut checks = Vec::new();
    let adapter_up = primary.is_some();
    let detail = match &primary {
        Some(a) => {
            let ip = a.ipv4.first().map(|i| i.to_string()).unwrap_or_default();
            if a.name == a.kind.label() {
                format!("{}, {ip}", a.name)
            } else {
                format!("{} ({}), {ip}", a.name, a.kind.label())
            }
        }
        None if adapters.iter().any(Adapter::has_apipa_only) => "Connected, but no address from the router (169.254.x.x)".into(),
        None => "No connected network adapter".into(),
    };
    checks.push(Check {
        layer: Layer::Adapter,
        label: "Network adapter".into(),
        ok: adapter_up,
        detail,
        ms: None,
    });

    let gateway_ok = gateway_ms.map(|r| r.is_some());
    checks.push(Check {
        layer: Layer::Router,
        label: "Router".into(),
        ok: gateway_ok.unwrap_or(false),
        detail: match (gateway, gateway_ms) {
            (Some(g), Some(Some(ms))) => format!("{g} answered in {ms:.0} ms"),
            (Some(g), _) => format!("{g} did not answer"),
            (None, _) => "No default gateway".into(),
        },
        ms: gateway_ms.flatten(),
    });

    checks.push(Check {
        layer: Layer::Internet,
        label: "Internet (ping)".into(),
        ok: internet_ping.is_some(),
        detail: match internet_ping {
            Some((ip, ms)) => format!("{ip} answered in {ms:.0} ms"),
            None => "No answer from 1.1.1.1 or 8.8.8.8".into(),
        },
        ms: internet_ping.map(|(_, ms)| ms),
    });
    checks.push(Check {
        layer: Layer::Internet,
        label: "Internet (TCP 443)".into(),
        ok: internet_tcp.is_some(),
        detail: match internet_tcp {
            Some((a, ms)) => format!("Connected to {a} in {ms:.0} ms"),
            None => "Could not open a connection".into(),
        },
        ms: internet_tcp.map(|(_, ms)| ms),
    });

    let (sys_results, sys_ms) = system_dns;
    let sys_ok = sys_results.iter().any(|(_, r)| r.is_ok());
    checks.push(Check {
        layer: Layer::Dns,
        label: "Your DNS".into(),
        ok: sys_ok,
        detail: sys_results
            .iter()
            .map(|(n, r)| match r {
                Ok(a) => format!("{n}: {}", a.first().map(|i| i.to_string()).unwrap_or_default()),
                Err(e) => format!("{n}: {e}"),
            })
            .collect::<Vec<_>>()
            .join("; "),
        ms: sys_ok.then_some(sys_ms),
    });
    let public_ok = public_dns
        .as_ref()
        .map(|(r, _)| r.rcode == 0 && !r.addresses.is_empty())
        .unwrap_or(false);
    checks.push(Check {
        layer: Layer::Dns,
        label: format!("Public DNS ({})", targets.public_dns.ip()),
        ok: public_ok,
        detail: match &public_dns {
            Ok((r, d)) => format!(
                "{} in {:.0} ms",
                if r.addresses.is_empty() {
                    "no addresses".to_string()
                } else {
                    r.addresses[0].to_string()
                },
                d.as_secs_f64() * 1000.0
            ),
            Err(e) => e.clone(),
        },
        ms: public_dns.as_ref().ok().map(|(_, d)| d.as_secs_f64() * 1000.0),
    });
    let ncsi_correct = match &ncsi_dns {
        Ok(addrs) => Some(addrs.contains(&IpAddr::V4(targets.ncsi_dns_expected))),
        Err(_) => None,
    };
    checks.push(Check {
        layer: Layer::Dns,
        label: "Windows DNS check".into(),
        ok: ncsi_correct == Some(true),
        detail: match &ncsi_dns {
            Ok(a) if ncsi_correct == Some(true) => format!("{}: {}", targets.ncsi_dns_name, a[0]),
            Ok(a) => format!(
                "{}: {} (expected {})",
                targets.ncsi_dns_name,
                a.first().map(|i| i.to_string()).unwrap_or_default(),
                targets.ncsi_dns_expected
            ),
            Err(e) => format!("{}: {e}", targets.ncsi_dns_name),
        },
        ms: None,
    });
    checks.push(Check {
        layer: Layer::SignIn,
        label: "Windows web check".into(),
        ok: matches!(web, WebProbe::Ok { .. }),
        detail: web.describe(),
        ms: if let WebProbe::Ok { ms } = web { Some(ms) } else { None },
    });

    let inputs = ConnectivityInputs {
        adapter_up,
        apipa: !adapter_up && adapters.iter().any(Adapter::has_apipa_only),
        has_gateway: gateway.is_some(),
        gateway_ping: gateway_ok,
        internet_ping: internet_ping.is_some(),
        internet_tcp: internet_tcp.is_some(),
        system_dns: sys_ok,
        public_dns: public_ok,
        ncsi_dns_correct: ncsi_correct,
        web,
    };

    Diagnosis {
        verdict: verdict::verdict(&inputs),
        adapter: primary,
        adapters,
        checks,
        duration_ms: started.elapsed().as_millis() as u64,
    }
}

/// `count` pings, `interval` apart, as statistics.
pub fn ping_series(probe: &dyn NetProbe, target: Ipv4Addr, count: usize, interval: Duration) -> PingStats {
    let mut samples = Vec::with_capacity(count);
    for i in 0..count {
        let started = Instant::now();
        samples.push(probe.ping(target, Duration::from_millis(1000)));
        if i + 1 < count {
            std::thread::sleep(interval.saturating_sub(started.elapsed()));
        }
    }
    PingStats::from_samples(&samples)
}

/// Traceroute with every TTL probed at once, so 30 hops take about as long
/// as the slowest single answer rather than 30 of them.
pub fn traceroute(probe: &dyn NetProbe, target: Ipv4Addr, max_hops: u8) -> Vec<Hop> {
    let replies: Vec<(u8, HopReply)> = std::thread::scope(|s| {
        let handles: Vec<_> = (1..=max_hops)
            .map(|ttl| {
                s.spawn(move || {
                    // Two tries: routers rate-limit their "time exceeded" replies.
                    let mut best = HopReply::NoReply;
                    for _ in 0..2 {
                        let reply = probe.ping_ttl(target, ttl, Duration::from_millis(1500));
                        best = match (best, reply) {
                            (HopReply::NoReply, r) => r,
                            (b, HopReply::NoReply) => b,
                            (HopReply::Transit { rtt_ms: a, .. } | HopReply::Reached { rtt_ms: a, .. }, r) => match r {
                                HopReply::Transit { from, rtt_ms } if rtt_ms < a => HopReply::Transit { from, rtt_ms },
                                HopReply::Reached { from, rtt_ms } if rtt_ms < a => HopReply::Reached { from, rtt_ms },
                                _ => best,
                            },
                        };
                    }
                    (ttl, best)
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    let hops = assemble_hops(replies);
    // Names in parallel too; reverse lookups are slow one by one.
    std::thread::scope(|s| {
        let named: Vec<_> = hops
            .into_iter()
            .map(|mut hop| {
                s.spawn(move || {
                    hop.name = hop.address.and_then(|a| probe.reverse_name(a));
                    hop
                })
            })
            .collect();
        named.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

/// Orders replies by TTL and stops at the first that reached the target.
pub fn assemble_hops(mut replies: Vec<(u8, HopReply)>) -> Vec<Hop> {
    replies.sort_by_key(|(ttl, _)| *ttl);
    let mut hops = Vec::new();
    for (ttl, reply) in replies {
        let hop = match reply {
            HopReply::Transit { from, rtt_ms } => Hop {
                ttl,
                address: Some(from),
                name: None,
                rtt_ms: Some(rtt_ms),
                reached: false,
            },
            HopReply::Reached { from, rtt_ms } => Hop {
                ttl,
                address: Some(from),
                name: None,
                rtt_ms: Some(rtt_ms),
                reached: true,
            },
            HopReply::NoReply => Hop {
                ttl,
                address: None,
                name: None,
                rtt_ms: None,
                reached: false,
            },
        };
        let reached = hop.reached;
        hops.push(hop);
        if reached {
            break;
        }
    }
    // Trailing silent hops after the last answer say nothing useful.
    while hops.last().is_some_and(|h| h.address.is_none()) && hops.len() > 1 {
        hops.pop();
    }
    hops
}

#[derive(Debug, Clone, Serialize)]
pub struct MtuResult {
    pub target: Ipv4Addr,
    /// The largest packet (header included) that crossed without splitting.
    pub mtu: Option<u16>,
    pub detail: String,
}

/// Binary search for the largest unfragmented ICMP payload: at most eleven
/// probes instead of the old thousand-step walk.
pub fn path_mtu(probe: &dyn NetProbe, target: Ipv4Addr) -> MtuResult {
    let t = Duration::from_millis(1500);
    let fits = |payload: u16| -> Option<bool> { (0..2).find_map(|_| probe.ping_df(target, payload, t)) };
    if fits(1472) == Some(true) {
        return MtuResult {
            target,
            mtu: Some(1500),
            detail: "Full 1500-byte path; nothing is being split.".into(),
        };
    }
    if fits(0).is_none() {
        return MtuResult {
            target,
            mtu: None,
            detail: format!("{target} does not answer pings, so the path size could not be measured."),
        };
    }
    let (mut lo, mut hi) = (0u16, 1472u16); // lo fits, hi does not
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if fits(mid) == Some(true) { lo = mid } else { hi = mid }
    }
    let mtu = lo + 28;
    let detail = match mtu {
        1492 => "1492 bytes: typical of PPPoE (DSL or fibre with a login). Normal.".to_string(),
        m if m >= 1400 => format!("{m} bytes: a little below 1500, usually a VPN or tunnel. Normal."),
        m => format!("{m} bytes: unusually small. Large downloads and some websites can stall; check VPN and router settings."),
    };
    MtuResult {
        target,
        mtu: Some(mtu),
        detail,
    }
}

#[cfg(test)]
mod tests;
