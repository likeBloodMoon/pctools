//! The network probes against the real machine and the real internet.
//! Windows only; read-only. The speed test moves a few MB in CI.

#![cfg(windows)]

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use pctools_core::net::{self, NetProbe, Targets, speed};
use pctools_win::WindowsNet;

const NET: WindowsNet = WindowsNet;

#[test]
fn adapters_have_a_primary_connection() {
    let adapters = NET.adapters().expect("adapters");
    for a in &adapters {
        println!(
            "{} [{:?}] up={} {:?} gw={:?} dns={:?} dhcp={} {} Mbit/s mtu {}",
            a.name,
            a.kind,
            a.up,
            a.ipv4,
            a.gateways,
            a.dns_servers,
            a.dhcp,
            a.link_speed_bps / 1_000_000,
            a.mtu
        );
    }
    let primary = net::primary_adapter(&adapters).expect("a usable adapter");
    assert!(primary.ipv4_gateway().is_some(), "{primary:#?}");
    assert!(!primary.dns_servers.is_empty());
    assert!(!primary.mac.is_empty() && !primary.id.is_empty());
}

#[test]
fn icmp_echo_ttl_and_df() {
    let lo = Ipv4Addr::LOCALHOST;
    let ms = NET.ping(lo, Duration::from_secs(1)).expect("loopback answers");
    assert!(ms < 50.0, "{ms}");
    assert!(matches!(NET.ping_ttl(lo, 1, Duration::from_secs(1)), net::HopReply::Reached { .. }));
    assert_eq!(NET.ping_df(lo, 1472, Duration::from_secs(1)), Some(true));
    // TEST-NET-1 is never routed: lost, quickly.
    let started = Instant::now();
    assert_eq!(NET.ping(Ipv4Addr::new(192, 0, 2, 1), Duration::from_millis(500)), None);
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn diagnosis_on_a_connected_runner_is_healthy() {
    let d = net::diagnose(&NET, &Targets::default());
    for c in &d.checks {
        println!("{:<22} {:<5} {}", c.label, c.ok, c.detail);
    }
    println!("{} in {} ms: {:?}", d.verdict.title, d.duration_ms, d.verdict.notes);
    // Azure blocks outbound ICMP, so pings may fail; everything else must work.
    assert!(d.verdict.healthy, "{:#?}", d.verdict);
    assert!(d.duration_ms < 8000);
}

#[test]
fn traceroute_and_mtu_do_not_hang() {
    let started = Instant::now();
    let hops = net::traceroute(&NET, Ipv4Addr::new(1, 1, 1, 1), 20);
    println!("{hops:#?}");
    let mtu = net::path_mtu(&NET, Ipv4Addr::LOCALHOST);
    println!("{mtu:?}");
    assert!(mtu.mtu.is_some());
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn wifi_status_reads_or_reports_none() {
    // CI runners have no Wi-Fi; this checks the WLAN calls do not fail or crash.
    let status = pctools_win::wifi_status().expect("wifi status");
    println!("{status:#?}");
}

#[test]
fn speed_test_reaches_cloudflare() {
    let targets = speed::SpeedTargets {
        streams: 2,
        phase_secs: 2.0,
        request_bytes: 10_000_000,
        ..Default::default()
    };
    assert!(speed::curl_available(&targets), "curl.exe ships with Windows 10 1803+");
    let r = speed::run(&NET, &targets, &speed::SpeedProgress::default());
    println!("{r:#?}");
    assert!(r.download_mbps > 1.0, "{:?}", r.notes);
    assert!(r.upload_mbps > 1.0, "{:?}", r.notes);
}
