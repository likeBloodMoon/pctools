//! Reads the `Uninstall` registry keys, where desktop programs register themselves.

use winreg::RegKey;
use winreg::enums::{HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, KEY_WRITE};

use pctools_core::uninstall::leftovers::{Evidence, Kind, Leftover, mentions};
use pctools_core::uninstall::quarantine::{Hive, Item, Keys, shared_class};
use pctools_core::uninstall::{Installer, Program, Source, install_date, installer, split_command};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

/// Machine-wide programs, 64-bit and 32-bit views.
pub fn machine() -> Vec<Program> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut apps = read(&hklm, UNINSTALL, KEY_WOW64_64KEY, &Source::Machine64);
    apps.extend(read(&hklm, UNINSTALL, KEY_WOW64_32KEY, &Source::Machine32));
    apps
}

/// Per-user programs for every profile whose hive is loaded.
///
/// Profiles of users who are not signed in are not loaded and need an
/// elevated `RegLoadKey`; that is a separate, explicit action.
pub fn users() -> Vec<Program> {
    let hku = RegKey::predef(HKEY_USERS);
    let me = std::env::var("USERNAME").unwrap_or_default();
    let mut apps = Vec::new();
    for sid in hku.enum_keys().flatten() {
        // Real accounts only; skip service accounts and the "_Classes" twins.
        if !sid.starts_with("S-1-5-21-") || sid.ends_with("_Classes") {
            continue;
        }
        let name = hku
            .open_subkey(format!(r"{sid}\Volatile Environment"))
            .and_then(|k| k.get_value::<String, _>("USERNAME"))
            .unwrap_or_else(|_| sid.clone());
        let current = name.eq_ignore_ascii_case(&me);
        let source = Source::User {
            sid: sid.clone(),
            name,
            current,
        };
        apps.extend(read(&hku, &format!(r"{sid}\{UNINSTALL}"), 0, &source));
    }
    apps
}

/// True while the app's `Uninstall` entry is still registered.
pub fn exists(app: &Program) -> bool {
    let (root, path, view) = match &app.source {
        Source::Machine64 => (HKEY_LOCAL_MACHINE, UNINSTALL.to_string(), KEY_WOW64_64KEY),
        Source::Machine32 => (HKEY_LOCAL_MACHINE, UNINSTALL.to_string(), KEY_WOW64_32KEY),
        Source::User { sid, .. } => (HKEY_USERS, format!(r"{sid}\{UNINSTALL}"), 0),
        Source::Store => return false,
    };
    RegKey::predef(root)
        .open_subkey_with_flags(format!(r"{path}\{}", app.key), KEY_READ | view)
        .is_ok()
}

/// Registry keys the app may have left: its own uninstall entry, and keys
/// named exactly after it under `Software`. `skip_named` turns the second
/// part off when the name is too generic or shared with another app.
pub fn leftover_keys(app: &Program, short: &str, skip_named: bool) -> Vec<Leftover> {
    let mut found = Vec::new();
    if exists(app) {
        let (hive, path, view32) = match &app.source {
            Source::User { sid, .. } => (Hive::Users, format!(r"{sid}\{UNINSTALL}\{}", app.key), false),
            source => (
                Hive::LocalMachine,
                format!(r"{UNINSTALL}\{}", app.key),
                *source == Source::Machine32,
            ),
        };
        found.push(key_leftover(hive, path, view32, Evidence::Certain, "The app's own uninstall entry"));
    }
    if skip_named {
        return found;
    }
    let mut names = vec![app.name.clone(), short.to_string()];
    names.dedup();
    // The user's hive has one view; the machine's 32-bit programs have their own.
    for (hive, view32) in [(Hive::CurrentUser, false), (Hive::LocalMachine, false), (Hive::LocalMachine, true)] {
        let root = RegKey::predef(predef(hive));
        for name in &names {
            let mut paths = vec![format!(r"Software\{name}")];
            if let Some(publisher) = &app.publisher {
                paths.push(format!(r"Software\{publisher}\{name}"));
            }
            for path in paths {
                if root.open_subkey_with_flags(&path, KEY_READ | view(view32)).is_ok() {
                    found.push(key_leftover(
                        hive,
                        path,
                        view32,
                        Evidence::Likely,
                        "Settings key named after the app",
                    ));
                }
            }
        }
    }
    found
}

