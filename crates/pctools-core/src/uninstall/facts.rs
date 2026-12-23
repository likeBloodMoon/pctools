//! What Windows already knows about each app, beyond the uninstall entry:
//! when it was last opened, whether it is running now, and how much space its
//! folder really takes.
//!
//! Everything here only reads, and nothing needs administrator rights.

use super::leftovers::{Roots, normalize, protected};
use super::split_command;
use super::{Program, Source};

/// Facts about one app, in the same order as the app list they were gathered for.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Facts {
    /// Last time it was opened from Start, the taskbar or Explorer (Unix seconds).
    pub last_opened: Option<i64>,
    /// How many times Windows saw it opened that way.
    pub launches: u32,
    /// Programs from its folder that are running right now.
    pub running: Vec<String>,
}

/// The folders that belong to an app, normalised, broad system folders excluded.
pub fn app_folders(app: &Program, roots: &Roots) -> Vec<String> {
    let parent = |path: &str| path.trim_matches('"').rsplit_once('\\').map(|(dir, _)| dir.to_string());
    let icon = app.icon.as_deref().map(|icon| icon.split(',').next().unwrap_or(icon).to_string());
    let uninstaller = app
        .uninstall_string
        .as_deref()
        .and_then(split_command)
        .map(|(program, _)| program)
        .filter(|program| !program.to_ascii_lowercase().contains("msiexec"));
    let mut folders: Vec<String> = [
        app.install_location.clone(),
        icon.as_deref().and_then(parent),
        uninstaller.as_deref().and_then(parent),
    ]
    .into_iter()
    .flatten()
    .filter(|folder| !protected(folder, roots))
    .filter_map(|folder| normalize(&folder))
    .collect();
    folders.sort();
    folders.dedup();
    folders
}

/// Maps file paths to apps: the app whose folder is the longest prefix of the path.
pub struct Owners {
    folders: Vec<(String, usize)>,
}

impl Owners {
    pub fn new(apps: &[Program], roots: &Roots) -> Self {
        let mut folders: Vec<(String, usize)> = apps
            .iter()
            .enumerate()
            .filter(|(_, app)| app.source != Source::Store)
            .flat_map(|(index, app)| app_folders(app, roots).into_iter().map(move |folder| (folder, index)))
            .collect();
        // Longest first, so "C:\Vendor\App" wins over "C:\Vendor".
        folders.sort_by_key(|(folder, _)| std::cmp::Reverse(folder.len()));
        Self { folders }
    }

    pub fn of(&self, path: &str) -> Option<usize> {
        let path = normalize(path)?;
        self.folders
            .iter()
            .find(|(folder, _)| path.strip_prefix(folder.as_str()).is_some_and(|rest| rest.starts_with('\\')))
            .map(|(_, index)| *index)
    }
}

