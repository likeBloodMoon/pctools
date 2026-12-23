//! Windows and hardware: checks that sit beside the health score without
//! changing it. Whether this Windows still gets security updates, the 2023
//! Secure Boot certificates, activation, devices with a problem, memory
//! errors, and Defender exclusions. All read-only.
//!
//! Each part is read on its own and can fail on its own; a part that can't
//! be read says why and adds no finding.

pub mod backup;
pub mod defender;
pub mod devices;
pub mod firmware;
pub mod secureboot;
pub mod support;
pub mod win11;

use chrono::{DateTime, Local};
use serde::Serialize;

use crate::format::format_bytes;
use crate::health::{Finding, Severity};

/// Windows' licence, from its licensing service.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Activation {
    /// "Windows(R), Professional edition".
    pub name: String,
    /// "Windows(R) Operating System, RETAIL channel".
    pub description: String,
    /// The licensing service's LicenseStatus: 1 is activated.
    pub status: u32,
    /// Minutes left of a grace period, when in one.
    pub grace_minutes: u32,
}

impl Activation {
    pub fn activated(&self) -> bool {
        self.status == 1
    }

    pub fn status_label(&self) -> &'static str {
        match self.status {
            0 => "Not activated",
            1 => "Activated",
            2 => "Not activated yet (first grace period)",
            3 => "Needs activating again after a hardware change",
            4 => "Failed the genuine check",
            5 => "Not activated (notification mode)",
            6 => "Not activated (extended grace period)",
            _ => "Unknown",
        }
    }

    /// Where the licence came from, in words.
    pub fn channel(&self) -> &'static str {
        let d = self.description.to_ascii_uppercase();
        if d.contains("OEM") {
            "From the PC's maker, stored in the firmware"
        } else if d.contains("RETAIL") {
            "Retail key or digital licence"
        } else if d.contains("KMSCLIENT") || d.contains("VOLUME_KMS") {
            "Volume licence through a KMS server"
        } else if d.contains("MAK") {
            "Volume licence (MAK)"
        } else {
            "Unknown"
        }
    }
}

/// The result of the Windows Memory Diagnostic, from its last run.
#[derive(Debug, Clone, Serialize)]
pub struct MemoryTest {
    pub when: Option<DateTime<Local>>,
    pub errors: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    /// Memory promised to programs, and the most Windows can promise
    /// (RAM plus the page file).
    pub commit_used: u64,
    pub commit_limit: u64,
    pub last_test: Option<MemoryTest>,
    /// Memory errors the hardware corrected itself, last 30 days.
    pub corrected: usize,
    pub last_corrected: Option<DateTime<Local>>,
}

impl Memory {
    pub fn commit_fraction(&self) -> Option<f64> {
        (self.commit_limit > 0).then(|| self.commit_used as f64 / self.commit_limit as f64)
    }

    pub fn sentence(&self) -> String {
        let mut s = format!(
            "{} of {} in use",
            format_bytes(self.total.saturating_sub(self.available)),
            format_bytes(self.total)
        );
        if let Some(f) = self.commit_fraction() {
            s.push_str(&format!(", {:.0}% of what Windows can hand out promised", f * 100.0));
        }
        s.push('.');
        match &self.last_test {
            Some(t) if t.errors => s.push_str(" The Windows Memory Diagnostic found errors."),
            Some(t) => s.push_str(&format!(
                " The Windows Memory Diagnostic found no errors{}.",
                t.when.map(|w| format!(" on {}", crate::format::date(&w))).unwrap_or_default()
            )),
            None => {}
        }
        if self.corrected > 0 {
            s.push_str(&format!(
                " {} corrected by the hardware in 30 days.",
                crate::format::count(self.corrected as u64, "memory error")
            ));
        }
        s
    }
}

/// Promised memory above this share of the limit makes programs fail to
/// start or crash.
pub const COMMIT_TIGHT: f64 = 0.9;