fn key_leftover(hive: Hive, path: String, view32: bool, evidence: Evidence, reason: &str) -> Leftover {
    Leftover {
        path: format!(r"{}\{path}", hive_label(hive, view32)),
        kind: Kind::RegistryKey,
        evidence,
        reason: reason.to_string(),
        bytes: 0,
        has_documents: false,
        item: Some(Item::Key { hive, path, view32 }),
    }
}

/// Deep scan: things elsewhere in the registry that point into the app's own
/// folders. `folders` are normalised paths; the folders themselves may be gone.
pub fn deep_leftovers(folders: &[String]) -> Vec<Leftover> {
    let mut found = Vec::new();
    if folders.is_empty() {
        return found;
    }
    let certain = |path: String, kind, reason: &str, item| Leftover {
        path,
        kind,
        evidence: Evidence::Certain,
        reason: reason.to_string(),
        bytes: 0,
        has_documents: false,
        item,
    };
    let current_version = r"Software\Microsoft\Windows\CurrentVersion";

    for (hive, view32) in [(Hive::CurrentUser, false), (Hive::LocalMachine, false), (Hive::LocalMachine, true)] {
        let root = RegKey::predef(predef(hive));
        let label = hive_label(hive, view32);

        // Programs that start with Windows.
        for run in ["Run", "RunOnce"] {
            let path = format!(r"{current_version}\{run}");
            let Ok(key) = root.open_subkey_with_flags(&path, KEY_READ | view(view32)) else {
                continue;
            };
            for (name, _) in key.enum_values().flatten() {
                if key.get_value::<String, _>(&name).is_ok_and(|command| mentions(&command, folders)) {
                    let item = Item::Value {
                        hive,
                        path: path.clone(),
                        view32,
                        name: name.clone(),
                    };
                    found.push(certain(
                        format!(r"{label}\{path} → {name}"),
                        Kind::RegistryValue,
                        "Starts with Windows and points into the app's folder",
                        Some(item),
                    ));
                }
            }
        }
        // "App Paths" lets Windows find a program by its file name.
        let app_paths = format!(r"{current_version}\App Paths");
        if let Ok(key) = root.open_subkey_with_flags(&app_paths, KEY_READ | view(view32)) {
            for name in key.enum_keys().flatten() {
                let target = key
                    .open_subkey_with_flags(&name, KEY_READ | view(view32))
                    .and_then(|k| k.get_value::<String, _>(""));
                if target.is_ok_and(|target| mentions(&target, folders)) {
                    let reason = "Program registration pointing into the app's folder";
                    found.push(key_leftover(
                        hive,
                        format!(r"{app_paths}\{name}"),
                        view32,
                        Evidence::Certain,
                        reason,
                    ));
                }
            }
        }
    }

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    // Windows services whose program lives in the app's folder.
    if let Ok(key) = hklm.open_subkey_with_flags(r"SYSTEM\CurrentControlSet\Services", KEY_READ) {
        for name in key.enum_keys().flatten() {
            let image = key
                .open_subkey_with_flags(&name, KEY_READ)
                .and_then(|k| k.get_value::<String, _>("ImagePath"));
            if image.is_ok_and(|image| mentions(&image, folders)) {
                let reason = "Windows service whose program is in the app's folder";
                found.push(certain(format!("Service: {name}"), Kind::Service, reason, None));
            }
        }
    }

    // Firewall rules written for a program in the app's folder.
    let rules = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules";
    if let Ok(key) = hklm.open_subkey_with_flags(rules, KEY_READ) {
        for (id, _) in key.enum_values().flatten() {
            let Ok(rule) = key.get_value::<String, _>(&id) else {
                continue;
            };
            if mentions(&rule, folders) {
                // A rule reads "v2.30|Action=Allow|...|Name=AnyDesk|"; show the name people know.
                let name = rule.split('|').find_map(|part| part.strip_prefix("Name=")).unwrap_or(&id);
                let direction = if rule.contains("|Dir=Out|") { "outgoing" } else { "incoming" };
                let reason = "Firewall rule for a program in the app's folder";
                found.push(certain(
                    format!("Firewall rule: {name} ({direction})"),
                    Kind::RegistryValue,
                    reason,
                    None,
                ));
            }
        }
    }

    // Scheduled tasks: the action is stored as UTF-16 text inside a binary value.
    let tasks = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tasks";
    if let Ok(key) = hklm.open_subkey_with_flags(tasks, KEY_READ) {
        for id in key.enum_keys().flatten() {
            let Ok(task) = key.open_subkey_with_flags(&id, KEY_READ) else {
                continue;
            };
            let Ok(actions) = task.get_raw_value("Actions") else {
                continue;
            };
            let wide: Vec<u16> = actions.bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
            if mentions(&String::from_utf16_lossy(&wide), folders) {
                let name = task.get_value::<String, _>("Path").unwrap_or(id);
                let reason = "Scheduled task that runs a program in the app's folder";
                found.push(certain(format!("Scheduled task: {name}"), Kind::ScheduledTask, reason, None));
            }
        }
    }

    // PATH entries, for the user and for the machine.
    let environments = [
        (Hive::CurrentUser, "your PATH", "Environment"),
        (
            Hive::LocalMachine,
            "the system PATH",
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        ),
    ];
    for (hive, label, path) in environments {
        let key = RegKey::predef(predef(hive)).open_subkey_with_flags(path, KEY_READ);
        let Ok(value) = key.and_then(|k| k.get_value::<String, _>("Path")) else {
            continue;
        };
        for entry in value.split(';').filter(|entry| mentions(entry, folders)) {
            let reason = "PATH entry pointing into the app's folder";
            found.push(certain(format!("{entry} (in {label})"), Kind::PathEntry, reason, None));
        }
    }
    found
}

