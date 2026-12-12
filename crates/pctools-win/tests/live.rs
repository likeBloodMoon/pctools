//! Runs every probe against the real machine. Windows only; in CI this is a
//! GitHub Windows runner. Read-only, so it is safe on any PC.
//!
//! Sanity checks rather than exact values: the point is that every WMI query
//! parses, every registry path is right, and nothing is slow.

#![cfg(windows)]

use std::time::{Duration, Instant};

use pctools_core::health::{ReportOptions, build_report};
use pctools_core::probe::SystemProbe;
use pctools_win::WindowsProbe;

const PROBE: WindowsProbe = WindowsProbe;

/// Generous ceiling for a cold CI VM; on a desktop these take well under 1 s.
const SLOW: Duration = Duration::from_secs(10);

fn timed<T>(name: &str, work: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let value = work();
    let elapsed = started.elapsed();
    println!("{name}: {} ms", elapsed.as_millis());
    assert!(elapsed < SLOW, "{name} took {elapsed:?}");
    value
}

#[test]
fn system_info_is_filled_in() {
    let info = timed("system_info", || PROBE.system_info()).expect("system info");
    assert!(!info.computer_name.is_empty());
    assert!(info.operating_system.contains("Windows"), "{}", info.operating_system);
    assert!(info.build.contains("build"), "{}", info.build);
    assert!(info.memory_bytes > 1 << 30, "at least 1 GB of memory");
    assert!(!info.processor.is_empty());
    assert!(info.logical_cores.unwrap_or(0) >= 1);
    assert!(info.last_boot.is_some() && info.uptime_secs.is_some());
    assert!(["UEFI", "BIOS", "Unknown"].contains(&info.firmware.as_str()));
    println!("{info:#?}");
}

#[test]
fn the_system_drive_is_listed() {
    let drives = timed("disk_space", || PROBE.disk_space()).expect("disk space");
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let c = drives
        .iter()
        .find(|d| d.drive.eq_ignore_ascii_case(&system))
        .expect("system drive present");
    assert!(c.size > 0 && c.free <= c.size);
    assert!(c.percent_free.is_some());
    println!("{drives:#?}");
}

#[test]
fn disk_health_reads() {
    let disks = timed("disk_health", || PROBE.disk_health()).expect("disk health");
    assert!(!disks.is_empty(), "at least one physical disk");
    for d in &disks {
        assert!(!d.friendly_name.is_empty());
        assert!(d.size > 0);
    }
    println!("{disks:#?}");
}

#[test]
fn security_status_reads_and_never_fails_as_a_whole() {
    let s = timed("security", || PROBE.security()).expect("security");
    assert_eq!(s.firewall.len(), 3, "Domain, Private and Public profiles: {:?}", s.firewall);
    assert!(s.uac_enabled.is_some(), "EnableLUA is always present");
    assert!(!s.grade.is_empty());
    println!("{s:#?}");
}

#[test]
fn event_history_reads_quickly() {
    let e = timed("events", || PROBE.events(7)).expect("events");
    assert_eq!(e.days, 7);
    assert!(!e.verdict.is_empty());
    // A 90-day look-back must not be dramatically slower: the filter runs in WMI.
    let e90 = timed("events (90 days)", || PROBE.events(90)).expect("events 90");
    assert!(e90.crashes.len() >= e.crashes.len());
    // Every crash read carries its event data, where the stop code that
    // tells a blue screen's two records apart from a power loss is.
    for c in &e90.crashes {
        println!("{:?} {} {} data {:?}", c.time, c.provider, c.event_id, c.data);
        match c.provider.as_str() {
            "Microsoft-Windows-Kernel-Power" => {
                assert_eq!(c.event_id, 41);
                assert!(
                    c.data.first().is_some_and(|code| code.trim().parse::<u64>().is_ok()),
                    "{:?}",
                    c.data
                );
            }
            _ => assert_eq!(c.event_id, 1001, "only 1001 means a blue screen: {c:?}"),
        }
    }
}

#[test]
fn battery_reads_or_is_empty() {
    let batteries = timed("battery", || PROBE.battery()).expect("battery");
    for b in &batteries {
        assert!(!b.verdict.is_empty());
    }
}

#[test]
fn startup_items_read() {
    let items = timed("startup", || PROBE.startup_items()).expect("startup");
    for i in &items {
        assert!(!i.name.is_empty());
        assert!(!i.location.is_empty());
    }
    println!("{} startup item(s)", items.len());
}

#[test]
fn full_report_reads_every_section_and_is_fast() {
    let report = timed("full report", || build_report(&PROBE, &ReportOptions::default()));
    for t in &report.timings {
        println!("  {:<12} {} ms", t.section, t.ms);
    }
    assert!(report.unavailable.is_empty(), "unreadable sections: {:?}", report.unavailable);
    assert_eq!(report.sections_read, report.sections_total);
    assert!(report.score <= 100);
    // The sections run in parallel, so the whole report costs about as much
    // as its slowest section, not the sum.
    let sum: u64 = report.timings.iter().map(|t| t.ms).sum();
    let slowest = report.timings.first().map(|t| t.ms).unwrap_or(0);
    println!("total {} ms, slowest {slowest} ms, sum {sum} ms", report.duration_ms);
    assert!(report.duration_ms <= slowest + 1_500, "sections did not overlap");
}

#[test]
fn probes_work_from_many_threads_at_once() {
    // WMI connections are per thread; hammer that from several at once.
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                PROBE.disk_space().expect("disk space");
                PROBE.security().expect("security");
            });
        }
    });
}

#[test]
fn elevation_check_does_not_panic() {
    let elevated = pctools_win::is_elevated();
    println!("elevated: {elevated}");
}
