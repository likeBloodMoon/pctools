//! The change journal: one line per change PC Tools made, with how to undo
//! it. Lines are only ever added; an undo is a new line that points back at
//! the change it undid. Kept in `%LOCALAPPDATA%\PCTools\journal.jsonl`.

use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::action::{ActionResult, Change, Mode, Status};
use crate::services::StartType;
use crate::tweaks::Hive;

/// How a change is put back. A change without one is permanent (a cleanup,
/// a repair, an installed update).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Undo {
    /// Set the tweak back to `on`. It was switched the other way.
    Tweak { id: String, on: bool },
    /// Put the service back to how it was before PC Tools first changed it.
    /// `now` is what PC Tools set, to notice a later change by someone else.
    Service { id: String, now: StartType },
    /// Switch the startup entry back to `enabled`.
    Startup {
        hive: Hive,
        key: String,
        name: String,
        enabled: bool,
    },
    /// Restore the DNS servers saved before the change.
    Dns,
    /// Open the app's Microsoft Store page to install it again.
    App { family: String },
    /// Remove the scheduled task that was added.
    Schedule { profile: String },
    /// Put back what the uninstaller moved into this quarantine session.
    Quarantine { session: String },
    /// Take away an old part of Windows that PC Tools brought back.
    Classic { id: String },
}

impl Undo {
    pub fn describe(&self) -> String {
        match self {
            // A tweak's title is the change, so its undo is said as one.
            Undo::Tweak { on, .. } => if *on { "Apply it again" } else { "Undo the change" }.into(),
            Undo::Service { .. } => "Put the service back as it was".into(),
            Undo::Startup { enabled, .. } => format!("Switch it back {}", if *enabled { "on" } else { "off" }),
            Undo::Dns => "Restore the DNS servers from before".into(),
            Undo::App { .. } => "Open its Microsoft Store page to install it again".into(),
            Undo::Schedule { .. } => "Remove the schedule".into(),
            Undo::Quarantine { .. } => "Put it back from quarantine".into(),
            Undo::Classic { .. } => "Take it away again".into(),
        }
    }
}

// How each kind of change is named and undone, for every place that makes one.

pub fn tweak(t: &crate::tweaks::Tweak, on: bool) -> (String, Option<Undo>) {
    // A tweak's title names the change, so its state is whether that
    // change is applied: "Turned off: Turn off the advertising ID" read as
    // a double negative.
    (
        format!("{}: {}", if on { "Applied" } else { "Reverted" }, t.title),
        Some(Undo::Tweak { id: t.id.into(), on: !on }),
    )
}

/// An entry's title as it is shown. Earlier versions wrote "Turned on:"
/// and "Turned off:" before a tweak and "Undid:" before what was undone;
/// those read the same as the titles written now.
pub fn shown_title(title: &str) -> String {
    if let Some(inner) = title.strip_prefix("Undid: ").or_else(|| title.strip_prefix("Undone: ")) {
        let inner = shown_title(inner);
        return if let Some(t) = inner.strip_prefix("Applied: ") {
            format!("Undone: {t}")
        } else if let Some(t) = inner.strip_prefix("Reverted: ") {
            format!("Applied again: {t}")
        } else {
            format!("Undone: {inner}")
        };
    }
    if let Some(t) = title.strip_prefix("Turned on: ") {
        format!("Applied: {t}")
    } else if let Some(t) = title.strip_prefix("Turned off: ") {
        format!("Reverted: {t}")
    } else {
        title.to_string()
    }
}

/// `set` is the start type chosen, or None for putting it back.
pub fn service(svc: &crate::services::OptionalService, set: Option<StartType>) -> (String, Option<Undo>) {
    match set {
        Some(now) => (
            format!("{}: {}", svc.title, now.label()),
            Some(Undo::Service { id: svc.id.into(), now }),
        ),
        None => (format!("{}: put back as it was", svc.title), None),
    }
}

pub fn app_removed(app: &crate::software::apps::InstalledApp) -> (String, Option<Undo>) {
    (
        format!("Removed app: {}", app.title),
        Some(Undo::App {
            family: app.family.clone(),
        }),
    )
}

/// Bringing back an old part of Windows, or taking it away again.
pub fn classic(item: &crate::classic::Item, back: bool) -> (String, Option<Undo>) {
    match back {
        true => (
            format!(
                "{}: {}",
                if item.verb() == "Install" { "Installed" } else { "Brought back" },
                item.title
            ),
            Some(Undo::Classic { id: item.id.into() }),
        ),
        false => (format!("Took away: {}", item.title), None),
    }
}

