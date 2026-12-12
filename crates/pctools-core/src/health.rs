//! One graded answer to "how is this machine doing".
//!
//! The score is a summary, not a measurement: its job is to rank findings so
//! the worst problem is at the top. The findings are what to act on, and each
//! one says where in PC Tools to go next. The penalties are carried over from
//! the PowerShell module unchanged, so scores stay comparable.

use std::time::Instant;

use anyhow::Result;
use chrono::{DateTime, Local};
use serde::Serialize;

use crate::model::{
    BatteryInfo, DiskHealth, DiskSpace, DiskVerdict, EventSummary, Pressure, RESTART_PENDING, SecurityStatus, StartupItem, StartupSource,
    SystemInfo,
};
use crate::probe::SystemProbe;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Severity {
    Critical,
    Warning,
    Info,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Critical => "Critical",
            Severity::Warning => "Warning",
            Severity::Info => "Info",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub severity: Severity,
    pub area: String,
    pub message: String,
    /// Where to go next, in plain words.
    pub next_step: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Grade {
    Excellent,
    Good,
    Fair,
    Poor,
    Critical,
}

impl Grade {
    pub fn from_score(score: u8) -> Self {
        match score {
            90.. => Grade::Excellent,
            75..=89 => Grade::Good,
            55..=74 => Grade::Fair,
            35..=54 => Grade::Poor,
            _ => Grade::Critical,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Grade::Excellent => "Excellent",
            Grade::Good => "Good",
            Grade::Fair => "Fair",
            Grade::Poor => "Poor",
            Grade::Critical => "Critical",
        }
    }
}

/// Everything the score is computed from. A `None` section could not be read
/// and costs nothing: an unavailable subsystem (no BitLocker on Home, no
/// battery on a desktop) must not take the report down or drag the score.
#[derive(Debug, Clone, Default)]
pub struct HealthInputs {
    pub disks: Option<Vec<DiskSpace>>,
    pub disk_health: Option<Vec<DiskHealth>>,
    pub security: Option<SecurityStatus>,
    pub events: Option<EventSummary>,
    pub battery: Option<Vec<BatteryInfo>>,
    pub startup: Option<Vec<StartupItem>>,
}

/// Counts what starts with Windows the way the old module did: enabled Run-key
/// and Startup-folder entries. Scheduled tasks are left out of the score.
pub fn enabled_startup_count(items: &[StartupItem]) -> usize {
    items
        .iter()
        .filter(|i| i.enabled && matches!(i.source, StartupSource::Registry | StartupSource::Folder))
        .count()
}

/// The pure scoring rules. Returns the score (0-100) and findings sorted worst
/// first.
pub fn score(inputs: &HealthInputs) -> (u8, Vec<Finding>) {
    let mut score: i32 = 100;
    let mut findings = Vec::new();
    let mut add = |severity, area: &str, message: String, next: &str| {
        findings.push(Finding {
            severity,
            area: area.into(),
            message,
            next_step: next.into(),
        });
    };

    for disk in inputs.disks.iter().flatten() {
        let pct = disk.percent_free.unwrap_or_default();
        match disk.pressure {
            Pressure::Critical => {
                score -= 25;
                add(
                    Severity::Critical,
                    "Disk",
                    format!("{} has only {} free ({pct}%).", disk.drive, disk.free_display()),
                    "Storage: find what is using the space",
                );
            }
            Pressure::Low => {
                score -= 12;
                add(
                    Severity::Warning,
                    "Disk",
                    format!("{} is low on space: {} free ({pct}%).", disk.drive, disk.free_display()),
                    "Storage: scan for the largest folders",
                );
            }
            Pressure::Tight => {
                score -= 4;
                add(
                    Severity::Info,
                    "Disk",
                    format!("{} has {} free ({pct}%).", disk.drive, disk.free_display()),
                    "Storage: scan for the largest folders",
                );
            }
            Pressure::Comfortable | Pressure::Unknown => {}
        }
    }

    for disk in inputs.disk_health.iter().flatten() {
        if disk.verdict == DiskVerdict::Attention {
            score -= 30;
            add(
                Severity::Critical,
                "Disk",
                format!("{}: {}", disk.friendly_name, disk.concerns.join("; ")),
                "Back up this disk now, then check it on the Health page",
            );
        }
    }

    if let Some(security) = &inputs.security {
        for item in &security.findings {
            // A pending restart is worth flagging but is not a security failure.
            if item == RESTART_PENDING {
                score -= 3;
                add(Severity::Info, "Updates", item.clone(), "Restart Windows");
            } else {
                score -= 8;
                add(
                    Severity::Warning,
                    "Security",
                    item.clone(),
                    "Change it in Windows Security; PC Tools never changes security settings",
                );
            }
        }
    }

    if let Some(events) = &inputs.events {
        if !events.crashes.is_empty() {
            score -= 20;
            add(
                Severity::Critical,
                "Stability",
                events.verdict.clone(),
                "Health: see the crash list",
            );
        } else if events.disk_errors > 0 {
            score -= 15;
            add(Severity::Warning, "Stability", events.verdict.clone(), "Health: check disk health");
        }
    }

    for cell in inputs.battery.iter().flatten() {
        match cell.health_percent {
            Some(p) if p < 60.0 => {
                score -= 8;
                add(Severity::Warning, "Battery", cell.verdict.clone(), "Plan a battery replacement");
            }
            Some(p) if p < 80.0 => {
                score -= 3;
                add(Severity::Info, "Battery", cell.verdict.clone(), "Health: battery");
            }
            _ => {}
        }
    }

    if let Some(items) = &inputs.startup {
        let count = enabled_startup_count(items);
        if count > 15 {
            score -= 5;
            add(
                Severity::Info,
                "Startup",
                format!("{count} programs start with Windows."),
                "Health: startup programs",
            );
        }
    }

    findings.sort_by_key(|f| f.severity);
    (score.clamp(0, 100) as u8, findings)
}

/// One-line summary of a set of findings.
pub fn summarize(findings: &[Finding]) -> String {
    if findings.is_empty() {
        return "Nothing needs attention.".into();
    }
    let critical = findings.iter().filter(|f| f.severity == Severity::Critical).count();
    let warning = findings.iter().filter(|f| f.severity == Severity::Warning).count();
    let mut parts = Vec::new();
    if critical > 0 {
        parts.push(format!("{critical} needing attention now"));
    }
    if warning > 0 {
        parts.push(format!("{warning} worth looking at"));
    }
    if parts.is_empty() {
        parts.push(crate::format::count(findings.len() as u64, "minor note"));
    }
    parts.join(", ")
}

#[derive(Debug, Clone, Serialize)]
pub struct SectionError {
    pub section: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SectionTiming {
    pub section: String,
    pub ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HealthReport {
    pub tool_version: String,
    pub computer_name: String,
    pub generated: DateTime<Local>,
    pub score: u8,
    pub grade: Grade,
    pub summary: String,
    pub findings: Vec<Finding>,
    pub system: Option<SystemInfo>,
    pub disk_space: Vec<DiskSpace>,
    pub disk_health: Vec<DiskHealth>,
    pub security: Option<SecurityStatus>,
    pub events: Option<EventSummary>,
    pub battery: Vec<BatteryInfo>,
    pub startup: Vec<StartupItem>,
    pub startup_count: usize,
    /// Windows and hardware checks beside the score; their findings are
    /// among `findings` but cost no points.
    pub checks: Option<crate::checks::PcChecks>,
    /// Sections that could not be read, and why. Shown, never hidden.
    pub unavailable: Vec<SectionError>,
    /// How many of the checks behind the score could be read.
    pub sections_read: usize,
    pub sections_total: usize,
    /// How long each check took, slowest first. The report takes as long as
    /// the slowest one, since they run at the same time.
    pub timings: Vec<SectionTiming>,
    pub duration_ms: u64,
}

/// System info plus the six scored sections.
const SECTIONS: usize = 7;

pub struct ReportOptions {
    /// How far back the event history looks.
    pub days: u32,
}

impl Default for ReportOptions {
    fn default() -> Self {
        Self { days: 7 }
    }
}

/// Runs every read-only check, concurrently, and grades the result. Nothing
/// here changes the machine, so it is safe to run anywhere, any time.
pub fn build_report(probe: &dyn SystemProbe, options: &ReportOptions) -> HealthReport {
    let started = Instant::now();
    let mut unavailable = Vec::new();

    let mut timings = Vec::new();
    let (system, disks, disk_health, security, events, battery, startup, checks) = std::thread::scope(|s| {
        let system = s.spawn(|| timed(|| probe.system_info()));
        let disks = s.spawn(|| timed(|| probe.disk_space()));
        let disk_health = s.spawn(|| timed(|| probe.disk_health()));
        let security = s.spawn(|| timed(|| probe.security()));
        let events = s.spawn(|| timed(|| probe.events(options.days)));
        let battery = s.spawn(|| timed(|| probe.battery()));
        let startup = s.spawn(|| timed(|| probe.startup_items()));
        let checks = s.spawn(|| timed(|| probe.pc_checks()));
        let t = &mut timings;
        (
            join(t, "System", system),
            join(t, "Disk space", disks),
            join(t, "Disk health", disk_health),
            join(t, "Security", security),
            join(t, "Events", events),
            join(t, "Battery", battery),
            join(t, "Startup", startup),
            join(t, "Windows and hardware", checks),
        )
    });
    timings.sort_by_key(|t: &SectionTiming| std::cmp::Reverse(t.ms));

    let u = &mut unavailable;
    let system = keep(u, "System", system);
    let inputs = HealthInputs {
        disks: keep(u, "Disk space", disks),
        disk_health: keep(u, "Disk health", disk_health),
        security: keep(u, "Security", security),
        events: keep(u, "Events", events),
        battery: keep(u, "Battery", battery),
        startup: keep(u, "Startup", startup),
    };

    let (score, mut findings) = score(&inputs);
    // Not a scored section: an Err only means this platform has none.
    let checks = checks.ok();
    if let Some(c) = &checks {
        findings.extend(c.findings());
        findings.sort_by_key(|f| f.severity);
    }
    let startup = inputs.startup.clone().unwrap_or_default();

    HealthReport {
        tool_version: crate::VERSION.into(),
        computer_name: system.as_ref().map(|s| s.computer_name.clone()).unwrap_or_default(),
        generated: Local::now(),
        score,
        grade: Grade::from_score(score),
        summary: summarize(&findings),
        findings,
        system,
        disk_space: inputs.disks.unwrap_or_default(),
        disk_health: inputs.disk_health.unwrap_or_default(),
        security: inputs.security,
        events: inputs.events,
        battery: inputs.battery.unwrap_or_default(),
        startup_count: enabled_startup_count(&startup),
        startup,
        checks,
        sections_read: SECTIONS - unavailable.len(),
        sections_total: SECTIONS,
        unavailable,
        timings,
        duration_ms: started.elapsed().as_millis() as u64,
    }
}

fn keep<T>(unavailable: &mut Vec<SectionError>, section: &str, result: Result<T>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            unavailable.push(SectionError {
                section: section.into(),
                error: format!("{error:#}"),
            });
            None
        }
    }
}

fn timed<T>(work: impl FnOnce() -> Result<T>) -> (Result<T>, u64) {
    let started = Instant::now();
    let result = work();
    (result, started.elapsed().as_millis() as u64)
}

/// A panicking probe becomes an error for its section instead of a crash.
fn join<T>(timings: &mut Vec<SectionTiming>, section: &str, handle: std::thread::ScopedJoinHandle<'_, (Result<T>, u64)>) -> Result<T> {
    match handle.join() {
        Ok((result, ms)) => {
            timings.push(SectionTiming {
                section: section.into(),
                ms,
            });
            result
        }
        Err(_) => Err(anyhow::anyhow!("the check crashed")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DefenderStatus, EventRecord};
    use anyhow::bail;

    fn startup(n: usize, enabled: bool) -> Vec<StartupItem> {
        (0..n)
            .map(|i| StartupItem {
                name: format!("app{i}"),
                source: StartupSource::Registry,
                scope: "CurrentUser".into(),
                enabled,
                command: String::new(),
                location: String::new(),
                toggle: None,
            })
            .collect()
    }

    #[test]
    fn a_healthy_machine_scores_100() {
        let inputs = HealthInputs {
            disks: Some(vec![DiskSpace::new("C:", "", "NTFS", 1000, 500)]),
            startup: Some(startup(15, true)),
            ..Default::default()
        };
        let (score, findings) = score(&inputs);
        assert_eq!(score, 100);
        assert!(findings.is_empty());
        assert_eq!(Grade::from_score(score), Grade::Excellent);
        assert_eq!(summarize(&findings), "Nothing needs attention.");
    }

    #[test]
    fn penalties_match_the_powershell_module() {
        let mut events = EventSummary::summarize(
            7,
            vec![EventRecord {
                provider: "BugCheck".into(),
                event_id: 1001,
                time: None,
                message: String::new(),
                data: Vec::new(),
            }],
        );
        events.disk_errors = 3; // crashes take precedence over disk errors
        let security = SecurityStatus {
            defender: Some(DefenderStatus {
                real_time_protection: false,
                antivirus_enabled: true,
                signature_age_days: Some(0),
                signature_version: String::new(),
            }),
            reboot_pending: true,
            ..Default::default()
        }
        .assess("C:");

        let inputs = HealthInputs {
            disks: Some(vec![
                DiskSpace::new("C:", "", "", 1000, 40),  // Critical -25
                DiskSpace::new("D:", "", "", 1000, 80),  // Low -12
                DiskSpace::new("E:", "", "", 1000, 150), // Tight -4
            ]),
            security: Some(security),                                        // -8 and -3
            events: Some(events),                                            // -20
            battery: Some(vec![BatteryInfo::new("b", Some(100), Some(70))]), // -3
            startup: Some(startup(16, true)),                                // -5
            ..Default::default()
        };
        let (score, findings) = score(&inputs);
        assert_eq!(score, 100 - 25 - 12 - 4 - 8 - 3 - 20 - 3 - 5);
        assert_eq!(findings.len(), 8);
        assert_eq!(findings[0].severity, Severity::Critical);
        assert_eq!(findings.last().unwrap().severity, Severity::Info);
        assert_eq!(summarize(&findings), "2 needing attention now, 2 worth looking at");
    }

    #[test]
    fn disabled_startup_items_do_not_count() {
        let inputs = HealthInputs {
            startup: Some(startup(40, false)),
            ..Default::default()
        };
        assert_eq!(score(&inputs).0, 100);
    }

    #[test]
    fn score_never_goes_below_zero() {
        let inputs = HealthInputs {
            disks: Some((0..10).map(|i| DiskSpace::new(format!("{i}:"), "", "", 100, 1)).collect()),
            ..Default::default()
        };
        assert_eq!(score(&inputs).0, 0);
        assert_eq!(Grade::from_score(0), Grade::Critical);
    }

    #[test]
    fn grade_boundaries() {
        assert_eq!(Grade::from_score(90), Grade::Excellent);
        assert_eq!(Grade::from_score(89), Grade::Good);
        assert_eq!(Grade::from_score(75), Grade::Good);
        assert_eq!(Grade::from_score(74), Grade::Fair);
        assert_eq!(Grade::from_score(55), Grade::Fair);
        assert_eq!(Grade::from_score(54), Grade::Poor);
        assert_eq!(Grade::from_score(35), Grade::Poor);
        assert_eq!(Grade::from_score(34), Grade::Critical);
    }

    struct FakeProbe;
    impl SystemProbe for FakeProbe {
        fn system_info(&self) -> Result<SystemInfo> {
            Ok(SystemInfo {
                computer_name: "TEST-PC".into(),
                ..Default::default()
            })
        }
        fn disk_space(&self) -> Result<Vec<DiskSpace>> {
            Ok(vec![DiskSpace::new("C:", "", "NTFS", 1000, 80)])
        }
        fn disk_health(&self) -> Result<Vec<DiskHealth>> {
            bail!("access denied")
        }
        fn security(&self) -> Result<SecurityStatus> {
            panic!("boom")
        }
        fn events(&self, days: u32) -> Result<EventSummary> {
            Ok(EventSummary::summarize(days, vec![]))
        }
        fn battery(&self) -> Result<Vec<BatteryInfo>> {
            Ok(vec![])
        }
        fn startup_items(&self) -> Result<Vec<StartupItem>> {
            Ok(startup(3, true))
        }
    }

    #[test]
    fn a_failing_section_is_reported_not_fatal() {
        let report = build_report(&FakeProbe, &ReportOptions::default());
        assert_eq!(report.computer_name, "TEST-PC");
        assert_eq!(report.score, 88); // Low disk only
        assert_eq!(report.startup_count, 3);
        let sections: Vec<_> = report.unavailable.iter().map(|u| u.section.as_str()).collect();
        assert_eq!(sections, vec!["Disk health", "Security"]);
        assert_eq!(report.unavailable[1].error, "the check crashed");
        assert_eq!((report.sections_read, report.sections_total), (5, 7));
        assert_eq!(report.timings.len(), 7, "the crashed section has no timing");
    }
}