/// Letters and digits only, lower case: "7-Zip File Manager" → "7zipfilemanager".
fn key(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// An app's name without its version, edition or architecture:
/// "7-Zip 25.01 (x64)" → "7zip", "Microsoft Visual Studio Code (User)" → "microsoftvisualstudiocode".
pub fn name_key(name: &str) -> String {
    let name = name.split(['(', '[']).next().unwrap_or(name);
    let mut words = Vec::new();
    for (n, word) in name.split_whitespace().enumerate() {
        let versionish = word.starts_with(|c: char| c.is_ascii_digit()) && word.contains(|c: char| c == '.' || c.is_ascii_digit());
        if n > 0 && (versionish || word.eq_ignore_ascii_case("x64") || word.eq_ignore_ascii_case("x86") || word == "-") {
            break;
        }
        words.push(word);
    }
    key(&words.join(" "))
}

/// Finds the app a Start menu or taskbar shortcut most likely opens, by name.
/// `names` holds each app's [`name_key`]. Returns None when nothing is close.
pub fn match_shortcut(stem: &str, names: &[(String, usize)]) -> Option<usize> {
    let lower = stem.to_lowercase();
    let stem = lower.strip_prefix("uninstall").unwrap_or(&lower);
    let wanted = key(stem);
    if wanted.len() < 3 {
        return None;
    }
    names
        .iter()
        .filter_map(|(name, index)| {
            let score = if *name == wanted {
                usize::MAX
            } else if name.len() >= 4 && wanted.starts_with(name.as_str()) {
                name.len()
            } else if wanted.len() >= 6 && name.contains(wanted.as_str()) {
                wanted.len()
            } else {
                return None;
            };
            Some((score, *index))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, index)| index)
}

/// Decodes the ROT13 that Windows applies to UserAssist value names.
pub fn rot13(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

/// Replaces a known-folder GUID at the start of a UserAssist path with the real folder.
pub fn expand_known_folder(path: &str, roots: &Roots) -> String {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    let program_files = roots.program_files.first().cloned().unwrap_or_default();
    let known: [(&str, String); 9] = [
        ("{6D809377-6AF0-444B-8957-A3773F02200E}", var("ProgramW6432")),
        ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", var("ProgramFiles(x86)")),
        ("{905E63B6-C1BF-494E-B29C-65B732D3D21A}", program_files),
        ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", roots.windows.clone()),
        ("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", format!(r"{}\System32", roots.windows)),
        ("{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}", roots.local.clone()),
        ("{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}", roots.roaming.clone()),
        ("{62AB5D82-FDC1-4DC3-A9DD-070D1D495D97}", roots.program_data.clone()),
        ("{5E6C858F-0E22-4760-9AFE-EA3317B67173}", roots.profile.clone()),
    ];
    for (guid, folder) in known {
        if let Some(rest) = path
            .get(..guid.len())
            .filter(|head| head.eq_ignore_ascii_case(guid))
            .map(|_| &path[guid.len()..])
        {
            if folder.is_empty() {
                return path.to_string();
            }
            return format!("{folder}{rest}");
        }
    }
    path.to_string()
}

/// Reads one UserAssist record: (launches, last opened as Unix seconds).
pub fn parse_record(data: &[u8]) -> Option<(u32, Option<i64>)> {
    if data.len() < 68 {
        return None;
    }
    let launches = u32::from_le_bytes(data[4..8].try_into().ok()?);
    let filetime = u64::from_le_bytes(data[60..68].try_into().ok()?);
    let unix = (filetime > 0).then(|| (filetime / 10_000_000) as i64 - 11_644_473_600);
    Some((launches, unix.filter(|&t| t > 0)))
}

/// "Name_1.2.3.0_x64__publisherid" → "Name_publisherid", the package family.
pub fn package_family(full_name: &str) -> Option<String> {
    let parts: Vec<&str> = full_name.split('_').collect();
    (parts.len() >= 2).then(|| format!("{}_{}", parts[0], parts[parts.len() - 1]).to_lowercase())
}

/// Adds one launch record to `facts`, keeping the most recent time.
pub fn record(facts: &mut Facts, launches: u32, last: Option<i64>) {
    facts.launches = facts.launches.saturating_add(launches);
    facts.last_opened = facts.last_opened.max(last);
}

/// Measures a folder on disk without following links: (bytes, complete).
/// Stops after `limit` entries; `complete` is then false.
pub fn folder_size(folder: &str, limit: usize) -> (u64, bool) {
    let (mut bytes, mut seen) = (0u64, 0usize);
    let mut todo = vec![std::path::PathBuf::from(folder)];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > limit {
                return (bytes, false);
            }
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                todo.push(entry.path());
            } else if kind.is_file() {
                bytes += entry.metadata().map_or(0, |m| m.len());
            }
        }
    }
    (bytes, true)
}

/// The one folder to measure for an app: its install location, or else the
/// folder its uninstaller sits in. System folders are never chosen.
pub fn measure_folder(app: &Program, roots: &Roots) -> Option<String> {
    if app.source == Source::Store || app.hidden {
        return None;
    }
    let uninstaller = || {
        app.uninstall_string
            .as_deref()
            .and_then(split_command)
            .map(|(program, _)| program)
            .filter(|p| !p.to_ascii_lowercase().contains("msiexec"))
            .and_then(|p| p.trim_matches('"').rsplit_once('\\').map(|(dir, _)| dir.to_string()))
    };
    let folder = app.install_location.clone().filter(|l| !l.trim().is_empty()).or_else(uninstaller)?;
    if protected(&folder, roots) {
        return None;
    }
    normalize(&folder)
}

