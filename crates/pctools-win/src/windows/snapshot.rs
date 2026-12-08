//! Takes a snapshot of how this PC is set up. Everything here only reads.

use std::time::Duration;

use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY};

use pctools_core::profiles::csv_fields;
use pctools_core::snapshot::{Item, Kind, Snapshot};

use super::startup::startup_items;

type Items = Vec<Item>;
/// Reads one part into the list; false when it couldn't be read.
type Reader = fn(&mut Items) -> bool;

fn item(kind: Kind, key: impl Into<String>, value: impl Into<String>) -> Item {
    Item {
        kind,
        key: key.into(),
        value: value.into(),
    }
}

pub fn take() -> Snapshot {
    let mut items = Vec::new();
    let mut unread = Vec::new();
    let parts: [(Kind, Reader); 8] = [
        (Kind::Autostart, autostarts),
        (Kind::Service, services),
        (Kind::Task, tasks),
        (Kind::Program, programs),
        (Kind::App, apps),
        (Kind::Network, network),
        (Kind::Hook, hooks),
        (Kind::Certificate, certificates),
    ];
    // The parts are independent; read them at the same time.
    std::thread::scope(|s| {
        let handles: Vec<_> = parts
            .iter()
            .map(|(kind, read)| {
                s.spawn(move || {
                    let mut found = Vec::new();
                    let ok = read(&mut found);
                    (*kind, ok, found)
                })
            })
            .collect();
        for h in handles {
            if let Ok((kind, ok, found)) = h.join() {
                if ok {
                    items.extend(found);
                } else {
                    unread.push(kind);
                    // Services and drivers are read together.
                    if kind == Kind::Service {
                        unread.push(Kind::Driver);
                    }
                }
            }
        }
    });
    items.sort_by(|a, b| (a.kind, &a.key).cmp(&(b.kind, &b.key)));
    Snapshot {
        taken: chrono::Local::now(),
        computer: std::env::var("COMPUTERNAME").unwrap_or_default(),
        version: pctools_core::VERSION.to_string(),
        items,
        unread,
    }
}

fn autostarts(out: &mut Items) -> bool {
    let Ok(list) = startup_items() else { return false };
    for i in list {
        let state = if i.enabled { "on" } else { "off" };
        out.push(item(
            Kind::Autostart,
            format!("{} ({})", i.name, i.scope),
            format!("{state}: {}", i.command),
        ));
    }
    true
}

/// Services and drivers, from their registry keys: fast, and it includes
/// drivers that aren't loaded.
fn services(out: &mut Items) -> bool {
    let Ok(root) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SYSTEM\CurrentControlSet\Services") else {
        return false;
    };
    for name in root.enum_keys().flatten() {
        let Ok(k) = root.open_subkey(&name) else { continue };
        let Ok(kind) = k.get_value::<u32, _>("Type") else { continue };
        // Per-user service copies get a new name at every sign-in.
        if kind & 0x80 != 0 {
            continue;
        }
        let start = match k.get_value::<u32, _>("Start").unwrap_or(3) {
            0 => "boot",
            1 => "system",
            2 if k.get_value::<u32, _>("DelayedAutostart").unwrap_or(0) == 1 => "automatic (delayed)",
            2 => "automatic",
            3 => "manual",
            4 => "disabled",
            _ => "other",
        };
        let image: String = k.get_value("ImagePath").unwrap_or_default();
        let kind = if kind & 0x3 != 0 { Kind::Driver } else { Kind::Service };
        out.push(item(kind, name, format!("{start}: {}", image.trim())));
    }
    true
}

fn tasks(out: &mut Items) -> bool {
    let Ok(o) = crate::process::run_hidden("schtasks.exe", &["/Query", "/FO", "CSV", "/V", "/NH"], Duration::from_secs(60)) else {
        return false;
    };
    if o.code != Some(0) {
        return false;
    }
    let mut seen = std::collections::BTreeSet::new();
    for line in o.stdout.lines() {
        let f = csv_fields(line.trim());
        // host, name, next run, status, logon mode, last run, last result,
        // author, task to run: the same columns in every language.
        if f.len() < 9 || !f[1].starts_with('\\') || !seen.insert(f[1].clone()) {
            continue;
        }
        out.push(item(Kind::Task, f[1].clone(), f[8].trim()));
    }
    true
}

fn programs(out: &mut Items) -> bool {
    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    let roots = [
        RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(UNINSTALL, KEY_READ),
        RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(UNINSTALL, KEY_READ | KEY_WOW64_32KEY),
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(UNINSTALL, KEY_READ),
    ];
    let mut any = false;
    for root in roots.into_iter().flatten() {
        any = true;
        for sub in root.enum_keys().flatten() {
            let Ok(k) = root.open_subkey(&sub) else { continue };
            let Ok(name) = k.get_value::<String, _>("DisplayName") else {
                continue;
            };
            // Updates and parts of other programs list themselves too.
            if k.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1 || k.get_value::<String, _>("ParentKeyName").is_ok() {
                continue;
            }
            let version: String = k.get_value("DisplayVersion").unwrap_or_default();
            out.push(item(Kind::Program, name, version));
        }
    }
    any
}

