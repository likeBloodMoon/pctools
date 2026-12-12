//! Measures what Windows itself keeps on the system drive. Read-only.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pctools_core::action::{ActionContext, Status};
use pctools_core::format::format_bytes;
use pctools_core::winspace::{Item, Kind, WindowsSpace, parse_size, parse_storage_reserve};

use crate::dism;
use crate::process::run_hidden;

fn drive() -> String {
    format!("{}\\", std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()))
}

fn item(kind: Kind, bytes: Option<u64>, note: Option<String>) -> Item {
    Item::new(kind, bytes, note)
}

/// A system file's size. `absent` is what to say when it isn't there.
fn file(kind: Kind, path: PathBuf, absent: &str) -> Item {
    match std::fs::metadata(&path) {
        Ok(m) => item(kind, Some(m.len()), None),
        Err(e) if e.kind() == ErrorKind::NotFound => item(kind, Some(0), Some(absent.into())),
        Err(e) => item(kind, None, Some(format!("Couldn't read {}: {e}", path.display()))),
    }
}

fn restore_points(is_admin: bool, drive: &str) -> Item {
    #[cfg(windows)]
    if is_admin {
        return match crate::windows::shadow::storage(drive) {
            Ok((used, max)) => {
                let limit = max
                    .filter(|&m| m > 0 && m < u64::MAX / 2)
                    .map(|m| format!("Limit: {}.", format_bytes(m)));
                item(Kind::RestorePoints, Some(used), limit)
            }
            Err(e) => item(Kind::RestorePoints, None, Some(format!("Couldn't read: {e:#}"))),
        };
    }
    let _ = drive;
    item(
        Kind::RestorePoints,
        None,
        Some(
            if is_admin {
                "Only Windows can measure this."
            } else {
                "Needs administrator rights to measure."
            }
            .into(),
        ),
    )
}

fn reserved_storage(is_admin: bool, drive: &str) -> Item {
    if !is_admin {
        return item(Kind::ReservedStorage, None, Some("Needs administrator rights to measure.".into()));
    }
    let letter = drive.trim_end_matches('\\');
    match run_hidden("fsutil.exe", &["storagereserve", "query", letter], Duration::from_secs(20)) {
        Ok(out) => match parse_storage_reserve(&out.stdout) {
            Some(0) => item(Kind::ReservedStorage, Some(0), Some("Turned off on this PC.".into())),
            Some(n) => item(Kind::ReservedStorage, Some(n), None),
            None => item(
                Kind::ReservedStorage,
                None,
                Some("This version of Windows doesn't report it.".into()),
            ),
        },
        Err(e) => item(Kind::ReservedStorage, None, Some(format!("Couldn't read: {e}"))),
    }
}

/// Everything except the component store, which takes DISM a minute or two
/// to measure: see [`component_store`].
pub fn report(is_admin: bool) -> WindowsSpace {
    let drive = drive();
    let root = Path::new(&drive);
    let mut items = vec![
        file(
            Kind::Hibernation,
            root.join("hiberfil.sys"),
            "Hibernation and Fast Startup are off.",
        ),
        file(Kind::PageFile, root.join("pagefile.sys"), "Not on this drive."),
        file(Kind::SwapFile, root.join("swapfile.sys"), "Not on this drive."),
        restore_points(is_admin, &drive),
        reserved_storage(is_admin, &drive),
        item(
            Kind::ComponentStore,
            None,
            Some(
                if is_admin {
                    "Measure it to see; DISM takes a minute or two."
                } else {
                    "Needs administrator rights to measure."
                }
                .into(),
            ),
        ),
    ];
    // The cleanups already know where their files are and how to size them.
    let ctx = ActionContext::new(is_admin);
    let cleanups = crate::actions::registry();
    items.push(crate::actions::windows_old_item(&ctx));
    for kind in [
        Kind::UpgradeLeftovers,
        Kind::UpdateDownloads,
        Kind::DeliveryOptimization,
        Kind::CrashDumps,
    ] {
        let pctools_core::winspace::Advice::Clean(id) = kind.advice() else {
            continue;
        };
        let Some(action) = cleanups.iter().find(|a| a.id() == id) else {
            continue;
        };
        let r = action.preview(&ctx);
        // Without admin rights these can't look inside their folders, so
        // "0 B" would be a guess.
        let bytes = if r.detail == pctools_core::cleanup::NEEDS_ADMIN {
            None
        } else {
            r.freed_bytes.or_else(|| r.changes.iter().map(|c| c.bytes).sum())
        };
        // A plain "would free" adds nothing; a reason it can't be cleaned does.
        let note = (r.status != Status::Success && !r.detail.is_empty()).then(|| r.detail.clone());
        items.push(item(kind, bytes, note));
    }
    let mut space = WindowsSpace { items };
    space.sort();
    space
}

/// The component store's real size and what a cleanup could take, from
/// DISM. Administrator only; takes one to two minutes.
pub fn component_store() -> Item {
    let out = match run_hidden(
        "dism.exe",
        &["/Online", "/Cleanup-Image", "/AnalyzeComponentStore", "/English"],
        Duration::from_secs(900),
    ) {
        Ok(out) => out,
        Err(e) => return item(Kind::ComponentStore, None, Some(e)),
    };
    let (outcome, text) = dism::outcome(out.code);
    if outcome == dism::DismOutcome::Failed {
        return item(Kind::ComponentStore, None, Some(text));
    }
    let a = dism::parse_analysis(&out.stdout);
    let field = |name: &str| {
        a.fields
            .iter()
            .find(|(l, _)| l.eq_ignore_ascii_case(name))
            .and_then(|(_, v)| parse_size(v))
    };
    let mut parts = Vec::new();
    if let Some(n) = field("Shared with Windows") {
        parts.push(format!("{} is shared with Windows itself", format_bytes(n)));
    }
    if let Some(n) = field("Backups and Disabled Features") {
        parts.push(format!("{} is backups and features you don't use", format_bytes(n)));
    }
    if let Some(n) = field("Cache and Temporary Data") {
        parts.push(format!("{} is cache", format_bytes(n)));
    }
    let mut note = if parts.is_empty() {
        String::new()
    } else {
        format!("{}.", parts.join(", "))
    };
    match (a.cleanup_recommended, a.reclaimable_packages) {
        (Some(true), Some(n)) if n > 0 => note.push_str(&format!(
            " Windows recommends a cleanup: {}.",
            pctools_core::format::count(n as u64, "old package")
        )),
        (Some(false), _) => note.push_str(" Windows says no cleanup is needed."),
        _ => {}
    }
    item(
        Kind::ComponentStore,
        field("Actual Size of Component Store"),
        Some(note.trim().to_string()).filter(|n| !n.is_empty()),
    )
}