fn predef(hive: Hive) -> winreg::HKEY {
    match hive {
        Hive::CurrentUser => winreg::enums::HKEY_CURRENT_USER,
        Hive::LocalMachine => HKEY_LOCAL_MACHINE,
        Hive::Users => HKEY_USERS,
    }
}

fn hive_label(hive: Hive, view32: bool) -> &'static str {
    match (hive, view32) {
        (Hive::CurrentUser, _) => "HKEY_CURRENT_USER",
        (Hive::Users, _) => "HKEY_USERS",
        (Hive::LocalMachine, false) => "HKEY_LOCAL_MACHINE",
        (Hive::LocalMachine, true) => "HKEY_LOCAL_MACHINE (32-bit)",
    }
}

fn view(view32: bool) -> u32 {
    if view32 { KEY_WOW64_32KEY } else { KEY_WOW64_64KEY }
}

/// The real registry, for quarantine.
pub struct RealKeys;

impl Keys for RealKeys {
    fn key_exists(&self, hive: Hive, path: &str, view32: bool) -> bool {
        // One that may not be read is there all the same.
        !RegKey::predef(predef(hive))
            .open_subkey_with_flags(path, KEY_READ | view(view32))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    }

    /// With Windows' own `reg export`, so the file is one people know.
    fn save_key(&self, hive: Hive, path: &str, view32: bool, file: &str) -> Result<(), String> {
        let full = format!(r"{}\{path}", hive_label(hive, false));
        reg(&["export", &full, file, "/y", if view32 { "/reg:32" } else { "/reg:64" }])
    }

    fn delete_key(&self, hive: Hive, path: &str, view32: bool) -> Result<(), String> {
        let (parent, leaf) = path.rsplit_once('\\').ok_or("Not a removable key")?;
        RegKey::predef(predef(hive))
            .open_subkey_with_flags(parent, KEY_READ | KEY_WRITE | view(view32))
            .and_then(|parent| parent.delete_subkey_all(leaf))
            .map_err(|e| denied(&e, "remove the key"))
    }