fn apps(out: &mut Items) -> bool {
    use windows::Management::Deployment::PackageManager;
    let run = || -> windows::core::Result<Items> {
        let mut found = Vec::new();
        for p in PackageManager::new()?.FindPackagesByUserSecurityId(&windows::core::HSTRING::new())? {
            if p.IsFramework().unwrap_or(true) || p.IsResourcePackage().unwrap_or(true) {
                continue;
            }
            let id = p.Id()?;
            let v = id.Version()?;
            found.push(item(
                Kind::App,
                id.Name()?.to_string(),
                format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision),
            ));
        }
        Ok(found)
    };
    match run() {
        Ok(found) => {
            out.extend(found);
            true
        }
        Err(_) => false,
    }
}

fn network(out: &mut Items) -> bool {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(k) = hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings") {
        let on = k.get_value::<u32, _>("ProxyEnable").unwrap_or(0) == 1;
        let server: String = k.get_value("ProxyServer").unwrap_or_default();
        out.push(item(Kind::Network, "Proxy", if on { server } else { "off".into() }));
        let pac: String = k.get_value("AutoConfigURL").unwrap_or_default();
        out.push(item(
            Kind::Network,
            "Proxy script",
            if pac.is_empty() { "none".into() } else { pac },
        ));
    }
    // DNS servers set by hand, per network adapter.
    if let Ok(ifs) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces") {
        for g in ifs.enum_keys().flatten() {
            let servers: String = ifs.open_subkey(&g).and_then(|k| k.get_value("NameServer")).unwrap_or_default();
            if !servers.trim().is_empty() {
                out.push(item(Kind::Network, format!("DNS servers {g}"), servers));
            }
        }
    }
    let hosts = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join(r"System32\drivers\etc\hosts");
    if let Ok(text) = std::fs::read_to_string(hosts) {
        for line in text
            .lines()
            .map(|l| l.split('#').next().unwrap_or("").trim())
            .filter(|l| !l.is_empty())
        {
            let mut parts = line.split_whitespace();
            let (Some(ip), names) = (parts.next(), parts.collect::<Vec<_>>().join(" ")) else {
                continue;
            };
            out.push(item(Kind::Network, format!("hosts: {names}"), ip));
        }
    }
    true
}

fn hooks(out: &mut Items) -> bool {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    const IFEO: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
    if let Ok(ifeo) = hklm.open_subkey(IFEO) {
        for exe in ifeo.enum_keys().flatten() {
            if let Ok(d) = ifeo.open_subkey(&exe).and_then(|k| k.get_value::<String, _>("Debugger")) {
                out.push(item(Kind::Hook, format!("Runs instead of {exe}"), d));
            }
        }
    }
    if let Ok(w) = hklm.open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon") {
        for name in ["Shell", "Userinit"] {
            out.push(item(
                Kind::Hook,
                format!("Sign-in {name}"),
                w.get_value::<String, _>(name).unwrap_or_default(),
            ));
        }
    }
    for (path, label) in [
        (
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Windows",
            "DLLs loaded into every app",
        ),
        (
            r"SOFTWARE\WOW6432Node\Microsoft\Windows NT\CurrentVersion\Windows",
            "DLLs loaded into every 32-bit app",
        ),
    ] {
        if let Ok(k) = hklm.open_subkey(path) {
            let on = k.get_value::<u32, _>("LoadAppInit_DLLs").unwrap_or(0) == 1;
            let dlls: String = k.get_value("AppInit_DLLs").unwrap_or_default();
            out.push(item(
                Kind::Hook,
                label,
                if on && !dlls.trim().is_empty() { dlls } else { "none".into() },
            ));
        }
    }
    // Commands WMI runs when something happens: a known hiding place.
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Consumer {
        name: String,
        command_line_template: Option<String>,
    }
    match super::query_in::<Consumer>(
        "ROOT\\subscription",
        "SELECT Name, CommandLineTemplate FROM CommandLineEventConsumer",
    ) {
        Ok(list) => {
            for c in list {
                out.push(item(
                    Kind::Hook,
                    format!("WMI command: {}", c.name),
                    c.command_line_template.unwrap_or_default(),
                ));
            }
            true
        }
        // Unreadable (often for lack of admin rights): leave the whole part
        // out, so its items never look removed.
        Err(_) => false,
    }
}

fn certificates(out: &mut Items) -> bool {
    let mut any = false;
    for (root, label) in [(HKEY_LOCAL_MACHINE, "this PC"), (HKEY_CURRENT_USER, "you")] {
        let Ok(k) = RegKey::predef(root).open_subkey(r"SOFTWARE\Microsoft\SystemCertificates\ROOT\Certificates") else {
            continue;
        };
        any = true;
        for thumb in k.enum_keys().flatten() {
            out.push(item(Kind::Certificate, thumb, format!("trusted for {label}")));
        }
    }
    any
}
