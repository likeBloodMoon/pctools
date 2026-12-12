//! Crash, boot, sleep and latency readings on a real machine. Read only.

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

#[test]
fn latency_check_measures() {
    use pctools_core::latency::LatencyProgress;
    let progress = LatencyProgress::default();
    let t = Instant::now();
    let r = pctools_win::measure_latency(3, &progress).expect("something is measured");
    println!(
        "latency in {:.1} s: measured {} ms, {} seconds of counters, {:?} processors, vm {:?}, power {:?}, firmware {:?}, notes {:?}",
        t.elapsed().as_secs_f32(),
        r.measured_ms,
        r.seconds.len(),
        r.processors,
        r.virtual_machine,
        r.power,
        r.firmware_limits,
        r.notes
    );
    println!("  {}", r.verdict());
    for s in &r.seconds {
        println!("  {s:?}");
    }
    for f in r.findings() {
        println!("  {:?} {}: {}", f.severity, f.title, f.detail);
    }
    assert!(!r.stopped);
    assert!((3000..10_000).contains(&r.measured_ms), "{}", r.measured_ms);
    let l = r.lateness.as_ref().expect("the timer works on every supported Windows");
    println!(
        "  {} wake-ups: median {} µs, p99 {} µs, max {} µs in second {}; per second {:?}",
        l.wakes, l.median_us, l.p99_us, l.max_us, l.max_second, l.per_second_us
    );
    // A 1 ms timer for 3 s; even a busy virtual machine wakes far more often than this.
    assert!(l.wakes >= 100 && l.wakes <= 3000, "{}", l.wakes);
    assert!(l.median_us <= l.p99_us && l.p99_us <= l.max_us);
    // One slot per second asked for, though the run ends a moment later.
    assert_eq!(l.per_second_us.len(), 3);
    assert!((1..=3).contains(&l.max_second), "{}", l.max_second);
    assert_eq!(progress.worst_us.load(std::sync::atomic::Ordering::Relaxed), l.max_us);
    // One reading a second, each from at least one processor.
    assert_eq!(r.seconds.len(), 3);
    let all = r.processors.expect("Windows counts its processors");
    assert!(r.seconds.iter().all(|s| s.processors >= 1 && s.processors <= all));
    for s in &r.seconds {
        if let Some(d) = s.drivers {
            assert!((0.0..=100.0).contains(&d.dpc) && (0.0..=100.0).contains(&d.interrupt), "{d:?}");
        }
        if let Some(l) = s.limit_percent {
            assert!((0.0..=100.0).contains(&l), "{l}");
        }
        if let Some(p) = s.speed_percent {
            assert!((0.0..1000.0).contains(&p), "{p}");
        }
        if let Some(m) = s.mhz {
            assert!((0.0..20_000.0).contains(&m), "{m}");
        }
    }
    assert_eq!(progress.seconds().len(), 3);
    assert!(r.power.plan.is_some(), "every Windows has an active power plan");
    assert!(r.memory.as_ref().is_some_and(|m| m.total > 1 << 30));
    assert!(r.firmware_limits.is_some(), "{:?}", r.notes);
}

#[test]
fn latency_check_stops_quickly() {
    use pctools_core::latency::LatencyProgress;
    let progress = LatencyProgress::default();
    let t = Instant::now();
    let r = std::thread::scope(|s| {
        s.spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        pctools_win::measure_latency(15, &progress).expect("something is measured")
    });
    println!("stopped after {} ms: {}", t.elapsed().as_millis(), r.verdict());
    assert!(r.stopped);
    assert!(t.elapsed().as_secs() < 10, "{:?}", t.elapsed());
    assert!(r.measured_ms < 4000, "{}", r.measured_ms);
    assert!(r.seconds.len() <= 2);
}
