//! Windows Update, as the Windows Update Agent reports it. PC Tools lists
//! and installs updates; it never changes how Windows Update is set up.

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde::Serialize;

use crate::action::Status;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WinUpdate {
    /// Windows Update's own id, used to pick it again for installing.
    pub id: String,
    pub title: String,
    pub kb: Vec<String>,
    /// The most it downloads; often much less.
    pub size: u64,
    /// "Critical", "Important" and so on, for security updates.
    pub severity: String,
    pub driver: bool,
    /// Optional: Settings lists these under "Optional updates".
    pub optional: bool,
    pub may_restart: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UpdateStatus {
    pub pending: Vec<WinUpdate>,
    pub restart_pending: bool,
    pub last_installed: Option<DateTime<Local>>,
    /// When paused in Settings: until when. Reported, never changed.
    pub paused_until: Option<String>,
}

impl UpdateStatus {
    pub fn summary(&self) -> String {
        let needed = self.pending.iter().filter(|u| !u.optional).count();
        let optional = self.pending.len() - needed;
        let mut s = match needed {
            0 => "Windows is up to date.".to_string(),
            n => format!("{} waiting.", crate::format::count(n as u64, "update")),
        };
        if optional > 0 {
            s.push_str(&format!(" {} optional.", optional));
        }
        if self.restart_pending {
            s.push_str(" A restart is needed to finish earlier updates.");
        }
        s
    }
}

/// An OLE automation date (days since 30 December 1899) as local time.
pub fn from_ole_date(days: f64) -> Option<DateTime<Local>> {
    if !days.is_finite() || days < 1.0 {
        return None;
    }
    let epoch = NaiveDate::from_ymd_opt(1899, 12, 30)?.and_hms_opt(0, 0, 0)?;
    let t = epoch + chrono::Duration::milliseconds((days * 86_400_000.0).round() as i64);
    // Windows Update records UTC.
    Some(chrono::Utc.from_utc_datetime(&t).with_timezone(&Local))
}

/// The Windows Update Agent's OperationResultCode for a whole install.
pub fn install_outcome(code: i32, installed: usize, failed: &[String], restart: bool) -> (Status, String) {
    let done = crate::format::count(installed as u64, "update");
    let tail = if restart { " Restart Windows to finish." } else { "" };
    match code {
        2 => (Status::Success, format!("{done} installed.{tail}")),
        3 => (
            Status::Warning,
            format!("{done} installed; these failed: {}.{tail}", failed.join(", ")),
        ),
        5 => (Status::Warning, format!("Stopped. {done} installed.{tail}")),
        _ => (
            Status::Failed,
            format!(
                "The installation failed{}.",
                if failed.is_empty() {
                    String::new()
                } else {
                    format!(": {}", failed.join(", "))
                }
            ),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ole_dates() {
        let t = from_ole_date(46_000.5).unwrap().with_timezone(&chrono::Utc);
        assert_eq!(t.format("%Y-%m-%d %H:%M").to_string(), "2025-12-09 12:00");
        assert!(from_ole_date(0.0).is_none());
        assert!(from_ole_date(f64::NAN).is_none());
    }

    #[test]
    fn summaries() {
        let u = |optional| WinUpdate {
            id: "x".into(),
            title: "t".into(),
            kb: vec![],
            size: 0,
            severity: String::new(),
            driver: false,
            optional,
            may_restart: false,
        };
        let mut s = UpdateStatus::default();
        assert_eq!(s.summary(), "Windows is up to date.");
        s.pending = vec![u(false), u(false), u(true)];
        s.restart_pending = true;
        assert_eq!(
            s.summary(),
            "2 updates waiting. 1 optional. A restart is needed to finish earlier updates."
        );
    }

    #[test]
    fn install_outcomes() {
        assert_eq!(
            install_outcome(2, 3, &[], true).1,
            "3 updates installed. Restart Windows to finish."
        );
        assert_eq!(install_outcome(3, 1, &["KB1".into()], false).0, Status::Warning);
        assert_eq!(install_outcome(4, 0, &[], false).0, Status::Failed);
    }
}
