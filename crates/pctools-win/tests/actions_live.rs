//! Cleanup actions against a real Windows machine.
//!
//! Previews change nothing and always run. Tests that delete run only when
//! `PCTOOLS_DESTRUCTIVE_TESTS=1`, which CI sets on its throwaway runner, so
//! `cargo test` on your own PC never cleans anything.

#![cfg(windows)]

use std::fs::{self, File};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use pctools_core::action::{Action, ActionContext, Mode, Status};
use pctools_win::actions::registry;
use pctools_win::process::run_hidden;

/// Tests in this file share the real TEMP folder and services; run them one
/// at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn destructive() -> bool {
    std::env::var("PCTOOLS_DESTRUCTIVE_TESTS").as_deref() == Ok("1")
}

fn action(id: &str) -> Box<dyn Action> {
    registry().into_iter().find(|a| a.id() == id).unwrap()
}

fn ctx() -> ActionContext {
    ActionContext::new(pctools_win::is_elevated())
}

#[test]
fn every_preview_runs_and_changes_nothing_measurable() {
    let _serial = serial();
    let ctx = ctx();
    // The component store's analysis takes about two minutes on its own.
    let slow = std::env::var("PCTOOLS_SLOW_TESTS").as_deref() == Ok("1");
    for a in registry().into_iter().filter(|a| slow || a.id() != "component-store") {
        let started = Instant::now();
        let r = a.preview(&ctx);
        println!(
            "{:<22} {:>6} ms  {:?}  {}",
            a.id(),
            started.elapsed().as_millis(),
            r.status,
            r.detail
        );
        assert_eq!(r.mode, Mode::Preview);
        assert_ne!(r.status, Status::Failed, "{} preview failed: {}", a.id(), r.detail);
        if a.id() != "component-store" {
            assert!(started.elapsed() < Duration::from_secs(60), "{} preview is slow", a.id());
        }
    }
}

#[test]
fn preview_of_temp_matches_a_second_preview() {
    let _serial = serial();
    // Two previews in a row must agree (nothing else deletes in between on
    // CI); a preview that changed anything would make the second smaller.
    let a = action("temp");
    let first = a.preview(&ctx());
    let second = a.preview(&ctx());
    let (f, s) = (first.freed_bytes.unwrap_or(0), second.freed_bytes.unwrap_or(0));
    assert!(s + 1024 * 1024 >= f, "second preview much smaller: {f} then {s}");
}

/// A file that arrived three days ago: both times set back, because the
/// cleanup keeps anything modified *or created* in the last day.
fn old_file(path: &PathBuf, bytes: usize) {
    use std::os::windows::fs::FileTimesExt;
    fs::write(path, vec![7u8; bytes]).unwrap();
    let then = SystemTime::now() - Duration::from_secs(3 * 86_400);
    let times = fs::FileTimes::new().set_modified(then).set_created(then);
    File::options().write(true).open(path).unwrap().set_times(times).unwrap();
}

#[test]
fn temp_cleanup_deletes_old_files_and_keeps_fresh_ones() {
    let _serial = serial();
    if !destructive() {
        println!("skipped: set PCTOOLS_DESTRUCTIVE_TESTS=1 to run");
        return;
    }
    let temp = std::env::temp_dir();
    let dir = temp.join(format!("pctools-ci-{}", std::process::id()));
    fs::create_dir_all(dir.join("nested")).unwrap();
    old_file(&dir.join("old.bin"), 2 * 1024 * 1024);
    old_file(&dir.join("nested").join("old2.bin"), 1024);
    let fresh = temp.join(format!("pctools-ci-fresh-{}.bin", std::process::id()));
    fs::write(&fresh, b"fresh").unwrap();

    let preview = action("temp").preview(&ctx());
    assert!(dir.join("old.bin").exists(), "preview deleted a file");
    let run = action("temp").run(&ctx());
    println!("preview: {}\nrun: {}", preview.detail, run.detail);
    assert_ne!(run.status, Status::Failed);
    assert!(
        !dir.join("old.bin").exists() && !dir.join("nested").join("old2.bin").exists(),
        "old files should be gone"
    );
    assert!(fresh.exists(), "files from the last day are kept");
    let _ = fs::remove_file(fresh);
}

fn service_running(name: &str) -> bool {
    run_hidden("sc.exe", &["query", name], Duration::from_secs(20))
        .map(|o| o.stdout.contains("RUNNING"))
        .unwrap_or(false)
}

#[test]
fn paused_services_are_running_again_afterwards() {
    let _serial = serial();
    if !destructive() || !pctools_win::is_elevated() {
        println!("skipped: needs PCTOOLS_DESTRUCTIVE_TESTS=1 and admin");
        return;
    }
    // Make sure there is something to restore.
    let _ = run_hidden("net.exe", &["start", "wuauserv"], Duration::from_secs(60));
    let before = service_running("wuauserv");
    let r = action("windows-update-cache").run(&ctx());
    println!("{:?}: {}", r.status, r.detail);
    assert_ne!(r.status, Status::Failed, "{}", r.detail);
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(service_running("wuauserv"), before, "wuauserv must be left as it was found");
}

#[test]
fn dns_flush_and_recycle_bin_run() {
    let _serial = serial();
    if !destructive() {
        println!("skipped: set PCTOOLS_DESTRUCTIVE_TESTS=1 to run");
        return;
    }
    let dns = action("dns-cache").run(&ctx());
    assert_eq!(dns.status, Status::Success, "{}", dns.detail);
    let bin = action("recycle-bin").run(&ctx());
    assert_ne!(bin.status, Status::Failed, "{}", bin.detail);
    // Emptying twice is fine and says so.
    let again = action("recycle-bin").run(&ctx());
    assert_eq!(again.status, Status::Skipped, "{}", again.detail);
}

#[test]
fn protected_folders_cannot_be_targets_on_windows() {
    let _serial = serial();
    use pctools_core::clean::{protected_roots, refusal};
    let roots = protected_roots();
    for var in [
        "SystemRoot",
        "USERPROFILE",
        "ProgramFiles",
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramData",
    ] {
        let path = PathBuf::from(std::env::var(var).unwrap());
        assert!(refusal(&path, &roots).is_some(), "{var} must be refused");
        // Case and a trailing slash do not get around it.
        let upper = PathBuf::from(format!("{}\\", path.display().to_string().to_uppercase()));
        assert!(refusal(&upper, &roots).is_some(), "{var} (upper case) must be refused");
    }
    assert!(refusal(&PathBuf::from("C:\\"), &roots).is_some());
    assert!(
        refusal(
            &PathBuf::from(format!("{}\\System32", std::env::var("SystemRoot").unwrap())),
            &roots
        )
        .is_some()
    );
}
