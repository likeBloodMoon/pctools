//! Technician mode: notices that PC Tools runs from a stick, and sets one up.

use std::path::{Path, PathBuf};

use pctools_core::technician::{MARKER, Stick, pc_folder};

/// The programs a stick carries.
const PROGRAMS: [&str; 2] = ["pctools", "pctools-cli"];

/// Switches to the stick when the folder `PC Tools data` is beside this
/// program. Must run before anything reads or writes a file. An error means
/// the stick can't be written to; nothing goes to the PC instead.
pub fn start() -> Result<(), String> {
    let Some(root) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(MARKER)))
        .filter(|d| d.is_dir())
    else {
        return Ok(());
    };
    let name = std::env::var("COMPUTERNAME").unwrap_or_default();
    let this_pc = root.join("PCs").join(pc_folder(&name, &machine_id()));
    pctools_core::use_stick(Stick {
        root,
        this_pc: this_pc.clone(),
    });
    // Creating a folder that is there already succeeds on a stick that is
    // write-protected or full, so write for real.
    let probe = this_pc.join(".write-test");
    std::fs::create_dir_all(&this_pc)
        .and_then(|()| std::fs::write(&probe, b"x"))
        .and_then(|()| std::fs::remove_file(&probe))
        .map_err(|e| format!("The stick can't be written to, so nothing is saved: {e}"))
}

/// What tells two PCs with the same name apart. Only a hash of it is used.
fn machine_id() -> String {
    #[cfg(windows)]
    {
        winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Cryptography")
            .and_then(|k| k.get_value("MachineGuid"))
            .unwrap_or_default()
    }
    #[cfg(not(windows))]
    String::new()
}

/// Copies PC Tools into `folder` and makes it run in technician mode there.
/// Reports already on the stick stay. Returns the folder.
pub fn set_up(folder: &Path) -> Result<PathBuf, String> {
    let here = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
        .ok_or("this program's folder could not be found")?;
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let same = |a: &Path, b: &Path| matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b);
    if same(&here, folder) {
        return Err("PC Tools runs from that folder; choose the stick, or a folder on it".into());
    }
    let mut copied = 0;
    for name in PROGRAMS.map(|p| format!("{p}{}", std::env::consts::EXE_SUFFIX)) {
        let from = here.join(&name);
        if from.is_file() {
            std::fs::copy(&from, folder.join(&name)).map_err(|e| format!("could not copy {name}: {e}"))?;
            copied += 1;
        }
    }
    if copied == 0 {
        return Err(format!("no PC Tools programs were found in {}", here.display()));
    }
    std::fs::create_dir_all(folder.join(MARKER)).map_err(|e| format!("could not make {MARKER}: {e}"))?;
    Ok(folder.to_path_buf())
}
