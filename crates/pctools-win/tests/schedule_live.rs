//! Task Scheduler on a real machine. Creating a task needs
//! `PCTOOLS_DESTRUCTIVE_TESTS=1` (CI's throwaway runner); listing doesn't.

#![cfg(windows)]

use std::path::Path;

use pctools_core::profiles::{Every, Schedule, parse_time};
use pctools_win::schedule;

#[test]
fn list_reads_task_scheduler() {
    let t = std::time::Instant::now();
    let tasks = schedule::list().expect("schtasks /Query");
    println!("{} PC Tools tasks, read in {} ms", tasks.len(), t.elapsed().as_millis());
}

#[test]
fn create_list_and_remove_a_task() {
    if std::env::var("PCTOOLS_DESTRUCTIVE_TESTS").as_deref() != Ok("1") {
        return;
    }
    let s = Schedule {
        profile: "PC Tools test".into(),
        every: Every::Month(28),
        at: parse_time("03:00").unwrap(),
        elevated: false,
    };
    let program = Path::new(r"C:\Windows\System32\cmd.exe");
    schedule::create(&s, program, Path::new(r"C:\Temp & reports")).expect("create");
    // Creating it again replaces it.
    schedule::create(&s, program, Path::new(r"C:\Temp")).expect("replace");
    let tasks = schedule::list().unwrap();
    let t = tasks.iter().find(|t| t.profile == "PC Tools test").expect("listed");
    println!("{t:?}");
    assert!(t.command.contains("cmd.exe"), "{}", t.command);
    assert_eq!(t.last_result, None);
    schedule::remove("PC Tools test").expect("remove");
    assert!(schedule::list().unwrap().iter().all(|t| t.profile != "PC Tools test"));
    assert!(schedule::remove("PC Tools test").is_err(), "removing twice reports it");
}
