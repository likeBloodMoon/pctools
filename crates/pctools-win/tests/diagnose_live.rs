//! Crash and boot history on a real machine. Read only.

#![cfg(windows)]

use std::time::Instant;

#[test]
fn crash_report_reads() {
    let t = Instant::now();
    let r = pctools_win::crashes::report(30);
    println!(
        "crashes in {:.1} s: {} events, {} dumps, stability {:?}, notes {:?}",
        t.elapsed().as_secs_f32(),
        r.crashes.len(),
        r.dumps.len(),
        r.stability,
        r.notes
    );
    for c in r.crashes.iter().take(10) {
        println!("  {:?} {:?} {:?} {} {:?}", c.time, c.kind, c.code, c.subject, c.module);
    }
    for l in &r.leads {
        println!("  lead {:?}: {}", l.confidence, l.title);
    }
    assert!(r.notes.iter().all(|n| !n.contains("event log could not be read")), "{:?}", r.notes);
}

#[test]
fn boot_report_reads() {
    let t = Instant::now();
    let r = pctools_win::boot::report(10);
    println!(
        "boot in {:.1} s: {} starts, {} slow items, notes {:?}",
        t.elapsed().as_secs_f32(),
        r.boots.len(),
        r.slow.len(),
        r.notes
    );
    println!("  {}", pctools_core::boot::verdict(&r));
    for b in &r.boots {
        println!("  {:?} {} {} {} {}", b.time, b.total_ms, b.main_path_ms, b.post_boot_ms, b.degraded);
        assert!(b.total_ms >= b.main_path_ms, "the whole start is at least its first part");
    }
}

#[test]
fn version_info_names_microsoft() {
    let root = std::env::var("SystemRoot").unwrap();
    let c = pctools_win::process::file_company(std::path::Path::new(&format!(r"{root}\System32\drivers\ntfs.sys")));
    println!("ntfs.sys company: {c:?}");
    assert!(c.is_some_and(|c| c.starts_with("Microsoft")));
}

#[test]
fn sleep_report_reads_what_windows_keeps() {
    let t = std::time::Instant::now();
    let r = pctools_win::sleep::report(14);
    println!(
        "sleep: {} batteries, {} drains, {} wakes, {} wake devices, blockers {:?}, timers {:?} in {} ms; notes {:?}",
        r.batteries.len(),
        r.drains.len(),
        r.wakes.len(),
        r.wake_devices.len(),
        r.blockers.as_ref().map(Vec::len),
        r.timers.as_ref().map(Vec::len),
        t.elapsed().as_millis(),
        r.notes
    );
    assert!(t.elapsed().as_secs() < 60);
    if pctools_win::is_elevated() {
        assert!(r.blockers.is_some(), "powercfg /requests should be readable as admin");
    }
    assert!(!r.notes.iter().any(|n| n.contains("couldn't be read")), "{:?}", r.notes);
}
