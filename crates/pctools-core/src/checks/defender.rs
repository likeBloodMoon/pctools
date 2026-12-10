//! Microsoft Defender's exclusions: folders, file types and programs it
//! doesn't scan. Developers and games add some for good reasons; malware
//! adds its own folder, or a whole drive. PC Tools lists them and points out
//! the ones that open a wide door. It never changes them.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exclusions {
    pub paths: Vec<String>,
    pub extensions: Vec<String>,
    pub processes: Vec<String>,
}

impl Exclusions {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && self.extensions.is_empty() && self.processes.is_empty()
    }

    pub fn count(&self) -> usize {
        self.paths.len() + self.extensions.len() + self.processes.len()
    }
}

/// An exclusion that lets a lot through, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Risky {
    pub item: String,
    pub why: &'static str,
}

const RUNNABLE: &[&str] = &[
    "exe", "dll", "ps1", "bat", "cmd", "vbs", "vbe", "js", "jse", "wsf", "scr", "msi", "com", "hta", "jar", "lnk", "sys",
];

const SCRIPT_HOSTS: &[&str] = &[
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "wscript.exe",
    "cscript.exe",
    "mshta.exe",
    "rundll32.exe",
    "regsvr32.exe",
    "explorer.exe",
    "svchost.exe",
    "msiexec.exe",
];

fn path_risk(path: &str) -> Option<&'static str> {
    let p = path.trim().trim_end_matches('\\').to_ascii_lowercase().replace('/', "\\");
    let p = p.as_str();
    if (p.len() <= 2 && p.ends_with(':')) || p == "*" || p == "\\" {
        return Some("a whole drive is not scanned");
    }
    let tail = |end: &str| p.ends_with(end);
    if tail("\\temp") || p.contains("\\appdata\\local\\temp") || p.starts_with("%temp%") || p.starts_with("%tmp%") {
        return Some("downloads and installers unpack here; malware too");
    }
    if tail("\\downloads") {
        return Some("everything downloaded lands here unscanned");
    }
    if tail("\\appdata")
        || tail("\\appdata\\roaming")
        || tail("\\appdata\\local")
        || p.starts_with("%appdata%")
        || p.starts_with("%localappdata%")
    {
        return Some("most programs and most malware live under AppData");
    }
    if tail("\\users") || tail("\\users\\public") || p == "%userprofile%" {
        return Some("a whole user folder is not scanned");
    }
    if p.ends_with(":\\windows") || tail("\\windows\\system32") || p.ends_with(":\\programdata") || p.ends_with(":\\program files") {
        return Some("a system folder is not scanned");
    }
    None
}

/// The exclusions that open a wide door, in the order they are listed.
pub fn risky(e: &Exclusions) -> Vec<Risky> {
    let mut out = Vec::new();
    for p in &e.paths {
        if let Some(why) = path_risk(p) {
            out.push(Risky { item: p.clone(), why });
        }
    }
    for x in &e.extensions {
        let ext = x.trim().trim_start_matches("*.").trim_start_matches('.').to_ascii_lowercase();
        if RUNNABLE.contains(&ext.as_str()) {
            out.push(Risky {
                item: x.clone(),
                why: "every file of a type that runs code is skipped",
            });
        }
    }
    for x in &e.processes {
        let name = x.rsplit(['\\', '/']).next().unwrap_or(x).to_ascii_lowercase();
        if SCRIPT_HOSTS.contains(&name.as_str()) {
            out.push(Risky {
                item: x.clone(),
                why: "whatever this Windows program opens is not scanned",
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_doors_are_named() {
        let e = Exclusions {
            paths: vec![
                "C:\\".into(),
                "C:\\Users\\krist\\AppData\\Local\\Temp".into(),
                "D:\\SteamLibrary".into(),
                "C:\\Users\\krist\\Downloads\\".into(),
                "%APPDATA%".into(),
                "C:\\Users\\krist\\source\\repos".into(),
            ],
            extensions: vec![".exe".into(), "*.iso".into(), "ps1".into()],
            processes: vec![
                "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe".into(),
                "code.exe".into(),
            ],
        };
        let r = risky(&e);
        let items: Vec<_> = r.iter().map(|r| r.item.as_str()).collect();
        assert_eq!(
            items,
            [
                "C:\\",
                "C:\\Users\\krist\\AppData\\Local\\Temp",
                "C:\\Users\\krist\\Downloads\\",
                "%APPDATA%",
                ".exe",
                "ps1",
                "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"
            ]
        );
        assert_eq!(e.count(), 11);
        assert!(risky(&Exclusions::default()).is_empty());
    }
}
