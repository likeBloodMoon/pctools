//! Removing built-in apps from the allowlist, for the signed-in user.

use pctools_core::action::{ActionResult, Change, Mode, Status};
use pctools_core::software::apps::{InstalledApp, Removed, RemovedApps, store_link};

/// The listed apps that are installed for you.
pub fn installed() -> Result<Vec<InstalledApp>, String> {
    #[cfg(windows)]
    return windows::installed().map_err(|e| format!("{e:#}"));
    #[cfg(not(windows))]
    Err("apps are only on Windows".into())
}

/// Previews or removes one app, and records its Store page to get it back.
pub fn remove(app: &InstalledApp, mode: Mode, removed: &mut RemovedApps) -> ActionResult {
    let mut r = ActionResult::simple(
        app.id,
        mode,
        Status::Success,
        format!("Would remove {} for your account.", app.title),
    );
    r.changes = vec![Change {
        target: app.title.into(),
        what: format!("remove {} {}; reinstall from the Microsoft Store", app.full_name, app.version),
        bytes: None,
    }];
    if mode == Mode::Preview {
        return r;
    }
    #[cfg(windows)]
    let result = windows::remove(&app.full_name);
    #[cfg(not(windows))]
    let result: Result<(), String> = Err("apps are only on Windows".into());
    match result {
        Ok(()) => {
            removed.0.insert(
                app.id.into(),
                Removed {
                    title: app.title.into(),
                    family: app.family.clone(),
                    removed: chrono::Local::now().format("%Y-%m-%d").to_string(),
                },
            );
            r.detail = format!("{} removed. It can come back from the Microsoft Store.", app.title);
        }
        Err(e) => {
            r.status = Status::Failed;
            r.detail = e;
        }
    }
    r
}

/// Opens the Store page for an app PC Tools removed.
pub fn open_store_page(family: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new(crate::process::windows_tool("explorer.exe"))
            .raw_arg(store_link(family))
            .spawn();
    }
    #[cfg(not(windows))]
    let _ = store_link(family);
}

#[cfg(windows)]
mod windows {
    use anyhow::{Context, Result};
    use pctools_core::software::apps::{InstalledApp, by_package};
    use windows::ApplicationModel::PackageSignatureKind;
    use windows::Management::Deployment::PackageManager;
    use windows::core::HSTRING;

    pub fn installed() -> Result<Vec<InstalledApp>> {
        let pm = PackageManager::new().context("PackageManager")?;
        // An empty SID means the signed-in user; no admin rights needed.
        let mut out = Vec::new();
        for p in pm.FindPackagesByUserSecurityId(&HSTRING::new())? {
            if p.IsFramework().unwrap_or(true) || p.IsResourcePackage().unwrap_or(true) {
                continue;
            }
            if p.SignatureKind().is_ok_and(|k| k == PackageSignatureKind::System) {
                continue; // part of Windows, can't be removed
            }
            let id = p.Id()?;
            let Some(app) = by_package(&id.Name()?.to_string()) else { continue };
            if out.iter().any(|a: &InstalledApp| a.id == app.id) {
                continue;
            }
            let v = id.Version()?;
            out.push(InstalledApp {
                id: app.id,
                title: app.title,
                what: app.what,
                full_name: id.FullName()?.to_string(),
                family: id.FamilyName()?.to_string(),
                version: format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision),
            });
        }
        out.sort_by_key(|a| a.title);
        Ok(out)
    }

    pub fn remove(full_name: &str) -> Result<(), String> {
        let run = || -> Result<()> {
            PackageManager::new()?.RemovePackageAsync(&HSTRING::from(full_name))?.join()?;
            Ok(())
        };
        run().map_err(|e| format!("Windows could not remove it: {e:#}"))
    }
}
