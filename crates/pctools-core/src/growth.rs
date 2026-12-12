//! What grew since the last scan. Each complete scan of a folder keeps its
//! total and its largest folders in `scan-history.json`; the next scan of
//! the same folder is compared with it. Only folders in both lists are
//! compared, so a folder that was too small to list before isn't shown as
//! having grown from nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::usage::DiskUsage;

/// Changes smaller than this are noise: caches, logs, a browser session.
pub const NOTICEABLE: u64 = 100 * 1024 * 1024;
/// Folders shown in the comparison.
const SHOWN: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Snapshot {
    when: DateTime<Local>,
    total: u64,
    folders: Vec<(PathBuf, u64)>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ScanHistory(BTreeMap<String, Snapshot>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub path: PathBuf,
    /// Bytes, plus for growth and minus for shrinking.
    pub change: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Growth {
    /// When the scan compared with ran.
    pub since: DateTime<Local>,
    pub total_change: i64,
    /// Biggest changes first, each only when no folder inside it explains
    /// most of it.
    pub folders: Vec<Change>,
}

fn key(root: &Path) -> String {
    root.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase()
}

impl ScanHistory {
    pub fn default_path() -> PathBuf {
        crate::data_dir().join("scan-history.json")
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_vec(self).map_err(std::io::Error::other)?)
    }

    /// Compares a finished scan with the last one of the same folder, then
    /// keeps it for next time. A scan that was stopped early is neither.
    pub fn compare_and_record(&mut self, usage: &DiskUsage) -> Option<Growth> {
        if usage.cancelled {
            return None;
        }
        let k = key(&usage.root);
        let growth = self.0.get(&k).map(|before| compare(before, usage));
        self.0.insert(
            k,
            Snapshot {
                when: Local::now(),
                total: usage.total_bytes,
                folders: usage.largest_folders.iter().map(|e| (e.path.clone(), e.size)).collect(),
            },
        );
        growth
    }
}

/// Compares with the last scan kept on this PC and keeps this one, setting
/// `usage.growth`. A history that can't be saved only loses the next
/// comparison.
pub fn note(usage: &mut DiskUsage) {
    let path = ScanHistory::default_path();
    let mut history = ScanHistory::load(&path);
    usage.growth = history.compare_and_record(usage);
    let _ = history.save(&path);
}

/// "+6.0 GB" or "−1.2 GB".
pub fn signed(bytes: i64) -> String {
    let sign = if bytes < 0 { "\u{2212}" } else { "+" };
    format!("{sign}{}", crate::format::format_bytes(bytes.unsigned_abs()))
}

impl Growth {
    /// "+6.0 GB since the scan on 3 December at 14:02."
    pub fn headline(&self) -> String {
        let when = crate::format::date_time(&self.since);
        if self.total_change.unsigned_abs() < NOTICEABLE {
            format!("About the same as at the scan on {when}.")
        } else {
            format!("{} since the scan on {when}.", signed(self.total_change))
        }
    }
}

/// Is `child` a folder somewhere under `parent`? By text, so Windows paths
/// compare the same on every platform the tests run on.
fn inside(child: &Path, parent: &Path) -> bool {
    let (c, p) = (key(child), key(parent));
    c.len() > p.len() && c.starts_with(&p) && c[p.len()..].starts_with(['\\', '/'])
}

fn compare(before: &Snapshot, now: &DiskUsage) -> Growth {
    let mut changes: Vec<Change> = now
        .largest_folders
        .iter()
        .filter_map(|e| {
            let (_, old) = before.folders.iter().find(|(p, _)| p == &e.path)?;
            let change = e.size as i64 - *old as i64;
            (change.unsigned_abs() >= NOTICEABLE).then(|| Change {
                path: e.path.clone(),
                change,
            })
        })
        .collect();
    changes.sort_by_key(|c| std::cmp::Reverse(c.change.unsigned_abs()));
    // "Users" grew because "Users\krist\Downloads" did: name the folder
    // inside when it accounts for most of the change.
    let explained = |c: &Change| {
        changes
            .iter()
            .any(|d| inside(&d.path, &c.path) && d.change.signum() == c.change.signum() && d.change.abs() * 5 >= c.change.abs() * 4)
    };
    let mut folders: Vec<Change> = changes.iter().filter(|c| !explained(c)).cloned().collect();
    folders.truncate(SHOWN);
    Growth {
        since: before.when,
        total_change: now.total_bytes as i64 - before.total as i64,
        folders,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::{Source, UsageEntry};

    const GB: u64 = 1 << 30;

    fn usage(total: u64, folders: &[(&str, u64)]) -> DiskUsage {
        DiskUsage {
            root: PathBuf::from("C:\\Users\\krist\\"),
            total_bytes: total,
            total_files: 0,
            largest_folders: folders
                .iter()
                .map(|(p, s)| UsageEntry {
                    path: PathBuf::from(p),
                    size: *s,
                    file_count: Some(1),
                })
                .collect(),
            largest_files: vec![],
            skipped_folders: 0,
            cancelled: false,
            duration_ms: 0,
            source: Source::FolderWalk,
            growth: None,
        }
    }

    #[test]
    fn growth_names_the_folder_inside() {
        let mut h = ScanHistory::default();
        let first = usage(
            40 * GB,
            &[
                ("C:\\Users\\krist", 40 * GB),
                ("C:\\Users\\krist\\Downloads", 5 * GB),
                ("C:\\Users\\krist\\Videos", 9 * GB),
            ],
        );
        assert_eq!(h.compare_and_record(&first), None, "nothing to compare with yet");
        let second = usage(
            46 * GB,
            &[
                ("C:\\Users\\krist", 46 * GB),
                ("C:\\Users\\krist\\Downloads", 11 * GB),
                ("C:\\Users\\krist\\Videos", 9 * GB),
                ("C:\\Users\\krist\\New", 3 * GB),
            ],
        );
        let g = h.compare_and_record(&second).unwrap();
        assert_eq!(g.total_change, 6 * GB as i64);
        let paths: Vec<_> = g.folders.iter().map(|c| c.path.to_string_lossy().to_string()).collect();
        // Downloads explains all of the parent's growth; Videos didn't move;
        // New wasn't listed before.
        assert_eq!(paths, ["C:\\Users\\krist\\Downloads"]);
        assert!(g.headline().starts_with("+6.0 GB since the scan on"), "{}", g.headline());
        assert_eq!(signed(-(GB as i64)), "\u{2212}1.0 GB");
    }

    #[test]
    fn stopped_scans_are_ignored_and_roots_match_loosely() {
        let mut h = ScanHistory::default();
        let mut a = usage(GB, &[]);
        h.compare_and_record(&a);
        a.cancelled = true;
        assert_eq!(h.compare_and_record(&a), None);
        let mut b = usage(2 * GB, &[]);
        b.root = PathBuf::from("c:\\users\\KRIST");
        assert_eq!(h.compare_and_record(&b).map(|g| g.total_change), Some(GB as i64));
    }
}
