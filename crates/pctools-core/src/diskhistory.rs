//! Drive space and disk wear over time, and when each will run out.
//!
//! A sample is kept each time the health check runs, at most every six
//! hours, in a JSON-lines file next to the logs. Forecasts use the median
//! of the slopes between every pair of samples (Theil-Sen), so one big
//! cleanup or one huge download doesn't swing the answer.

use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Local};
use serde::{Deserialize, Serialize};

use crate::health::HealthReport;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VolumeSample {
    pub drive: String,
    pub size: u64,
    pub used: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiskSample {
    pub serial: String,
    pub name: String,
    pub wear: Option<u32>,
    pub temperature_c: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub time: DateTime<Local>,
    pub volumes: Vec<VolumeSample>,
    pub disks: Vec<DiskSample>,
}

impl Sample {
    pub fn from_report(r: &HealthReport) -> Self {
        Self {
            time: r.generated,
            volumes: r
                .disk_space
                .iter()
                .filter(|d| d.size > 0)
                .map(|d| VolumeSample {
                    drive: d.drive.clone(),
                    size: d.size,
                    used: d.used,
                })
                .collect(),
            disks: r
                .disk_health
                .iter()
                .filter(|d| !d.serial_number.trim().is_empty())
                .map(|d| DiskSample {
                    serial: d.serial_number.trim().to_string(),
                    name: d.friendly_name.clone(),
                    wear: d.wear,
                    temperature_c: d.temperature_c,
                })
                .collect(),
        }
    }
}

/// Samples closer together than this add nothing to a forecast.
const MIN_GAP_HOURS: i64 = 6;
/// About two years of daily samples.
const KEEP: usize = 800;

pub struct History {
    path: PathBuf,
}

impl History {
    pub fn default_path() -> PathBuf {
        crate::data_dir().join("disk-history.jsonl")
    }

    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every readable sample, oldest first. Damaged lines are skipped.
    pub fn read(&self) -> Vec<Sample> {
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        let mut samples: Vec<Sample> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        samples.sort_by_key(|s| s.time);
        samples
    }

    /// Adds `sample` unless the last one is under six hours old. Returns
    /// whether it was added. Old samples are dropped past about two years.
    pub fn record(&self, sample: &Sample) -> std::io::Result<bool> {
        let mut samples = self.read();
        if samples
            .last()
            .is_some_and(|last| sample.time - last.time < Duration::hours(MIN_GAP_HOURS))
        {
            return Ok(false);
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if samples.len() >= KEEP {
            samples.push(sample.clone());
            let keep = &samples[samples.len() - KEEP..];
            let mut text = String::new();
            for s in keep {
                text.push_str(&serde_json::to_string(s).map_err(std::io::Error::other)?);
                text.push('\n');
            }
            std::fs::write(&self.path, text)?;
        } else {
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.path)?;
            writeln!(f, "{}", serde_json::to_string(sample).map_err(std::io::Error::other)?)?;
        }
        Ok(true)
    }
}

/// Where a quantity is heading.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Forecast {
    /// Change per day: bytes for space, percentage points for wear.
    pub per_day: f64,
    /// Days until the limit, when it's heading there.
    pub days_left: Option<f64>,
    /// How many days of history it rests on.
    pub span_days: f64,
}

/// Theil-Sen: the median slope over every pair of points.
fn median_slope(points: &[(f64, f64)]) -> Option<f64> {
    let mut slopes = Vec::new();
    for (i, a) in points.iter().enumerate() {
        for b in &points[i + 1..] {
            let dx = b.0 - a.0;
            if dx > 0.05 {
                slopes.push((b.1 - a.1) / dx);
            }
        }
    }
    if slopes.is_empty() {
        return None;
    }
    slopes.sort_by(f64::total_cmp);
    Some(slopes[slopes.len() / 2])
}

/// The last 90 days as (days since the first, value).
fn series(samples: &[Sample], value: impl Fn(&Sample) -> Option<f64>) -> Vec<(f64, f64)> {
    let Some(last) = samples.last() else { return Vec::new() };
    let since = last.time - Duration::days(90);
    let recent: Vec<&Sample> = samples.iter().filter(|s| s.time >= since).collect();
    let Some(first) = recent.first().map(|s| s.time) else {
        return Vec::new();
    };
    recent
        .iter()
        .filter_map(|s| Some(((s.time - first).num_seconds() as f64 / 86_400.0, value(s)?)))
        .collect()
}

/// Needs a few samples over a few days before it says anything.
fn enough(points: &[(f64, f64)]) -> Option<f64> {
    let span = points.last()?.0 - points.first()?.0;
    (points.len() >= 4 && span >= 3.0).then_some(span)
}

/// When `drive` ("C:") fills up, at its recent pace. Full means 98%: past
/// that Windows can't update or save much.
pub fn space(samples: &[Sample], drive: &str) -> Option<Forecast> {
    let points = series(samples, |s| s.volumes.iter().find(|v| v.drive == drive).map(|v| v.used as f64));
    let span = enough(&points)?;
    let per_day = median_slope(&points)?;
    let latest = samples.last()?.volumes.iter().find(|v| v.drive == drive)?;
    let room = latest.size as f64 * 0.98 - latest.used as f64;
    // Under 50 MB a day is noise from logs and caches, not a trend.
    let days_left = (per_day > 50.0 * 1024.0 * 1024.0).then(|| (room / per_day).max(0.0));
    Some(Forecast {
        per_day,
        days_left,
        span_days: span,
    })
}

