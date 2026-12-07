//! What starts with Windows: Run keys and Startup folders, and Task
//! Manager's switch for each (which never deletes the entry).

use std::path::PathBuf;

use anyhow::Result;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::types::FromRegValue;

use pctools_core::model::{STARTUP_APPROVED, StartupItem, StartupSource, StartupToggle, startup_approved_enabled, startup_approved_value};
use pctools_core::tweaks::Hive;

pub fn startup_items() -> Result<Vec<StartupItem>> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut items = Vec::new();

    // Task Manager's switch for an item lives in the same hive, under the
    // StartupApproved subkey matching where the item came from.
    let toggle = |hive: Hive, sub: &str, name: &str| StartupToggle {
        hive,
        key: format!("{STARTUP_APPROVED}\\{sub}"),
        name: name.to_string(),
    };
    let enabled = |t: &StartupToggle| {
        let root = if t.hive == Hive::User { &hkcu } else { &hklm };
        root.open_subkey(&t.key)
            .and_then(|k| k.get_raw_value(&t.name))
            .ok()
            .and_then(|v| startup_approved_enabled(&v.bytes))
            .unwrap_or(true)
    };

    let run_keys = [
        (
            Hive::User,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
            "CurrentUser",
            Some("Run"),
        ),
        (
            Hive::User,
            "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
            "CurrentUser",
            None,
        ),
        (
            Hive::Machine,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
            "AllUsers",
            Some("Run"),
        ),
        (
            Hive::Machine,
            "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
            "AllUsers",
            None,
        ),
        (
            Hive::Machine,
            "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Run",
            "AllUsers (32-bit)",
            Some("Run32"),
        ),
        (
            Hive::Machine,
            "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
            "AllUsers (32-bit)",
            None,
        ),
    ];
    for (hive, path, scope, approved) in run_keys {
        let root = if hive == Hive::User { &hkcu } else { &hklm };
        let Ok(key) = root.open_subkey(path) else {
            continue;
        };
        for (name, value) in key.enum_values().flatten() {
            let command = String::from_reg_value(&value).unwrap_or_default();
            let toggle = approved.map(|sub| toggle(hive, sub, &name));
            items.push(StartupItem {
                enabled: toggle.as_ref().is_none_or(&enabled),
                name,
                source: StartupSource::Registry,
                scope: scope.into(),
                command,
                location: format!("{}\\{path}", hive.short()),
                toggle,
            });
        }
    }

    let folders = [
        (
            std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Microsoft\\Windows\\Start Menu\\Programs\\Startup")),
            "CurrentUser",
            Hive::User,
        ),
        (
            std::env::var_os("ProgramData").map(|p| PathBuf::from(p).join("Microsoft\\Windows\\Start Menu\\Programs\\StartUp")),
            "AllUsers",
            Hive::Machine,
        ),
    ];
    for (folder, scope, hive) in folders {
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
            let toggle = toggle(hive, "StartupFolder", &file_name);
            items.push(StartupItem {
                name: path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| file_name.clone()),
                source: StartupSource::Folder,
                scope: scope.into(),
                enabled: enabled(&toggle),
                command: path.display().to_string(),
                location: folder.display().to_string(),
                toggle: Some(toggle),
            });
        }
    }

    items.sort_by_key(|a| a.name.to_lowercase());
    Ok(items)
}

/// Switches an item on or off the way Task Manager does, so Task Manager
/// shows the same state and either tool can switch it back.
pub fn set_startup_enabled(toggle: &StartupToggle, enabled: bool) -> Result<()> {
    let root = RegKey::predef(if toggle.hive == Hive::User {
        HKEY_CURRENT_USER
    } else {
        HKEY_LOCAL_MACHINE
    });
    let (key, _) = root.create_subkey(&toggle.key)?;
    // FILETIME: 100 ns ticks since 1601.
    let filetime = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64 / 100 + 116_444_736_000_000_000)
        .unwrap_or(0);
    let bytes = startup_approved_value(enabled, filetime);
    key.set_raw_value(
        &toggle.name,
        &winreg::RegValue {
            bytes: bytes.into(),
            vtype: winreg::enums::RegType::REG_BINARY,
        },
    )?;
    Ok(())
}
