//! Repairs against a real Windows machine.
//!
//! Only the checks run everywhere (as administrator); they change nothing.
//! The rest needs `PCTOOLS_DESTRUCTIVE_TESTS=1`, which CI sets on its
//! throwaway runner, so `cargo test` never repairs your own PC.
//! SFC and CHKDSK take minutes, so they run only with `PCTOOLS_SLOW_TESTS=1`
//! (the weekly "Slow checks" workflow).

#![cfg(windows)]

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use pctools_core::action::{Action, ActionContext, Status};
use pctools_win::dism;
use pctools_win::process::run_hidden;
use pctools_win::repair::{registry, restore_points};

fn action(id: &str) -> Box<dyn Action> {
    registry().into_iter().find(|a| a.id() == id).unwrap()
}

fn destructive() -> bool {
    std::env::var("PCTOOLS_DESTRUCTIVE_TESTS").as_deref() == Ok("1")
}

fn slow() -> bool {
    std::env::var("PCTOOLS_SLOW_TESTS").as_deref() == Ok("1")
}

fn admin() -> Option<ActionContext> {
    pctools_win::is_elevated().then(|| ActionContext::new(true))
}

#[test]
fn dism_check_health_reads_as_healthy() {
    if admin().is_none() {
        return;
    }
    let t = Instant::now();
    let out = run_hidden(
        "dism.exe",
        &["/Online", "/Cleanup-Image", "/CheckHealth", "/English"],
        Duration::from_secs(300),
    )
    .unwrap();
    println!("DISM /CheckHealth: exit {:?} in {:.1} s", out.code, t.elapsed().as_secs_f32());
    assert_eq!(dism::outcome(out.code).0, dism::DismOutcome::Success, "{}", out.stdout);
    assert!(out.stdout.contains("No component store corruption detected"), "{}", out.stdout);
}

#[test]
fn chkdsk_scan_runs_and_reports() {
    let Some(ctx) = admin().filter(|_| slow()) else { return };
    let t = Instant::now();
    let r = action("disk-check").run(&ctx);
    println!("disk-check: {:?} {} in {:.1} s", r.status, r.detail, t.elapsed().as_secs_f32());
    assert_ne!(r.status, Status::Failed, "{}", r.detail);
}

#[test]
fn sfc_verify_streams_progress_and_reads_its_log() {
    let Some(ctx) = admin().filter(|_| slow()) else { return };
    let t = Instant::now();
    let r = action("system-files-check").run(&ctx);
    println!(
        "system-files-check: {:?} {} in {:.0} s, last progress {}‰",
        r.status,
        r.detail,
        t.elapsed().as_secs_f32(),
        ctx.progress.permille.load(Ordering::Relaxed)
    );
    assert_ne!(r.status, Status::Failed, "{}", r.detail);
    assert!(
        !r.detail.contains("could not be read") && !r.detail.contains("doesn't know"),
        "the result must be understood: {}",
        r.detail
    );
    assert!(
        ctx.progress.permille.load(Ordering::Relaxed) > 0,
        "SFC's percentage never reached the progress bar"
    );
}

#[test]
fn repairs_stop_when_no_restore_point_can_be_made() {
    let Some(ctx) = admin() else { return };
    // Only where System Restore is missing (Windows Server, CI): on a PC with
    // it, this would make a real restore point.
    let points = restore_points();
    println!("restore points: {points:?}");
    if points.is_ok() {
        return;
    }
    let r = action("wmi-repair").run(&ctx);
    assert_eq!(r.status, Status::Failed);
    assert!(r.detail.contains("nothing was changed"), "{}", r.detail);
    // With the user's explicit choice it goes ahead; WMI repair only
    // salvages a repository that is inconsistent.
    if destructive() {
        let mut ctx = ctx.clone();
        ctx.allow_no_restore_point = true;
        let r = action("wmi-repair").run(&ctx);
        println!("wmi-repair: {:?} {}", r.status, r.detail);
        assert_eq!(r.status, Status::Success, "{}", r.detail);
        assert!(r.detail.contains("No restore point was made"), "{}", r.detail);
    }
}

#[test]
fn print_queue_reset_leaves_the_spooler_running() {
    let Some(ctx) = admin() else { return };
    if !destructive() {
        return;
    }
    let r = action("print-queue-reset").run(&ctx);
    println!("print-queue-reset: {:?} {}", r.status, r.detail);
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    let q = run_hidden("sc.exe", &["query", "Spooler"], Duration::from_secs(10)).unwrap();
    assert!(q.stdout.contains("RUNNING"), "{}", q.stdout);
}
