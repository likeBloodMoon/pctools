//! Snapshots on a real machine: they only read, so they run everywhere.

#![cfg(windows)]

use std::time::Instant;

use pctools_core::snapshot::{Kind, diff};

#[test]
fn snapshot_reads_and_two_in_a_row_barely_differ() {
    let t = Instant::now();
    let a = pctools_win::snapshot::take().unwrap();
    println!(
        "snapshot: {} items in {:.1} s, unread {:?}",
        a.items.len(),
        t.elapsed().as_secs_f32(),
        a.unread
    );
    for k in [
        Kind::Autostart,
        Kind::Service,
        Kind::Driver,
        Kind::Task,
        Kind::Program,
        Kind::App,
        Kind::Network,
        Kind::Hook,
        Kind::Certificate,
    ] {
        println!("  {:<26} {}", k.label(), a.items.iter().filter(|i| i.kind == k).count());
    }
    assert!(a.items.iter().filter(|i| i.kind == Kind::Service).count() > 50);
    assert!(a.items.iter().filter(|i| i.kind == Kind::Driver).count() > 50);
    assert!(a.items.iter().filter(|i| i.kind == Kind::Task).count() > 20, "scheduled tasks");
    let json = serde_json::to_vec(&a).unwrap();
    println!("  {} KB as JSON", json.len() / 1024);

    // Nothing was installed in between, so any difference is noise that
    // would show up for users too.
    let again = |a: &_| {
        let b = pctools_win::snapshot::take().unwrap();
        let d = diff(a, &b);
        for x in &d {
            println!("  noise: {:?} {} {:?}", x.kind, x.key, x.change);
        }
        (b, d)
    };
    let (b, mut d) = again(&a);
    if d.len() > 3 {
        // Defender can update itself in between, a real change; not twice.
        println!("  once more");
        d = again(&b).1;
    }
    assert!(d.len() <= 3, "{} differences between two snapshots taken back to back", d.len());
}
