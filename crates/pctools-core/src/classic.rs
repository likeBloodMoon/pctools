//! Older parts of Windows and how each one comes back: a setting that shows
//! what is still there, one of Windows' own optional components, or a copy
//! from an older Windows the user has. PC Tools neither carries nor downloads
//! copies of Microsoft's programs, so what has none of these ways back is
//! listed with what to use instead.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::dism_table::Row;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    Hidden,
    Optional,
    OldPrograms,
    OwnCopy,
    Games,
    Gone,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Hidden,
        Group::Optional,
        Group::OldPrograms,
        Group::OwnCopy,
        Group::Games,
        Group::Gone,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::Hidden => "Still in Windows, but hidden",
            Group::Optional => "Optional parts of Windows",
            Group::OldPrograms => "For old programs and games",
            Group::OwnCopy => "From an older Windows you have",
            Group::Games => "Games",
            Group::Gone => "Gone for good",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Group::Hidden => "",
            Group::Optional | Group::OldPrograms => "Windows Update downloads these from Microsoft when they aren't on this PC.",
            Group::OwnCopy => {
                "Copied from the Windows.old folder an upgrade leaves behind, or from an old drive or backup. PC Tools doesn't download Microsoft's programs."
            }
            Group::Games => {
                "Microsoft's current versions, from its Store, with ads. The Windows 7 originals refuse to start on newer Windows unless their files are altered, which PC Tools doesn't do."
            }
            Group::Gone => "",
        }
    }
}