pub fn startup(toggle: &crate::model::StartupToggle, app: &str, on: bool) -> (String, Option<Undo>) {
    (
        format!("Startup app {}: {app}", if on { "on" } else { "off" }),
        Some(Undo::Startup {
            hive: toggle.hive,
            key: toggle.key.clone(),
            name: toggle.name.clone(),
            enabled: !on,
        }),
    )
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub seq: u64,
    pub time: DateTime<Local>,
    pub version: String,
    /// The action or setting id.
    pub action: String,
    /// What happened, in words.
    pub title: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Change>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<Undo>,
    /// Set on the line written by an undo: the change it undid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undoes: Option<u64>,
}

pub struct Journal {
    path: PathBuf,
}

/// What reading the journal found.
#[derive(Debug, Default)]
pub struct Read {
    pub entries: Vec<Entry>,
    /// Lines that could not be read, kept as they are and skipped.
    pub damaged: usize,
}

impl Read {
    /// Whether a later line undid `seq`.
    pub fn is_undone(&self, seq: u64) -> bool {
        self.entries.iter().any(|e| e.undoes == Some(seq))
    }

    /// Changes that can still be undone, newest first.
    pub fn undoable(&self) -> Vec<&Entry> {
        self.entries
            .iter()
            .rev()
            .filter(|e| e.undo.is_some() && e.undoes.is_none() && !self.is_undone(e.seq))
            .collect()
    }
}

impl Journal {
    pub fn default_path() -> PathBuf {
        crate::data_dir().join("journal.jsonl")
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read(&self) -> Read {
        let mut r = Read::default();
        let Ok(text) = std::fs::read_to_string(&self.path) else { return r };
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            match serde_json::from_str(line) {
                Ok(e) => r.entries.push(e),
                Err(_) => r.damaged += 1,
            }
        }
        r
    }

    /// Writes a result down if it changed something. Previews, skips and
    /// failures change nothing and are left out, and so is an action that
    /// refused to start without admin rights: it says so as a warning, so
    /// the run reads as not done, but nothing was touched. Returns the entry
    /// written.
    pub fn record(&self, result: &ActionResult, title: &str, undo: Option<Undo>) -> Option<Entry> {
        if result.mode != Mode::Apply
            || !matches!(result.status, Status::Success | Status::Warning)
            || result.detail == crate::cleanup::NEEDS_ADMIN
        {
            return None;
        }
        self.append(Entry {
            seq: 0,
            time: Local::now(),
            version: crate::VERSION.to_string(),
            action: result.action.clone(),
            title: title.to_string(),
            detail: result.detail.clone(),
            changes: result.changes.clone(),
            undo,
            undoes: None,
        })
    }

    /// Writes that `of` was undone.
    pub fn record_undo(&self, of: &Entry, result: &ActionResult) -> Option<Entry> {
        if result.status != Status::Success {
            return None;
        }
        self.append(Entry {
            seq: 0,
            time: Local::now(),
            version: crate::VERSION.to_string(),
            action: of.action.clone(),
            title: shown_title(&format!("Undid: {}", of.title)),
            detail: result.detail.clone(),
            changes: Vec::new(),
            undo: None,
            undoes: Some(of.seq),
        })
    }

