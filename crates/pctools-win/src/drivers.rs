//! Installed drivers from WMI, and driver backups through pnputil.

use std::path::Path;
use std::time::Duration;

use pctools_core::drivers::{Driver, pnputil_outcome, sorted};

/// Every driver Windows has for a device, third-party ones first.
pub fn list() -> Result<Vec<Driver>, String> {
    #[cfg(windows)]
    return crate::windows::drivers().map(sorted).map_err(|e| format!("{e:#}"));
    #[cfg(not(windows))]
    {
        let _ = sorted;
        Err("drivers are only listed on Windows".into())
    }
}

fn pnputil() -> String {
    crate::process::windows_tool("pnputil.exe").to_string_lossy().to_string()
}

/// pnputil can take a while on a PC with many drivers.
const LIMIT: Duration = Duration::from_secs(600);

/// Copies every third-party driver package into `dir`, one folder each.
/// Needs administrator rights. Returns how many packages were saved.
pub fn backup(dir: &Path) -> Result<usize, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    let target = dir.to_string_lossy().to_string();
    let out = crate::process::run_hidden(&pnputil(), &["/export-driver", "*", &target], LIMIT)?;
    let (ok, words) = pnputil_outcome(out.code);
    if !ok {
        return Err(format!("{words} ({})", out.stdout.lines().last().unwrap_or("").trim()));
    }
    Ok(pctools_core::drivers::inf_files(dir).len())
}

/// Adds and installs every driver package found under `dir`. Needs
/// administrator rights; callers make a restore point first.
pub fn restore(dir: &Path) -> Result<(bool, String), String> {
    let pattern = dir.join("*.inf").to_string_lossy().to_string();
    let out = crate::process::run_hidden(&pnputil(), &["/add-driver", &pattern, "/subdirs", "/install"], LIMIT)?;
    let (ok, words) = pnputil_outcome(out.code);
    if ok {
        Ok((out.code == Some(3010), words.to_string()))
    } else {
        Err(format!("{words} ({})", out.stdout.lines().last().unwrap_or("").trim()))
    }
}
