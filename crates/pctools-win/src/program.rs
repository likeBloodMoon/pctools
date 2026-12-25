//! Reading an old program's file, and whether this PC has what it needs.

use std::path::{Path, PathBuf};

use pctools_core::exe::{self, Kind};
use pctools_core::guide::ProgramReading;

/// Reads `path` without running it. Text pasted from Explorer's "Copy as
/// path" comes in quotes.
pub fn read(path: &str) -> Result<ProgramReading, String> {
    let path = PathBuf::from(path.trim().trim_matches('"').trim());
    if path.is_dir() {
        return Err("That is a folder. Give the .exe inside it that doesn't start.".into());
    }
    let mut file = std::fs::File::open(&path).map_err(|e| format!("{} can't be read: {e}", path.display()))?;
    let needs = exe::needs(&mut file)?;
    let mut config = path.clone().into_os_string();
    config.push(".config");
    let accepts_net4 = std::fs::read_to_string(config).is_ok_and(|c| exe::accepts_net4(&c));
    let windows = windows_kind();
    let missing = missing(&needs.dlls, needs.kind, windows, &path);
    let (net35, directplay) = installed();
    Ok(ProgramReading {
        name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        needs,
        missing,
        accepts_net4,
        windows,
        net35,
        directplay,
    })
}

fn windows_kind() -> Kind {
    #[cfg(windows)]
    return crate::windows::native_kind();
    #[cfg(not(windows))]
    Kind::X64
}

/// Whether .NET Framework 3.5 and DirectPlay are here.
fn installed() -> (Option<bool>, Option<bool>) {
    use pctools_core::classic::{State, component_state};
    use pctools_core::tweaks::{Hive, Registry, Value};
    let net35 = crate::WinRegistry
        .get(Hive::Machine, r"SOFTWARE\Microsoft\NET Framework Setup\NDP\v3.5", "Install")
        .ok()
        .map(|v| v == Some(Value::Dword(1)));
    #[cfg(windows)]
    let features = crate::windows::features().unwrap_or_default();
    #[cfg(not(windows))]
    let features: Vec<pctools_core::dism_table::Row> = Vec::new();
    let directplay = features
        .iter()
        .find(|f| f.name == "DirectPlay")
        .map(|f| component_state(&f.state) == State::Here);
    (net35, directplay)
}

/// The DLLs Windows wouldn't find, looking where it looks.
fn missing(dlls: &[String], program: Kind, windows: Kind, exe: &Path) -> Vec<String> {
    let Some(root) = std::env::var_os("SystemRoot").map(PathBuf::from) else {
        return Vec::new();
    };
    let own = if program == Kind::X86 && windows != Kind::X86 {
        "SysWOW64"
    } else {
        "System32"
    };
    let mut dirs: Vec<PathBuf> = exe.parent().map(Path::to_path_buf).into_iter().collect();
    dirs.extend([root.join(own), root.join("System"), root.clone()]);
    dirs.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
    dlls.iter()
        // Names Windows answers itself, whatever files there are.
        .filter(|d| !d.starts_with("api-ms-") && !d.starts_with("ext-ms-"))
        .filter(|d| !dirs.iter().any(|dir| dir.join(d).is_file()))
        .filter(|d| !side_by_side(d, program, &root))
        .cloned()
        .collect()
}

/// Visual C++ 2005 and 2008 keep their files in WinSxS, a folder per version.
fn side_by_side(dll: &str, program: Kind, root: &Path) -> bool {
    let stem = dll.trim_end_matches(".dll");
    let Some(version) = ["80", "90"].into_iter().find(|v| stem.trim_end_matches(['u', 'd']).ends_with(v)) else {
        return false;
    };
    let family = match stem {
        s if s.starts_with("msvc") => "crt",
        s if s.starts_with("mfc") => "mfc",
        s if s.starts_with("atl") => "atl",
        s if s.starts_with("vcomp") => "openmp",
        _ => return false,
    };
    let arch = if program == Kind::X64 { "amd64" } else { "x86" };
    let prefix = format!("{arch}_microsoft.vc{version}.{family}_");
    std::fs::read_dir(root.join("WinSxS"))
        .into_iter()
        .flatten()
        .flatten()
        .any(|d| d.file_name().to_string_lossy().to_ascii_lowercase().starts_with(&prefix))
}
