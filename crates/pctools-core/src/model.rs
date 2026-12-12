//! What the read-only checks report. The Windows probes fill these in; the
//! grading rules (pressure, disk verdict, security findings, battery wear,
//! crash detection) live here so they can be tested without Windows.

use chrono::{DateTime, Local};
use serde::Serialize;

use crate::format::format_bytes;

// ---------------------------------------------------------------- system ---

#[derive(Debug, Clone, Default, Serialize)]
pub struct SystemInfo {
    pub computer_name: String,
    pub user: String,
    pub manufacturer: String,
    pub model: String,
    pub serial_number: String,
    pub bios_version: String,
    /// "UEFI", "BIOS" or "Unknown".
    pub firmware: String,
    pub secure_boot: Option<bool>,
    pub operating_system: String,
    /// The marketing version, e.g. "24H2". Only in the registry.
    pub display_version: String,
    pub build: String,
    pub architecture: String,
    pub processor: String,
    pub cores: Option<u32>,
    pub logical_cores: Option<u32>,
    pub memory_bytes: u64,
    pub last_boot: Option<DateTime<Local>>,
    pub uptime_secs: Option<u64>,
    pub is_admin: bool,
}

// ------------------------------------------------------------ disk space ---

/// A plain-language free-space grade, because "48 GB free" means something
/// very different on a 4 TB disk and a 128 GB one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Pressure {
    Comfortable,
    Tight,
    Low,
    Critical,
    Unknown,
}

