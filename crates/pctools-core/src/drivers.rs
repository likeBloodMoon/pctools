//! Installed drivers with their age and signer, and what a driver backup
//! holds. Backups and restores go through Windows' own pnputil.

use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Driver {
    pub device: String,
    pub class: String,
    pub provider: String,
    pub version: String,
    pub date: Option<NaiveDate>,
    pub signer: String,
    /// "oem12.inf" for drivers that came from outside Windows.
    pub inf: String,
}

impl Driver {
    /// Installed from outside Windows: by the PC's maker, a device's maker,
    /// or Windows Update on their behalf. Only these can be backed up.
    pub fn third_party(&self) -> bool {
        self.inf.to_ascii_lowercase().starts_with("oem")
    }

    pub fn age_years(&self) -> Option<i64> {
        self.date.map(|d| (Local::now().date_naive() - d).num_days() / 365)
    }
}

/// Drivers older than this are worth a look for an update, on hardware
/// that misbehaves.
pub const OLD_YEARS: i64 = 5;

/// WMI's datetime ("20230315000000.******+000") as a day.
pub fn cim_date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..8)?, "%Y%m%d").ok()
}

/// Third-party drivers first, oldest first within each group, then the
/// ones Windows brought, by class and device.
pub fn sorted(mut list: Vec<Driver>) -> Vec<Driver> {
    list.sort_by(|a, b| {
        b.third_party()
            .cmp(&a.third_party())
            .then(a.date.cmp(&b.date))
            .then(a.class.cmp(&b.class))
            .then(a.device.cmp(&b.device))
    });
    list
}

/// What pnputil's exit code means after exporting or adding drivers.
pub fn pnputil_outcome(code: Option<i32>) -> (bool, &'static str) {
    match code {
        Some(0) => (true, "Done."),
        Some(3010) => (true, "Done; Windows needs a restart to finish."),
        Some(259) => (true, "There were no drivers to handle."),
        Some(5) => (false, "Needs administrator rights."),
        Some(2) => (false, "The folder or files weren't found."),
        _ => (false, "pnputil reported a problem; see the log."),
    }
}

/// .inf files under a backup folder, at any depth.
pub fn inf_files(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("inf")) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(device: &str, inf: &str, date: &str) -> Driver {
        Driver {
            device: device.into(),
            class: "Net".into(),
            provider: String::new(),
            version: String::new(),
            date: cim_date(date),
            signer: String::new(),
            inf: inf.into(),
        }
    }

    #[test]
    fn order_dates_and_codes() {
        assert_eq!(cim_date("20230315000000.******+000"), NaiveDate::from_ymd_opt(2023, 3, 15));
        assert_eq!(cim_date("bad"), None);
        let list = sorted(vec![
            d("Wi-Fi", "net.inf", "20200101"),
            d("GPU", "oem3.inf", "20240101"),
            d("Old pad", "oem7.inf", "20150101"),
        ]);
        let names: Vec<_> = list.iter().map(|d| d.device.as_str()).collect();
        assert_eq!(names, ["Old pad", "GPU", "Wi-Fi"]);
        assert!(list[0].age_years().unwrap() >= 10);
        assert_eq!(pnputil_outcome(Some(3010)), (true, "Done; Windows needs a restart to finish."));
        assert!(!pnputil_outcome(Some(5)).0);
    }

    #[test]
    fn finds_inf_files_in_subfolders() {
        let dir = std::env::temp_dir().join(format!("pctools-inf-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::write(dir.join("a").join("x.INF"), "").unwrap();
        std::fs::write(dir.join("y.sys"), "").unwrap();
        assert_eq!(inf_files(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