/// Picks the folders that belong to exactly one app: a folder that another
/// app also uses, or that holds another app's folder, is shared and skipped.
pub fn unshared(folders: &[Option<String>]) -> Vec<Option<String>> {
    let inside = |inner: &str, outer: &str| inner == outer || inner.strip_prefix(outer).is_some_and(|rest| rest.starts_with('\\'));
    folders
        .iter()
        .enumerate()
        .map(|(i, mine)| {
            let mine = mine.as_ref()?;
            let shared = folders
                .iter()
                .enumerate()
                .any(|(j, other)| j != i && other.as_ref().is_some_and(|o| inside(o, mine) || inside(mine, o)));
            (!shared).then(|| mine.clone())
        })
        .collect()
}

/// Measures each app's own folder on disk, several at a time. Store apps,
/// system components, shared folders and folders too big to finish counting
/// get None. `done` is called after each app.
pub fn measure(apps: &[Program], roots: &Roots, done: impl Fn() + Sync) -> Vec<Option<u64>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    const LIMIT: usize = 300_000;
    let candidates: Vec<Option<String>> = apps.iter().map(|app| measure_folder(app, roots)).collect();
    let jobs: Vec<Option<String>> = unshared(&candidates)
        .into_iter()
        .map(|f| f.filter(|f| std::path::Path::new(f).is_dir()))
        .collect();
    let results: Vec<std::sync::Mutex<Option<u64>>> = (0..apps.len()).map(|_| std::sync::Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(2, 8));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= jobs.len() {
                        break;
                    }
                    let Some(folder) = &jobs[i] else { continue };
                    let (bytes, complete) = folder_size(folder, LIMIT);
                    if complete
                        && bytes > 0
                        && let Ok(mut slot) = results[i].lock()
                    {
                        *slot = Some(bytes);
                    }
                    done();
                }
            });
        }
    });
    results.into_iter().map(|m| m.into_inner().ok().flatten()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uninstall::Installer;

    fn roots() -> Roots {
        Roots {
            windows: r"C:\Windows".into(),
            program_files: vec![r"C:\Program Files".into(), r"C:\Program Files (x86)".into()],
            program_data: r"C:\ProgramData".into(),
            profile: r"C:\Users\me".into(),
            roaming: r"C:\Users\me\AppData\Roaming".into(),
            local: r"C:\Users\me\AppData\Local".into(),
            personal: Vec::new(),
        }
    }

    fn app(location: Option<&str>, icon: Option<&str>, uninstall: Option<&str>) -> Program {
        Program {
            name: "Demo".into(),
            version: None,
            publisher: None,
            source: Source::Machine64,
            key: "Demo".into(),
            install_location: location.map(String::from),
            uninstall_string: uninstall.map(String::from),
            quiet_uninstall_string: None,
            icon: icon.map(String::from),
            estimated_size_kib: None,
            installed: None,
            installer: Installer::Unknown,
            hidden: false,
            no_remove: false,
            broken: false,
        }
    }

    #[test]
    fn shortcuts_match_by_name() {
        let apps = [
            "7-Zip 25.01 (x64)",
            "Microsoft Visual Studio Code (User)",
            "AMD Software",
            "AnyDesk",
            "Adobe Photoshop Elements 2026",
            "Adobe Photoshop Elements Add-on Utilities 2026",
        ];
        let names: Vec<(String, usize)> = apps.iter().enumerate().map(|(i, n)| (name_key(n), i)).collect();
        assert_eq!(name_key("7-Zip 25.01 (x64)"), "7zip");
        assert_eq!(match_shortcut("7-Zip File Manager", &names), Some(0));
        assert_eq!(match_shortcut("Visual Studio Code", &names), Some(1));
        assert_eq!(match_shortcut("AMD Software Adrenalin Edition", &names), Some(2));
        assert_eq!(match_shortcut("AnyDesk", &names), Some(3));
        assert_eq!(match_shortcut("Uninstall AnyDesk", &names), Some(3));
        assert_eq!(match_shortcut("Adobe Photoshop Elements 2026", &names), Some(4));
        assert_eq!(match_shortcut("File Explorer", &names), None);
        assert_eq!(match_shortcut("Go", &names), None);
    }

    #[test]
    fn shared_folders_are_not_measured() {
        let f = |p: &str| Some(p.to_string());
        let folders = [
            f(r"c:\program files\adobe"),
            f(r"c:\program files\adobe"),
            f(r"c:\program files\vendor"),
            f(r"c:\program files\vendor\tool"),
            f(r"c:\games\racer"),
            f(r"c:\games\racer2"),
            None,
        ];
        let kept = unshared(&folders);
        assert_eq!(kept[0], None, "two apps in one folder");
        assert_eq!(kept[1], None);
        assert_eq!(kept[2], None, "holds another app's folder");
        assert_eq!(kept[3], None, "inside another app's folder");
        assert_eq!(kept[4], f(r"c:\games\racer"), "a similar name is not nesting");
        assert_eq!(kept[5], f(r"c:\games\racer2"));
        assert_eq!(kept[6], None);
    }

    #[test]
    fn folder_sizes_add_up_and_stop_at_the_limit() {
        let dir = std::env::temp_dir().join(format!("pctools-size-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.bin"), vec![0u8; 1000]).unwrap();
        std::fs::write(dir.join("sub").join("b.bin"), vec![0u8; 500]).unwrap();
        let path = dir.to_string_lossy().into_owned();
        assert_eq!(folder_size(&path, 100), (1500, true));
        assert!(!folder_size(&path, 1).1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rot13_round_trip() {
        assert_eq!(rot13(r"P:\Cebtenz Svyrf\7-Mvc\7mSZ.rkr"), r"C:\Program Files\7-Zip\7zFM.exe");
        assert_eq!(rot13(&rot13("Abc-XYZ 123")), "Abc-XYZ 123");
    }

    #[test]
    fn known_folders_expand() {
        let r = roots();
        assert_eq!(
            expand_known_folder(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\notepad.exe", &r),
            r"C:\Windows\System32\notepad.exe"
        );
        assert_eq!(
            expand_known_folder(r"{f1b32785-6fba-4fcf-9d55-7b8e7f157091}\Discord\Update.exe", &r),
            r"C:\Users\me\AppData\Local\Discord\Update.exe"
        );
        assert_eq!(expand_known_folder(r"C:\Tools\x.exe", &r), r"C:\Tools\x.exe");
    }

    #[test]
    fn records_parse() {
        let mut data = vec![0u8; 72];
        data[4..8].copy_from_slice(&12u32.to_le_bytes());
        // 2026-12-14 00:00:00 UTC as a FILETIME.
        let filetime: u64 = (1_797_206_400 + 11_644_473_600) * 10_000_000;
        data[60..68].copy_from_slice(&filetime.to_le_bytes());
        assert_eq!(parse_record(&data), Some((12, Some(1_797_206_400))));
        assert_eq!(parse_record(&[0u8; 16]), None);
        assert_eq!(parse_record(&[0u8; 72]), Some((0, None)));
    }

    #[test]
    fn package_families() {
        assert_eq!(
            package_family("Microsoft.WindowsCalculator_11.2405.2.0_x64__8wekyb3d8bbwe").as_deref(),
            Some("microsoft.windowscalculator_8wekyb3d8bbwe")
        );
        assert_eq!(package_family("nounderscore"), None);
    }

    #[test]
    fn owners_pick_the_most_specific_folder_and_skip_system_ones() {
        let r = roots();
        let apps = [
            app(Some(r"C:\Program Files\Vendor"), None, None),
            app(Some(r"C:\Program Files\Vendor\Tool"), None, None),
            app(
                None,
                Some(r#""C:\Games\Racer\racer.exe",0"#),
                Some(r#""C:\Games\Racer\uninst.exe" /S"#),
            ),
            app(Some(r"C:\Program Files"), None, Some("MsiExec.exe /X{0}")),
        ];
        let owners = Owners::new(&apps, &r);
        assert_eq!(owners.of(r"C:\Program Files\Vendor\Tool\tool.exe"), Some(1));
        assert_eq!(owners.of(r"c:\program files\vendor\other.exe"), Some(0));
        assert_eq!(owners.of(r"C:\Games\Racer\bin\racer.exe"), Some(2));
        assert_eq!(
            owners.of(r"C:\Program Files\Elsewhere\x.exe"),
            None,
            "a Program Files root is never an app's folder"
        );
        assert_eq!(owners.of(r"C:\Program Files\VendorX\x.exe"), None, "whole folder names only");
    }

    #[test]
    fn records_keep_the_latest_time() {
        let mut f = Facts::default();
        record(&mut f, 3, Some(100));
        record(&mut f, 2, None);
        record(&mut f, 1, Some(50));
        assert_eq!((f.launches, f.last_opened), (6, Some(100)));
    }
}