#[derive(Debug, Clone, Serialize)]
pub struct PcChecks {
    pub support: Result<support::Support, String>,
    pub secure_boot: Result<secureboot::SecureBootCerts, String>,
    pub activation: Result<Activation, String>,
    pub devices: Result<Vec<devices::ProblemDevice>, String>,
    pub memory: Result<Memory, String>,
    pub exclusions: Result<defender::Exclusions, String>,
    pub backup: Result<backup::Backup, String>,
    pub firmware: Result<firmware::FirmwareAge, String>,
    /// Only on Windows 10.
    pub win11: Option<Result<win11::Win11, String>>,
}

impl PcChecks {
    /// Nothing read: for platforms without these checks.
    pub fn unavailable(why: &str) -> Self {
        Self {
            support: Err(why.into()),
            secure_boot: Err(why.into()),
            activation: Err(why.into()),
            devices: Err(why.into()),
            memory: Err(why.into()),
            exclusions: Err(why.into()),
            backup: Err(why.into()),
            firmware: Err(why.into()),
            win11: None,
        }
    }

    /// Findings for the dashboard, worst first. They don't change the score.
    pub fn findings(&self) -> Vec<Finding> {
        let mut out = Vec::new();
        let mut add = |severity, area: &str, message: String, next: &str| {
            out.push(Finding {
                severity,
                area: area.into(),
                message,
                next_step: next.into(),
            })
        };
        if let Ok(s) = &self.support {
            match &s.verdict {
                support::Verdict::Ended { since } => add(
                    Severity::Critical,
                    "Windows",
                    format!("{} gets no more security updates (since {}).", s.name(), crate::format::date(since)),
                    "See how to move to a supported version",
                ),
                support::Verdict::Supported { until: Some(d) } if (*d - Local::now().date_naive()).num_days() <= 60 => add(
                    Severity::Warning,
                    "Windows",
                    format!("{} stops getting security updates on {}.", s.name(), crate::format::date(d)),
                    "Install the newer version Windows Update offers",
                ),
                _ => {}
            }
        }
        if let Ok(c) = &self.secure_boot {
            use secureboot::State;
            match &c.state {
                State::NotUpdated => add(
                    Severity::Warning,
                    "Secure Boot",
                    "This PC still has the 2011 Secure Boot certificates, which expired in 2026.".into(),
                    "Install Windows updates, then a firmware update if it stays",
                ),
                State::Failed(code) => add(
                    Severity::Warning,
                    "Secure Boot",
                    format!("Windows couldn't add the 2023 Secure Boot certificates (0x{code:08X})."),
                    "A firmware (BIOS) update from the maker usually fixes this",
                ),
                _ => {}
            }
        }
        if let Ok(a) = &self.activation
            && !a.activated()
        {
            add(
                Severity::Warning,
                "Activation",
                format!("Windows is not activated: {}.", a.status_label().to_lowercase()),
                "Settings, System, Activation",
            );
        }
        if let Ok(list) = &self.devices {
            let bad: Vec<_> = list.iter().filter(|d| devices::needs_attention(d.code)).collect();
            match bad.as_slice() {
                [] => {}
                [one] => add(
                    Severity::Warning,
                    "Devices",
                    format!("{} has a problem (code {}).", one.name, one.code),
                    "See what the code means",
                ),
                many => add(
                    Severity::Warning,
                    "Devices",
                    format!(
                        "{} have a problem in Device Manager.",
                        crate::format::count(many.len() as u64, "device")
                    ),
                    "See what each code means",
                ),
            }
        }
        if let Ok(m) = &self.memory {
            if m.last_test.as_ref().is_some_and(|t| t.errors) {
                add(
                    Severity::Critical,
                    "Memory",
                    "The Windows Memory Diagnostic found errors in this PC's RAM.".into(),
                    "Test each memory stick on its own",
                );
            } else if m.corrected > 0 {
                add(
                    Severity::Warning,
                    "Memory",
                    format!(
                        "The hardware corrected {} in the last 30 days.",
                        crate::format::count(m.corrected as u64, "memory error")
                    ),
                    "Run the Windows Memory Diagnostic",
                );
            }
            if m.commit_fraction().is_some_and(|f| f >= COMMIT_TIGHT) {
                add(
                    Severity::Warning,
                    "Memory",
                    format!(
                        "Memory is nearly used up: {} of {} promised to programs.",
                        format_bytes(m.commit_used),
                        format_bytes(m.commit_limit)
                    ),
                    "Close programs, or let Windows manage the page file size",
                );
            }
        }
        if let Ok(e) = &self.exclusions {
            let risky = defender::risky(e);
            if let Some(first) = risky.first() {
                add(
                    Severity::Warning,
                    "Security",
                    if risky.len() == 1 {
                        format!("Microsoft Defender doesn't scan {}: {}.", first.item, first.why)
                    } else {
                        format!(
                            "Microsoft Defender skips {} that let a lot through.",
                            crate::format::count(risky.len() as u64, "exclusion")
                        )
                    },
                    "Remove exclusions you didn't add in Windows Security",
                );
            }
        }
        if let Ok(b) = &self.backup {
            if b.system_restore == Some(false) {
                add(
                    Severity::Warning,
                    "Backup",
                    "System Restore is off, so there is nothing to go back to after a bad update or driver.".into(),
                    "Turn it on in System Protection",
                );
            }
            if b.recovery_keys.iter().any(|(_, k)| *k == Some(false)) {
                add(
                    Severity::Warning,
                    "Backup",
                    "A BitLocker drive has no recovery key; if Windows ever asks for one, its files are lost.".into(),
                    "Add a recovery key and save it",
                );
            }
            if b.files_unprotected() {
                add(
                    Severity::Info,
                    "Backup",
                    "Your files are only on this PC: no File History and no folder sync.".into(),
                    "Set up File History or OneDrive folder backup",
                );
            }
        }
        if let Some(Ok(w)) = &self.win11 {
            let b = w.blockers();
            if !b.is_empty() {
                add(
                    Severity::Info,
                    "Windows 11",
                    format!("This PC can't take Windows 11: {}.", b.join(", ")),
                    "See what that means for updates",
                );
            }
        }
        out.sort_by_key(|f| f.severity);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findings_from_each_part() {
        let mut c = PcChecks::unavailable("test");
        assert!(c.findings().is_empty(), "unreadable parts add nothing");
        c.activation = Ok(Activation {
            status: 5,
            ..Default::default()
        });
        c.memory = Ok(Memory {
            total: 16 << 30,
            available: 1 << 30,
            commit_used: 30 << 30,
            commit_limit: 32 << 30,
            last_test: Some(MemoryTest { when: None, errors: true }),
            corrected: 0,
            last_corrected: None,
        });
        c.devices = Ok(vec![devices::ProblemDevice {
            name: "Wi-Fi".into(),
            class: "Net".into(),
            code: 10,
            device_id: String::new(),
        }]);
        c.exclusions = Ok(defender::Exclusions {
            paths: vec!["C:\\".into()],
            ..Default::default()
        });
        let f = c.findings();
        let areas: Vec<_> = f.iter().map(|f| f.area.as_str()).collect();
        assert_eq!(areas, ["Memory", "Activation", "Devices", "Memory", "Security"]);
        assert!(f[2].message.contains("code 10"));
        assert!(f[4].message.contains("C:\\"));
        for finding in &f {
            assert!(crate::help::topic(finding.help()).is_some(), "{} has a help page", finding.message);
        }
    }

    #[test]
    fn activation_words() {
        let a = Activation {
            description: "Windows(R) Operating System, OEM_DM channel".into(),
            status: 1,
            ..Default::default()
        };
        assert!(a.activated());
        assert_eq!(a.channel(), "From the PC's maker, stored in the firmware");
    }
}
