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
    /// What it is for, in Microsoft's words.
    pub description: String,
    /// Microsoft's page about it, when there is one and it is https.
    pub support_url: Option<String>,
    /// When Microsoft last published it.
    pub released: Option<NaiveDate>,
    /// "Security Updates", "Windows 11", "Drivers"…
    pub categories: Vec<String>,
    /// Already downloaded, so an install starts with the install.
    pub downloaded: bool,
}

impl WinUpdate {
    /// Microsoft's description, unless it is the stock text every monthly
    /// Windows update carries, which says nothing about this one.
    pub fn useful_description(&self) -> Option<&str> {
        let d = self.description.trim();
        let stock = d.is_empty()
            || d.starts_with("Install this update to resolve issues in Windows.")
            || d.contains("see the associated Microsoft Knowledge Base article");
        (!stock).then_some(d)
    }

    /// Each KB article with its page on Microsoft's support site.
    pub fn articles(&self) -> Vec<(String, String)> {
        self.kb.iter().filter_map(|kb| Some((kb.clone(), kb_url(kb)?))).collect()
    }
}

/// "KB5071234" -> Microsoft's support page for it.
pub fn kb_url(kb: &str) -> Option<String> {
    let digits = kb.trim().trim_start_matches(['K', 'k']).trim_start_matches(['B', 'b']);
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| format!("https://support.microsoft.com/help/{digits}"))
}

/// A link PC Tools may hand to the browser: https, and nothing that could
/// be read as a second argument or a command.
pub fn safe_link(url: &str) -> bool {
    url.starts_with("https://")
        && url.len() < 512
        && url
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&()*+,;=%".contains(&b))
}

/// One line of Windows Update's own history on this PC, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryEntry {
    pub date: Option<DateTime<Local>>,
    pub update_id: String,
    pub title: String,
    pub uninstall: bool,
    /// Windows Update's OperationResultCode: 1 running, 2 succeeded, 3 with
    /// errors, 4 failed, 5 stopped.
    pub result: i32,
    pub hresult: i32,
    /// The program that asked for it, as Windows Update recorded it.
    pub by: String,
}

impl HistoryEntry {
    pub fn succeeded(&self) -> bool {
        matches!(self.result, 2 | 3)
    }

    pub fn failed(&self) -> bool {
        self.result == 4
    }

    pub fn outcome(&self) -> &'static str {
        match (self.uninstall, self.result) {
            (false, 2) => "Installed",
            (false, 3) => "Installed with errors",
            (true, 2 | 3) => "Removed",
            (_, 1) => "Still running",
            (_, 5) => "Stopped",
            (false, _) => "Failed",
            (true, _) => "Removal failed",
        }
    }

    /// The error code, for an attempt that didn't succeed.
    pub fn code(&self) -> Option<String> {
        (!self.succeeded() && self.hresult != 0).then(|| format!("0x{:08X}", self.hresult as u32))
    }

    /// The error code and what it means.
    pub fn error(&self) -> Option<String> {
        let code = self.code()?;
        Some(format!("{code}: {}", crate::guide::update_error(self.hresult as u32).0))
    }

    /// Who started it, in a word or two.
    pub fn by_label(&self) -> String {
        let id = self.by.trim();
        match id {
            "PC Tools" => id.into(),
            ""
            | "UpdateOrchestrator"
            | "MoUpdateOrchestrator"
            | "Windows Update"
            | "AutomaticUpdates"
            | "AutomaticUpdatesWuApp"
            | "wuauclt"
            | "UpdateAgentLCU" => "Windows Update".into(),
            id if id.contains("Defender") || id.contains("MpSigStub") || id.contains("MpCmdRun") => "Defender".into(),
            id => id.into(),
        }
    }
}

