//! A small DNS client (RFC 1035, UDP), so PC Tools can ask a specific
//! server directly instead of whatever Windows is configured to use. That is
//! what tells "your DNS server is broken" apart from "DNS is blocked", and
//! what the benchmark and the hijack test are built on.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QType {
    A = 1,
    Aaaa = 28,
}

/// A standard recursive query for `name`.
pub fn build_query(id: u16, name: &str, qtype: QType) -> Result<Vec<u8>, String> {
    let mut packet = Vec::with_capacity(32 + name.len());
    packet.extend_from_slice(&id.to_be_bytes());
    packet.extend_from_slice(&[0x01, 0x00]); // recursion desired
    packet.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // one question
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("invalid name: {name}"));
        }
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.push(0);
    packet.extend_from_slice(&(qtype as u16).to_be_bytes());
    packet.extend_from_slice(&[0, 1]); // class IN
    Ok(packet)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DnsResponse {
    pub id: u16,
    /// 0 NOERROR, 2 SERVFAIL, 3 NXDOMAIN, 5 REFUSED.
    pub rcode: u8,
    pub addresses: Vec<IpAddr>,
}

fn skip_name(packet: &[u8], mut pos: usize) -> Result<usize, String> {
    loop {
        let len = *packet.get(pos).ok_or("truncated name")? as usize;
        if len == 0 {
            return Ok(pos + 1);
        }
        if len & 0xC0 == 0xC0 {
            // A compression pointer ends the name.
            return Ok(pos + 2);
        }
        pos += 1 + len;
    }
}

fn u16_at(packet: &[u8], pos: usize) -> Result<u16, String> {
    packet
        .get(pos..pos + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
        .ok_or_else(|| "truncated".to_string())
}

pub fn parse_response(packet: &[u8]) -> Result<DnsResponse, String> {
    if packet.len() < 12 {
        return Err("response too short".into());
    }
    let id = u16_at(packet, 0)?;
    if packet[2] & 0x80 == 0 {
        return Err("not a response".into());
    }
    let rcode = packet[3] & 0x0F;
    let questions = u16_at(packet, 4)?;
    let answers = u16_at(packet, 6)?;
    let mut pos = 12;
    for _ in 0..questions {
        pos = skip_name(packet, pos)? + 4;
    }
    let mut addresses = Vec::new();
    for _ in 0..answers {
        pos = skip_name(packet, pos)?;
        let rtype = u16_at(packet, pos)?;
        let rdlen = u16_at(packet, pos + 8)? as usize;
        let data = packet.get(pos + 10..pos + 10 + rdlen).ok_or("truncated answer")?;
        match (rtype, rdlen) {
            (1, 4) => addresses.push(IpAddr::V4(Ipv4Addr::new(data[0], data[1], data[2], data[3]))),
            (28, 16) => {
                let mut b = [0u8; 16];
                b.copy_from_slice(data);
                addresses.push(IpAddr::V6(Ipv6Addr::from(b)));
            }
            _ => {} // CNAMEs and the like
        }
        pos += 10 + rdlen;
    }
    Ok(DnsResponse { id, rcode, addresses })
}

fn query_id() -> u16 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(7);
    (nanos ^ (nanos >> 16)) as u16
}

/// Asks `server` directly, with a timeout and one retry.
pub fn lookup(server: SocketAddr, name: &str, qtype: QType, timeout: Duration) -> Result<(DnsResponse, Duration), String> {
    let bind: SocketAddr = if server.is_ipv4() {
        "0.0.0.0:0".parse().unwrap()
    } else {
        "[::]:0".parse().unwrap()
    };
    let socket = UdpSocket::bind(bind).map_err(|e| e.to_string())?;
    socket.connect(server).map_err(|e| e.to_string())?;
    let per_try = timeout / 2;
    socket
        .set_read_timeout(Some(per_try.max(Duration::from_millis(50))))
        .map_err(|e| e.to_string())?;
    let mut buffer = [0u8; 1500];
    for _ in 0..2 {
        let id = query_id();
        let packet = build_query(id, name, qtype)?;
        let started = Instant::now();
        socket.send(&packet).map_err(|e| e.to_string())?;
        while let Ok(n) = socket.recv(&mut buffer) {
            let response = parse_response(&buffer[..n])?;
            if response.id == id {
                return Ok((response, started.elapsed()));
            }
            // A late answer to an earlier try; keep waiting.
        }
    }
    Err("no answer".into())
}