    fn load_key(&self, view32: bool, file: &str) -> Result<(), String> {
        reg(&["import", file, if view32 { "/reg:32" } else { "/reg:64" }])
    }

    fn read_value(&self, hive: Hive, path: &str, view32: bool, name: &str) -> Result<Option<String>, String> {
        let value = RegKey::predef(predef(hive))
            .open_subkey_with_flags(path, KEY_READ | view(view32))
            .and_then(|key| key.get_raw_value(name));
        match value {
            Ok(v) => {
                let hex: String = v.bytes.iter().map(|b| format!("{b:02x}")).collect();
                Ok(Some(format!("{}:{hex}", v.vtype.clone() as u32)))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(denied(&e, "read the value")),
        }
    }

    fn write_value(&self, hive: Hive, path: &str, view32: bool, name: &str, saved: &str) -> Result<(), String> {
        let broken = || "The saved value is unreadable".to_string();
        let (kind, hex) = saved.split_once(':').ok_or_else(broken)?;
        let bytes: Option<Vec<u8>> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok())
            .collect();
        let vtype = match kind.parse::<u32>().map_err(|_| broken())? {
            0 => winreg::enums::REG_NONE,
            1 => winreg::enums::REG_SZ,
            2 => winreg::enums::REG_EXPAND_SZ,
            3 => winreg::enums::REG_BINARY,
            4 => winreg::enums::REG_DWORD,
            7 => winreg::enums::REG_MULTI_SZ,
            11 => winreg::enums::REG_QWORD,
            _ => return Err("The saved value has a type PC Tools does not restore".into()),
        };
        let value = winreg::RegValue {
            bytes: bytes.ok_or_else(broken)?.into(),
            vtype,
        };
        RegKey::predef(predef(hive))
            .open_subkey_with_flags(path, KEY_WRITE | view(view32))
            .and_then(|key| key.set_raw_value(name, &value))
            .map_err(|e| denied(&e, "write the value back"))
    }

    fn delete_value(&self, hive: Hive, path: &str, view32: bool, name: &str) -> Result<(), String> {
        RegKey::predef(predef(hive))
            .open_subkey_with_flags(path, KEY_WRITE | view(view32))
            .and_then(|key| key.delete_value(name))
            .map_err(|e| denied(&e, "remove the value"))
    }
}

fn denied(error: &std::io::Error, action: &str) -> String {
    if error.kind() == std::io::ErrorKind::PermissionDenied {
        format!("Access denied. Administrator rights are needed to {action}.")
    } else {
        format!("Could not {action}: {error}")
    }
}

fn reg(args: &[&str]) -> Result<(), String> {
    let out = crate::process::run_hidden("reg.exe", args, std::time::Duration::from_secs(60))?;
    match out.code {
        Some(0) => Ok(()),
        // reg.exe says "Access is denied" in the display language, so what
        // happened is asked of the key itself by the delete that follows.
        _ => Err(out.stdout.trim().to_string()),
    }
}

fn read(root: &RegKey, path: &str, view: u32, source: &Source) -> Vec<Program> {
    let Ok(uninstall) = root.open_subkey_with_flags(path, KEY_READ | view) else {
        return Vec::new();
    };
    uninstall
        .enum_keys()
        .flatten()
        .filter_map(|name| {
            let key = uninstall.open_subkey_with_flags(&name, KEY_READ | view).ok()?;
            entry(name, &key, source)
        })
        .collect()
}

