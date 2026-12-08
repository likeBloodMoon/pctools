//! Collects the sleep and battery report. Read-only.

use std::time::Duration;

use pctools_core::sleep::{SleepReport, parse_battery_report, parse_requests, parse_wake_timers, sleep_drains};

use crate::process::run_hidden;

/// The last `days` of sleep, wakes and battery.
pub fn report(days: u32) -> SleepReport {
    let mut r = SleepReport::default();
    let admin = crate::is_elevated();

    // powercfg writes the battery report to a file; read it and remove it.
    let path = pctools_core::data_dir().join("battery-report.xml");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let out = path.display().to_string();
    match run_hidden(
        "powercfg.exe",
        &["/batteryreport", "/xml", "/output", &out],
        Duration::from_secs(60),
    ) {
        // Without a battery, powercfg fails and writes no file: that's not an error.
        Ok(o) if o.code != Some(0) || !path.exists() => {}
        Ok(_) => match std::fs::read(&path) {
            Ok(bytes) => {
                let (batteries, usage) = parse_battery_report(&crate::process::decode(&bytes));
                let since = chrono::Local::now().naive_local() - chrono::Duration::days(days as i64);
                r.drains = sleep_drains(&usage).into_iter().filter(|d| d.from >= since).collect();
                r.batteries = batteries;
                let _ = std::fs::remove_file(&path);
            }
            Err(e) => r.notes.push(format!("The battery report couldn't be read: {e}")),
        },
        Err(e) => r.notes.push(format!("Windows' battery report couldn't be made: {e}")),
    }
    if r.batteries.is_empty() {
        r.notes
            .push("No battery: this PC runs on mains power, so only wakes and what keeps it awake are shown.".into());
    }

    #[cfg(windows)]
    {
        let ms = days as u64 * 86_400_000;
        let xpath = format!(
            "*[System[Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and EventID=1 and TimeCreated[timediff(@SystemTime) <= {ms}]]]"
        );
        match crate::windows::eventlog::query("System", &xpath, 200) {
            Ok(events) => r.wakes = events.iter().filter_map(|x| pctools_core::sleep::parse_wake(x)).collect(),
            Err(e) => r.notes.push(format!("Wake history couldn't be read: {e:#}")),
        }
        match crate::windows::power::wake_devices() {
            Ok(d) => r.wake_devices = d,
            Err(e) => r.notes.push(format!("The devices allowed to wake the PC couldn't be read: {e:#}")),
        }
    }

    if admin {
        if let Ok(o) = run_hidden("powercfg.exe", &["/requests"], Duration::from_secs(20)) {
            r.blockers = Some(parse_requests(&o.stdout));
        }
        if let Ok(o) = run_hidden("powercfg.exe", &["/waketimers"], Duration::from_secs(20)) {
            r.timers = Some(parse_wake_timers(&o.stdout));
        }
    } else {
        r.notes
            .push("What keeps the PC awake right now, and its wake timers, need administrator rights.".into());
    }
    r
}