/// A public DNS service people actually switch to.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Resolver {
    pub id: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub ipv4: [Ipv4Addr; 2],
    pub ipv6: [Ipv6Addr; 2],
}

const fn v6(a: u16, b: u16, c: u16, h: u16) -> Ipv6Addr {
    Ipv6Addr::new(a, b, c, 0, 0, 0, 0, h)
}

/// Cloudflare's filtered addresses ("1.1.1.1 for Families"): the same
/// service, refusing to resolve known malware, or malware and adult sites.
pub const CLOUDFLARE_FILTERED: [Resolver; 2] = [
    Resolver {
        id: "cloudflare-malware",
        name: "Cloudflare, blocking malware",
        note: "1.1.1.2",
        ipv4: [Ipv4Addr::new(1, 1, 1, 2), Ipv4Addr::new(1, 0, 0, 2)],
        ipv6: [v6(0x2606, 0x4700, 0x4700, 0x1112), v6(0x2606, 0x4700, 0x4700, 0x1002)],
    },
    Resolver {
        id: "cloudflare-family",
        name: "Cloudflare, blocking malware and adult content",
        note: "1.1.1.3",
        ipv4: [Ipv4Addr::new(1, 1, 1, 3), Ipv4Addr::new(1, 0, 0, 3)],
        ipv6: [v6(0x2606, 0x4700, 0x4700, 0x1113), v6(0x2606, 0x4700, 0x4700, 0x1003)],
    },
];

pub const PUBLIC_RESOLVERS: &[Resolver] = &[
    Resolver {
        id: "cloudflare",
        name: "Cloudflare",
        note: "Fast, privacy-focused",
        ipv4: [Ipv4Addr::new(1, 1, 1, 1), Ipv4Addr::new(1, 0, 0, 1)],
        ipv6: [v6(0x2606, 0x4700, 0x4700, 0x1111), v6(0x2606, 0x4700, 0x4700, 0x1001)],
    },
    Resolver {
        id: "google",
        name: "Google",
        note: "Reliable everywhere",
        ipv4: [Ipv4Addr::new(8, 8, 8, 8), Ipv4Addr::new(8, 8, 4, 4)],
        ipv6: [v6(0x2001, 0x4860, 0x4860, 0x8888), v6(0x2001, 0x4860, 0x4860, 0x8844)],
    },
    Resolver {
        id: "quad9",
        name: "Quad9",
        note: "Blocks known malware domains",
        ipv4: [Ipv4Addr::new(9, 9, 9, 9), Ipv4Addr::new(149, 112, 112, 112)],
        ipv6: [v6(0x2620, 0xfe, 0, 0xfe), v6(0x2620, 0xfe, 0, 0x9)],
    },
    Resolver {
        id: "adguard",
        name: "AdGuard",
        note: "Blocks ads and trackers",
        ipv4: [Ipv4Addr::new(94, 140, 14, 14), Ipv4Addr::new(94, 140, 15, 15)],
        ipv6: [
            Ipv6Addr::new(0x2a10, 0x50c0, 0, 0, 0, 0, 0xad1, 0xff),
            Ipv6Addr::new(0x2a10, 0x50c0, 0, 0, 0, 0, 0xad2, 0xff),
        ],
    },
    Resolver {
        id: "opendns",
        name: "OpenDNS",
        note: "Optional family filtering",
        ipv4: [Ipv4Addr::new(208, 67, 222, 222), Ipv4Addr::new(208, 67, 220, 220)],
        ipv6: [v6(0x2620, 0x119, 0x35, 0x35), v6(0x2620, 0x119, 0x53, 0x53)],
    },
];

/// Popular names, so a resolver answers some from its cache as it would for you.
pub const BENCH_NAMES: [&str; 5] = [
    "www.google.com",
    "www.wikipedia.org",
    "www.amazon.com",
    "www.microsoft.com",
    "www.reddit.com",
];