/// How an item comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// A setting from the Tweaks catalogue, and the Settings page where the
    /// user finishes the job: Windows lets no program choose a default app.
    Tweak {
        id: &'static str,
        /// Without this file there is nothing to show.
        needs: &'static str,
        settings: &'static str,
        next: &'static str,
    },
    /// An optional component: the name DISM lists it by without its version,
    /// or a Windows feature. `parent` is switched on with a feature, and off
    /// again with it if PC Tools switched it on.
    Component {
        capability: &'static str,
        feature: &'static str,
        parent: &'static str,
        /// Any of these on the disk means it is installed. Read without
        /// administrator rights.
        files: &'static [&'static str],
    },
    /// Copied from an older Windows.
    Copy(&'static Program),
    /// Searched for in the Microsoft Store.
    Store(&'static str),
    /// No way back; what to use instead.
    Gone(&'static str),
}

/// A program to copy out of an older Windows.
#[derive(Debug, PartialEq, Eq)]
pub struct Program {
    /// Its files, relative to the drive or folder that holds that Windows.
    /// The first set whose program is there is used; the program comes first.
    pub sets: &'static [&'static [&'static str]],
    /// Smaller than this is only a stub that opens the Store app.
    pub min_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    pub id: &'static str,
    pub title: &'static str,
    pub what: &'static str,
    pub group: Group,
    pub how: How,
    /// The program to open once it is there.
    pub open: &'static str,
}

const fn component(capability: &'static str, files: &'static [&'static str]) -> How {
    How::Component {
        capability,
        feature: "",
        parent: "",
        files,
    }
}

/// `%name%` in a path is an environment variable.
pub const ITEMS: &[Item] = &[
    Item {
        id: "photo-viewer",
        title: "Windows Photo Viewer",
        what: "The Windows 7 picture viewer, for JPG, PNG, BMP and GIF. It opens fast, but doesn't know HEIC, WebP or AVIF.",
        group: Group::Hidden,
        how: How::Tweak {
            id: "photo-viewer",
            needs: r"%ProgramFiles%\Windows Photo Viewer\PhotoViewer.dll",
            settings: "ms-settings:defaultapps?registeredAppMachine=Windows%20Photo%20Viewer",
            next: "To have it open your pictures, choose it as the default in Settings. Windows lets only you do that.",
        },
        open: "",
    },
    Item {
        id: "notepad",
        title: "Classic Notepad",
        what: "Notepad without tabs, sign-in or AI. Offered under Open with, beside the new one.",
        group: Group::Hidden,
        how: How::Tweak {
            id: "classic-notepad",
            needs: r"%SystemRoot%\System32\notepad.exe",
            settings: "ms-settings:advanced-apps",
            next: "While the new Notepad is installed, Windows opens it in the classic one's place. In Settings, open App execution aliases and turn Notepad off.",
        },
        open: "",
    },
    Item {
        id: "context-menu",
        title: "Full right-click menu",
        what: "File Explorer shows every entry straight away, without Show more options.",
        group: Group::Hidden,
        how: How::Tweak {
            id: "classic-context-menu",
            needs: "",
            settings: "",
            next: "",
        },
        open: "",
    },
    Item {
        id: "media-player",
        title: "Windows Media Player Legacy",
        what: "The Windows 7 player, with CD ripping, burning and the old library.",
        group: Group::Optional,
        how: How::Component {
            capability: "Media.WindowsMediaPlayer",
            feature: "WindowsMediaPlayer",
            parent: "",
            files: &[
                r"%ProgramFiles%\Windows Media Player\wmplayer.exe",
                r"%ProgramFiles(x86)%\Windows Media Player\wmplayer.exe",
            ],
        },
        open: r"%ProgramFiles(x86)%\Windows Media Player\wmplayer.exe",
    },
    Item {
        id: "steps-recorder",
        title: "Steps Recorder",
        what: "Records what you click as a page of screenshots, to show someone a problem. Microsoft plans to remove it.",
        group: Group::Optional,
        how: component("App.StepsRecorder", &[r"%SystemRoot%\System32\psr.exe"]),
        open: r"%SystemRoot%\System32\psr.exe",
    },
    Item {
        id: "xps-viewer",
        title: "XPS Viewer",
        what: "Opens and signs XPS and OXPS documents.",
        group: Group::Optional,
        how: component("XPS.Viewer", &[r"%SystemRoot%\System32\xpsrchvw.exe"]),
        open: r"%SystemRoot%\System32\xpsrchvw.exe",
    },
    Item {
        id: "fax-scan",
        title: "Windows Fax and Scan",
        what: "Scans from older scanners, and sends faxes with a fax modem.",
        group: Group::Optional,
        how: component("Print.Fax.Scan", &[r"%SystemRoot%\System32\WFS.exe"]),
        open: r"%SystemRoot%\System32\WFS.exe",
    },
    Item {
        id: "powershell-ise",
        title: "PowerShell ISE",
        what: "The old script editor for Windows PowerShell 5.1.",
        group: Group::Optional,
        how: component(
            "Microsoft.Windows.PowerShell.ISE",
            &[r"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell_ise.exe"],
        ),
        open: r"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell_ise.exe",
    },
    Item {
        id: "dotnet35",
        title: ".NET Framework 3.5",
        what: "Many programs from about 2005 to 2012 need it, also those made for .NET 2.0 and 3.0.",
        group: Group::OldPrograms,
        how: How::Component {
            capability: "",
            feature: "NetFx3",
            parent: "",
            files: &[],
        },
        open: "",
    },
    Item {
        id: "directplay",
        title: "DirectPlay",
        what: "The network part of old DirectX. Some games from before about 2008 don't start without it.",
        group: Group::OldPrograms,
        how: How::Component {
            capability: "",
            feature: "DirectPlay",
            parent: "LegacyComponents",
            files: &[],
        },
        open: "",
    },
    Item {
        id: "paint",
        title: "Classic Paint",
        what: "Paint as it was in Windows 7 to 10, without layers or AI.",
        group: Group::OwnCopy,
        how: How::Copy(&Program {
            sets: &[&[r"Windows\System32\mspaint.exe"]],
            min_bytes: 300 << 10,
        }),
        open: "",
    },
    Item {
        id: "calculator",
        title: "Classic Calculator",
        what: "The small calculator from Windows 7 and 8, which opens at once.",
        group: Group::OwnCopy,
        how: How::Copy(&Program {
            sets: &[&[r"Windows\System32\win32calc.exe"], &[r"Windows\System32\calc.exe"]],
            min_bytes: 300 << 10,
        }),
        open: "",
    },
    Item {
        id: "wordpad",
        title: "WordPad",
        what: "The simple word processor for RTF files. Windows 11 dropped it in 24H2.",
        group: Group::OwnCopy,
        how: How::Copy(&Program {
            sets: &[&[
                r"Program Files\Windows NT\Accessories\wordpad.exe",
                r"Program Files\Windows NT\Accessories\WordpadFilter.dll",
            ]],
            min_bytes: 300 << 10,
        }),
        open: "",
    },
    Item {
        id: "solitaire",
        title: "Solitaire, Spider and FreeCell",
        what: "Microsoft Solitaire Collection. Also has Pyramid and TriPeaks.",
        group: Group::Games,
        how: How::Store("Microsoft Solitaire Collection"),
        open: "",
    },
    Item {
        id: "minesweeper",
        title: "Minesweeper",
        what: "Microsoft Minesweeper, with the classic board.",
        group: Group::Games,
        how: How::Store("Microsoft Minesweeper"),
        open: "",
    },
    Item {
        id: "mahjong",
        title: "Mahjong",
        what: "Microsoft Mahjong, in place of Mahjong Titans.",
        group: Group::Games,
        how: How::Store("Microsoft Mahjong"),
        open: "",
    },
    Item {
        id: "powershell2",
        title: "Windows PowerShell 2.0",
        what: "Removed in 2025. It ran scripts without the security checks later versions have.",
        group: Group::Gone,
        how: How::Gone("Windows PowerShell 5.1, which is part of Windows, runs almost every script written for it."),
        open: "",
    },
    Item {
        id: "wmic",
        title: "The wmic command",
        what: "Microsoft removed it from Windows 11 in 2026.",
        group: Group::Gone,
        how: How::Gone("PowerShell's Get-CimInstance answers the same questions."),
        open: "",
    },
];

impl Item {
    pub fn needs_admin(&self) -> bool {
        match self.how {
            How::Tweak { id, .. } => crate::tweaks::catalogue::find(id).is_some_and(|t| t.needs_admin()),
            How::Component { .. } => true,
            _ => false,
        }
    }
}

pub fn find(id: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|i| i.id.eq_ignore_ascii_case(id))
}

/// Whether an item is on this PC, as far as could be told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case", tag = "state", content = "why")]
pub enum State {
    /// Installed, or switched on.
    Here,
    /// Can come back.
    Off,
    /// Windows finishes adding or removing it at the next start.
    Restart,
    /// Not in this version of Windows, or its files are gone.
    Unavailable(String),
    /// Not installed; whether Windows still offers it takes administrator
    /// rights to read.
    NeedsAdmin,
    /// Could not be read.
    Unknown(String),
    /// Opens in the Microsoft Store.
    Store,
    Gone,
}

impl State {
    pub fn label(&self) -> &'static str {
        match self {
            State::Here => "On this PC",
            State::Off => "Can come back",
            State::Restart => "Restart to finish",
            State::Unavailable(_) => "Not available",
            State::NeedsAdmin => "Not on this PC",
            State::Unknown(_) => "Couldn't be read",
            State::Store => "In the Store",
            State::Gone => "Gone",
        }
    }

    /// More about the state, where there is something to say.
    pub fn why(&self) -> Option<&str> {
        match self {
            State::Unavailable(w) | State::Unknown(w) => Some(w),
            State::NeedsAdmin => Some("Restart as administrator to see whether this Windows still offers it."),
            _ => None,
        }
    }
}

/// What DISM or WMI calls the state of a component.
pub fn component_state(word: &str) -> State {
    match word.trim().to_ascii_lowercase().as_str() {
        "installed" | "enabled" => State::Here,
        w if w.contains("pending") => State::Restart,
        // "Not Present", "Staged", "Removed", "Disabled", "Disabled with
        // Payload Removed": Windows can add each of these.
        "not present" | "staged" | "removed" | "superseded" => State::Off,
        w if w.starts_with("disabled") => State::Off,
        w => State::Unknown(format!("Windows calls its state \"{w}\", which PC Tools doesn't know.")),
    }
}

/// What to ask DISM for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    /// Its full name, with the version Windows has.
    Capability(String),
    Feature(String),
}

impl Part {
    pub fn name(&self) -> &str {
        match self {
            Part::Capability(n) | Part::Feature(n) => n,
        }
    }
}

/// Looks an item's component up in DISM's two lists. The capability wins:
/// where Windows lists both, the feature is only a switch inside it.
pub fn lookup(capability: &str, feature: &str, capabilities: &[Row], features: &[Row]) -> Option<(Part, State)> {
    let cap = capabilities.iter().find(|r| {
        !capability.is_empty()
            && r.name
                .split_once('~')
                .is_some_and(|(name, _)| name.eq_ignore_ascii_case(capability))
    });
    if let Some(r) = cap {
        return Some((Part::Capability(r.name.clone()), component_state(&r.state)));
    }
    let f = features
        .iter()
        .find(|r| !feature.is_empty() && r.name.eq_ignore_ascii_case(feature))?;
    Some((Part::Feature(f.name.clone()), component_state(&f.state)))
}

pub const NOT_OFFERED: &str = "This version of Windows doesn't offer it any more.";
pub const NET35_ELSEWHERE: &str = "From Windows 11 26H1 it comes as an installer of its own, from Microsoft's .NET download page.";
/// Microsoft's page that has the right .NET 3.5 installer per version.
pub const NET35_PAGE: &str = "https://learn.microsoft.com/dotnet/framework/install/dotnet-35-windows-11";

/// Why Windows couldn't fetch a component, for DISM's download errors.
pub fn fetch_error(code: i32) -> Option<&'static str> {
    Some(match code as u32 {
        0x800F_0954 | 0x800F_0950 => {
            "This PC gets its updates from a company server that doesn't offer it. Whoever manages the PC can allow it."
        }
        0x800F_081F | 0x800F_0907 | 0x800F_0906 => {
            "Windows couldn't download it. Check the internet connection and that Windows Update works, then try again."
        }
        0x8024_402C | 0x8024_4022 | 0x8024_401C | 0x8007_2EE7 | 0x8007_2EFD | 0x8007_2EE2 => {
            "Windows Update couldn't be reached. Check the internet connection, then try again."
        }
        0x8024_002E | 0x8007_0422 => "Windows Update is switched off on this PC, and it is where this comes from.",
        _ => return None,
    })
}

