//! The autostart audit: everything that starts by itself (Run keys and
//! Startup folders, third-party services, scheduled tasks outside
//! Microsoft's folder, and hooks into Windows), each with its program's
//! signature, a note when it runs from an odd place or through a script
//! host, and whether it is new since the last snapshot. It reports and
//! never quarantines.
//!
//! It is built on a snapshot (see [`crate::snapshot`]), so "new" means the
//! same thing here as on the History page.

use std::collections::BTreeSet;

use chrono::{DateTime, Local};
use serde::Serialize;

use crate::snapshot::{Kind, Snapshot};

/// What Windows says about a program's digital signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Signature {
    /// Valid, and by this publisher.
    Signed(String),
    Unsigned,
    /// Signed, but the signature doesn't hold: changed after signing,
    /// revoked or untrusted. The code is WinVerifyTrust's.
    Invalid(u32),
    /// In the Windows folder, where most files are signed through
    /// catalogues rather than in the file; not checked one by one.
    WindowsFile,
    /// The program isn't there.
    Missing,
    /// No program could be read from the command.
    NotChecked,
}

impl Signature {
    pub fn label(&self) -> String {
        match self {
            Signature::Signed(by) if by.is_empty() => "Signed".into(),
            Signature::Signed(by) => format!("Signed by {by}"),
            Signature::Unsigned => "Not signed".into(),
            Signature::Invalid(code) => format!("Signature doesn't hold (0x{code:08X})"),
            Signature::WindowsFile => "Windows file".into(),
            Signature::Missing => "Program not found".into(),
            Signature::NotChecked => "Not checked".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Flag {
    /// Unsigned or a broken signature.
    Unsigned,
    /// Runs from Temp, Downloads, Public, the Recycle Bin or a drive's root.
    OddPlace,
    /// Starts a script through PowerShell, wscript, mshta and the like.
    Script,
    /// Points at a program that isn't there.
    Missing,
    /// Wasn't in the last snapshot.
    New,
}

impl Flag {
    pub fn label(self) -> &'static str {
        match self {
            Flag::Unsigned => "unsigned",
            Flag::OddPlace => "odd place",
            Flag::Script => "script",
            Flag::Missing => "missing",
            Flag::New => "new",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub kind: Kind,
    pub name: String,
    pub command: String,
    pub program: Option<String>,
    pub signature: Signature,
    pub flags: Vec<Flag>,
    /// Why it runs from an odd place, or which script host it uses.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Audit {
    /// Flagged entries first, then by kind and name.
    pub entries: Vec<Entry>,
    /// When the snapshot that "new" is measured against was taken.
    pub compared_with: Option<DateTime<Local>>,
    /// Parts that couldn't be read, usually for lack of admin rights.
    pub unread: Vec<Kind>,
}

impl Audit {
    pub fn flagged(&self) -> usize {
        self.entries.iter().filter(|e| e.flags.iter().any(|f| *f != Flag::New)).count()
    }
}

/// The program a command runs: quoted, or up to the first ".exe" (or other
/// runnable) when unquoted paths contain spaces. Environment variables are
/// left for the caller to expand.
pub fn program_of(command: &str) -> Option<String> {
    let c = command.trim();
    if c.is_empty() {
        return None;
    }
    if let Some(rest) = c.strip_prefix('"') {
        return rest.split('"').next().filter(|p| !p.is_empty()).map(String::from);
    }
    let lower = c.to_ascii_lowercase();
    for ext in [".exe", ".com", ".bat", ".cmd", ".dll", ".scr", ".vbs", ".js", ".ps1", ".lnk"] {
        if let Some(i) = lower.find(ext) {
            let end = i + ext.len();
            if lower[end..].is_empty() || lower[end..].starts_with([' ', ',', '"']) {
                return Some(c[..end].to_string());
            }
        }
    }
    c.split_whitespace().next().map(String::from)
}

/// Why a program's folder is an odd place to start from, if it is.
pub fn odd_place(path: &str) -> Option<&'static str> {
    let p = path.to_ascii_lowercase().replace('/', "\\");
    if p.contains("\\temp\\") || p.contains("%temp%") || p.contains("%tmp%") {
        Some("runs from a Temp folder, where installers unpack and nothing should stay")
    } else if p.contains("\\downloads\\") {
        Some("runs straight from Downloads")
    } else if p.contains("\\users\\public\\") {
        Some("runs from the Public folder, which every account can write to")
    } else if p.contains("$recycle.bin") {
        Some("runs from the Recycle Bin")
    } else if p.contains("\\programdata\\") && p.matches('\\').count() == 2 {
        Some("sits loose in ProgramData instead of a program's own folder")
    } else if p.len() > 3 && p.as_bytes()[1] == b':' && p[3..].matches('\\').count() == 0 {
        Some("sits in the root of a drive")
    } else {
        None
    }
}

/// The script host a command uses, if it is one.
pub fn script_host(command: &str, program: Option<&str>) -> Option<&'static str> {
    let exe = program
        .map(|p| p.rsplit(['\\', '/']).next().unwrap_or(p).to_ascii_lowercase())
        .unwrap_or_default();
    let host = match exe.as_str() {
        "powershell.exe" | "powershell" | "pwsh.exe" => "PowerShell",
        "wscript.exe" | "cscript.exe" | "wscript" | "cscript" => "Windows Script Host",
        "mshta.exe" | "mshta" => "mshta (an HTML application)",
        "rundll32.exe" | "rundll32" => "rundll32",
        "regsvr32.exe" | "regsvr32" => "regsvr32",
        "cmd.exe" | "cmd" => "the command prompt",
        _ => return None,
    };
    // rundll32 with a Windows DLL is how many Windows parts start.
    if host == "rundll32" && command.to_ascii_lowercase().contains("\\windows\\system32\\") {
        return None;
    }
    Some(host)
}

/// The snapshot's items that start by themselves: everything under
/// Autostart and Hook, automatic services outside the Windows folder, and
/// scheduled tasks outside Microsoft's own folder. (kind, name, command)
pub fn candidates(s: &Snapshot) -> Vec<(Kind, String, String)> {
    s.items
        .iter()
        .filter_map(|i| match i.kind {
            Kind::Autostart => {
                let command = i.value.split_once(": ").map(|(_, c)| c).unwrap_or(&i.value);
                Some((i.kind, i.key.clone(), command.to_string()))
            }
            // The snapshot writes "none" for a hook that isn't set.
            Kind::Hook => {
                let v = i.value.trim();
                (!v.is_empty() && !v.eq_ignore_ascii_case("none")).then(|| (i.kind, i.key.clone(), v.to_string()))
            }
            Kind::Service => {
                let (start, image) = i.value.split_once(": ")?;
                let lower = image.to_ascii_lowercase();
                let windows = lower.contains("\\windows\\")
                    || lower.starts_with("%systemroot%")
                    || lower.starts_with("\\systemroot\\")
                    || lower.starts_with("system32\\");
                (start.starts_with("automatic") && !windows).then(|| (i.kind, i.key.clone(), image.to_string()))
            }
            Kind::Task => {
                let command = i.value.trim();
                let runs_program = !command.is_empty() && !command.eq_ignore_ascii_case("COM handler") && !command.contains("N/A");
                (!i.key.to_ascii_lowercase().starts_with("\\microsoft\\") && runs_program)
                    .then(|| (i.kind, i.key.clone(), command.to_string()))
            }
            _ => None,
        })
        .collect()
}

/// Builds the audit. `verify` checks one program's signature; it gets the
/// path as the command has it, environment variables and all.
pub fn audit(now: &Snapshot, previous: Option<&Snapshot>, verify: impl Fn(&str) -> Signature) -> Audit {
    let known: Option<BTreeSet<(Kind, &str)>> = previous.map(|p| p.items.iter().map(|i| (i.kind, i.key.as_str())).collect());
    let mut entries: Vec<Entry> = candidates(now)
        .into_iter()
        .map(|(kind, name, command)| {
            let program = program_of(&command);
            let signature = program.as_deref().map(&verify).unwrap_or(Signature::NotChecked);
            let mut flags = Vec::new();
            let mut notes = Vec::new();
            match signature {
                Signature::Unsigned | Signature::Invalid(_) => flags.push(Flag::Unsigned),
                Signature::Missing => flags.push(Flag::Missing),
                _ => {}
            }
            if let Some(why) = program.as_deref().and_then(odd_place) {
                flags.push(Flag::OddPlace);
                notes.push(why.to_string());
            }
            if let Some(host) = script_host(&command, program.as_deref()) {
                flags.push(Flag::Script);
                notes.push(format!("starts {host}"));
            }
            // Parts the previous snapshot couldn't read say nothing about "new".
            let readable = previous.is_some_and(|p| !p.unread.contains(&kind));
            if readable && known.as_ref().is_some_and(|k| !k.contains(&(kind, name.as_str()))) {
                flags.push(Flag::New);
            }
            Entry {
                kind,
                name,
                command,
                program,
                signature,
                flags,
                notes,
            }
        })
        .collect();
    entries.sort_by(|a, b| {
        let worry = |e: &Entry| e.flags.iter().filter(|f| **f != Flag::New).count();
        worry(b)
            .cmp(&worry(a))
            .then(b.flags.contains(&Flag::New).cmp(&a.flags.contains(&Flag::New)))
            .then(a.kind.cmp(&b.kind))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Audit {
        entries,
        compared_with: previous.map(|p| p.taken),
        unread: now.unread.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::Item;

    fn snap(items: &[(Kind, &str, &str)]) -> Snapshot {
        Snapshot {
            taken: Local::now(),
            computer: "PC".into(),
            version: "0.9.0".into(),
            items: items
                .iter()
                .map(|(k, key, v)| Item {
                    kind: *k,
                    key: key.to_string(),
                    value: v.to_string(),
                })
                .collect(),
            unread: vec![],
        }
    }

    #[test]
    fn programs_from_commands() {
        assert_eq!(
            program_of(r#""C:\Program Files\App\app.exe" --min"#).as_deref(),
            Some(r"C:\Program Files\App\app.exe")
        );
        assert_eq!(
            program_of(r"C:\Program Files\App\app.exe --min").as_deref(),
            Some(r"C:\Program Files\App\app.exe")
        );
        assert_eq!(
            program_of(r"%windir%\system32\rundll32.exe x.dll,Run").as_deref(),
            Some(r"%windir%\system32\rundll32.exe")
        );
        assert_eq!(program_of("wscript.exe //B a.vbs").as_deref(), Some("wscript.exe"));
        assert_eq!(program_of(""), None);
    }

    #[test]
    fn odd_places_and_scripts() {
        assert!(odd_place(r"C:\Users\k\AppData\Local\Temp\x\a.exe").is_some());
        assert!(odd_place(r"C:\Users\k\Downloads\setup.exe").is_some());
        assert!(odd_place(r"C:\ProgramData\updater.exe").is_some());
        assert!(odd_place(r"C:\ProgramData\Vendor\updater.exe").is_none());
        assert!(odd_place(r"C:\a.exe").is_some());
        assert!(odd_place(r"C:\Program Files\App\app.exe").is_none());
        assert_eq!(script_host("powershell.exe -enc AAAA", Some("powershell.exe")), Some("PowerShell"));
        assert_eq!(
            script_host(
                r"C:\Windows\System32\rundll32.exe C:\Windows\System32\shell32.dll,X",
                Some(r"C:\Windows\System32\rundll32.exe")
            ),
            None
        );
    }

    #[test]
    fn audit_flags_and_order() {
        let before = snap(&[(Kind::Autostart, "Spotify (CurrentUser)", "on: x")]);
        let now = snap(&[
            (
                Kind::Autostart,
                "Spotify (CurrentUser)",
                r#"on: "C:\Users\k\AppData\Roaming\Spotify\Spotify.exe" /min"#,
            ),
            (
                Kind::Autostart,
                "Updater (CurrentUser)",
                r"on: C:\Users\k\AppData\Local\Temp\upd.exe",
            ),
            (
                Kind::Task,
                "\\Microsoft\\Windows\\Defrag\\ScheduledDefrag",
                r"%windir%\system32\defrag.exe -c",
            ),
            (Kind::Task, "\\Sync", "powershell.exe -w hidden -enc AAA"),
            (
                Kind::Service,
                "Steam Client Service",
                r#"automatic: "C:\Program Files (x86)\Common Files\Steam\steamservice.exe" /RunAsService"#,
            ),
            (Kind::Service, "Spooler", r"automatic: %SystemRoot%\System32\spoolsv.exe"),
            (Kind::Service, "Manual one", r"manual: C:\Tools\x.exe"),
            (Kind::Program, "Something", "1.0"),
            (Kind::Hook, "DLLs loaded into every app", "none"),
        ]);
        let verify = |p: &str| {
            if p.contains("upd.exe") {
                Signature::Unsigned
            } else if p.starts_with("powershell") {
                Signature::WindowsFile
            } else {
                Signature::Signed("Valve".into())
            }
        };
        let a = audit(&now, Some(&before), verify);
        let names: Vec<_> = a.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            ["Updater (CurrentUser)", "\\Sync", "Steam Client Service", "Spotify (CurrentUser)"]
        );
        assert_eq!(a.entries[0].flags, [Flag::Unsigned, Flag::OddPlace, Flag::New]);
        assert_eq!(a.entries[1].flags, [Flag::Script, Flag::New]);
        assert_eq!(a.entries[3].flags, [] as [Flag; 0]);
        assert_eq!(a.flagged(), 2);
        // Without an earlier snapshot nothing is "new".
        assert!(audit(&now, None, verify).entries.iter().all(|e| !e.flags.contains(&Flag::New)));
    }
}