fn entry(key_name: String, key: &RegKey, source: &Source) -> Option<Program> {
    let text = |value: &str| {
        key.get_raw_value(value)
            .ok()
            .and_then(|v| {
                let text = <String as winreg::types::FromRegValue>::from_reg_value(&v).ok()?;
                Some(if v.vtype == winreg::enums::REG_EXPAND_SZ {
                    expand(&text)
                } else {
                    text
                })
            })
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let flag = |value: &str| key.get_value::<u32, _>(value).is_ok_and(|v| v != 0);

    // Entries without a display name are never shown by Windows either.
    let name = text("DisplayName")?;
    let uninstall_string = text("UninstallString");
    let is_update = text("ReleaseType").is_some_and(|t| t.contains("Update") || t.contains("Hotfix"));
    let installed = text("InstallDate").and_then(|raw| install_date(&raw)).or_else(|| last_write(key));

    let installer = installer(&key_name, flag("WindowsInstaller"), uninstall_string.as_deref());
    let install_location = text("InstallLocation");
    let broken = installer == Installer::Unknown
        && missing(uninstall_string.as_deref().and_then(split_command).map(|(program, _)| program))
        && missing(install_location.clone());

    Some(Program {
        name,
        version: text("DisplayVersion"),
        publisher: text("Publisher"),
        source: source.clone(),
        install_location,
        quiet_uninstall_string: text("QuietUninstallString"),
        icon: text("DisplayIcon"),
        estimated_size_kib: key.get_value("EstimatedSize").ok(),
        installed,
        installer,
        hidden: flag("SystemComponent") || text("ParentKeyName").is_some() || is_update,
        no_remove: flag("NoRemove"),
        broken,
        uninstall_string,
        key: key_name,
    })
}

/// Fills in `%ProgramFiles%` and the like.
fn expand(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('%') else { break };
        out.push_str(&rest[..start]);
        match std::env::var(&after[..end]) {
            Ok(value) => out.push_str(&value),
            Err(_) => out.push_str(&rest[start..start + end + 2]),
        }
        rest = &after[end + 1..];
    }
    out + rest
}

fn last_write(key: &RegKey) -> Option<chrono::NaiveDate> {
    let time = key.query_info().ok()?.get_last_write_time_system();
    chrono::NaiveDate::from_ymd_opt(time.wYear.into(), time.wMonth.into(), time.wDay.into())
}

/// True when the path is absent or no longer exists. Paths with unexpanded
/// variables or no drive letter cannot be judged and count as present.
fn missing(path: Option<String>) -> bool {
    match path {
        None => true,
        Some(p) if p.contains('%') || !p.contains(":\\") => false,
        Some(p) => !std::path::Path::new(&p).exists(),
    }
}