/// What PC Tools brought back, so that only that is taken away again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum Brought {
    Component {
        part: Part,
        /// The parent feature, if it was off before.
        parent: Option<String>,
    },
    Copy {
        dir: PathBuf,
        exe: PathBuf,
        shortcut: Option<PathBuf>,
    },
}

/// `classic.json`: what was brought back, by item id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record(pub BTreeMap<String, Brought>);

impl Record {
    pub fn default_path() -> PathBuf {
        crate::data_dir().join("classic.json")
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(self).unwrap_or_default())
    }
}

/// One item as the tab and `classic list` show it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub id: &'static str,
    pub title: &'static str,
    pub what: &'static str,
    pub group: Group,
    #[serde(flatten)]
    pub state: State,
    /// PC Tools brought it back and can take it away again.
    pub can_undo: bool,
    /// Its program, when there is one to open.
    pub open: Option<PathBuf>,
}

impl Entry {
    pub fn item(&self) -> &'static Item {
        find(self.id).expect("entries are made from ITEMS")
    }
}

/// A program found in an older Windows, ready to copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub exe: PathBuf,
    /// Every file with its place under the new folder.
    pub files: Vec<(PathBuf, PathBuf)>,
    pub bytes: u64,
}

/// The roots a folder may stand for: what holds `Windows`, when the user
/// gives the drive, the `Windows` folder itself or its `System32`.
fn roots(given: &Path) -> Vec<PathBuf> {
    let mut out = vec![given.to_path_buf(), given.join("Windows.old")];
    let named = |p: &Path, n: &str| p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(n));
    let windows = if named(given, "System32") { given.parent() } else { Some(given) };
    if let Some(w) = windows
        && named(w, "Windows")
        && let Some(root) = w.parent()
    {
        out.push(root.to_path_buf());
    }
    out
}