    fn append(&self, mut e: Entry) -> Option<Entry> {
        e.seq = self.read().entries.iter().map(|x| x.seq).max().unwrap_or(0) + 1;
        let line = serde_json::to_string(&e).ok()?;
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).ok()?;
        }
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path).ok()?;
        // One write per line, so a crash can't leave half an entry mid-file.
        f.write_all(format!("{line}\n").as_bytes()).ok()?;
        Some(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> Journal {
        let dir = std::env::temp_dir().join(format!("pctools-journal-{}-{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        Journal::at(dir.join("journal.jsonl"))
    }

    fn result(mode: Mode, status: Status) -> ActionResult {
        ActionResult::simple("web-search", mode, status, "Changed 2 values.")
    }

    #[test]
    fn only_real_changes_are_written() {
        let j = temp();
        assert!(j.record(&result(Mode::Preview, Status::Success), "x", None).is_none());
        assert!(j.record(&result(Mode::Apply, Status::Skipped), "x", None).is_none());
        assert!(j.record(&result(Mode::Apply, Status::Failed), "x", None).is_none());
        let a = j
            .record(
                &result(Mode::Apply, Status::Success),
                "Turned on: web search",
                Some(Undo::Tweak {
                    id: "web-search".into(),
                    on: false,
                }),
            )
            .unwrap();
        let refused = ActionResult::simple("old", Mode::Apply, Status::Warning, crate::cleanup::NEEDS_ADMIN);
        assert!(j.record(&refused, "Previous Windows installation", None).is_none());
        let b = j.record(&result(Mode::Apply, Status::Warning), "Cleaned temp files", None).unwrap();
        assert_eq!((a.seq, b.seq), (1, 2));
        let r = j.read();
        assert_eq!(r.entries.len(), 2);
        assert_eq!(r.undoable().len(), 1, "a cleanup can't be undone");
        let _ = std::fs::remove_dir_all(j.path().parent().unwrap());
    }

    #[test]
    fn undo_is_a_new_line_and_happens_once() {
        let j = temp();
        let a = j.record(&result(Mode::Apply, Status::Success), "t", Some(Undo::Dns)).unwrap();
        assert!(
            j.record_undo(&a, &ActionResult::simple("x", Mode::Apply, Status::Failed, ""))
                .is_none()
        );
        let u = j
            .record_undo(&a, &ActionResult::simple("x", Mode::Apply, Status::Success, "Restored."))
            .unwrap();
        assert_eq!(u.undoes, Some(a.seq));
        assert_eq!(u.title, "Undone: t");
        let r = j.read();
        assert!(r.is_undone(a.seq));
        assert!(r.undoable().is_empty());
        let _ = std::fs::remove_dir_all(j.path().parent().unwrap());
    }

    #[test]
    fn tweaks_read_as_applied_or_not_in_old_and_new_journals() {
        // Lines as versions before 0.10 wrote them: a tweak turned on, the
        // same one undone, and one turned off.
        let j = temp();
        let line = |seq: u64, title: &str, undoes: Option<u64>| {
            serde_json::to_string(&Entry {
                seq,
                time: Local::now(),
                version: "0.9.0".into(),
                action: "advertising-id".into(),
                title: title.into(),
                detail: "Changed 1 value.".into(),
                changes: Vec::new(),
                undo: undoes.is_none().then(|| Undo::Tweak {
                    id: "advertising-id".into(),
                    on: false,
                }),
                undoes,
            })
            .unwrap()
        };
        let old = [
            line(1, "Turned on: Turn off the advertising ID", None),
            line(2, "Undid: Turned on: Turn off the advertising ID", Some(1)),
            line(3, "Turned off: No web results in Windows search", None),
            line(4, "Undid: Cleaned up: Temporary files", Some(9)),
        ];
        std::fs::create_dir_all(j.path().parent().unwrap()).unwrap();
        std::fs::write(j.path(), old.join("\n") + "\n").unwrap();
        let shown: Vec<String> = j.read().entries.iter().map(|e| shown_title(&e.title)).collect();
        assert_eq!(
            shown,
            [
                "Applied: Turn off the advertising ID",
                "Undone: Turn off the advertising ID",
                "Reverted: No web results in Windows search",
                "Undone: Cleaned up: Temporary files",
            ]
        );
        assert!(j.read().is_undone(1), "the old undo line still undoes its change");

        // What is written now reads the same, and is left as it is.
        let t = crate::tweaks::catalogue::find("advertising-id").unwrap();
        let (title, undo) = tweak(t, true);
        assert_eq!(title, "Applied: Turn off the advertising ID");
        let a = j.record(&result(Mode::Apply, Status::Success), &title, undo).unwrap();
        let u = j
            .record_undo(&a, &ActionResult::simple("x", Mode::Apply, Status::Success, "Put back."))
            .unwrap();
        assert_eq!(u.title, "Undone: Turn off the advertising ID");
        assert_eq!(shown_title(&u.title), u.title);
        assert_eq!(tweak(t, false).0, "Reverted: Turn off the advertising ID");
        assert_eq!(
            shown_title(&format!("Undid: {}", tweak(t, false).0)),
            "Applied again: Turn off the advertising ID"
        );
        let _ = std::fs::remove_dir_all(j.path().parent().unwrap());
    }

    #[test]
    fn damaged_lines_are_skipped_not_fatal() {
        let j = temp();
        j.record(
            &result(Mode::Apply, Status::Success),
            "t",
            Some(Undo::Schedule { profile: "Quick".into() }),
        )
        .unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(j.path()).unwrap();
        f.write_all(b"{ half a line\n").unwrap();
        j.record(&result(Mode::Apply, Status::Success), "u", None).unwrap();
        let r = j.read();
        assert_eq!((r.entries.len(), r.damaged), (2, 1));
        assert_eq!(r.entries[1].seq, 2);
        let _ = std::fs::remove_dir_all(j.path().parent().unwrap());
    }

    #[test]
    fn undo_round_trips_as_json() {
        for u in [
            Undo::Tweak { id: "a".into(), on: true },
            Undo::Service {
                id: "telemetry".into(),
                now: StartType::Disabled,
            },
            Undo::Startup {
                hive: Hive::User,
                key: "Run".into(),
                name: "Spotify".into(),
                enabled: true,
            },
            Undo::Dns,
            Undo::App {
                family: "Microsoft.Copilot_8wekyb3d8bbwe".into(),
            },
            Undo::Schedule { profile: "Quick".into() },
        ] {
            let s = serde_json::to_string(&u).unwrap();
            assert_eq!(serde_json::from_str::<Undo>(&s).unwrap(), u, "{s}");
            assert!(!u.describe().is_empty());
        }
    }
}
