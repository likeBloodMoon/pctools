//! App updates through winget (Windows Package Manager).

use std::path::PathBuf;
use std::time::Duration;

use pctools_core::action::{ActionResult, Change, Mode, Status};
use pctools_core::software::winget::{AppInfo, AppUpgrade, complete_ids, exported_ids, outcome, parse_show, parse_upgrades};

use crate::process::{run_hidden, run_streaming};

/// winget is an app execution alias in the user's WindowsApps folder.
pub fn path() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\WindowsApps\winget.exe");
    std::fs::symlink_metadata(&p).is_ok().then_some(p)
}

pub const MISSING: &str = "winget is not installed. It comes with App Installer from the Microsoft Store.";

fn winget() -> Result<String, String> {
    path().map(|p| p.display().to_string()).ok_or_else(|| MISSING.to_string())
}

const AGREE: [&str; 2] = ["--accept-source-agreements", "--disable-interactivity"];

/// Apps with a newer version, as winget sees them.
pub fn upgrades() -> Result<Vec<AppUpgrade>, String> {
    let exe = winget()?;
    let out = run_hidden(&exe, &["upgrade", AGREE[0], AGREE[1]], Duration::from_secs(180))?;
    let mut rows = parse_upgrades(&out.stdout);
    if rows.is_empty() && out.code != Some(0) && !out.stdout.contains("No installed package") {
        return Err(format!(
            "winget could not list updates: {}",
            out.stdout.lines().last().unwrap_or("").trim()
        ));
    }
    if rows.iter().any(|r| !r.id_complete()) {
        // winget cut some ids short; its export lists them whole.
        let file = std::env::temp_dir().join(format!("pctools-winget-{}.json", std::process::id()));
        let f = file.display().to_string();
        let _ = run_hidden(&exe, &["export", "-o", &f, AGREE[0], AGREE[1]], Duration::from_secs(120));
        let known = std::fs::read_to_string(&file).map(|j| exported_ids(&j)).unwrap_or_default();
        let _ = std::fs::remove_file(&file);
        complete_ids(&mut rows, &known);
    }
    Ok(rows)
}

/// What winget knows about the newest version of `id`: publisher, release
/// notes and their link, licence, and the rest of its manifest.
pub fn show(id: &str) -> Result<AppInfo, String> {
    let exe = winget()?;
    let out = run_hidden(&exe, &["show", "--id", id, "--exact", AGREE[0], AGREE[1]], Duration::from_secs(60))?;
    let info = parse_show(&out.stdout);
    if info.fields.is_empty() {
        return Err(format!(
            "winget has nothing to show for {id}: {}",
            out.stdout.lines().last().unwrap_or("").trim()
        ));
    }
    Ok(info)
}

/// Updates one app, silently. `cancelled` stops winget.
pub fn upgrade(app: &AppUpgrade, mode: Mode, cancelled: &dyn Fn() -> bool) -> ActionResult {
    let mut r = ActionResult::simple(
        &app.id,
        mode,
        Status::Success,
        format!("Would update {} from {} to {}.", app.name, app.version, app.available),
    );
    r.changes = vec![Change {
        target: app.name.clone(),
        what: format!("{} to {} ({})", app.version, app.available, app.source),
        bytes: None,
    }];
    if mode == Mode::Preview {
        if !app.id_complete() {
            r.status = Status::Warning;
            r.detail = format!(
                "winget shortened this app's id to {}, so it can't be updated from here. Use winget or the app itself.",
                app.id
            );
        }
        return r;
    }
    if !app.id_complete() {
        r.status = Status::Skipped;
        r.detail = "Its full id is unknown; nothing was done.".into();
        return r;
    }
    let exe = match winget() {
        Ok(e) => e,
        Err(e) => {
            r.status = Status::Failed;
            r.detail = e;
            return r;
        }
    };
    let args = [
        "upgrade",
        "--id",
        &app.id,
        "--exact",
        "--silent",
        "--accept-package-agreements",
        AGREE[0],
        AGREE[1],
    ];
    let out = run_streaming(&exe, &args, Duration::from_secs(30 * 60), &mut |_| {}, cancelled);
    (r.status, r.detail, r.restart_required) = match out {
        Ok(o) => outcome(o.code, &o.stdout),
        Err(e) => (Status::Failed, e, false),
    };
    r
}