/// Joins a catalogue path, written with backslashes, on any platform.
fn under(root: &Path, rel: &str) -> PathBuf {
    rel.split('\\').fold(root.to_path_buf(), |p, part| p.join(part))
}

/// Looks for `program` in the Windows that `given` names.
pub fn find_copy(program: &Program, given: &Path) -> Option<Found> {
    roots(given).iter().find_map(|r| find_in(program, r))
}

/// Looks for `program` in the Windows directly under `root`. Its text lives
/// in `<language>\<program>.mui` beside it, and without that it doesn't
/// start, so those come along.
pub fn find_in(program: &Program, root: &Path) -> Option<Found> {
    for set in program.sets {
        let exe = under(root, set[0]);
        if !std::fs::metadata(&exe).is_ok_and(|m| m.is_file() && m.len() >= program.min_bytes) {
            continue;
        }
        let mut files = Vec::new();
        for rel in *set {
            let from = under(root, rel);
            let (Some(dir), Some(name)) = (from.parent(), from.file_name()) else {
                continue;
            };
            if from.is_file() {
                files.push((from.clone(), PathBuf::from(name)));
            }
            let mui = format!("{}.mui", name.to_string_lossy());
            for lang in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let text = lang.path().join(&mui);
                // Language folders only: "en-US", "sr-Latn-RS".
                if lang.file_name().to_string_lossy().contains('-') && text.is_file() {
                    files.push((text, PathBuf::from(lang.file_name()).join(&mui)));
                }
            }
        }
        files.sort();
        files.dedup();
        let bytes = files.iter().filter_map(|(f, _)| f.metadata().ok()).map(|m| m.len()).sum();
        return Some(Found { exe, files, bytes });
    }
    None
}

