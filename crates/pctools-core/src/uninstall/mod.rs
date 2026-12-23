//! The uninstaller: which programs are installed, how each is removed, and
//! what it leaves behind. Leftovers are moved into quarantine, never deleted,
//! and only what is provably the program's own starts out ticked.
//!
//! The Windows side (registry, processes, Store packages) is in
//! `pctools_win::uninstall`.

pub mod facts;
pub mod family;
pub mod forced;
pub mod leftovers;
pub mod plan;
pub mod quarantine;
pub mod recipe;

use chrono::NaiveDate;
use serde::Serialize;

/// Where an entry was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Source {
    /// `HKLM\...\Uninstall`, 64-bit view.
    Machine64,
    /// `HKLM\...\Uninstall`, 32-bit view.
    Machine32,
    /// `HKEY_USERS\<sid>\...\Uninstall`. `current` is the signed-in user.
    User { sid: String, name: String, current: bool },
    /// Store / MSIX package registered for the current user.
    Store,
}

/// The installer technology behind an entry, as far as it can be told
/// without opening the uninstaller file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Installer {
    /// Windows Installer; holds the product code, braces included.
    Msi(String),
    Inno,
    Msix,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct Program {
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub source: Source,
    /// Registry key name, or the package full name for Store apps.
    pub key: String,
    pub install_location: Option<String>,
    pub uninstall_string: Option<String>,
    pub quiet_uninstall_string: Option<String>,
    pub icon: Option<String>,
    /// As registered by the installer, in KiB. Often missing or wrong.
    pub estimated_size_kib: Option<u32>,
    /// `InstallDate` if it parses, otherwise the key's last-write date.
    pub installed: Option<NaiveDate>,
    pub installer: Installer,
    /// Hidden by default: system components, updates, child entries, frameworks.
    pub hidden: bool,
    /// The installer asked that the entry cannot be removed.
    pub no_remove: bool,
    /// Its uninstaller and its folder are both gone; only the entry is left.
    pub broken: bool,
}

/// The program someone means by `text`: its exact name, or else the only one
/// whose name holds it. Hidden entries have to be named exactly.
pub fn find<'a>(all: &'a [Program], text: &str) -> Result<&'a Program, String> {
    let wanted = text.trim().to_lowercase();
    let mut found: Vec<&Program> = all.iter().filter(|p| p.name.to_lowercase() == wanted).collect();
    if found.is_empty() && !wanted.is_empty() {
        found = all
            .iter()
            .filter(|p| !p.hidden && p.name.to_lowercase().contains(&wanted))
            .collect();
    }
    // The same name twice is a choice too, told apart by the registry key.
    if found.len() != 1
        && let Some(p) = all.iter().find(|p| p.key.eq_ignore_ascii_case(text.trim()))
    {
        return Ok(p);
    }
    match found[..] {
        [one] => Ok(one),
        [] => Err(format!(
            "no installed program is called '{text}' (see 'pctools-cli apps installed')"
        )),
        _ => {
            let names: Vec<String> = found.iter().map(|p| format!("{} (key {})", p.name, p.key)).collect();
            Err(format!("'{text}' could mean {}; give one full name or key", names.join(", ")))
        }
    }
}

impl Program {
    /// Whether both are the same entry on this PC.
    pub fn same(&self, other: &Program) -> bool {
        self.key == other.key && self.source == other.source
    }

    /// Its uninstaller's program file, when it isn't Windows Installer.
    pub fn uninstaller(&self) -> Option<String> {
        let (program, _) = split_command(self.uninstall_string.as_deref()?)?;
        (!program.to_ascii_lowercase().contains("msiexec")).then_some(program)
    }
}

/// Parses `InstallDate`. The documented format is `YYYYMMDD`, but installers
/// also write dashes, slashes, or plain garbage; garbage gives `None`.
pub fn install_date(raw: &str) -> Option<NaiveDate> {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if digits.len() != 8 || raw.trim().len() > 10 {
        return None;
    }
    let date = NaiveDate::parse_from_str(&digits, "%Y%m%d").ok()?;
    (1990..=2100).contains(&chrono::Datelike::year(&date)).then_some(date)
}

/// Splits a registered command line into the program and its arguments.
///
/// Handles `"C:\Program Files\App\unins000.exe" /SILENT` as well as the
/// unquoted `C:\Program Files\App\uninst.exe /S`, where the program ends at
/// the first `.exe`.
pub fn split_command(raw: &str) -> Option<(String, String)> {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix('"') {
        let end = rest.find('"')?;
        return Some((rest[..end].to_string(), rest[end + 1..].trim().to_string()));
    }
    let lower = raw.to_ascii_lowercase();
    let end = match lower.find(".exe") {
        Some(i) => i + 4,
        None => raw.find(' ').unwrap_or(raw.len()),
    };
    (end > 0).then(|| (raw[..end].to_string(), raw[end..].trim().to_string()))
}

