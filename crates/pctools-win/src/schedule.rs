//! Schedules in Task Scheduler, through schtasks.exe. Only tasks in the
//! `\PC Tools\` folder are ever listed, changed or removed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use pctools_core::profiles::{Schedule, ScheduledTask, TASK_FOLDER, parse_task_list};

use crate::process::run_hidden;

const LIMIT: Duration = Duration::from_secs(60);

fn schtasks(args: &[&str]) -> Result<String, String> {
    let out = run_hidden("schtasks.exe", args, LIMIT)?;
    match out.code {
        Some(0) => Ok(out.stdout),
        _ => Err(out.stdout.trim().trim_start_matches("ERROR:").trim().to_string()),
    }
}

pub fn list() -> Result<Vec<ScheduledTask>, String> {
    schtasks(&["/Query", "/FO", "CSV", "/V", "/NH"]).map(|t| parse_task_list(&t))
}

/// `pctools-cli.exe` next to the running program: the CLI itself, or the
/// window's companion. Schedules run the CLI.
pub fn cli_path() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let cli = exe.with_file_name(if cfg!(windows) { "pctools-cli.exe" } else { "pctools-cli" });
    if cli.is_file() {
        Ok(cli)
    } else {
        Err(format!("pctools-cli.exe must be in the same folder as {}", exe.display()))
    }
}

/// Creates or replaces the task for `s.profile`.
pub fn create(s: &Schedule, program: &Path, report_dir: &Path) -> Result<(), String> {
    if pctools_core::stick().is_some() {
        return Err("PC Tools runs from a stick here, so there would be nothing for Windows to start once it is unplugged. Put PC Tools on the PC to schedule it.".into());
    }
    let xml = s.task_xml(program, report_dir, chrono::Local::now().date_naive());
    // Task Scheduler reads the file as UTF-16, as the XML says.
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    let file = std::env::temp_dir().join(format!("pctools-task-{}.xml", std::process::id()));
    std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
    let name = s.task_name();
    let result = schtasks(&["/Create", "/XML", &file.to_string_lossy(), "/TN", &name, "/F"]);
    let _ = std::fs::remove_file(&file);
    result.map(|_| ())
}

fn task_name(profile: &str) -> Result<String, String> {
    if profile.is_empty() || profile.contains(['\\', '/', '"']) {
        return Err(format!("'{profile}' is not a PC Tools schedule"));
    }
    Ok(format!("{TASK_FOLDER}{profile}"))
}

pub fn remove(profile: &str) -> Result<(), String> {
    schtasks(&["/Delete", "/TN", &task_name(profile)?, "/F"]).map(|_| ())
}

pub fn run_now(profile: &str) -> Result<(), String> {
    schtasks(&["/Run", "/TN", &task_name(profile)?]).map(|_| ())
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_our_folder_by_name() {
        assert_eq!(super::task_name("Quick").unwrap(), r"\PC Tools\Quick");
        for bad in ["", r"..\Microsoft\Windows\Defrag", "a/b", "a\"b"] {
            assert!(super::task_name(bad).is_err(), "{bad}");
        }
    }
}