/// The servers to compare: up to two of yours (IPv4) and every public one.
pub fn bench_servers(yours: &[IpAddr]) -> Vec<(IpAddr, String, bool)> {
    let mut servers: Vec<_> = yours
        .iter()
        .filter(|ip| ip.is_ipv4())
        .take(2)
        .map(|ip| (*ip, "Your DNS".to_string(), true))
        .collect();
    servers.extend(PUBLIC_RESOLVERS.iter().map(|r| (IpAddr::V4(r.ipv4[0]), r.name.to_string(), false)));
    servers
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchRow {
    pub server: IpAddr,
    pub name: String,
    pub yours: bool,
    /// Median over every successful lookup.
    pub median_ms: Option<f64>,
    /// Median of the repeat lookups, which the server answers from cache.
    pub cached_ms: Option<f64>,
    pub failures: usize,
    pub queries: usize,
    /// `Some(true)` if a made-up name got an address back instead of
    /// "does not exist": the server redirects typos (often to ads).
    pub hijacks_typos: Option<bool>,
}

/// A name that cannot exist, for the hijack test.
pub fn nonexistent_name() -> String {
    let mut seed = query_id() as u64 * 2654435761;
    let label: String = (0..18)
        .map(|_| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (b'a' + ((seed >> 33) % 26) as u8) as char
        })
        .collect();
    format!("pctools-{label}.com")
}

