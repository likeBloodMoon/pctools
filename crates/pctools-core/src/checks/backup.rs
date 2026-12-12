//! Backup readiness: could this PC's files and Windows be got back? System
//! Restore, File History, folders synced to OneDrive, and a BitLocker
//! recovery key for each encrypted drive. It says what is set up and what
//! is missing; it sets nothing up.

use chrono::{DateTime, Local};
use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Backup {
    /// System Restore on the system drive; None when it can't be told.
    pub system_restore: Option<bool>,
    pub restore_points: Option<usize>,
    pub newest_point: Option<DateTime<Local>>,
    /// File History is set up for this account.
    pub file_history: bool,
    /// Desktop, Documents and Pictures, and whether each is inside OneDrive.
    pub synced: Vec<(String, bool)>,
    /// Each BitLocker-protected drive, and whether it has a recovery
    /// password protector; None when that couldn't be read (needs admin).
    pub recovery_keys: Vec<(String, Option<bool>)>,
}

/// Restore points older than this are little use after a bad driver.
pub const STALE_DAYS: i64 = 30;

/// How far a part of the backups is set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ready {
    Yes,
    /// Some of it: some folders sync and others don't.
    Partly,
    No,
}

impl From<bool> for Ready {
    fn from(good: bool) -> Self {
        if good { Ready::Yes } else { Ready::No }
    }
}

impl Backup {
    /// One line per part: (part, how ready, sentence).
    pub fn lines(&self) -> Vec<(&'static str, Ready, String)> {
        let mut out = Vec::new();
        let restore = match (self.system_restore, self.restore_points, self.newest_point) {
            (Some(false), ..) => (
                false,
                "Off on the system drive: nothing to go back to after a bad update or driver.".to_string(),
            ),
            (_, Some(0), _) => (false, "On, but there are no restore points yet.".to_string()),
            (_, Some(n), Some(t)) => {
                let days = (Local::now() - t).num_days();
                let fresh = days <= STALE_DAYS;
                (
                    fresh,
                    format!(
                        "{} {}, the newest from {}{}.",
                        n,
                        if n == 1 { "restore point" } else { "restore points" },
                        crate::format::date(&t),
                        if fresh { "" } else { ", which is old" }
                    ),
                )
            }
            (Some(true), ..) => (true, "On.".to_string()),
            (None, ..) => (
                false,
                "Couldn't tell; restore points are only readable as administrator.".to_string(),
            ),
        };
        out.push(("System Restore", restore.0.into(), restore.1));
        out.push((
            "File History",
            self.file_history.into(),
            if self.file_history {
                "Set up: copies of your files go to another drive.".to_string()
            } else {
                "Not set up.".to_string()
            },
        ));
        if !self.synced.is_empty() {
            let on: Vec<_> = self.synced.iter().filter(|(_, s)| *s).map(|(n, _)| n.as_str()).collect();
            let off: Vec<_> = self.synced.iter().filter(|(_, s)| !*s).map(|(n, _)| n.as_str()).collect();
            let (ready, text) = match (on.is_empty(), off.is_empty()) {
                (_, true) => (Ready::Yes, format!("{} sync to OneDrive.", on.join(", "))),
                (true, _) => (Ready::No, format!("{} are only on this PC.", off.join(", "))),
                _ => (
                    Ready::Partly,
                    format!("{} sync to OneDrive; {} only on this PC.", on.join(", "), off.join(", ")),
                ),
            };
            out.push(("Folder sync", ready, text));
        }
        for (drive, key) in &self.recovery_keys {
            let (good, text) = match key {
                Some(true) => (
                    true,
                    format!(
                        "{drive} has a recovery key. Check you can find it: aka.ms/myrecoverykey, or the printout or USB stick you saved."
                    ),
                ),
                Some(false) => (
                    false,
                    format!("{drive} is encrypted without a recovery key: if Windows ever asks for one, the files are gone."),
                ),
                None => (
                    false,
                    format!("{drive} is encrypted; whether it has a recovery key needs administrator rights to read."),
                ),
            };
            out.push(("BitLocker recovery key", good.into(), text));
        }
        out
    }

    /// Nothing at all would bring files back if the drive died.
    pub fn files_unprotected(&self) -> bool {
        !self.file_history && !self.synced.is_empty() && self.synced.iter().all(|(_, s)| !*s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_say_what_is_missing() {
        let b = Backup {
            system_restore: Some(true),
            restore_points: Some(2),
            newest_point: Some(Local::now() - chrono::Duration::days(3)),
            file_history: false,
            synced: vec![("Desktop".into(), true), ("Documents".into(), false)],
            recovery_keys: vec![("C:".into(), Some(false))],
        };
        let lines = b.lines();
        assert!(lines[0].1 == Ready::Yes && lines[0].2.starts_with("2 restore points"));
        assert_eq!(lines[1].1, Ready::No);
        // Some folders sync and some don't: partly, not missing.
        assert_eq!(lines[2].1, Ready::Partly);
        assert_eq!(lines[2].2, "Desktop sync to OneDrive; Documents only on this PC.");
        assert!(lines[3].1 == Ready::No && lines[3].2.contains("without a recovery key"));
        let all = Backup {
            synced: vec![("Desktop".into(), true), ("Documents".into(), true)],
            ..Default::default()
        };
        assert_eq!(all.lines()[2].1, Ready::Yes);
        assert!(!b.files_unprotected());
        let none = Backup {
            synced: vec![("Desktop".into(), false)],
            ..Default::default()
        };
        assert!(none.files_unprotected());
    }
}