/// When the disk with `serial` reaches 100% of its rated wear.
pub fn wear(samples: &[Sample], serial: &str) -> Option<Forecast> {
    let points = series(samples, |s| s.disks.iter().find(|d| d.serial == serial)?.wear.map(f64::from));
    let span = enough(&points)?;
    let per_day = median_slope(&points)?;
    let now = points.last()?.1;
    let days_left = (per_day > 0.0).then(|| ((100.0 - now) / per_day).max(0.0));
    Some(Forecast {
        per_day,
        days_left,
        span_days: span,
    })
}

/// "in about 4 months", "in about 2 years".
pub fn in_about(days: f64) -> String {
    match days {
        d if d < 1.5 => "within a day".into(),
        d if d < 14.0 => format!("in about {:.0} days", d),
        d if d < 60.0 => format!("in about {:.0} weeks", d / 7.0),
        d if d < 730.0 => format!("in about {:.0} months", d / 30.4),
        d => format!("in about {:.0} years", d / 365.0),
    }
}

/// One line for a drive: where it's heading and why we think so.
pub fn describe_space(f: &Forecast) -> String {
    let pace = crate::format::format_bytes(f.per_day.abs() as u64);
    match f.days_left {
        Some(d) if d > 3650.0 => format!("Growing slowly ({pace} a day); years from full."),
        Some(d) => {
            let date = (Local::now() + Duration::days(d.round() as i64)).format("%B %Y");
            format!("Fills up {} (around {date}) at {pace} a day.", in_about(d))
        }
        None if f.per_day < -50.0 * 1024.0 * 1024.0 => format!("Getting emptier, by {pace} a day."),
        None => format!("Steady over the last {:.0} days.", f.span_days),
    }
}

pub fn describe_wear(f: &Forecast) -> String {
    match f.days_left {
        Some(d) if d > 3650.0 => "Wear is barely moving; it will outlast the PC.".into(),
        Some(d) => format!("Reaches its rated wear {} at its recent pace.", in_about(d)),
        None => format!("No added wear in the last {:.0} days.", f.span_days),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn sample(days_ago: i64, used_gb: f64, wear: Option<u32>) -> Sample {
        Sample {
            time: Local::now() - Duration::days(days_ago),
            volumes: vec![VolumeSample {
                drive: "C:".into(),
                size: 500 * GB,
                used: (used_gb * GB as f64) as u64,
            }],
            disks: vec![DiskSample {
                serial: "S1".into(),
                name: "NVMe".into(),
                wear,
                temperature_c: Some(40),
            }],
        }
    }

    #[test]
    fn a_drive_filling_steadily() {
        // 1 GB a day for 30 days, with one big cleanup that shouldn't fool it.
        let mut samples: Vec<Sample> = (0..=30).rev().map(|d| sample(d, 400.0 - d as f64, None)).collect();
        samples[20].volumes[0].used -= 40 * GB;
        let f = space(&samples, "C:").unwrap();
        assert!((f.per_day / GB as f64 - 1.0).abs() < 0.05, "{}", f.per_day / GB as f64);
        let left = f.days_left.unwrap();
        assert!((left - 90.0).abs() < 6.0, "{left}"); // 490 GB full at 98%, 400 used
        assert!(
            describe_space(&f).starts_with("Fills up in about 3 months"),
            "{}",
            describe_space(&f)
        );
    }

    #[test]
    fn steady_and_too_little_say_so() {
        let samples: Vec<Sample> = (0..10).rev().map(|d| sample(d, 300.0, None)).collect();
        let f = space(&samples, "C:").unwrap();
        assert_eq!(f.days_left, None);
        assert!(describe_space(&f).starts_with("Steady"));
        let two: Vec<Sample> = (0..2).map(|d| sample(d, 300.0, None)).collect();
        assert_eq!(space(&two, "C:"), None);
        assert_eq!(space(&samples, "D:"), None);
    }

    #[test]
    fn wear_heads_for_its_rating() {
        // 1 point every 10 days from 20%: 80 points left, 800 days.
        let samples: Vec<Sample> = (0..=60).rev().map(|d| sample(d, 300.0, Some(20 + (60 - d) as u32 / 10))).collect();
        let f = wear(&samples, "S1").unwrap();
        assert!((f.per_day - 0.1).abs() < 0.02, "{}", f.per_day);
        assert!(describe_wear(&f).contains("in about 2 years"), "{}", describe_wear(&f));
        let none: Vec<Sample> = (0..10).rev().map(|d| sample(d, 300.0, None)).collect();
        assert_eq!(wear(&none, "S1"), None);
    }

    #[test]
    fn history_keeps_one_sample_per_six_hours() {
        let dir = std::env::temp_dir().join(format!("pctools-dh-{}", std::process::id()));
        let h = History::at(dir.join("h.jsonl"));
        let _ = std::fs::remove_file(h.path());
        assert!(h.record(&sample(2, 100.0, None)).unwrap());
        assert!(
            !h.record(&Sample {
                time: sample(2, 1.0, None).time + Duration::hours(1),
                ..sample(2, 1.0, None)
            })
            .unwrap()
        );
        assert!(h.record(&sample(1, 101.0, None)).unwrap());
        std::fs::write(h.path(), format!("{}not json\n", std::fs::read_to_string(h.path()).unwrap())).unwrap();
        assert_eq!(h.read().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn plain_durations() {
        assert_eq!(in_about(0.5), "within a day");
        assert_eq!(in_about(10.0), "in about 10 days");
        assert_eq!(in_about(21.0), "in about 3 weeks");
        assert_eq!(in_about(120.0), "in about 4 months");
        assert_eq!(in_about(1100.0), "in about 3 years");
    }
}
