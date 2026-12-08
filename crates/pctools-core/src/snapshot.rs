//! Snapshots of how the PC is set up, and what changed between two of them.
//!
//! A snapshot is a flat list of items (a service, a driver, a scheduled
//! task, an autostart, a program...), each with a key that names it and a
//! value that says how it is set up. Two snapshots differ where a key
//! appears, disappears or its value changes. Kept in
//! `%LOCALAPPDATA%\PCTools\snapshots`, the newest few only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Kind {
    Autostart,
    Service,
    Driver,
    Task,
    Program,
    App,
    Network,
    /// Places programs hook into Windows: debugger redirections, the logon
    /// shell, DLLs loaded into every app, WMI event consumers.
    Hook,
    Certificate,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Autostart => "Starts with Windows",
            Kind::Service => "Services",
            Kind::Driver => "Drivers",
            Kind::Task => "Scheduled tasks",
            Kind::Program => "Programs",
            Kind::App => "Store apps",
            Kind::Network => "Network settings",
            Kind::Hook => "Hooks into Windows",
            Kind::Certificate => "Trusted root certificates",
        }
    }

    /// Whether a change here deserves a closer look: these are where
    /// unwanted software makes itself at home.
    pub fn sensitive(self) -> bool {
        matches!(
            self,
            Kind::Autostart | Kind::Hook | Kind::Certificate | Kind::Network | Kind::Task | Kind::Service
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub taken: DateTime<Local>,
    pub computer: String,
    pub version: String,
    pub items: Vec<Item>,
    /// Parts that could not be read this time (often for lack of admin
    /// rights). Their items are missing, so they are left out of a diff.
    #[serde(default)]
    pub unread: Vec<Kind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Change {
    Added { value: String },
    Removed { value: String },
    Changed { from: String, to: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diff {
    pub kind: Kind,
    pub key: String,
    pub change: Change,
}

/// What changed from `old` to `new`, grouped by kind. A kind either side
/// couldn't read is skipped, so missing rights never look like removals.
pub fn diff(old: &Snapshot, new: &Snapshot) -> Vec<Diff> {
    let index = |s: &Snapshot| -> BTreeMap<(Kind, String), String> {
        s.items
            .iter()
            .filter(|i| !old.unread.contains(&i.kind) && !new.unread.contains(&i.kind))
            .map(|i| ((i.kind, i.key.to_lowercase()), i.value.clone()))
            .collect()
    };
    let (a, b) = (index(old), index(new));
    let name = |s: &Snapshot, kind: Kind, low: &str| {
        s.items
            .iter()
            .find(|i| i.kind == kind && i.key.to_lowercase() == low)
            .map(|i| i.key.clone())
            .unwrap_or_else(|| low.to_string())
    };
    let mut out = Vec::new();
    for ((kind, key), to) in &b {
        match a.get(&(*kind, key.clone())) {
            None => out.push(Diff {
                kind: *kind,
                key: name(new, *kind, key),
                change: Change::Added { value: to.clone() },
            }),
            Some(from) if from != to => out.push(Diff {
                kind: *kind,
                key: name(new, *kind, key),
                change: Change::Changed {
                    from: from.clone(),
                    to: to.clone(),
                },
            }),
            _ => {}
        }
    }
    for ((kind, key), from) in &a {
        if !b.contains_key(&(*kind, key.clone())) {
            out.push(Diff {
                kind: *kind,
                key: name(old, *kind, key),
                change: Change::Removed { value: from.clone() },
            });
        }
    }
    out.sort_by(|x, y| (x.kind, &x.key).cmp(&(y.kind, &y.key)));
    out
}

/// The part of two "state: detail" values that differs, so "automatic:
/// C:\x.exe" to "disabled: C:\x.exe" reads as "automatic" to "disabled".
pub fn differing<'a>(from: &'a str, to: &'a str) -> (&'a str, &'a str) {
    match (from.split_once(": "), to.split_once(": ")) {
        (Some((a, x)), Some((b, y))) if x == y => (a, b),
        (Some((a, x)), Some((b, y))) if a == b => (x, y),
        _ => (from, to),
    }
}

pub const KEEP: usize = 12;

pub fn default_dir() -> PathBuf {
    crate::data_dir().join("snapshots")
}

/// Saved snapshots, oldest first, by file name (which sorts by date).
pub fn list(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

pub fn load(path: &Path) -> anyhow::Result<Snapshot> {
    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
}

/// Saves `s` and drops all but the newest [`KEEP`].
pub fn save(dir: &Path, s: &Snapshot) -> anyhow::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{}.json", s.taken.format("%Y-%m-%d %H%M%S")));
    std::fs::write(&path, serde_json::to_vec(s)?)?;
    let all = list(dir);
    for old in all.iter().take(all.len().saturating_sub(KEEP)) {
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(items: &[(Kind, &str, &str)], unread: Vec<Kind>) -> Snapshot {
        Snapshot {
            taken: Local::now(),
            computer: "PC".into(),
            version: "0.7.0".into(),
            items: items
                .iter()
                .map(|(k, key, v)| Item {
                    kind: *k,
                    key: key.to_string(),
                    value: v.to_string(),
                })
                .collect(),
            unread,
        }
    }

    #[test]
    fn added_removed_changed_and_case() {
        let a = snap(
            &[
                (Kind::Service, "Spooler", "Automatic"),
                (Kind::Program, "7-Zip", "24.08"),
                (Kind::Autostart, "OneDrive", "on"),
            ],
            vec![],
        );
        let b = snap(
            &[
                (Kind::Service, "spooler", "Automatic"),
                (Kind::Program, "7-Zip", "24.09"),
                (Kind::Hook, "IFEO sethc.exe", "cmd.exe"),
            ],
            vec![],
        );
        let d = diff(&a, &b);
        assert_eq!(d.len(), 3, "{d:?}");
        assert_eq!(d[0].kind, Kind::Autostart);
        assert!(matches!(d[0].change, Change::Removed { .. }));
        assert_eq!(
            d[1],
            Diff {
                kind: Kind::Program,
                key: "7-Zip".into(),
                change: Change::Changed {
                    from: "24.08".into(),
                    to: "24.09".into()
                }
            }
        );
        assert!(matches!(d[2].change, Change::Added { .. }) && d[2].kind == Kind::Hook);
    }

    #[test]
    fn only_the_differing_part() {
        assert_eq!(differing(r"automatic: C:\a.exe", r"disabled: C:\a.exe"), ("automatic", "disabled"));
        assert_eq!(differing(r"manual: C:\a.sys", r"manual: D:\b.sys"), (r"C:\a.sys", r"D:\b.sys"));
        assert_eq!(differing("24.08", "24.09"), ("24.08", "24.09"));
    }

    #[test]
    fn unread_parts_never_look_removed() {
        let a = snap(&[(Kind::Task, r"\Updater", "x.exe"), (Kind::Program, "Git", "2.47")], vec![]);
        let b = snap(&[(Kind::Program, "Git", "2.47")], vec![Kind::Task]);
        assert!(diff(&a, &b).is_empty());
    }

    #[test]
    fn save_keeps_the_newest() {
        let dir = std::env::temp_dir().join(format!("pctools-snap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for i in 0..KEEP + 3 {
            let mut s = snap(&[(Kind::Program, "Git", "2.47")], vec![]);
            s.taken = Local::now() + chrono::Duration::seconds(i as i64);
            save(&dir, &s).unwrap();
        }
        let files = list(&dir);
        assert_eq!(files.len(), KEEP);
        assert_eq!(load(files.last().unwrap()).unwrap().items.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