impl Pressure {
    pub fn from_percent_free(percent_free: Option<f64>) -> Self {
        match percent_free {
            None => Pressure::Unknown,
            Some(p) if p < 5.0 => Pressure::Critical,
            Some(p) if p < 10.0 => Pressure::Low,
            Some(p) if p < 20.0 => Pressure::Tight,
            Some(_) => Pressure::Comfortable,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Pressure::Comfortable => "Comfortable",
            Pressure::Tight => "Tight",
            Pressure::Low => "Low",
            Pressure::Critical => "Critical",
            Pressure::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskSpace {
    /// "C:"
    pub drive: String,
    pub label: String,
    pub file_system: String,
    pub size: u64,
    pub used: u64,
    pub free: u64,
    pub percent_free: Option<f64>,
    pub pressure: Pressure,
}

impl DiskSpace {
    pub fn new(drive: impl Into<String>, label: impl Into<String>, file_system: impl Into<String>, size: u64, free: u64) -> Self {
        let free = free.min(size);
        // A share or an unreadable volume reports zero, and dividing by it
        // would be the only failure in an otherwise fine report.
        let percent_free = (size > 0).then(|| ((free as f64 / size as f64) * 1000.0).round() / 10.0);
        Self {
            drive: drive.into(),
            label: label.into(),
            file_system: file_system.into(),
            size,
            used: size - free,
            free,
            percent_free,
            pressure: Pressure::from_percent_free(percent_free),
        }
    }

    pub fn free_display(&self) -> String {
        format_bytes(self.free)
    }
}

// ----------------------------------------------------------- disk health ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DiskVerdict {
    Healthy,
    Attention,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskHealth {
    pub friendly_name: String,
    pub serial_number: String,
    /// "SSD", "HDD", "SCM" or "Unspecified".
    pub media_type: String,
    /// "NVMe", "SATA", "USB", ...
    pub bus_type: String,
    pub size: u64,
    /// Windows' own verdict: "Healthy", "Warning", "Unhealthy", "Unknown".
    pub health_status: String,
    /// Percent of rated write endurance used. Needs admin; absent behind USB.
    pub wear: Option<u32>,
    pub uncorrected_read_errors: Option<u64>,
    pub temperature_c: Option<u32>,
    pub power_on_hours: Option<u64>,
    pub counters_readable: bool,
    pub concerns: Vec<String>,
    pub verdict: DiskVerdict,
}

impl DiskHealth {
    /// Fills in `concerns` and `verdict`. HealthStatus is the operating
    /// system's own judgement and the most trustworthy single field; the
    /// reliability counters refine it.
    pub fn assess(mut self) -> Self {
        let mut concerns = Vec::new();
        if !self.health_status.is_empty() && self.health_status != "Healthy" && self.health_status != "Unknown" {
            concerns.push(format!("Windows reports the disk as {}", self.health_status));
        }
        if let Some(wear) = self.wear.filter(|w| *w >= 80) {
            concerns.push(format!("{wear}% of rated write endurance used"));
        }
        if let Some(errors) = self.uncorrected_read_errors.filter(|e| *e > 0) {
            concerns.push(crate::format::count(errors, "uncorrected read error"));
        }
        self.verdict = if !concerns.is_empty() {
            DiskVerdict::Attention
        } else if self.health_status == "Healthy" {
            DiskVerdict::Healthy
        } else {
            DiskVerdict::Unknown
        };
        self.concerns = concerns;
        self
    }
}

// -------------------------------------------------------------- security ---

#[derive(Debug, Clone, Default, Serialize)]
pub struct DefenderStatus {
    pub real_time_protection: bool,
    pub antivirus_enabled: bool,
    pub signature_age_days: Option<u32>,
    pub signature_version: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FirewallProfile {
    /// "Domain", "Private" or "Public".
    pub name: String,
    pub enabled: bool,
    /// True when a group policy sets the value, which wins over the local one.
    pub from_policy: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BitLockerVolume {
    pub mount_point: String,
    /// "On", "Off" or "Unknown".
    pub protection_status: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SecurityStatus {
    /// `None` when Defender is absent or its status cannot be read.
    pub defender: Option<DefenderStatus>,
    /// Products registered with Windows Security Center, Defender included.
    pub antivirus_products: Vec<String>,
    pub firewall_products: Vec<String>,
    pub firewall: Vec<FirewallProfile>,
    /// `None` when BitLocker cannot be queried: Home editions, or no admin.
    pub bitlocker: Option<Vec<BitLockerVolume>>,
    pub uac_enabled: Option<bool>,
    /// "On", "Off", "Warn", "On (policy)", "Off (policy)" or empty if unset.
    pub smart_screen: String,
    pub reboot_pending: bool,
    pub findings: Vec<String>,
    pub grade: String,
}

/// Defender's own name in Security Center, whatever the display language.
fn is_defender(product: &str) -> bool {
    let p = product.to_ascii_lowercase();
    p.contains("windows defender") || p.contains("microsoft defender")
}

impl SecurityStatus {
    /// Fills in `findings` and `grade`. Read-only by design: this reports, and
    /// nothing anywhere in PC Tools changes a security setting.
    pub fn assess(mut self, system_drive: &str) -> Self {
        let mut findings = Vec::new();

        let third_party_av = self.antivirus_products.iter().any(|p| !is_defender(p));
        if let Some(defender) = &self.defender {
            // With another antivirus registered, Defender switching its
            // real-time protection off is Windows working as designed.
            if !defender.real_time_protection && !third_party_av {
                findings.push("Defender real-time protection is off.".to_string());
            }
            if defender.antivirus_enabled
                && let Some(age) = defender.signature_age_days.filter(|a| *a > 7)
            {
                findings.push(format!("Defender signatures are {age} days old."));
            }
        }

        let third_party_fw = self
            .firewall_products
            .iter()
            .any(|p| !is_defender(p) && !p.to_ascii_lowercase().contains("windows firewall"));
        if !third_party_fw {
            for profile in self.firewall.iter().filter(|p| !p.enabled) {
                findings.push(format!("The {} firewall profile is off.", profile.name));
            }
        }

        if let Some(volumes) = &self.bitlocker {
            let system = volumes.iter().find(|v| v.mount_point.eq_ignore_ascii_case(system_drive));
            if let Some(volume) = system
                && volume.protection_status != "On"
            {
                findings.push(format!("{system_drive} is not encrypted with BitLocker."));
            }
        }

        if self.uac_enabled == Some(false) {
            findings.push("User Account Control is disabled, so elevation prompts are suppressed.".to_string());
        }

        if self.smart_screen == "Off" || self.smart_screen == "Off (policy)" {
            findings.push("SmartScreen application reputation checking is off.".to_string());
        }

        if self.reboot_pending {
            findings.push(RESTART_PENDING.to_string());
        }

        self.grade = match findings.len() {
            0 => "Good",
            1..=2 => "Fair",
            _ => "Needs attention",
        }
        .to_string();
        self.findings = findings;
        self
    }
}

/// Scored as information rather than a security failure.
pub const RESTART_PENDING: &str = "A restart is pending; updates are not fully applied until it happens.";

// --------------------------------------------------------------- battery ---

#[derive(Debug, Clone, Serialize)]
pub struct BatteryInfo {
    pub name: String,
    pub design_capacity_mwh: Option<u32>,
    pub full_charge_capacity_mwh: Option<u32>,
    pub health_percent: Option<f64>,
    pub verdict: String,
}

impl BatteryInfo {
    pub fn new(name: impl Into<String>, design: Option<u32>, full: Option<u32>) -> Self {
        let health_percent = match (design, full) {
            (Some(d), Some(f)) if d > 0 && f > 0 => Some(((f as f64 / d as f64) * 1000.0).round() / 10.0),
            _ => None,
        };
        let verdict = match health_percent {
            None => "Capacity could not be read.".to_string(),
            Some(p) if p >= 80.0 => {
                format!("Healthy: the battery holds {p}% of its original capacity.")
            }
            Some(p) if p >= 60.0 => format!("Worn: the battery holds {p}% of its original capacity. Runtime will be noticeably shorter."),
            Some(p) => format!("Badly worn: the battery holds only {p}% of its original capacity and is due for replacement."),
        };
        Self {
            name: name.into(),
            design_capacity_mwh: design,
            full_charge_capacity_mwh: full,
            health_percent,
            verdict,
        }
    }
}

// --------------------------------------------------------------- startup ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StartupSource {
    Registry,
    Folder,
    ScheduledTask,
}

#[derive(Debug, Clone, Serialize)]
pub struct StartupItem {
    pub name: String,
    pub source: StartupSource,
    /// "CurrentUser", "AllUsers" or "AllUsers (32-bit)".
    pub scope: String,
    pub enabled: bool,
    pub command: String,
    pub location: String,
    /// Where Task Manager's on/off switch for this item lives. `None` for
    /// RunOnce entries, which Windows cannot switch off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toggle: Option<StartupToggle>,
}

impl StartupItem {
    /// Where it starts from, in plain words: whose sign-in starts it, and
    /// whether from a Startup folder.
    pub fn origin(&self) -> String {
        let everyone = self.scope.starts_with("AllUsers");
        let bits = if self.scope.ends_with("(32-bit)") { " (32-bit)" } else { "" };
        match (self.source, everyone) {
            (StartupSource::ScheduledTask, _) => "Scheduled task".into(),
            (StartupSource::Folder, false) => "Your Startup folder".into(),
            (StartupSource::Folder, true) => "Startup folder, all users".into(),
            (StartupSource::Registry, false) => format!("Your account{bits}"),
            (StartupSource::Registry, true) => format!("All users{bits}"),
        }
    }
}

/// A value under `...\Explorer\StartupApproved\Run`, `Run32` or
/// `StartupFolder`, in the same hive as the item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StartupToggle {
    pub hive: crate::tweaks::Hive,
    pub key: String,
    pub name: String,
}

pub const STARTUP_APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

/// Task Manager records what it has switched off in a `StartupApproved` value.
/// The first byte carries the flag: even is enabled, odd is disabled.
pub fn startup_approved_enabled(value: &[u8]) -> Option<bool> {
    value.first().map(|b| b % 2 == 0)
}

/// The 12 bytes Task Manager writes: 2 (on) or 3 (off), three zero bytes,
/// then the time it was switched off as a FILETIME (zero when on).
pub fn startup_approved_value(enabled: bool, filetime: u64) -> Vec<u8> {
    let mut v = vec![if enabled { 2 } else { 3 }, 0, 0, 0];
    v.extend_from_slice(&if enabled { 0 } else { filetime }.to_le_bytes());
    v
}

// ---------------------------------------------------------------- events ---

#[derive(Debug, Clone, Serialize)]
pub struct EventRecord {
    pub provider: String,
    pub event_id: u32,
    pub time: Option<DateTime<Local>>,
    pub message: String,
    /// The event's data fields in template order, where a crash's stop
    /// code is: language-independent, unlike the message.
    #[serde(skip)]
    pub data: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EventSummary {
    pub days: u32,
    /// Unexpected shutdowns and blue screens, newest first, at most ten.
    pub crashes: Vec<EventRecord>,
    pub disk_errors: u32,
    pub verdict: String,
}

impl EventSummary {
    /// Reduces error and critical events from the System log to the two
    /// things that matter for a health score: crashes and disk errors.
    pub fn summarize(days: u32, mut events: Vec<EventRecord>) -> Self {
        events.sort_by_key(|e| std::cmp::Reverse(e.time));
        let found: Vec<&EventRecord> = events.iter().filter(|e| is_crash(&e.provider, e.event_id)).collect();
        // A blue screen is logged twice; it counts once, by the rule the
        // crash history on the Diagnose page uses.
        let logged: Vec<crate::crashes::Logged> = found
            .iter()
            .map(|e| {
                let shutdown = is_unexpected_shutdown(&e.provider, e.event_id);
                crate::crashes::Logged {
                    time: e.time,
                    code: if shutdown {
                        crate::crashes::from_kernel_power(e.time, &e.data).code
                    } else {
                        crate::crashes::from_bugcheck_event(e.time, &e.data).and_then(|c| c.code)
                    },
                    shutdown,
                }
            })
            .collect();
        let crashes: Vec<EventRecord> = found
            .into_iter()
            .zip(crate::crashes::repeats(&logged))
            .filter(|(_, repeat)| !repeat)
            .map(|(e, _)| e.clone())
            .take(10)
            .collect();
        let disk_errors = events
            .iter()
            .filter(|e| ["disk", "ntfs", "volmgr"].contains(&e.provider.to_ascii_lowercase().as_str()))
            .count() as u32;

        let verdict = if !crashes.is_empty() {
            let times = crate::format::times(crashes.len() as u64);
            format!(
                "This machine has crashed or lost power unexpectedly {times} in the last {}.",
                crate::format::count(days as u64, "day")
            )
        } else if disk_errors > 0 {
            format!(
                "{} in the last {}. Check disk health.",
                crate::format::count(disk_errors as u64, "disk or filesystem error"),
                crate::format::count(days as u64, "day")
            )
        } else {
            format!(
                "No crashes or disk errors in the last {}.",
                crate::format::count(days as u64, "day")
            )
        };

        Self {
            days,
            crashes,
            disk_errors,
            verdict,
        }
    }
}

/// Kernel-Power 41, and the 1001 that says Windows restarted from a stop
/// error (logged by BugCheck, or by WER-SystemErrorReporting on newer
/// Windows). Only 1001 means "a blue screen happened"; Diagnose reads the
/// same two, so the pages count the same crashes.
fn is_crash(provider: &str, event_id: u32) -> bool {
    is_unexpected_shutdown(provider, event_id)
        || (event_id == 1001 && (provider == "BugCheck" || provider == "Microsoft-Windows-WER-SystemErrorReporting"))
}

fn is_unexpected_shutdown(provider: &str, event_id: u32) -> bool {
    provider == "Microsoft-Windows-Kernel-Power" && event_id == 41
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_thresholds_match_the_powershell_module() {
        assert_eq!(Pressure::from_percent_free(None), Pressure::Unknown);
        assert_eq!(Pressure::from_percent_free(Some(4.9)), Pressure::Critical);
        assert_eq!(Pressure::from_percent_free(Some(5.0)), Pressure::Low);
        assert_eq!(Pressure::from_percent_free(Some(9.9)), Pressure::Low);
        assert_eq!(Pressure::from_percent_free(Some(10.0)), Pressure::Tight);
        assert_eq!(Pressure::from_percent_free(Some(19.9)), Pressure::Tight);
        assert_eq!(Pressure::from_percent_free(Some(20.0)), Pressure::Comfortable);
    }

    #[test]
    fn disk_space_handles_zero_size_and_rounds_percent() {
        let share = DiskSpace::new("Z:", "", "", 0, 0);
        assert_eq!(share.percent_free, None);
        assert_eq!(share.pressure, Pressure::Unknown);

        let c = DiskSpace::new("C:", "Windows", "NTFS", 1000, 123);
        assert_eq!(c.percent_free, Some(12.3));
        assert_eq!(c.used, 877);
        assert_eq!(c.pressure, Pressure::Tight);
    }

    fn disk(status: &str) -> DiskHealth {
        DiskHealth {
            friendly_name: "WD_BLACK SN850X".into(),
            serial_number: String::new(),
            media_type: "SSD".into(),
            bus_type: "NVMe".into(),
            size: 2_000_000_000_000,
            health_status: status.into(),
            wear: None,
            uncorrected_read_errors: None,
            temperature_c: None,
            power_on_hours: None,
            counters_readable: false,
            concerns: vec![],
            verdict: DiskVerdict::Unknown,
        }
    }

    #[test]
    fn disk_verdicts() {
        assert_eq!(disk("Healthy").assess().verdict, DiskVerdict::Healthy);
        assert_eq!(disk("").assess().verdict, DiskVerdict::Unknown);
        assert_eq!(disk("Warning").assess().verdict, DiskVerdict::Attention);

        let mut worn = disk("Healthy");
        worn.wear = Some(85);
        let worn = worn.assess();
        assert_eq!(worn.verdict, DiskVerdict::Attention);
        assert_eq!(worn.concerns, vec!["85% of rated write endurance used"]);

        let mut errors = disk("Healthy");
        errors.uncorrected_read_errors = Some(0);
        assert_eq!(errors.assess().verdict, DiskVerdict::Healthy);
    }

    fn security() -> SecurityStatus {
        SecurityStatus {
            defender: Some(DefenderStatus {
                real_time_protection: true,
                antivirus_enabled: true,
                signature_age_days: Some(1),
                signature_version: "1.1".into(),
            }),
            antivirus_products: vec!["Windows Defender".into()],
            firewall: vec![
                FirewallProfile {
                    name: "Domain".into(),
                    enabled: true,
                    from_policy: false,
                },
                FirewallProfile {
                    name: "Private".into(),
                    enabled: true,
                    from_policy: false,
                },
                FirewallProfile {
                    name: "Public".into(),
                    enabled: true,
                    from_policy: false,
                },
            ],
            bitlocker: Some(vec![BitLockerVolume {
                mount_point: "C:".into(),
                protection_status: "On".into(),
            }]),
            uac_enabled: Some(true),
            smart_screen: "Warn".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_clean_machine_has_no_security_findings() {
        let s = security().assess("C:");
        assert!(s.findings.is_empty(), "{:?}", s.findings);
        assert_eq!(s.grade, "Good");
    }

    #[test]
    fn security_findings_are_reported() {
        let mut s = security();
        s.defender.as_mut().unwrap().real_time_protection = false;
        s.defender.as_mut().unwrap().signature_age_days = Some(12);
        s.firewall[2].enabled = false;
        s.uac_enabled = Some(false);
        let s = s.assess("C:");
        assert_eq!(
            s.findings,
            vec![
                "Defender real-time protection is off.",
                "Defender signatures are 12 days old.",
                "The Public firewall profile is off.",
                "User Account Control is disabled, so elevation prompts are suppressed.",
            ]
        );
        assert_eq!(s.grade, "Needs attention");
    }

    #[test]
    fn defender_off_is_fine_when_another_antivirus_is_registered() {
        let mut s = security();
        s.defender.as_mut().unwrap().real_time_protection = false;
        s.defender.as_mut().unwrap().antivirus_enabled = false;
        s.defender.as_mut().unwrap().signature_age_days = Some(40);
        s.antivirus_products.push("ESET Security".into());
        assert!(s.assess("C:").findings.is_empty());
    }

    #[test]
    fn unknown_bitlocker_is_not_a_finding() {
        let mut s = security();
        s.bitlocker = None;
        assert!(s.clone().assess("C:").findings.is_empty());
        s.bitlocker = Some(vec![BitLockerVolume {
            mount_point: "C:".into(),
            protection_status: "Off".into(),
        }]);
        assert_eq!(s.assess("c:").findings, vec!["c: is not encrypted with BitLocker."]);
    }

    #[test]
    fn smartscreen_off_and_pending_restart() {
        let mut s = security();
        s.smart_screen = "Off (policy)".into();
        s.reboot_pending = true;
        let s = s.assess("C:");
        assert_eq!(s.findings.len(), 2);
        assert_eq!(s.findings[1], RESTART_PENDING);
        assert_eq!(s.grade, "Fair");
    }

    #[test]
    fn battery_wear_grades() {
        assert_eq!(BatteryInfo::new("b", Some(50_000), Some(45_000)).health_percent, Some(90.0));
        assert!(BatteryInfo::new("b", Some(50_000), Some(35_000)).verdict.starts_with("Worn"));
        assert!(BatteryInfo::new("b", Some(50_000), Some(20_000)).verdict.starts_with("Badly worn"));
        assert_eq!(BatteryInfo::new("b", None, Some(20_000)).health_percent, None);
        assert_eq!(BatteryInfo::new("b", Some(0), Some(20_000)).health_percent, None);
    }

    #[test]
    fn startup_approved_flag_is_the_low_bit_of_the_first_byte() {
        assert_eq!(startup_approved_enabled(&[2, 0, 0]), Some(true));
        assert_eq!(startup_approved_enabled(&[3, 0, 0]), Some(false));
        assert_eq!(startup_approved_enabled(&[]), None);
    }

    fn event(provider: &str, id: u32, minutes_ago: i64) -> EventRecord {
        EventRecord {
            provider: provider.into(),
            event_id: id,
            time: Some(Local::now() - chrono::Duration::minutes(minutes_ago)),
            message: String::new(),
            data: Vec::new(),
        }
    }

    /// A 41 with its BugcheckCode (decimal; 0 when there was no stop
    /// error), as Windows logs it.
    fn shutdown(minutes_ago: i64, code: u32) -> EventRecord {
        EventRecord {
            data: [code.to_string()]
                .into_iter()
                .chain(std::iter::repeat_n("0".to_string(), 6))
                .collect(),
            ..event("Microsoft-Windows-Kernel-Power", 41, minutes_ago)
        }
    }

    /// A 1001 with its stop code, parameters and dump, as Windows logs it.
    fn bugcheck(provider: &str, minutes_ago: i64, code: u32) -> EventRecord {
        EventRecord {
            data: vec![
                format!("0x{code:08x} (0xffffd40f00000000, 0x0000000000000002, 0x0000000000000000, 0xfffff80512345678)"),
                r"C:\WINDOWS\Minidump\121126-9171-01.dmp".into(),
                "12345678-1234-1234-1234-123456789012".into(),
            ],
            ..event(provider, 1001, minutes_ago)
        }
    }

    #[test]
    fn startup_origin_in_plain_words() {
        let item = |source, scope: &str| StartupItem {
            name: "x".into(),
            source,
            scope: scope.into(),
            enabled: true,
            command: String::new(),
            location: String::new(),
            toggle: None,
        };
        assert_eq!(item(StartupSource::Registry, "CurrentUser").origin(), "Your account");
        assert_eq!(item(StartupSource::Registry, "AllUsers").origin(), "All users");
        assert_eq!(item(StartupSource::Registry, "AllUsers (32-bit)").origin(), "All users (32-bit)");
        assert_eq!(item(StartupSource::Folder, "CurrentUser").origin(), "Your Startup folder");
        assert_eq!(item(StartupSource::Folder, "AllUsers").origin(), "Startup folder, all users");
        assert_eq!(item(StartupSource::ScheduledTask, "AllUsers").origin(), "Scheduled task");
    }

    #[test]
    fn crashes_and_disk_errors_are_counted() {
        let s = EventSummary::summarize(
            7,
            vec![
                event("Microsoft-Windows-Kernel-Power", 41, 30),
                event("Microsoft-Windows-Kernel-Power", 137, 20),
                event("BugCheck", 1001, 10),
                event("Ntfs", 55, 5),
            ],
        );
        assert_eq!(s.crashes.len(), 2);
        assert_eq!(s.crashes[0].provider, "BugCheck", "newest first");
        assert_eq!(s.disk_errors, 1);
        assert!(s.verdict.contains("twice"), "{}", s.verdict);

        let count = |e: Vec<EventRecord>| EventSummary::summarize(7, e).crashes.len();
        // One blue screen, logged as 41 and then 1001, listed in either order.
        assert_eq!(count(vec![shutdown(62, 0xD1), bugcheck("BugCheck", 60, 0xD1)]), 1);
        assert_eq!(count(vec![bugcheck("BugCheck", 60, 0xD1), shutdown(62, 0xD1)]), 1);
        // A 41 logged after the 1001 is a later start: two.
        assert_eq!(count(vec![bugcheck("BugCheck", 62, 0xD1), shutdown(60, 0xD1)]), 2);
        assert_eq!(
            count(vec![
                shutdown(62, 0x3B),
                bugcheck("Microsoft-Windows-WER-SystemErrorReporting", 61, 0x3B)
            ]),
            1
        );
        // A blue screen, then a power loss ten minutes later: two.
        assert_eq!(count(vec![shutdown(70, 0xD1), bugcheck("BugCheck", 68, 0xD1), shutdown(60, 0)]), 2);
        // Two blue screens close together: two.
        assert_eq!(
            count(vec![
                shutdown(70, 0xD1),
                bugcheck("BugCheck", 69, 0xD1),
                shutdown(64, 0xD1),
                bugcheck("BugCheck", 63, 0xD1)
            ]),
            2
        );
        // A 41 with no stop code on its own: one.
        assert_eq!(count(vec![shutdown(60, 0)]), 1);
        // Only 1001 means a blue screen; the providers' other events don't count.
        assert_eq!(count(vec![event("BugCheck", 1003, 60)]), 0);
        assert_eq!(count(vec![event("Microsoft-Windows-WER-SystemErrorReporting", 1018, 60)]), 0);

        let quiet = EventSummary::summarize(7, vec![event("disk", 7, 1)]);
        assert!(quiet.crashes.is_empty());
        assert!(quiet.verdict.starts_with("1 disk or filesystem error"));
    }
}

/// A System Restore point.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RestorePoint {
    pub sequence: u32,
    pub description: String,
    pub created: Option<DateTime<Local>>,
}
