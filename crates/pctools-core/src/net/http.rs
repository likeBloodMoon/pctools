//! Windows' web connectivity probe, done by hand over plain HTTP. It has to
//! be plain HTTP: that is what lets a sign-in page intercept it and give
//! itself away.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use super::Targets;
use super::verdict::WebProbe;

/// Status, `Location` header and body of a raw HTTP/1.x response.
pub fn parse_response(raw: &[u8]) -> Option<(u16, Option<String>, String)> {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let location = lines.find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case("location").then(|| v.trim().to_string())
    });
    Some((status, location, body.to_string()))
}

pub fn classify(status: u16, location: Option<String>, body: &str, expected: &str, ms: f64) -> WebProbe {
    if (300..400).contains(&status) {
        return WebProbe::Redirect {
            status,
            location: location.unwrap_or_else(|| "(no address given)".into()),
        };
    }
    if status == 200 && body.trim_start().starts_with(expected) {
        return WebProbe::Ok { ms };
    }
    let snippet: String = body.chars().filter(|c| !c.is_control()).take(80).collect();
    WebProbe::Unexpected {
        status,
        snippet: if snippet.is_empty() { "(empty)".into() } else { snippet },
    }
}

/// GET http://<web_host><web_path> and classify what comes back.
pub fn probe(targets: &Targets, timeout: Duration) -> WebProbe {
    let addr: SocketAddr = match targets.web_addr_override {
        Some(a) => a,
        None => match super::system_resolve(&targets.web_host, timeout) {
            Ok(addrs) => match addrs.iter().find(|a| a.is_ipv4()).or(addrs.first()) {
                Some(ip) => SocketAddr::new(*ip, 80),
                None => return WebProbe::Failed("no address".into()),
            },
            Err(e) => {
                // One more try through the standard resolver path.
                match (targets.web_host.as_str(), 80).to_socket_addrs().ok().and_then(|mut a| a.next()) {
                    Some(a) => a,
                    None => return WebProbe::Failed(format!("name not resolved: {e}")),
                }
            }
        },
    };
    let started = Instant::now();
    let mut stream = match TcpStream::connect_timeout(&addr, timeout) {
        Ok(s) => s,
        Err(e) => return WebProbe::Failed(e.to_string()),
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Microsoft NCSI\r\nConnection: close\r\nCache-Control: no-cache\r\n\r\n",
        targets.web_path, targets.web_host
    );
    if let Err(e) = stream.write_all(request.as_bytes()) {
        return WebProbe::Failed(e.to_string());
    }
    let mut raw = Vec::new();
    let mut buf = [0u8; 2048];
    while raw.len() < 16 * 1024 {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
            Err(_) if !raw.is_empty() => break,
            Err(e) => return WebProbe::Failed(e.to_string()),
        }
    }
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    match parse_response(&raw) {
        Some((status, location, body)) => classify(status, location, &body, &targets.web_expected, ms),
        None => WebProbe::Failed("not an HTTP response".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_and_classifying() {
        let ok = b"HTTP/1.1 200 OK\r\nContent-Length: 22\r\n\r\nMicrosoft Connect Test";
        let (s, l, b) = parse_response(ok).unwrap();
        assert_eq!((s, l.as_deref(), b.as_str()), (200, None, "Microsoft Connect Test"));
        assert!(matches!(classify(s, l, &b, "Microsoft Connect Test", 12.0), WebProbe::Ok { .. }));

        let portal = b"HTTP/1.1 302 Found\r\nlocation: http://login.hotspot.example/?u=1\r\n\r\n";
        let (s, l, b) = parse_response(portal).unwrap();
        assert_eq!(
            classify(s, l, &b, "Microsoft Connect Test", 1.0),
            WebProbe::Redirect {
                status: 302,
                location: "http://login.hotspot.example/?u=1".into()
            }
        );

        let filter = b"HTTP/1.1 200 OK\r\n\r\n<html><body>Blocked by policy</body></html>";
        let (s, l, b) = parse_response(filter).unwrap();
        assert!(matches!(
            classify(s, l, &b, "Microsoft Connect Test", 1.0),
            WebProbe::Unexpected { status: 200, .. }
        ));
        assert!(parse_response(b"garbage").is_none());
    }
}
