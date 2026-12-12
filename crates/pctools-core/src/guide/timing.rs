//! The stutter and sound guides. Both build on the latency measurement,
//! which takes a while, so they also work without it and say so. Around
//! it they add what PC Tools already knows: memory, the disk, startup apps
//! and the graphics driver for stutter; the sound devices and their
//! drivers for sound.

use crate::checks::{COMMIT_TIGHT, devices};
use crate::crashes::Confidence;
use crate::drivers::Driver;
use crate::health::HealthReport;
use crate::latency::LatencyReport;
use crate::model::{DiskVerdict, Pressure};
use crate::sleep::Severity;

use super::{Go, Step, answer, listing, old_driver, step, system_drive};

/// Where the latency measurement a guide builds on stands.
#[derive(Debug, Clone, Copy)]
pub enum Measured<'a> {
    NotYet,
    Running,
    Failed(&'a str),
    Done(&'a LatencyReport),
}

/// The measurement's own findings, with how sure each is as a cause: a
/// delay long enough to matter is likely, and so is a deep speed limit
/// when `limit` says so (it is for stutter; sound needs little speed).
/// Settings in force, shorter delays and smaller limits are possible
/// causes, and the firmware's past limits a lead. Partial readings become
/// notes.
fn from_measurement(r: &LatencyReport, limit: Confidence, findings: &mut Vec<Step>, notes: &mut Vec<Step>) {
    for f in r.findings() {
        let s = step(f.severity, f.title, f.detail, Some(Go::Stutter)).about(f.help);
        let confidence = match (f.help, f.severity) {
            ("latency/late-wakeups", Severity::Good) => continue,
            ("latency/driver-time", _) => {
                notes.push(s);
                continue;
            }
            ("latency/late-wakeups", Severity::Bad) => Confidence::High,
            ("latency/speed-limit", Severity::Caution) => limit.clone(),
            ("latency/firmware-limit", _) => Confidence::Low,
            _ => Confidence::Medium,
        };
        findings.push(s.sure(confidence));
    }
}

/// What the measurement said, or why there is none, for the headline.
fn measurement(measured: Measured, what: &str) -> String {
    match measured {
        Measured::NotYet => format!("Not measured yet: measure while {what} to see delays and slowdowns."),
        Measured::Running => "Measuring now; until it finishes, this is only what PC Tools already knows.".into(),
        Measured::Failed(e) => {
            let mut reason = e.chars();
            let first = reason.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
            let stop = if e.ends_with('.') { "" } else { "." };
            format!("The measurement didn't run. {first}{}{stop}", reason.as_str())
        }
        Measured::Done(r) if r.stopped => format!(
            "Measured for {:.1} of {} seconds, stopped early: {}",
            r.measured_ms as f64 / 1000.0,
            r.planned_secs,
            r.verdict()
        ),
        Measured::Done(r) => format!("Measured for {} seconds: {}", r.planned_secs, r.verdict()),
    }
}

/// Findings and notes shared by both guides: the measurement, or memory
/// from the health check when the measurement didn't read it. Also
/// whether memory was read at all.
fn common(measured: Measured, limit: Confidence, health: &HealthReport) -> (Vec<Step>, Vec<Step>, bool) {
    let (mut findings, mut notes) = (Vec::new(), Vec::new());
    if let Measured::Done(r) = measured {
        from_measurement(r, limit, &mut findings, &mut notes);
    }
    let measured_memory = matches!(measured, Measured::Done(r) if r.memory.is_some());
    let checked_memory = match health.checks.as_ref().map(|c| &c.memory) {
        Some(Ok(m)) => Some(m),
        _ => None,
    };
    if !measured_memory
        && let Some(m) = checked_memory
        && m.commit_fraction().is_some_and(|f| f >= COMMIT_TIGHT)
    {
        findings.push(
            step(
                Severity::Caution,
                "Memory is nearly used up",
                format!(
                    "{} of {} promised to programs. Windows then moves parts of programs to the disk and reads them back when they are needed, which makes games and video pause.",
                    crate::format_bytes(m.commit_used),
                    crate::format_bytes(m.commit_limit)
                ),
                Some(Go::Health),
            )
            .about("memory/commit")
            .sure(Confidence::Medium),
        );
    }
    (findings, notes, measured_memory || checked_memory.is_some())
}

/// The headline's detail: the measurement, what else was read, and what
/// PC Tools can't see.
fn checked(measured: Measured, what: &str, read: &[&str], unseen: &str) -> String {
    let also = if read.is_empty() {
        String::new()
    } else {
        format!(" Also checked: {}.", listing(read))
    };
    format!("{}{also} {unseen}", measurement(measured, what))
}

/// Whether the result can be called good when nothing stood out.
fn judged(measured: Measured) -> bool {
    matches!(measured, Measured::Done(r) if r.tone().is_some())
}

/// Old drivers of one device class as findings, or a note when the list
/// couldn't be read.
fn old_drivers(drivers: &Result<Vec<Driver>, String>, class: &str, when: &str, help: &'static str) -> Result<Vec<Step>, Step> {
    match drivers {
        Ok(list) => Ok(list
            .iter()
            .filter(|d| d.class.eq_ignore_ascii_case(class))
            .filter_map(|d| old_driver(d, when))
            .collect()),
        Err(e) => Err(step(Severity::Info, "The drivers couldn't be listed", e.clone(), Some(Go::Drivers)).about(help)),
    }
}

/// Games or video that stutter.
pub fn stutter(measured: Measured, health: &HealthReport, drivers: &Result<Vec<Driver>, String>) -> Vec<Step> {
    let (mut findings, mut notes, memory) = common(measured, Confidence::High, health);
    if let Some(c) = system_drive(health)
        && matches!(c.pressure, Pressure::Low | Pressure::Critical)
    {
        findings.push(
            step(
                Severity::Caution,
                format!("{} is nearly full", c.drive),
                "Windows slows down when the system drive has little room left for its page file and updates.",
                Some(Go::Storage),
            )
            .sure(Confidence::Medium),
        );
    }
    for d in health.disk_health.iter().filter(|d| d.verdict == DiskVerdict::Attention) {
        findings.push(
            step(
                Severity::Bad,
                format!("{} needs attention", d.friendly_name),
                "A failing disk can make the PC pause while Windows waits for it. Back up what matters on it first.",
                Some(Go::Health),
            )
            .sure(Confidence::Medium),
        );
    }
    if health.startup_count > 15 {
        findings.push(
            step(
                Severity::Info,
                format!("{} programs start with Windows", health.startup_count),
                "The ones that keep running use memory and processor time while you play. Most PCs need fewer than ten.",
                Some(Go::StartupApps),
            )
            .sure(Confidence::Medium),
        );
    }
    match old_drivers(drivers, "Display", "games stutter", "guide/stutter") {
        Ok(old) => findings.extend(old),
        Err(note) => notes.push(note),
    }
    let read = [
        (memory, "memory"),
        (system_drive(health).is_some(), "free space"),
        (!health.disk_health.is_empty(), "disk health"),
        (!health.startup.is_empty(), "startup apps"),
        (drivers.is_ok(), "the graphics driver"),
    ];
    let read: Vec<&str> = read.iter().filter(|r| r.0).map(|r| r.1).collect();
    let detail = checked(
        measured,
        "the game or video runs",
        &read,
        "PC Tools can't see inside the game or video itself, its settings or its servers.",
    );
    answer(findings, notes, detail, judged(measured), "guide/stutter")
}

/// Sound that crackles or cuts out.
pub fn sound(measured: Measured, health: &HealthReport, drivers: &Result<Vec<Driver>, String>) -> Vec<Step> {
    let (mut findings, mut notes, memory) = common(measured, Confidence::Medium, health);
    let devices_read = matches!(health.checks.as_ref().map(|c| &c.devices), Some(Ok(_)));
    match health.checks.as_ref().map(|c| &c.devices) {
        Some(Ok(list)) => {
            for d in list
                .iter()
                .filter(|d| d.class.eq_ignore_ascii_case("Media") && devices::needs_attention(d.code))
            {
                findings.push(
                    step(
                        Severity::Caution,
                        format!("{} has a problem (code {})", d.name, d.code),
                        format!("Windows reports it isn't working right. {}", devices::explain(d.code)),
                        Some(Go::Health),
                    )
                    .about("devices/problem")
                    .sure(Confidence::High),
                );
            }
        }
        Some(Err(e)) => notes.push(
            step(
                Severity::Info,
                "Devices with a problem couldn't be read",
                e.clone(),
                Some(Go::Health),
            )
            .about("devices/problem"),
        ),
        None => notes.push(
            step(
                Severity::Info,
                "Devices with a problem weren't checked",
                "The health check couldn't read Windows' device list here.",
                Some(Go::Health),
            )
            .about("devices/problem"),
        ),
    }
    match old_drivers(drivers, "Media", "sound misbehaves", "guide/sound") {
        Ok(old) => findings.extend(old),
        Err(note) => notes.push(note),
    }
    let read = [
        (memory, "memory"),
        (devices_read, "the sound devices"),
        (drivers.is_ok(), "the sound drivers"),
    ];
    let read: Vec<&str> = read.iter().filter(|r| r.0).map(|r| r.1).collect();
    let detail = checked(
        measured,
        "the sound plays",
        &read,
        "PC Tools can't see the speakers or headphones, their cable or Bluetooth link, or the program playing the sound.",
    );
    answer(findings, notes, detail, judged(measured), "guide/sound")
}

#[cfg(test)]
mod tests;
