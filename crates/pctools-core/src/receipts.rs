//! Before and after: a fix is measured before it runs and again once its
//! effect can show, and the receipt says whether it helped. A cleanup is
//! measured in free space straight after; switching off startup apps or
//! services in how long Windows takes to start, at the first start after
//! the change. Kept in `receipts.json`, newest last.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::boot::Boot;
use crate::format::format_bytes;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Measure {
    /// Bytes free on a drive.
    FreeSpace { drive: String },
    /// Milliseconds from power on to a usable desktop, as Windows measures it.
    StartTime,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    pub when: DateTime<Local>,
    /// What was done: "Cleaned 4 items", "Turned off Spotify at startup".
    pub what: String,
    pub measure: Measure,
    pub before: f64,
    pub after: Option<f64>,
    pub measured: Option<DateTime<Local>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Verdict {
    Helped(String),
    NoChange(String),
    Worse(String),
    Waiting(String),
}

/// Start-ups vary by a few seconds on their own; less than this is noise.
const START_NOISE: f64 = 0.10;
/// Free space moves by itself too: caches, updates, the page file.
const SPACE_NOISE: f64 = 50.0 * 1024.0 * 1024.0;
/// Receipts kept.
const KEEP: usize = 60;
/// Starts averaged for the "before" of a start-time receipt.
pub const STARTS_AVERAGED: usize = 3;

fn secs(ms: f64) -> String {
    format!("{:.1} s", ms / 1000.0)
}

impl Receipt {
    pub fn verdict(&self) -> Verdict {
        match (&self.measure, self.after) {
            (Measure::StartTime, None) => Verdict::Waiting("Measured at the next start of Windows.".into()),
            (Measure::FreeSpace { .. }, None) => Verdict::Waiting("Not measured after.".into()),
            (Measure::FreeSpace { drive }, Some(after)) => {
                let gained = after - self.before;
                let range = format!(
                    "{} free on {drive} before, {} after",
                    format_bytes(self.before as u64),
                    format_bytes(after as u64)
                );
                if gained >= SPACE_NOISE {
                    Verdict::Helped(format!("{} more free space ({range}).", format_bytes(gained as u64)))
                } else if gained <= -SPACE_NOISE {
                    Verdict::Worse(format!(
                        "{} less free space ({range}); something else wrote to the drive meanwhile.",
                        format_bytes((-gained) as u64)
                    ))
                } else {
                    Verdict::NoChange(format!("Free space about the same ({range})."))
                }
            }
            (Measure::StartTime, Some(after)) => {
                let range = format!("{} before, {} after", secs(self.before), secs(after));
                let change = (after - self.before) / self.before.max(1.0);
                if change <= -START_NOISE {
                    Verdict::Helped(format!("Windows starts {} faster ({range}).", secs(self.before - after)))
                } else if change >= START_NOISE {
                    Verdict::Worse(format!(
                        "Windows starts {} slower ({range}); a start after updates is often slower once.",
                        secs(after - self.before)
                    ))
                } else {
                    Verdict::NoChange(format!("Start time about the same ({range})."))
                }
            }
        }
    }
}

/// The average start time of the newest few starts, in milliseconds.
pub fn usual_start(boots: &[Boot]) -> Option<f64> {
    let recent: Vec<_> = boots.iter().filter(|b| b.total_ms > 0).take(STARTS_AVERAGED).collect();
    (!recent.is_empty()).then(|| recent.iter().map(|b| b.total_ms as f64).sum::<f64>() / recent.len() as f64)
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Receipts(pub Vec<Receipt>);

impl Receipts {
    pub fn default_path() -> PathBuf {
        crate::data_dir().join("receipts.json")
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
        std::fs::write(path, serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?)
    }

    pub fn add(&mut self, r: Receipt) {
        self.0.push(r);
        let extra = self.0.len().saturating_sub(KEEP);
        self.0.drain(..extra);
    }

    /// Fills in start-time receipts from Windows' boot measurements: the
    /// first start after each change is its "after". Returns how many were
    /// filled in.
    pub fn settle(&mut self, boots: &[Boot]) -> usize {
        let mut filled = 0;
        for r in self.0.iter_mut().filter(|r| r.measure == Measure::StartTime && r.after.is_none()) {
            let first_after = boots
                .iter()
                .filter(|b| b.total_ms > 0 && b.time.is_some_and(|t| t > r.when))
                .min_by_key(|b| b.time);
            if let Some(b) = first_after {
                r.after = Some(b.total_ms as f64);
                r.measured = b.time;
                filled += 1;
            }
        }
        filled
    }

    /// Adds one receipt to the file on disk. A file that can't be written
    /// only loses this receipt.
    pub fn append(r: Receipt) {
        let path = Self::default_path();
        let mut all = Self::load(&path);
        all.add(r);
        let _ = all.save(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn boot(day: u32, ms: u64) -> Boot {
        Boot {
            time: Local.with_ymd_and_hms(2026, 12, day, 8, 0, 0).single(),
            total_ms: ms,
            main_path_ms: 0,
            post_boot_ms: 0,
            degraded: false,
        }
    }

    #[test]
    fn start_time_receipts_settle_at_the_next_start() {
        // Newest first, as the boot log reads.
        let before = [boot(9, 30_000), boot(8, 34_000), boot(7, 32_000), boot(6, 90_000)];
        assert_eq!(usual_start(&before), Some(32_000.0));
        let mut all = Receipts::default();
        all.add(Receipt {
            when: Local.with_ymd_and_hms(2026, 12, 9, 12, 0, 0).single().unwrap(),
            what: "Turned off Spotify at startup".into(),
            measure: Measure::StartTime,
            before: 32_000.0,
            after: None,
            measured: None,
        });
        assert!(matches!(all.0[0].verdict(), Verdict::Waiting(_)));
        assert_eq!(all.settle(&before), 0, "no start since the change");
        let later = [boot(11, 21_000), boot(10, 24_000), boot(9, 30_000)];
        assert_eq!(all.settle(&later), 1);
        assert_eq!(all.0[0].after, Some(24_000.0), "the first start after, not the newest");
        assert_eq!(
            all.0[0].verdict(),
            Verdict::Helped("Windows starts 8.0 s faster (32.0 s before, 24.0 s after).".into())
        );
    }

    #[test]
    fn free_space_verdicts() {
        let gb = 1024.0 * 1024.0 * 1024.0;
        let r = |before: f64, after: f64| Receipt {
            when: Local::now(),
            what: "Cleaned".into(),
            measure: Measure::FreeSpace { drive: "C:".into() },
            before,
            after: Some(after),
            measured: Some(Local::now()),
        };
        assert!(matches!(r(10.0 * gb, 12.5 * gb).verdict(), Verdict::Helped(t) if t.starts_with("2.5 GB more free space")));
        assert!(matches!(r(10.0 * gb, 10.0 * gb + 1.0).verdict(), Verdict::NoChange(_)));
        assert!(matches!(r(10.0 * gb, 9.0 * gb).verdict(), Verdict::Worse(_)));
    }

    #[test]
    fn only_the_newest_are_kept() {
        let mut all = Receipts::default();
        for i in 0..KEEP + 5 {
            all.add(Receipt {
                when: Local::now() + Duration::seconds(i as i64),
                what: format!("{i}"),
                measure: Measure::StartTime,
                before: 1.0,
                after: None,
                measured: None,
            });
        }
        assert_eq!(all.0.len(), KEEP);
        assert_eq!(all.0[0].what, "5");
    }
}
