//! Drive details on a real PC, and the optimiser's plan. Reads only: the
//! optimiser itself runs only with PCTOOLS_DESTRUCTIVE_TESTS=1.

#![cfg(windows)]

use pctools_core::action::{Mode, Status};
use pctools_core::steps::Steps;

#[test]
fn the_system_drive_is_described() {
    let d = pctools_win::drives::details("C:");
    println!("{d:#?}");
    assert_eq!(d.kind, "Fixed");
    assert_eq!(d.file_system, "NTFS");
    assert!(d.holds_windows);
    assert!(d.cluster_bytes.is_some_and(|c| c >= 512));
    assert!(d.volume_serial.is_some());
    // Some virtual disks don't answer the seek-penalty query; then Windows'
    // optimiser picks what fits (slab consolidation on a thin disk).
    println!("media: {:?}", d.media());
    assert!(d.can_optimise().is_ok());
    let plan = pctools_win::drives::optimise(&d, Mode::Preview, false, &Steps::new(), &|| false);
    assert_eq!(plan.status, Status::Success, "{}", plan.detail);
}

#[test]
fn optimising_runs_with_steps() {
    if std::env::var("PCTOOLS_DESTRUCTIVE_TESTS").as_deref() != Ok("1") || !pctools_win::is_elevated() {
        return;
    }
    let d = pctools_win::drives::details("C:");
    let steps = Steps::new();
    let r = pctools_win::drives::optimise(&d, Mode::Apply, true, &steps, &|| false);
    println!("{}", steps.as_text());
    assert_ne!(r.status, Status::Failed, "{}", r.detail);
    // The optimiser logs its run; the details read it back.
    std::thread::sleep(std::time::Duration::from_secs(2));
    println!(
        "last optimised after the run: {:?}",
        pctools_win::drives::details("C:").last_optimised
    );
    for xml in pctools_win::drives::optimiser_events(4) {
        println!("{xml}");
    }
}
