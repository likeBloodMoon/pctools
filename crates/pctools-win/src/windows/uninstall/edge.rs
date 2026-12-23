//! Removing Microsoft Edge, step by step. What may go is listed in
//! [`pctools_core::uninstall::recipe`].

use std::os::windows::process::CommandExt;
use std::path::Path;
use std::time::{Duration, Instant};

use winreg::RegKey;
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY};

use pctools_core::steps::Steps;
use pctools_core::uninstall::leftovers::normalize;
use pctools_core::uninstall::quarantine::{Hive, Item, Rules, State, refused};
use pctools_core::uninstall::recipe::{EDGE_KEYS, REGISTERED};

use super::registry::RealKeys;
use super::runner;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Removes Edge. Returns the quarantine session, or None when Edge's own
/// uninstaller did it. Needs administrator rights.
pub fn force_uninstall(steps: &Steps) -> Result<Option<std::path::PathBuf>, String> {
    let x86 = std::env::var("ProgramFiles(x86)").map_err(|_| "Program Files (x86) not found")?;
    let edge = format!(r"{x86}\Microsoft\Edge");
    let application = format!(r"{edge}\Application");
    let browser = format!(r"{application}\msedge.exe");
    if !Path::new(&browser).exists() {
        steps.line(&format!("{browser} is not there; nothing to remove"));
        return Err("Edge is not installed".into());
    }

    // 1. Close Edge and its elevation service, so its files are not in use.
    close_edge(&edge, steps);
    stop_service("MicrosoftEdgeElevationService", steps);

    // 2. Edge's own uninstaller, briefly. Waiting on it can reach Windows'
    //    Restart Manager and sign the user out on 24H2 and later (AtlasOS).
    try_own_uninstaller(&application, steps);
    if !Path::new(&browser).exists() {
        steps.line("Edge's own uninstaller removed it");
        return Ok(None);
    }
    steps.line("Edge's own uninstaller did not remove it; removing the browser directly");
    close_edge(&edge, steps);

    // 3. Everything else goes into one quarantine session, folder first.
    //    If the folder cannot be moved, nothing else is touched.
    let roots = crate::uninstall::roots();
    let mut session = crate::uninstall::new_session(&roots, "Microsoft Edge")?;
    let refuse = |item: &Item| refused(item, &roots);
    let rules = Rules {
        keys: &RealKeys,
        refuse: &refuse,
    };
    let mut take = |item: Item, label: String| match session.take(item, &label, &rules) {
        Ok(()) => {
            steps.line(&format!("Moved to quarantine: {label}"));
            true
        }
        Err(reason) => {
            steps.line(&format!("Could not move {label}: {reason}"));
            false
        }
    };

    if !take(Item::Path { path: edge.clone() }, edge.clone()) {
        for (name, id) in blockers(&edge) {
            steps.line(&format!("Still running from the Edge folder: {name} (process {id})"));
        }
        return Err("The Edge folder could not be moved, so nothing else was changed".into());
    }

    for key in EDGE_KEYS {
        for view32 in [false, true] {
            // Classes is shared between the two views; one pass is enough.
            if view32 && key.starts_with(r"SOFTWARE\Classes") {
                continue;
            }
            if exists(key, view32) {
                let label = format!(r"HKEY_LOCAL_MACHINE{}\{key}", if view32 { " (32-bit)" } else { "" });
                take(
                    Item::Key {
                        hive: Hive::LocalMachine,
                        path: key.into(),
                        view32,
                    },
                    label,
                );
            }
        }
    }
    let has_value = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(REGISTERED, KEY_READ | KEY_WOW64_64KEY)
        .is_ok_and(|k| k.get_raw_value("Microsoft Edge").is_ok());
    if has_value {
        let item = Item::Value {
            hive: Hive::LocalMachine,
            path: REGISTERED.into(),
            view32: false,
            name: "Microsoft Edge".into(),
        };
        take(item, format!(r"HKEY_LOCAL_MACHINE\{REGISTERED} → Microsoft Edge"));
    }
    for shortcut in shortcuts() {
        if Path::new(&shortcut).is_file() {
            take(Item::Path { path: shortcut.clone() }, shortcut);
        }
    }

    let failed = session.entries.iter().filter(|e| matches!(e.state, State::Failed(_))).count();
    steps.line(&format!(
        "{} items in quarantine, {failed} could not be moved",
        session.entries.len() - failed
    ));
    if Path::new(&browser).exists() {
        Err("Edge is still there".into())
    } else {
        Ok(Some(session.dir))
    }
}