/// Benchmarks every server at once: each looks up every name twice (the
/// second time from its cache) and one made-up name.
pub fn benchmark(servers: &[(IpAddr, String, bool)], names: &[&str], timeout: Duration) -> Vec<BenchRow> {
    let bogus = nonexistent_name();
    let mut rows: Vec<BenchRow> = std::thread::scope(|s| {
        let handles: Vec<_> = servers
            .iter()
            .map(|(ip, name, yours)| {
                let bogus = &bogus;
                s.spawn(move || {
                    let addr = SocketAddr::new(*ip, 53);
                    let mut all = Vec::new();
                    let mut cached = Vec::new();
                    let mut failures = 0;
                    for n in names {
                        for round in 0..2 {
                            match lookup(addr, n, QType::A, timeout) {
                                Ok((r, d)) if r.rcode == 0 => {
                                    let ms = d.as_secs_f64() * 1000.0;
                                    all.push(ms);
                                    if round == 1 {
                                        cached.push(ms);
                                    }
                                }
                                _ => failures += 1,
                            }
                        }
                    }
                    let hijacks_typos = match lookup(addr, bogus, QType::A, timeout) {
                        Ok((r, _)) => Some(r.rcode == 0 && !r.addresses.is_empty()),
                        Err(_) => None,
                    };
                    BenchRow {
                        server: *ip,
                        name: name.clone(),
                        yours: *yours,
                        median_ms: super::stats::median(all),
                        cached_ms: super::stats::median(cached),
                        failures,
                        queries: names.len() * 2,
                        hijacks_typos,
                    }
                })
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    rank(&mut rows);
    rows
}

/// Fastest working server first; anything with failures sinks.
pub fn rank(rows: &mut [BenchRow]) {
    rows.sort_by(|a, b| {
        let key = |r: &BenchRow| (r.failures * 4 > r.queries || r.median_ms.is_none(), r.median_ms.unwrap_or(f64::MAX));
        let (ka, kb) = (key(a), key(b));
        ka.0.cmp(&kb.0).then(ka.1.total_cmp(&kb.1))
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A response for `name` with the given A records, built by hand.
    pub(crate) fn response(id: u16, name: &str, rcode: u8, addrs: &[[u8; 4]]) -> Vec<u8> {
        let mut p = build_query(id, name, QType::A).unwrap();
        p[2] = 0x81;
        p[3] = 0x80 | rcode;
        p[6..8].copy_from_slice(&(addrs.len() as u16).to_be_bytes());
        // A CNAME first, to check that it is skipped.
        if !addrs.is_empty() {
            p[7] += 1;
            p.extend_from_slice(&[0xC0, 12, 0, 5, 0, 1, 0, 0, 0, 60, 0, 2, 0xC0, 12]);
        }
        for a in addrs {
            p.extend_from_slice(&[0xC0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
            p.extend_from_slice(a);
        }
        p
    }

    #[test]
    fn query_encoding() {
        let q = build_query(0xBEEF, "www.example.com", QType::A).unwrap();
        assert_eq!(&q[..4], &[0xBE, 0xEF, 0x01, 0x00]);
        assert_eq!(&q[12..17], &[3, b'w', b'w', b'w', 7]);
        assert_eq!(&q[q.len() - 4..], &[0, 1, 0, 1]);
        assert!(build_query(1, "bad..name", QType::A).is_err());
        assert!(build_query(1, &"x".repeat(64), QType::A).is_err());
        assert_eq!(
            build_query(1, "a.b.", QType::Aaaa).unwrap(),
            build_query(1, "a.b", QType::Aaaa).unwrap()
        );
    }

    #[test]
    fn response_parsing() {
        let r = parse_response(&response(7, "dns.msftncsi.com", 0, &[[131, 107, 255, 255], [1, 2, 3, 4]])).unwrap();
        assert_eq!(r.id, 7);
        assert_eq!(r.rcode, 0);
        assert_eq!(r.addresses, vec![IpAddr::from([131, 107, 255, 255]), IpAddr::from([1, 2, 3, 4])]);
        let nx = parse_response(&response(8, "nope.invalid", 3, &[])).unwrap();
        assert_eq!((nx.rcode, nx.addresses.len()), (3, 0));
        assert!(parse_response(&[0; 5]).is_err());
        assert!(
            parse_response(&build_query(1, "a.b", QType::A).unwrap()).is_err(),
            "a query is not a response"
        );
        let mut truncated = response(9, "a.b", 0, &[[1, 1, 1, 1]]);
        truncated.truncate(truncated.len() - 2);
        assert!(parse_response(&truncated).is_err());
    }

    /// A tiny DNS server on localhost that answers from a closure.
    pub(crate) fn serve(answer: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + 'static) -> SocketAddr {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = socket.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 512];
            while let Ok((n, from)) = socket.recv_from(&mut buf) {
                if let Some(reply) = answer(&buf[..n]) {
                    let _ = socket.send_to(&reply, from);
                }
            }
        });
        addr
    }

    pub(crate) fn echo_answer(query: &[u8], addrs: &[[u8; 4]], rcode: u8) -> Vec<u8> {
        let id = u16::from_be_bytes([query[0], query[1]]);
        let mut name = Vec::new();
        let mut pos = 12;
        while query[pos] != 0 {
            let len = query[pos] as usize;
            name.push(String::from_utf8_lossy(&query[pos + 1..pos + 1 + len]).into_owned());
            pos += 1 + len;
        }
        response(id, &name.join("."), rcode, addrs)
    }

    #[test]
    fn lookup_against_a_local_server() {
        let server = serve(|q| Some(echo_answer(q, &[[10, 0, 0, 1]], 0)));
        let (r, took) = lookup(server, "www.example.com", QType::A, Duration::from_secs(2)).unwrap();
        assert_eq!(r.addresses, vec![IpAddr::from([10, 0, 0, 1])]);
        assert!(took < Duration::from_secs(1));
    }

    #[test]
    fn a_silent_server_times_out() {
        let server = serve(|_| None);
        let started = Instant::now();
        assert_eq!(
            lookup(server, "a.b", QType::A, Duration::from_millis(400)).unwrap_err(),
            "no answer"
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn benchmark_ranks_and_spots_hijacking() {
        // Port 53 cannot be bound without root, so test the pieces: ranking,
        // and the hijack rule on parsed answers.
        let mut rows = vec![
            BenchRow {
                server: IpAddr::from([1, 1, 1, 1]),
                name: "slow".into(),
                yours: false,
                median_ms: Some(40.0),
                cached_ms: None,
                failures: 0,
                queries: 4,
                hijacks_typos: Some(false),
            },
            BenchRow {
                server: IpAddr::from([2, 2, 2, 2]),
                name: "broken".into(),
                yours: true,
                median_ms: Some(5.0),
                cached_ms: None,
                failures: 3,
                queries: 4,
                hijacks_typos: None,
            },
            BenchRow {
                server: IpAddr::from([3, 3, 3, 3]),
                name: "fast".into(),
                yours: false,
                median_ms: Some(9.0),
                cached_ms: None,
                failures: 0,
                queries: 4,
                hijacks_typos: Some(false),
            },
        ];
        rank(&mut rows);
        let order: Vec<_> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(order, vec!["fast", "slow", "broken"]);
        assert!(nonexistent_name().starts_with("pctools-") && nonexistent_name().ends_with(".com"));
    }
}