/// True for `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
pub fn is_product_code(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 38
        && b[0] == b'{'
        && b[37] == b'}'
        && b[1..37].iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// Works out the installer technology from registry data alone.
///
/// NSIS, InstallShield and the rest need a look inside the uninstaller file
/// and stay `Unknown` here.
pub fn installer(key: &str, windows_installer: bool, uninstall_string: Option<&str>) -> Installer {
    let msiexec = uninstall_string.is_some_and(|s| s.to_ascii_lowercase().contains("msiexec"));
    if is_product_code(key) && (windows_installer || msiexec) {
        return Installer::Msi(key.to_string());
    }
    // Inno Setup always registers under "<AppId>_is1".
    if key.ends_with("_is1") {
        return Installer::Inno;
    }
    Installer::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_found_by_name_or_key() {
        let make = |name: &str, key: &str, hidden| Program {
            name: name.into(),
            version: None,
            publisher: None,
            source: Source::Machine64,
            key: key.into(),
            install_location: None,
            uninstall_string: None,
            quiet_uninstall_string: None,
            icon: None,
            estimated_size_kib: None,
            installed: None,
            installer: Installer::Unknown,
            hidden,
            no_remove: false,
            broken: false,
        };
        let all = [
            make("Paint Pro", "a", false),
            make("Paint Pro Plugins", "b", false),
            make("Twin", "c", false),
            make("Twin", "d", false),
            make("Runtime", "e", true),
        ];
        let key = |text| find(&all, text).map(|p| p.key.as_str());
        assert_eq!(key("paint pro"), Ok("a"));
        assert_eq!(key("plugins"), Ok("b"));
        assert_eq!(key("D"), Ok("d"));
        assert_eq!(key("Runtime"), Ok("e"));
        for unclear in ["paint", "twin", "runt", "nothing", " "] {
            assert!(key(unclear).is_err(), "{unclear}");
        }
    }

    #[test]
    fn install_dates() {
        let d = NaiveDate::from_ymd_opt;
        assert_eq!(install_date("20240131"), d(2024, 1, 31));
        assert_eq!(install_date("2024-01-31"), d(2024, 1, 31));
        assert_eq!(install_date("2024/01/31"), d(2024, 1, 31));
        assert_eq!(install_date(""), None);
        assert_eq!(install_date("20241301"), None);
        assert_eq!(install_date("00000000"), None);
        assert_eq!(install_date("1/31/2024 10:22:01 AM"), None);
        assert_eq!(install_date("1700000000"), None);
    }

    #[test]
    fn commands() {
        let split = |s| split_command(s).unwrap();
        assert_eq!(
            split(r#""C:\Program Files\App\unins000.exe" /SILENT"#),
            (r"C:\Program Files\App\unins000.exe".into(), "/SILENT".into())
        );
        assert_eq!(
            split(r"C:\Program Files\App\uninst.exe /S"),
            (r"C:\Program Files\App\uninst.exe".into(), "/S".into())
        );
        assert_eq!(
            split("MsiExec.exe /X{0A1B2C3D-0000-1111-2222-333344445555}"),
            ("MsiExec.exe".into(), "/X{0A1B2C3D-0000-1111-2222-333344445555}".into())
        );
        assert_eq!(split(r"C:\Tools\remove.EXE"), (r"C:\Tools\remove.EXE".into(), String::new()));
        assert_eq!(split_command(r#""C:\broken"#), None);
        assert_eq!(split_command("   "), None);
    }

    #[test]
    fn installers() {
        let code = "{0A1B2C3D-0000-1111-2222-333344445555}";
        assert_eq!(installer(code, true, None), Installer::Msi(code.into()));
        assert_eq!(installer(code, false, Some("MsiExec.exe /I{...}")), Installer::Msi(code.into()));
        // A GUID-named key that is not Windows Installer (some NSIS apps do this).
        assert_eq!(installer(code, false, Some(r"C:\App\uninstall.exe")), Installer::Unknown);
        assert_eq!(installer("MyApp_is1", false, None), Installer::Inno);
        assert_eq!(
            installer("7-Zip", false, Some(r"C:\Program Files\7-Zip\Uninstall.exe")),
            Installer::Unknown
        );
        assert!(!is_product_code("{0A1B2C3D-0000-1111-2222-33334444555}"));
        assert!(!is_product_code("0A1B2C3D-0000-1111-2222-3333444455556}"));
    }
}