/// Runs `setup.exe --uninstall --system-level --force-uninstall` hidden, gives it a
/// few seconds, then stops it if it is still running.
fn try_own_uninstaller(application: &str, steps: &Steps) {
    let mut setups: Vec<std::path::PathBuf> = std::fs::read_dir(application)
        .into_iter()
        .flatten()
        .flatten()
        .map(|version| version.path().join("Installer").join("setup.exe"))
        .filter(|setup| setup.is_file())
        .collect();
    setups.sort();
    let Some(setup) = setups.pop() else {
        steps.line("Edge's own uninstaller (setup.exe) was not found");
        return;
    };
    steps.line(&format!(
        "Running Edge's own uninstaller: {} --uninstall --system-level --force-uninstall",
        setup.display()
    ));
    let child = std::process::Command::new(&setup)
        .args(["--uninstall", "--system-level", "--force-uninstall"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            steps.line(&format!("Could not start it: {e}"));
            return;
        }
    };
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            steps.line(&format!("Edge's uninstaller exited with code {}", status.code().unwrap_or(-1)));
            break;
        }
        if Instant::now() > deadline {
            steps.line("Edge's uninstaller was still running after 4 s; stopping it");
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // It may have handed over to a copy of itself.
    std::thread::sleep(Duration::from_millis(500));
    for (id, _, name) in runner::processes() {
        if name.eq_ignore_ascii_case("setup.exe")
            && runner::process_path(id).is_some_and(|path| path.to_lowercase().contains(r"\microsoft\edge\"))
        {
            steps.line(&format!("Stopping a leftover Edge setup.exe (process {id})"));
            runner::end_process(id);
        }
    }
}

/// Ends every process whose program is inside the Edge browser folder. The
/// WebView2 Runtime lives in a different folder and is never touched.
fn close_edge(edge: &str, steps: &Steps) {
    for (name, id) in blockers(edge) {
        if runner::end_process(id) {
            steps.line(&format!("Closed {name} (process {id})"));
        } else {
            steps.line(&format!("Could not close {name} (process {id})"));
        }
    }
    std::thread::sleep(Duration::from_millis(300));
}

/// Processes running from inside `folder`.
fn blockers(folder: &str) -> Vec<(String, u32)> {
    let Some(folder) = normalize(folder) else {
        return Vec::new();
    };
    runner::processes()
        .into_iter()
        .filter(|(id, _, _)| {
            runner::process_path(*id)
                .and_then(|path| normalize(&path))
                .is_some_and(|path| path.starts_with(&format!("{folder}\\")))
        })
        .map(|(id, _, name)| (name, id))
        .collect()
}

fn stop_service(name: &str, steps: &Steps) {
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let stopped = std::process::Command::new(format!(r"{system}\System32\sc.exe"))
        .args(["stop", name])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match stopped {
        Ok(out) if out.status.success() => steps.line(&format!("Stopped the {name} service")),
        _ => steps.line(&format!("The {name} service was not running")),
    }
}

fn exists(key: &str, view32: bool) -> bool {
    let view = if view32 { KEY_WOW64_32KEY } else { KEY_WOW64_64KEY };
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(key, KEY_READ | view)
        .is_ok()
}

/// "Microsoft Edge.lnk" on the desktops and in the Start menus.
fn shortcuts() -> Vec<String> {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let start_menu = r"Microsoft\Windows\Start Menu\Programs";
    [
        format!(r"{}\Desktop", var("PUBLIC")),
        format!(r"{}\Desktop", var("USERPROFILE")),
        format!(r"{}\{start_menu}", var("ProgramData")),
        format!(r"{}\{start_menu}", var("APPDATA")),
    ]
    .into_iter()
    .map(|folder| format!(r"{folder}\Microsoft Edge.lnk"))
    .collect()
}
