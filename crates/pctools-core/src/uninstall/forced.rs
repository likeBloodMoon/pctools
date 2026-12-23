//! Forced removal: remove a program that is not in the list, or whose entry
//! is gone, starting from its folder or one of its .exe files. Nothing runs;
//! the leftover scan finds what is provably tied to the folder, and the
//! person reviews it before anything moves to quarantine.

use super::facts::Owners;
use super::leftovers::{Roots, normalize, protected};
use super::{Installer, Program, Source};

pub enum Forced {
    /// Ready for the removal screen.
    Ready(Box<Program>),
    /// A listed app lives there; remove it normally instead.
    Installed(usize),
    Refused(String),
}

/// True when the folder holds a program within two levels.
fn has_program(folder: &std::path::Path, depth: u8) -> bool {
    std::fs::read_dir(folder).into_iter().flatten().flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            depth > 0 && has_program(&path, depth - 1)
        } else {
            path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        }
    })
}

/// Turns a picked folder or .exe into an app the removal screen can handle.
pub fn prepare(picked: &str, installed: &[Program], roots: &Roots) -> Forced {
    let picked = picked.trim().trim_matches('"');
    let path = std::path::Path::new(picked);
    let folder = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        match path.parent() {
            Some(parent) => parent.to_string_lossy().into_owned(),
            None => return Forced::Refused("That file has no folder.".into()),
        }
    } else {
        picked.to_string()
    };
    // Judged and scanned by its real name: "C:\PROGRA~1" and links can
    // stand for anything.
    let folder = match std::fs::canonicalize(&folder) {
        Ok(real) => {
            let real = real.to_string_lossy().into_owned();
            real.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(real)
        }
        Err(_) => folder,
    };
    if protected(&folder, roots) {
        return Forced::Refused("That is a system or shared folder, or holds your own files. PC Tools will not remove it.".into());
    }
    let Some(normal) = normalize(&folder) else {
        return Forced::Refused("That is not a folder on this PC.".into());
    };
    if !std::path::Path::new(&folder).is_dir() {
        return Forced::Refused("That folder does not exist.".into());
    }
    if !has_program(std::path::Path::new(&folder), 2) {
        return Forced::Refused("There is no program (.exe) in that folder.".into());
    }
    // A listed app that is still installed there should be uninstalled normally.
    let owners = Owners::new(installed, roots);
    if let Some(index) = owners.of(&format!(r"{folder}\x.exe")).filter(|&i| !installed[i].broken) {
        return Forced::Installed(index);
    }

    let trimmed = folder.trim_end_matches('\\');
    let name = trimmed.rsplit('\\').next().unwrap_or(trimmed).to_string();
    // "C:\Program Files\Vendor\App": the folder above is the publisher,
    // unless it is a standard root.
    let parent = trimmed.rsplit_once('\\').map(|(p, _)| p.to_string()).unwrap_or_default();
    let publisher = (!protected(&parent, roots))
        .then(|| parent.rsplit('\\').next().map(str::to_string))
        .flatten()
        .filter(|p| !p.is_empty());
    let for_everyone = roots
        .program_files
        .iter()
        .filter_map(|p| normalize(p))
        .any(|p| normal.starts_with(&p));
    Forced::Ready(Box::new(Program {
        name,
        version: None,
        publisher,
        source: if for_everyone {
            Source::Machine64
        } else {
            Source::User {
                sid: String::new(),
                name: "you".into(),
                current: true,
            }
        },
        key: format!("forced:{normal}"),
        install_location: Some(folder),
        uninstall_string: None,
        quiet_uninstall_string: None,
        icon: None,
        estimated_size_kib: None,
        installed: None,
        installer: Installer::Unknown,
        hidden: false,
        no_remove: false,
        broken: true,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots(base: &str) -> Roots {
        Roots {
            windows: format!(r"{base}\Windows"),
            program_files: vec![format!(r"{base}\Program Files")],
            program_data: format!(r"{base}\ProgramData"),
            profile: format!(r"{base}\Users\me"),
            roaming: format!(r"{base}\Users\me\AppData\Roaming"),
            local: format!(r"{base}\Users\me\AppData\Local"),
            personal: Vec::new(),
        }
    }

    #[test]
    fn refuses_broad_and_missing_folders() {
        let r = roots(r"C:");
        for picked in [
            r"C:\",
            r"C:\Windows\System32",
            r"C:\Program Files",
            r"C:\Users\me\Documents",
            r"C:\Program Files\Common Files",
        ] {
            assert!(matches!(prepare(picked, &[], &r), Forced::Refused(_)), "{picked}");
        }
        assert!(matches!(prepare(r"C:\Nowhere\Gone", &[], &r), Forced::Refused(_)));
    }

    #[cfg(windows)]
    #[test]
    fn builds_an_entry_free_app_from_a_folder() {
        let dir = std::env::temp_dir().join("pctools-forced-test").join("Acme").join("Tool");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tool.exe"), b"MZ").unwrap();
        let picked = dir.join("tool.exe").to_string_lossy().into_owned();
        match prepare(&picked, &[], &Roots::from_env()) {
            Forced::Ready(app) => {
                assert_eq!(app.name, "Tool");
                assert!(app.broken);
                assert_eq!(super::super::plan::plan(&app, true, false), super::super::plan::Plan::EntryOnly);
            }
            _ => panic!("expected a ready app"),
        }
        std::fs::remove_dir_all(std::env::temp_dir().join("pctools-forced-test")).unwrap();
    }
}