/// Copies every file of `found` into `dir`. On a failure what was copied is
/// removed again, so no half program is left.
pub fn copy_into(found: &Found, dir: &Path) -> std::io::Result<PathBuf> {
    let run = || -> std::io::Result<()> {
        for (from, rel) in &found.files {
            let to = dir.join(rel);
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::copy(from, &to)?;
        }
        Ok(())
    };
    if let Err(e) = run() {
        let _ = std::fs::remove_dir_all(dir);
        return Err(e);
    }
    Ok(dir.join(found.exe.file_name().unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(list: &[(&str, &str)]) -> Vec<Row> {
        list.iter()
            .map(|(name, state)| Row {
                name: (*name).into(),
                state: (*state).into(),
            })
            .collect()
    }

    #[test]
    fn the_list_is_sound() {
        let mut ids: Vec<_> = ITEMS.iter().map(|i| i.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), ITEMS.len(), "duplicate id");
        for i in ITEMS {
            assert!(i.what.ends_with('.'), "{}", i.id);
            if let How::Tweak { id, .. } = i.how {
                assert!(crate::tweaks::catalogue::find(id).is_some(), "{id} is not a tweak");
            }
            assert_eq!(matches!(i.how, How::Gone(_)), i.group == Group::Gone, "{}", i.id);
        }
        // Security leftovers never come back through here.
        for i in ITEMS {
            if let How::Component { capability, feature, .. } = i.how {
                for bad in ["SMB1", "PowerShellV2", "PowerShellRoot", "VBSCRIPT", "InternetExplorer"] {
                    assert!(!capability.contains(bad) && !feature.contains(bad), "{}", i.id);
                }
            }
        }
    }

    #[test]
    fn components_are_found_by_name_whatever_their_version() {
        let caps = rows(&[
            ("Microsoft.Windows.PowerShell.ISE~~~~0.0.1.0", "Installed"),
            ("XPS.Viewer~~~~0.0.1.0", "Not Present"),
        ]);
        let feats = rows(&[
            ("DirectPlay", "Disabled"),
            ("NetFx3", "Disabled with Payload Removed"),
            ("WindowsMediaPlayer", "Enabled"),
        ]);
        assert_eq!(
            lookup("XPS.Viewer", "", &caps, &feats),
            Some((Part::Capability("XPS.Viewer~~~~0.0.1.0".into()), State::Off))
        );
        assert_eq!(
            lookup("", "NetFx3", &caps, &feats),
            Some((Part::Feature("NetFx3".into()), State::Off))
        );
        assert_eq!(
            lookup("Media.WindowsMediaPlayer", "WindowsMediaPlayer", &caps, &feats).map(|r| r.1),
            Some(State::Here),
            "Windows 10 has it as a feature only"
        );
        assert_eq!(lookup("Print.Fax.Scan", "", &caps, &feats), None);
        assert_eq!(lookup("XPS", "", &caps, &feats), None, "only the whole name");
    }

    #[test]
    fn dism_words() {
        assert_eq!(component_state("Install Pending"), State::Restart);
        assert_eq!(component_state("Disable Pending"), State::Restart);
        assert_eq!(component_state("Staged"), State::Off);
        assert!(matches!(component_state("Sideways"), State::Unknown(_)));
    }

    fn write(path: &Path, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![7u8; bytes]).unwrap();
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pctools-classic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn program(id: &str) -> &'static Program {
        match find(id).unwrap().how {
            How::Copy(p) => p,
            _ => panic!("{id} isn't copied"),
        }
    }

    #[test]
    fn an_old_windows_is_found_from_any_of_its_folders() {
        let d = temp("roots");
        let sys = d.join("Windows").join("System32");
        write(&sys.join("mspaint.exe"), 400 << 10);
        write(&sys.join("en-US").join("mspaint.exe.mui"), 100);
        write(&sys.join("de-DE").join("mspaint.exe.mui"), 100);
        write(&sys.join("drivers").join("mspaint.exe.mui"), 100);
        for given in [d.clone(), d.join("Windows"), sys.clone()] {
            let f = find_copy(program("paint"), &given).unwrap_or_else(|| panic!("{given:?}"));
            assert_eq!(f.exe.file_name().unwrap(), "mspaint.exe");
            assert_eq!(f.files.len(), 3, "the program and two languages: {:?}", f.files);
            assert_eq!(f.bytes, (400 << 10) + 200);
        }
        let found = find_copy(program("paint"), &d).unwrap();
        let to = d.join("copy");
        let exe = copy_into(&found, &to).unwrap();
        assert_eq!(exe, to.join("mspaint.exe"));
        assert!(exe.is_file() && to.join("de-DE").join("mspaint.exe.mui").is_file());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn windows_10s_calculator_stub_is_not_the_old_calculator() {
        let d = temp("calc");
        let sys = d.join("Windows.old").join("Windows").join("System32");
        write(&sys.join("calc.exe"), 45 << 10);
        assert_eq!(find_copy(program("calculator"), &d), None);
        write(&sys.join("win32calc.exe"), 700 << 10);
        let f = find_copy(program("calculator"), &d).unwrap();
        assert_eq!(f.exe.file_name().unwrap(), "win32calc.exe");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_copy_leaves_nothing() {
        let d = temp("fail");
        write(&d.join("a.exe"), 10);
        let found = Found {
            exe: d.join("a.exe"),
            files: vec![(d.join("a.exe"), "a.exe".into()), (d.join("missing.dll"), "missing.dll".into())],
            bytes: 10,
        };
        let to = d.join("to");
        assert!(copy_into(&found, &to).is_err());
        assert!(!to.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_record_survives_a_round_trip() {
        let d = temp("record");
        let path = d.join("classic.json");
        let mut r = Record::default();
        r.0.insert(
            "directplay".into(),
            Brought::Component {
                part: Part::Feature("DirectPlay".into()),
                parent: Some("LegacyComponents".into()),
            },
        );
        r.save(&path).unwrap();
        assert_eq!(Record::load(&path), r);
        let _ = std::fs::remove_dir_all(&d);
    }
}
