//! The network probes against the real machine and the real internet.
//! Windows only; read-only. The speed test moves a few MB in CI.

#![cfg(windows)]

use std::net::Ipv4Addr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use pctools_core::action::{ActionContext, Status};

use pctools_core::net::{self, NetProbe, Targets, speed};
use pctools_win::WindowsNet;

const NET: WindowsNet = WindowsNet;

/// The DNS test changes settings the other tests depend on.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn adapters_have_a_primary_connection() {
    let _g = serial();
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
    let _g = serial();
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
    let _g = serial();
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

#[test]
fn dns_switch_and_restore() {
    let _g = serial();
    let reg = pctools_win::netsettings::registry();
    let action = |id: &str| reg.iter().find(|a| a.id() == id).unwrap();
    let preview = action("dns-cloudflare").preview(&ActionContext::default());
    println!("{preview:#?}");
    assert!(matches!(preview.status, Status::Success | Status::Skipped), "{}", preview.detail);

    if std::env::var("PCTOOLS_DESTRUCTIVE_TESTS").as_deref() != Ok("1") {
        return;
    }
    let ctx = ActionContext::new(pctools_win::is_elevated());
    let adapter = pctools_core::net::primary_adapter(&NET.adapters().unwrap()).unwrap().clone();
    let before = pctools_win::dns_config(&adapter.id).unwrap();
    let r = action("dns-quad9").run(&ctx);
    println!("{r:#?}");
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    let during = pctools_win::dns_config(&adapter.id).unwrap();
    assert_eq!(during.ipv4.as_ref().unwrap()[0].to_string(), "9.9.9.9");
    let r = action("dns-restore").run(&ctx);
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    assert_eq!(pctools_win::dns_config(&adapter.id).unwrap(), before);
    assert_eq!(action("dns-restore").preview(&ctx).status, Status::Skipped, "backup is cleared");
}

#[test]
fn wifi_drops_guide_reads() {
    let started = Instant::now();
    let r = pctools_win::wifi_drops(7).expect("reads on Windows");
    println!("{r:#?}");
    let steps = pctools_core::guide::wifi_drops(&r);
    println!("{steps:#?}\nin {:?}", started.elapsed());
    assert!(!steps.is_empty());
    // On a PC with Wi-Fi, a count is only given for what the log holds.
    if r.disconnects.is_some() {
        assert!(r.log_oldest.is_some() || r.disconnects.as_ref().is_some_and(Vec::is_empty));
    }
    // A CI runner has no Wi-Fi adapter: the guide says so, and only that.
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        assert_eq!(r.state(), pctools_core::guide::WifiState::NoAdapter);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].title, "This PC has no Wi-Fi adapter");
        // Connected by cable, or through Hyper-V's virtual adapter.
        assert!(r.connected_by.is_some(), "{:?}", r.connected_by);
    }
}

/// The way from an adapter's GUID to its device, on the adapter the PC is
/// connected through: CI runners have no Wi-Fi to try it on.
#[test]
fn an_adapter_leads_to_its_driver_and_state() {
    let adapters = NET.adapters().expect("adapters");
    let Some(a) = net::primary_adapter(&adapters) else {
        println!("not connected, nothing to follow");
        return;
    };
    let (driver, problem, notes) = pctools_win::adapter_device(&a.id);
    println!("{} ({}): {driver:?}, problem {problem:?}, notes {notes:?}", a.description, a.id);
    assert!(notes.is_empty(), "{notes:?}");
    assert_eq!(problem, Some(0));
    assert!(driver.is_some_and(|d| !d.device.is_empty()));
}
