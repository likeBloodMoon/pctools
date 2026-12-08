//! winget, Windows Update and built-in apps on a real machine. Reading runs
//! everywhere; removing an app needs `PCTOOLS_DESTRUCTIVE_TESTS=1` (CI).

#![cfg(windows)]

use std::time::Instant;

use pctools_core::action::{Mode, Status};
use pctools_core::software::apps::RemovedApps;

#[test]
fn winget_lists_updates() {
    if pctools_win::winget::path().is_none() {
        println!("winget is not installed here");
        return;
    }
    let t = Instant::now();
    let list = pctools_win::winget::upgrades().expect("winget upgrade");
    println!("winget: {} updates in {:.1} s", list.len(), t.elapsed().as_secs_f32());
    for a in &list {
        println!("  {} {} {} -> {}", a.name, a.id, a.version, a.available);
        assert!(!a.id.is_empty() && !a.available.is_empty());
    }
    if let Some(a) = list.first() {
        let r = pctools_win::winget::upgrade(a, Mode::Preview, &|| false);
        assert!(r.detail.contains(&a.available) || !a.id_complete(), "{}", r.detail);
    }
}

#[test]
fn windows_update_reports() {
    let t = Instant::now();
    match pctools_win::updates::status() {
        Ok(s) => {
            println!("Windows Update in {:.1} s: {}", t.elapsed().as_secs_f32(), s.summary());
            println!("  last installed {:?}, paused {:?}", s.last_installed, s.paused_until);
            for u in &s.pending {
                println!("  {} {:?} {} optional={}", u.title, u.kb, u.size, u.optional);
            }
            let r = pctools_win::updates::install(&s.pending, Mode::Preview, true, &pctools_core::steps::Steps::new(), &|| false);
            assert_ne!(r.status, Status::Failed);
        }
        // A runner can have the service disabled or no route to Microsoft.
        Err(e) => println!("Windows Update unavailable after {:.1} s: {e}", t.elapsed().as_secs_f32()),
    }
    // The list kept on the PC, shown while the online check runs, comes
    // back quickly; it may be empty on a runner that never checked.
    let t = Instant::now();
    let on_pc = pctools_win::updates::status_on_pc();
    println!(
        "On the PC in {:.1} s: {:?}",
        t.elapsed().as_secs_f32(),
        on_pc.as_ref().map(|s| s.summary())
    );
    assert!(
        t.elapsed().as_secs() < 60,
        "reading the kept list shouldn't take as long as asking online"
    );
}

#[test]
fn removable_apps_list_and_remove() {
    let t = Instant::now();
    let apps = pctools_win::apps::installed().expect("PackageManager");
    println!("{} removable apps installed, read in {} ms", apps.len(), t.elapsed().as_millis());
    for a in &apps {
        println!("  {} {} {}", a.id, a.full_name, a.family);
    }
    if std::env::var("PCTOOLS_DESTRUCTIVE_TESTS").as_deref() != Ok("1") {
        return;
    }
    let Some(app) = apps.first() else { return };
    let mut removed = RemovedApps::default();
    let r = pctools_win::apps::remove(app, Mode::Apply, &mut removed);
    println!("{:?} {}", r.status, r.detail);
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    assert!(removed.0.contains_key(app.id));
    assert!(
        pctools_win::apps::installed().unwrap().iter().all(|a| a.id != app.id),
        "still listed"
    );
}
