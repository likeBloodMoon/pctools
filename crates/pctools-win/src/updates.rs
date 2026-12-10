//! Windows Update: list what is waiting, install what you pick.

use pctools_core::action::{ActionResult, Change, Mode, Status};
use pctools_core::format::format_bytes;
use pctools_core::software::updates::{UpdateStatus, WinUpdate};
use pctools_core::steps::Steps;

/// What is waiting, asking Microsoft's servers. Can take minutes.
pub fn status() -> Result<UpdateStatus, String> {
    #[cfg(windows)]
    return crate::windows::update::status(true).map_err(|e| format!("{e:#}"));
    #[cfg(not(windows))]
    Err("Windows Update is only on Windows".into())
}

/// What was waiting at Windows Update's last check, from the list it keeps
/// on the PC. Takes seconds; shown while [`status`] runs.
pub fn status_on_pc() -> Result<UpdateStatus, String> {
    #[cfg(windows)]
    return crate::windows::update::status(false).map_err(|e| format!("{e:#}"));
    #[cfg(not(windows))]
    Err("Windows Update is only on Windows".into())
}

/// Previews or installs `chosen`, writing each step to `steps`. Installing
/// needs administrator rights; `cancelled` can stop it during the download.
pub fn install(chosen: &[WinUpdate], mode: Mode, is_admin: bool, steps: &Steps, cancelled: &dyn Fn() -> bool) -> ActionResult {
    let total: u64 = chosen.iter().map(|u| u.size).sum();
    let mut r = ActionResult::simple(
        "windows-update",
        mode,
        Status::Success,
        format!(
            "Would download up to {} and install {}.",
            format_bytes(total),
            pctools_core::format::count(chosen.len() as u64, "update")
        ),
    );
    r.changes = chosen
        .iter()
        .map(|u| Change {
            target: u.title.clone(),
            what: if u.may_restart {
                "install; may need a restart".into()
            } else {
                "install".into()
            },
            bytes: Some(u.size),
        })
        .collect();
    if chosen.is_empty() {
        r.status = Status::Skipped;
        r.detail = "Nothing chosen.".into();
        return r;
    }
    if mode == Mode::Preview {
        return r;
    }
    if !is_admin {
        r.status = Status::Warning;
        r.detail = pctools_core::cleanup::NEEDS_ADMIN.into();
        return r;
    }
    #[cfg(windows)]
    {
        let ids: Vec<String> = chosen.iter().map(|u| u.id.clone()).collect();
        match crate::windows::update::install(&ids, steps, cancelled) {
            Ok((code, installed, failed, restart)) => {
                (r.status, r.detail) = pctools_core::software::updates::install_outcome(code, installed, &failed, restart);
                r.restart_required = restart;
            }
            Err(e) => {
                r.status = Status::Failed;
                r.detail = format!("{e:#}");
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (steps, cancelled);
        r.status = Status::Failed;
        r.detail = "Windows Update is only on Windows".into();
    }
    r
}

/// Opens an update's support page in the browser. Explorer hands it to the
/// signed-in user's browser, so it never runs as administrator.
pub fn open_article(url: &str) {
    #[cfg(windows)]
    if pctools_core::software::updates::safe_link(url) {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new(crate::process::windows_tool("explorer.exe"))
            .raw_arg(url)
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = url;
}

/// Updates that failed to install in the last `days`, newest first, from
/// the System log (WindowsUpdateClient event 20).
pub fn failures(days: u32) -> Result<Vec<pctools_core::guide::UpdateFailure>, String> {
    #[cfg(windows)]
    {
        let ms = days as u64 * 86_400_000;
        let xpath = format!(
            "*[System[Provider[@Name='Microsoft-Windows-WindowsUpdateClient'] and EventID=20 and TimeCreated[timediff(@SystemTime) <= {ms}]]]"
        );
        crate::windows::eventlog::query("System", &xpath, 200)
            .map(|events| events.iter().filter_map(|x| pctools_core::guide::parse_update_failure(x)).collect())
            .map_err(|e| format!("{e:#}"))
    }
    #[cfg(not(windows))]
    {
        let _ = days;
        Ok(Vec::new())
    }
}
