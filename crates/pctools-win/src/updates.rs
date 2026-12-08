//! Windows Update: list what is waiting, install what you pick.

use pctools_core::action::{ActionResult, Change, Mode, Status};
use pctools_core::format::format_bytes;
use pctools_core::software::updates::{UpdateStatus, WinUpdate};

pub fn status() -> Result<UpdateStatus, String> {
    #[cfg(windows)]
    return crate::windows::update::status().map_err(|e| format!("{e:#}"));
    #[cfg(not(windows))]
    Err("Windows Update is only on Windows".into())
}

/// Previews or installs `chosen`. Installing needs administrator rights.
pub fn install(chosen: &[WinUpdate], mode: Mode, is_admin: bool, step: &dyn Fn(&str)) -> ActionResult {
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
        match crate::windows::update::install(&ids, step) {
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
        let _ = step;
        r.status = Status::Failed;
        r.detail = "Windows Update is only on Windows".into();
    }
    r
}