/// Does `title` name this KB, as a whole number and not the start of a longer one?
fn names_kb(title: &str, kb: &str) -> bool {
    let (title, kb) = (title.to_ascii_uppercase(), kb.to_ascii_uppercase());
    title
        .match_indices(&kb)
        .any(|(i, m)| !title[i + m.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

/// What Windows Update's history says about earlier tries of an update,
/// in a sentence or two; None when it has never been tried on this PC.
pub fn history_summary(entries: &[&HistoryEntry]) -> Option<String> {
    let installs: Vec<_> = entries.iter().filter(|e| !e.uninstall).collect();
    let day = |e: &HistoryEntry| e.date.map(|d| format!(", last on {}", d.format("%-d %B %Y"))).unwrap_or_default();
    let mut out = Vec::new();
    let ok: Vec<_> = installs.iter().filter(|e| e.succeeded()).collect();
    if let Some(last) = ok.first() {
        out.push(format!(
            "An earlier version installed {} on this PC{}.",
            crate::format::times(ok.len() as u64),
            day(last)
        ));
    }
    let failed: Vec<_> = installs.iter().filter(|e| e.failed()).collect();
    if let Some(last) = failed.first() {
        let why = last.error().map(|e| format!(" {e}")).unwrap_or_default();
        out.push(format!(
            "Failed {} on this PC{}.{why}",
            crate::format::times(failed.len() as u64),
            day(last)
        ));
    }
    if out.is_empty() && !entries.is_empty() {
        out.push(format!(
            "Windows Update's history mentions it {}.",
            crate::format::times(entries.len() as u64)
        ));
    }
    (!out.is_empty()).then(|| out.join(" "))
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UpdateStatus {
    pub pending: Vec<WinUpdate>,
    pub restart_pending: bool,
    pub last_installed: Option<DateTime<Local>>,
    /// When paused in Settings: until when. Reported, never changed.
    pub paused_until: Option<String>,
    /// Windows Update's history on this PC, newest first.
    pub history: Vec<HistoryEntry>,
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

    /// History lines for this update: the same update, or one naming any of
    /// its KB numbers (a monthly update keeps its KB through re-releases).
    pub fn history_of(&self, u: &WinUpdate) -> Vec<&HistoryEntry> {
        self.history
            .iter()
            .filter(|e| e.update_id == u.id || u.kb.iter().any(|kb| names_kb(&e.title, kb)))
            .collect()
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
            description: String::new(),
            support_url: None,
            released: None,
            categories: vec![],
            downloaded: false,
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

    fn entry(title: &str, result: i32, hresult: i32, day: u32) -> HistoryEntry {
        HistoryEntry {
            date: Local.with_ymd_and_hms(2026, 11, day, 10, 0, 0).single(),
            update_id: "other".into(),
            title: title.into(),
            uninstall: false,
            result,
            hresult,
            by: "UpdateOrchestrator".into(),
        }
    }

    #[test]
    fn history_matches_by_id_or_whole_kb() {
        let mut u = WinUpdate {
            id: "abc".into(),
            title: "Cumulative Update (KB50712)".into(),
            kb: vec!["KB50712".into()],
            size: 0,
            severity: String::new(),
            driver: false,
            optional: false,
            may_restart: true,
            description: String::new(),
            support_url: None,
            released: None,
            categories: vec![],
            downloaded: false,
        };
        let mut same = entry("Something else", 2, 0, 3);
        same.update_id = "abc".into();
        let status = UpdateStatus {
            history: vec![
                entry("2026-11 Cumulative Update (KB50712)", 4, 0x800F_0922u32 as i32, 20),
                entry("2026-10 Cumulative Update (KB507123)", 2, 0, 10),
                same,
            ],
            ..Default::default()
        };
        assert_eq!(status.history_of(&u).len(), 2);
        u.kb.clear();
        u.id = "none".into();
        assert!(status.history_of(&u).is_empty());
    }

    #[test]
    fn history_summaries() {
        assert_eq!(history_summary(&[]), None);
        let failed = entry("x", 4, 0x800F_0922u32 as i32, 20);
        let older = entry("x", 4, 0x8007_0002u32 as i32, 12);
        let ok = entry("x", 2, 0, 3);
        let s = history_summary(&[&failed, &older, &ok]).unwrap();
        assert!(
            s.starts_with("An earlier version installed once on this PC, last on 3 November 2026."),
            "{s}"
        );
        assert!(s.contains("Failed twice on this PC, last on 20 November 2026. 0x800F0922: "), "{s}");
        assert_eq!(failed.outcome(), "Failed");
        let mut u = WinUpdate {
            id: String::new(),
            title: String::new(),
            kb: vec![],
            size: 0,
            severity: String::new(),
            driver: false,
            optional: false,
            may_restart: false,
            description: "Install this update to resolve issues in Windows. For a complete listing, see the associated Microsoft Knowledge Base article.".into(),
            support_url: None,
            released: None,
            categories: vec![],
            downloaded: false,
        };
        assert_eq!(u.useful_description(), None);
        u.description = "Revises the files used to detect viruses.".into();
        assert_eq!(u.useful_description(), Some("Revises the files used to detect viruses."));
        assert_eq!(ok.error(), None);
    }

    #[test]
    fn links() {
        assert_eq!(kb_url("KB5071234").as_deref(), Some("https://support.microsoft.com/help/5071234"));
        assert_eq!(kb_url("KB"), None);
        assert_eq!(kb_url("KB12a"), None);
        assert!(safe_link("https://support.microsoft.com/help/5071234"));
        assert!(!safe_link("http://example.com"));
        assert!(!safe_link("https://x.com/\" & calc"));
        assert!(!safe_link("https://x.com/ a"));
    }

    #[test]
    fn who_started_it() {
        let mut e = entry("x", 2, 0, 1);
        assert_eq!(e.by_label(), "Windows Update");
        e.by = "PC Tools".into();
        assert_eq!(e.by_label(), "PC Tools");
        e.by = "Windows Defender (77BDAF73-B396-481F-9042-AD358843EC24)".into();
        assert_eq!(e.by_label(), "Defender");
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