/// Registry classes left behind by an app: COM components loaded from its
/// folder, right-click menu handlers and approvals for those components, file
/// types that open with it, and its "Open with" registration. All are marked
/// Likely, so they are offered but never pre-ticked.
pub fn class_leftovers(folders: &[String]) -> Vec<Leftover> {
    let mut found = Vec::new();
    if folders.is_empty() {
        return found;
    }
    let read = |key: &RegKey, path: &str, view32: bool| -> Option<String> {
        key.open_subkey_with_flags(path, KEY_READ | view(view32))
            .ok()?
            .get_value::<String, _>("")
            .ok()
    };
    let likely = |hive, path: String, view32, reason: &str| key_leftover(hive, path, view32, Evidence::Likely, reason);
    let mut components: Vec<String> = Vec::new();
    let mut progids: Vec<String> = Vec::new();

    for (hive, view32) in [(Hive::CurrentUser, false), (Hive::LocalMachine, false), (Hive::LocalMachine, true)] {
        let root = RegKey::predef(predef(hive));
        let Ok(classes) = root.open_subkey_with_flags(r"Software\Classes", KEY_READ | view(view32)) else {
            continue;
        };
        // COM components whose code lives in the app's folder.
        if let Ok(clsid) = classes.open_subkey_with_flags("CLSID", KEY_READ | view(view32)) {
            for guid in clsid.enum_keys().flatten() {
                let server = ["InprocServer32", "LocalServer32"]
                    .iter()
                    .find_map(|s| read(&clsid, &format!(r"{guid}\{s}"), view32));
                if server.is_some_and(|s| mentions(&s, folders)) {
                    found.push(likely(
                        hive,
                        format!(r"Software\Classes\CLSID\{guid}"),
                        view32,
                        "Component that loads from the app's folder",
                    ));
                    components.push(guid.to_lowercase());
                }
            }
        }
        // ProgIDs and "Open with" entries; the class root is shared between
        // the 32- and 64-bit views, so it is read once.
        if view32 {
            continue;
        }
        for name in classes.enum_keys().flatten() {
            if name.eq_ignore_ascii_case("Applications") {
                let Ok(apps) = classes.open_subkey_with_flags("Applications", KEY_READ) else {
                    continue;
                };
                for exe in apps.enum_keys().flatten() {
                    if read(&apps, &format!(r"{exe}\shell\open\command"), false).is_some_and(|c| mentions(&c, folders)) {
                        found.push(likely(
                            hive,
                            format!(r"Software\Classes\Applications\{exe}"),
                            false,
                            "“Open with” entry for a program in the app's folder",
                        ));
                    }
                }
                continue;
            }
            if shared_class(&name) {
                continue;
            }
            if read(&classes, &format!(r"{name}\shell\open\command"), false).is_some_and(|c| mentions(&c, folders)) {
                found.push(likely(
                    hive,
                    format!(r"Software\Classes\{name}"),
                    false,
                    "File type that opens with the app",
                ));
                progids.push(name.to_lowercase());
            }
        }
    }

    // Right-click menu handlers and shell approvals that name those components.
    if !components.is_empty() {
        let handler_roots = ["*", "Directory", r"Directory\Background", "Folder", "Drive", "AllFilesystemObjects"];
        for (hive, view32) in [(Hive::CurrentUser, false), (Hive::LocalMachine, false)] {
            let root = RegKey::predef(predef(hive));
            for base in handler_roots {
                for kind in ["ContextMenuHandlers", "DragDropHandlers", "PropertySheetHandlers"] {
                    let path = format!(r"Software\Classes\{base}\shellex\{kind}");
                    let Ok(key) = root.open_subkey_with_flags(&path, KEY_READ) else {
                        continue;
                    };
                    for name in key.enum_keys().flatten() {
                        let target = read(&key, &name, view32).unwrap_or_default().to_lowercase();
                        if components.contains(&target) || components.contains(&name.to_lowercase()) {
                            found.push(likely(
                                hive,
                                format!(r"{path}\{name}"),
                                view32,
                                "Right-click menu entry for the app's component",
                            ));
                        }
                    }
                }
            }
            let approved = r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved";
            if let Ok(key) = root.open_subkey_with_flags(approved, KEY_READ) {
                for (name, _) in key.enum_values().flatten() {
                    if components.contains(&name.to_lowercase()) {
                        found.push(Leftover {
                            path: format!(r"{}\{approved} → {name}", hive_label(hive, false)),
                            kind: Kind::RegistryValue,
                            evidence: Evidence::Likely,
                            reason: "Shell approval for the app's component".into(),
                            bytes: 0,
                            has_documents: false,
                            item: Some(Item::Value {
                                hive,
                                path: approved.into(),
                                view32: false,
                                name,
                            }),
                        });
                    }
                }
            }
        }
    }

    // File extensions that list one of those file types under "Open with".
    if !progids.is_empty() {
        for hive in [Hive::CurrentUser, Hive::LocalMachine] {
            let root = RegKey::predef(predef(hive));
            let Ok(classes) = root.open_subkey_with_flags(r"Software\Classes", KEY_READ) else {
                continue;
            };
            for ext in classes.enum_keys().flatten().filter(|n| n.starts_with('.')) {
                let path = format!(r"Software\Classes\{ext}\OpenWithProgids");
                let Ok(key) = root.open_subkey_with_flags(&path, KEY_READ) else {
                    continue;
                };
                for (name, _) in key.enum_values().flatten() {
                    if progids.contains(&name.to_lowercase()) {
                        found.push(Leftover {
                            path: format!(r"{}\{path} → {name}", hive_label(hive, false)),
                            kind: Kind::RegistryValue,
                            evidence: Evidence::Likely,
                            reason: format!("Lists the app's file type for {ext} files"),
                            bytes: 0,
                            has_documents: false,
                            item: Some(Item::Value {
                                hive,
                                path: path.clone(),
                                view32: false,
                                name,
                            }),
                        });
                    }
                }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|l| seen.insert(l.path.to_lowercase()));
    found
}
