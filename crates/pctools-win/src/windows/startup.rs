//! What starts with Windows: Run keys and Startup folders. Read-only in v0.1;
//! reversible disabling arrives in v0.4.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::types::FromRegValue;

use pctools_core::model::{StartupItem, StartupSource, startup_approved_enabled};

pub fn startup_items() -> Result<Vec<StartupItem>> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);

    // What Task Manager has switched off.
    let mut approved: HashMap<String, bool> = HashMap::new();
    let approved_base = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved";
    for root in [&hkcu, &hklm] {
        for sub in ["Run", "Run32", "StartupFolder"] {
            let Ok(key) = root.open_subkey(format!("{approved_base}\\{sub}")) else {
                continue;
            };
            for (name, value) in key.enum_values().flatten() {
                if let Some(enabled) = startup_approved_enabled(&value.bytes) {
                    approved.insert(name.to_lowercase(), enabled);
                }
            }
        }
    }
    let is_enabled = |name: &str| approved.get(&name.to_lowercase()).copied().unwrap_or(true);

    let mut items = Vec::new();
    let run_keys = [
        (&hkcu, "HKCU", "Software\\Microsoft\\Windows\\CurrentVersion\\Run", "CurrentUser"),
        (
            &hkcu,
            "HKCU",
            "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
            "CurrentUser",
        ),
        (&hklm, "HKLM", "Software\\Microsoft\\Windows\\CurrentVersion\\Run", "AllUsers"),
        (&hklm, "HKLM", "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce", "AllUsers"),
        (
            &hklm,
            "HKLM",
            "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run",
            "AllUsers (32-bit)",
        ),
        (
            &hklm,
            "HKLM",
            "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
            "AllUsers (32-bit)",
        ),
    ];
    for (root, hive, path, scope) in run_keys {
        let Ok(key) = root.open_subkey(path) else {
            continue;
        };
        for (name, value) in key.enum_values().flatten() {
            let command = String::from_reg_value(&value).unwrap_or_default();
            items.push(StartupItem {
                enabled: is_enabled(&name),
                name,
                source: StartupSource::Registry,
                scope: scope.into(),
                command,
                location: format!("{hive}\\{path}"),
            });
        }
    }

    let folders = [
        (
            std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup")),
            "CurrentUser",
        ),
        (
            std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("Microsoft\\Windows\\Start Menu\\Programs\\StartUp")),
            "AllUsers",
        ),
    ];
    for (folder, scope) in folders {
        let Some(folder) = folder else { continue };
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if file_name.eq_ignore_ascii_case("desktop.ini") || !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let path = entry.path();
            items.push(StartupItem {
                name: path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file_name.clone()),
                source: StartupSource::Folder,
                scope: scope.into(),
                enabled: is_enabled(&file_name),
                command: path.display().to_string(),
                location: folder.display().to_string(),
            });
        }
    }

    items.sort_by_key(|a| a.name.to_lowercase());
    Ok(items)
}
