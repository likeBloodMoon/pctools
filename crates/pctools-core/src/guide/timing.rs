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

/// Findings and notes shared by both guides: the measurement, and memory
/// from it or, when it didn't read memory, from the health check, said
/// with what running short does to `effect`. Also whether memory was read
/// at all.
fn common(measured: Measured, limit: Confidence, effect: &str, health: &HealthReport) -> (Vec<Step>, Vec<Step>, bool) {
    let (mut findings, mut notes) = (Vec::new(), Vec::new());
    if let Measured::Done(r) = measured {
        from_measurement(r, limit, &mut findings, &mut notes);
    }
    let measured_memory = match measured {
        Measured::Done(r) => r.memory.as_ref(),
        _ => None,
    };
    let checked_memory = match health.checks.as_ref().map(|c| &c.memory) {
        Some(Ok(m)) => Some(m),
        _ => None,
    };
    let memory = measured_memory.or(checked_memory);
    // The measurement's own memory finding is said again, for this problem.
    findings.retain(|f| f.help != "memory/commit");
    if let Some(m) = memory.filter(|m| m.commit_fraction().is_some_and(|f| f >= COMMIT_TIGHT)) {
        findings.push(
            step(
                Severity::Caution,
                "Memory is nearly used up",
                format!(
                    "{} of {} promised to programs. Windows then moves parts of programs to the disk and reads them back when they are needed, {effect}.",
                    crate::format_bytes(m.commit_used),
                    crate::format_bytes(m.commit_limit)
                ),
                Some(if measured_memory.is_some() { Go::Stutter } else { Go::Health }),
            )
            .about("memory/commit")
            .sure(Confidence::Medium),
        );
    }
    (findings, notes, memory.is_some())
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

/// The headline when nothing was found but the measurement is missing,
/// so nothing can be called clean; `None` when it was measured.
fn unchecked(measured: Measured) -> Option<String> {
    match measured {
        Measured::Done(r) if r.tone().is_some() => None,
        Measured::NotYet | Measured::Running => Some("Nothing stood out yet".into()),
        _ => Some("Not measured; nothing else stood out".into()),
    }
}

/// Whether the list holds a driver from outside Windows of this class,
/// so that "checked" means something was looked at.
fn has_driver(drivers: &Result<Vec<Driver>, String>, class: &str, third_party: bool) -> bool {
    drivers.as_ref().is_ok_and(|list| {
        list.iter()
            .any(|d| d.class.eq_ignore_ascii_case(class) && (d.third_party() || !third_party))
    })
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
    let (mut findings, mut notes, memory) = common(measured, Confidence::High, "which makes games and video pause", health);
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
        (has_driver(drivers, "Display", true), "the graphics driver"),
    ];
    let read: Vec<&str> = read.iter().filter(|r| r.0).map(|r| r.1).collect();
    let detail = checked(
        measured,
        "the game or video runs",
        &read,
        "PC Tools can't see inside the game or video itself, its settings or its servers.",
    );
    answer(findings, notes, detail, unchecked(measured), "guide/stutter")
}

/// Sound that crackles or cuts out.
pub fn sound(measured: Measured, health: &HealthReport, drivers: &Result<Vec<Driver>, String>) -> Vec<Step> {
    let (mut findings, mut notes, memory) = common(measured, Confidence::Medium, "which can make sound drop out", health);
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
                "Windows' device list couldn't be read.",
                Some(Go::Health),
            )
            .about("devices/problem"),
        ),
    }
    match old_drivers(drivers, "Media", "sound misbehaves", "guide/sound") {
        Ok(old) => findings.extend(old),
        Err(note) => notes.push(note),
    }
    if drivers.is_ok() && !has_driver(drivers, "Media", false) {
        notes.push(
            step(
                Severity::Info,
                "No sound driver was found",
                "Windows lists no driver in Device Manager's sound, video and game controllers, so this PC may have no sound device, or it isn't set up.",
                Some(Go::Drivers),
            )
            .about("guide/sound"),
        );
    }
    let read = [
        (memory, "memory"),
        (devices_read, "sound devices with a problem"),
        (has_driver(drivers, "Media", true), "the sound drivers"),
    ];
    let read: Vec<&str> = read.iter().filter(|r| r.0).map(|r| r.1).collect();
    let detail = checked(
        measured,
        "the sound plays",
        &read,
        "PC Tools can't see the speakers or headphones, their cable or Bluetooth link, or the program playing the sound.",
    );
    answer(findings, notes, detail, unchecked(measured), "guide/sound")
}

#[cfg(test)]
mod tests;
