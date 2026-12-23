//! Finds what an app left behind, and decides what may never be touched.
//!
//! Nothing here deletes or moves anything. The scan only reads, and every
//! result says why it was matched.

use std::path::Path;

use serde::Serialize;

use super::Program;
use super::quarantine::Item;

/// The well-known folders of this PC, taken from the environment.
#[derive(Debug, Clone, Default)]
pub struct Roots {
    pub windows: String,
    /// "Program Files" and "Program Files (x86)".
    pub program_files: Vec<String>,
    pub program_data: String,
    pub profile: String,
    pub roaming: String,
    pub local: String,
    /// Where Desktop, Documents, OneDrive and the like really are, when they
    /// were moved.
    pub personal: Vec<String>,
}

impl Roots {
    pub fn from_env() -> Self {
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        let mut program_files = vec![var("ProgramFiles"), var("ProgramFiles(x86)"), var("ProgramW6432")];
        program_files.retain(|p| !p.is_empty());
        program_files.dedup();
        Self {
            windows: var("SystemRoot"),
            program_files,
            program_data: var("ProgramData"),
            profile: var("USERPROFILE"),
            roaming: var("APPDATA"),
            local: var("LOCALAPPDATA"),
            personal: ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
                .map(var)
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect(),
        }
    }
}

/// Lower-cases and cleans up a path so two spellings of one place compare equal.
/// `None` for anything that is not a plain `X:\...` path.
pub fn normalize(path: &str) -> Option<String> {
    let path = path.trim().trim_matches('"').replace('/', "\\");
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    let mut parts = path.split('\\');
    let drive = parts.next()?.to_ascii_lowercase();
    if drive.len() != 2 || !drive.ends_with(':') || !drive.as_bytes()[0].is_ascii_alphabetic() {
        return None;
    }
    let mut clean: Vec<String> = Vec::new();
    for part in parts {
        match part {
            "" | "." => continue,
            ".." => {
                clean.pop()?;
                continue;
            }
            _ => {}
        }
        // Windows ignores trailing dots and spaces in a name.
        let part = part.trim_end_matches(['.', ' ']);
        // An 8.3 short name ("PROGRA~1") could stand for anything; refuse to judge it.
        let short_name = part
            .rsplit_once('~')
            .is_some_and(|(_, tail)| tail.starts_with(|c: char| c.is_ascii_digit()));
        if part.is_empty() || short_name {
            return None;
        }
        clean.push(part.to_lowercase());
    }
    Some(std::iter::once(drive).chain(clean).collect::<Vec<_>>().join("\\"))
}

pub(super) fn inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('\\'))
}

/// True for any place that must never be removed, whatever the evidence says.
///
/// Checked when the list is built and again right before anything is moved.
pub fn protected(path: &str, roots: &Roots) -> bool {
    let Some(path) = normalize(path) else {
        return true; // Not a plain local path: cannot be judged, so hands off.
    };
    // Drive roots and top-level folders ("C:\Games") are too broad to remove.
    if path.matches('\\').count() < 2 {
        return true;
    }
    let norm = |p: &str| normalize(p).filter(|p| p.contains('\\'));
    if norm(&roots.windows).is_some_and(|windows| inside(&path, &windows)) {
        return true;
    }

    // Everything of other accounts, and what all accounts share; a program's
    // shortcut on the shared desktop is the one exception.
    if let Some((profile, (users, _))) = norm(&roots.profile).as_ref().and_then(|p| Some((p, p.rsplit_once('\\')?)))
        && inside(&path, users)
        && path != *profile
        && !inside(&path, profile)
    {
        let shared_shortcut = path
            .strip_prefix(users)
            .is_some_and(|p| p.starts_with("\\public\\desktop\\") && p.ends_with(".lnk"));
        if !shared_shortcut {
            return true;
        }
    }

    let mut keep: Vec<String> = Vec::new();
    let mut add = |base: &str, children: &[&str]| {
        if let Some(base) = norm(base) {
            keep.extend(children.iter().map(|child| format!("{base}\\{child}")));
            keep.push(base);
        }
    };
    add(&roots.windows, &[]);
    for program_files in &roots.program_files {
        add(program_files, &["common files", "windowsapps", "microsoft", "windows nt"]);
    }
    add(&roots.program_data, &["microsoft", "packages"]);
    add(
        &roots.profile,
        &[
            "desktop",
            "documents",
            "downloads",
            "pictures",
            "music",
            "videos",
            "onedrive",
            "appdata",
            "appdata\\locallow",
        ],
    );
    add(&roots.roaming, &["microsoft"]);
    add(&roots.local, &["microsoft", "programs", "packages", "temp", "pctools"]);
    for folder in &roots.personal {
        add(folder, &[]);
    }

    // A protected place, or any folder that contains one.
    keep.iter().any(|kept| *kept == path || inside(kept, &path))
}

/// The app's name without a trailing version or architecture: "7-Zip 25.01 (x64)" → "7-Zip".
pub fn short_name(name: &str) -> String {
    let mut words: Vec<&str> = name.split_whitespace().collect();
    while words.len() > 1 {
        let last = words[words.len() - 1];
        let is_noise = last.chars().any(|c| c.is_ascii_digit()) || (last.starts_with('(') && last.ends_with(')'));
        if !is_noise {
            break;
        }
        words.pop();
    }
    words.join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Evidence {
    /// Provably this app's. Pre-selected.
    Certain,
    /// Named after the app and claimed by nothing else. Shown unticked.
    Likely,
    /// Also used by another installed app. Shown for information, never removable.
    Shared,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Kind {
    Folder,
    File,
    RegistryKey,
    /// One value inside a key that stays, such as a startup entry or a firewall rule.
    RegistryValue,
    Service,
    ScheduledTask,
    /// One entry of the PATH variable.
    PathEntry,
}

/// How far the scan goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// The app's folders and its own registry keys.
    Standard,
    /// Also startup entries, services, scheduled tasks, firewall rules, PATH
    /// entries, app-path registrations, shortcuts and empty publisher folders.
    Deep,
}

#[derive(Debug, Clone, Serialize)]
pub struct Leftover {
    pub path: String,
    pub kind: Kind,
    pub evidence: Evidence,
    /// Why it was matched, in words a user can check.
    pub reason: String,
    pub bytes: u64,
    /// Holds office documents, projects or saves: never pre-selected.
    pub has_documents: bool,
    /// What quarantine would move. `None` for kinds that are listed only
    /// (services, scheduled tasks, firewall rules, PATH entries).
    pub item: Option<Item>,
}

impl Leftover {
    /// Whether it can be ticked at all.
    pub fn movable(&self) -> bool {
        self.item.is_some() && self.evidence != Evidence::Shared
    }

    /// Whether it starts out ticked: provably the program's, and holding
    /// nothing a person made.
    pub fn preselected(&self) -> bool {
        self.movable() && self.evidence == Evidence::Certain && !self.has_documents
    }
}

/// What the scan of the folders found, and what the registry's needs to know.
pub struct Files {
    pub found: Vec<Leftover>,
    /// The program's own folders, normalised, also those already gone:
    /// other leftovers are recognised by pointing into them.
    pub home: Vec<String>,
    /// The program's name without version and architecture.
    pub short: String,
    /// The name is too general, or another program has it too, so nothing
    /// may be matched by name.
    pub skip_named: bool,
}

/// The order they are shown in: the surest first, then the largest.
pub fn sort(found: &mut [Leftover]) {
    found.sort_by(|a, b| a.evidence.cmp(&b.evidence).then(b.bytes.cmp(&a.bytes)));
}

/// Looks for the folders `app` left behind. `installed` is everything still on
/// the PC, so shared folders and look-alike names can be ruled out.
pub fn files(app: &Program, installed: &[Program], roots: &Roots, depth: Depth) -> Files {
    let others: Vec<&Program> = installed.iter().filter(|other| !other.same(app)).collect();
    let mut found = Vec::new();

    // The app's own folders are remembered even when already deleted, because
    // other leftovers are recognised by pointing into them.
    let claims = claims(app, &others, roots);
    let home: Vec<String> = claims.iter().filter(|c| c.sharer.is_none()).map(|c| c.normal.clone()).collect();
    for claim in claims.iter().filter(|claim| Path::new(&claim.path).is_dir()) {
        found.push(match &claim.sharer {
            Some(other) => folder(&claim.path, Evidence::Shared, format!("App folder, but {other} also uses it")),
            None => folder(&claim.path, claim.evidence, claim.reason.to_string()),
        });
    }

    // Folders named after the app in the usual data locations.
    let short = short_name(&app.name);
    let generic = short.len() < 3 || app.publisher.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(&short));
    let twin = others.iter().any(|other| short_name(&other.name).eq_ignore_ascii_case(&short));
    if !generic && !twin {
        let names = [app.name.as_str(), short.as_str()];
        let start_menu = r"Microsoft\Windows\Start Menu\Programs";
        let mut bases = vec![
            (roots.roaming.clone(), "AppData\\Roaming"),
            (roots.local.clone(), "AppData\\Local"),
            (format!(r"{}\Programs", roots.local), "AppData\\Local\\Programs"),
            (roots.program_data.clone(), "ProgramData"),
            (format!(r"{}\{start_menu}", roots.roaming), "your Start menu"),
            (format!(r"{}\{start_menu}", roots.program_data), "the Start menu"),
        ];
        if let Some(publisher) = &app.publisher {
            for base in [&roots.roaming, &roots.local, &roots.program_data] {
                bases.push((format!(r"{base}\{publisher}"), "the publisher's data folder"));
            }
        }
        for (base, place) in bases {
            for name in subfolders(&base)
                .into_iter()
                .filter(|n| names.iter().any(|want| n.eq_ignore_ascii_case(want)))
            {
                let path = format!(r"{base}\{name}");
                let known = found.iter().any(|f: &Leftover| normalize(&f.path) == normalize(&path));
                if !known && !protected(&path, roots) {
                    found.push(folder(&path, Evidence::Likely, format!("Folder named after the app in {place}")));
                }
            }
        }
    }

    if depth == Depth::Deep {
        if !generic && !twin {
            found.extend(shortcuts(&app.name, &short, roots));
        }
        if let Some(publisher) = &app.publisher {
            let bases = roots
                .program_files
                .iter()
                .chain([&roots.roaming, &roots.local, &roots.program_data]);
            for base in bases {
                let path = format!(r"{base}\{publisher}");
                let empty = std::fs::read_dir(&path).is_ok_and(|mut entries| entries.next().is_none());
                if empty && !protected(&path, roots) {
                    found.push(folder(&path, Evidence::Likely, "Empty folder left by the publisher".into()));
                }
            }
        }
    }

    Files {
        found,
        home,
        short,
        skip_named: generic || twin,
    }
}

/// A folder the app says is its own, and who else has a stake in it.
struct Claim {
    path: String,
    normal: String,
    evidence: Evidence,
    reason: &'static str,
    /// Another installed app that keeps its files, uninstaller or icon in there.
    sharer: Option<String>,
}

/// The app's install folder and the folder of its uninstaller, minus anything
/// protected. Reads nothing from disk.
fn claims(app: &Program, others: &[&Program], roots: &Roots) -> Vec<Claim> {
    let uses = |other: &&Program, folder: &str| {
        let uninstaller = other
            .uninstall_string
            .as_deref()
            .and_then(super::split_command)
            .map(|(program, _)| program);
        let icon = other.icon.as_deref().map(|icon| icon.trim_matches('"').to_string());
        let places = [other.install_location.clone(), uninstaller, icon];
        places
            .into_iter()
            .flatten()
            .any(|place| normalize(&place).is_some_and(|p| p == folder || inside(&p, folder)))
    };
    let uninstaller_folder = app
        .uninstall_string
        .as_deref()
        .and_then(super::split_command)
        .and_then(|(program, _)| program.rsplit_once('\\').map(|(folder, _)| folder.to_string()));
    let candidates = [
        (
            app.install_location.clone(),
            Evidence::Certain,
            "The install folder this app registered",
        ),
        (uninstaller_folder, Evidence::Likely, "The folder that held its uninstaller"),
    ];
    let mut claims: Vec<Claim> = Vec::new();
    for (path, evidence, reason) in candidates {
        let Some(path) = path.filter(|p| !protected(p, roots)) else {
            continue;
        };
        let Some(normal) = normalize(&path) else { continue };
        if claims.iter().any(|claim| claim.normal == normal) {
            continue;
        }
        let sharer = others.iter().find(|other| uses(other, &normal)).map(|other| other.name.clone());
        claims.push(Claim {
            path,
            normal,
            evidence,
            reason,
            sharer,
        });
    }
    claims
}

/// True when `text` (a command line, a rule, a PATH entry) points into one of `folders`.
/// `folders` must already be normalised.
pub fn mentions(text: &str, folders: &[String]) -> bool {
    let text = text.to_lowercase().replace('/', "\\");
    folders.iter().any(|folder| {
        text.match_indices(folder.as_str()).any(|(at, _)| {
            // The match must be the whole folder name, not the start of a longer one.
            matches!(
                text[at + folder.len()..].chars().next(),
                None | Some('\\' | '"' | ';' | '|' | ' ' | ',')
            )
        })
    })
}

/// Shortcut files named exactly after the app, on the desktop and in the Start menu.
fn shortcuts(name: &str, short: &str, roots: &Roots) -> Vec<Leftover> {
    let public = std::env::var("PUBLIC").unwrap_or_default();
    let start_menu = r"Microsoft\Windows\Start Menu\Programs";
    let places = [
        format!(r"{}\Desktop", roots.profile),
        format!(r"{public}\Desktop"),
        format!(r"{}\{start_menu}", roots.roaming),
        format!(r"{}\{start_menu}", roots.program_data),
    ];
    let mut found = Vec::new();
    for place in places {
        for entry in std::fs::read_dir(&place).into_iter().flatten().flatten() {
            let file = entry.path();
            let is_link = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"));
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            if is_link && (stem.eq_ignore_ascii_case(name) || stem.eq_ignore_ascii_case(short)) {
                found.push(Leftover {
                    path: file.to_string_lossy().into_owned(),
                    kind: Kind::File,
                    evidence: Evidence::Likely,
                    reason: "Shortcut named after the app".into(),
                    bytes: entry.metadata().map_or(0, |m| m.len()),
                    has_documents: false,
                    item: Some(Item::Path {
                        path: file.to_string_lossy().into_owned(),
                    }),
                });
            }
        }
    }
    found
}

fn folder(path: &str, evidence: Evidence, reason: String) -> Leftover {
    let (bytes, has_documents) = measure(Path::new(path));
    let item = Some(Item::Path { path: path.to_string() });
    Leftover {
        path: path.to_string(),
        kind: Kind::Folder,
        evidence,
        reason,
        bytes,
        has_documents,
        item,
    }
}

fn subfolders(base: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(base) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// Total size, and whether the folder holds files a person made. Links are not followed.
fn measure(root: &Path) -> (u64, bool) {
    const DOCUMENTS: [&str; 13] = [
        "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "pdf", "psd", "ai", "blend", "sav",
    ];
    let (mut bytes, mut documents, mut seen) = (0u64, false, 0u32);
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 200_000 {
                return (bytes, documents); // Big enough to make the point.
            }
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                todo.push(entry.path());
            } else if kind.is_file() {
                bytes += entry.metadata().map_or(0, |m| m.len());
                let extension = entry.path().extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
                documents |= extension.is_some_and(|e| DOCUMENTS.contains(&e.as_str()));
            }
        }
    }
    (bytes, documents)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> Roots {
        Roots {
            windows: r"C:\Windows".into(),
            program_files: vec![r"C:\Program Files".into(), r"C:\Program Files (x86)".into()],
            program_data: r"C:\ProgramData".into(),
            profile: r"C:\Users\me".into(),
            roaming: r"C:\Users\me\AppData\Roaming".into(),
            local: r"C:\Users\me\AppData\Local".into(),
            personal: vec![r"E:\Cloud\OneDrive".into()],
        }
    }

    #[test]
    fn normalizing() {
        assert_eq!(normalize(r"C:\Program Files\App\").as_deref(), Some(r"c:\program files\app"));
        assert_eq!(normalize(r"c:/program files//app/./").as_deref(), Some(r"c:\program files\app"));
        assert_eq!(
            normalize(r"C:\Program Files\App\..\Other").as_deref(),
            Some(r"c:\program files\other")
        );
        assert_eq!(normalize(r"\\?\C:\Program Files\App. ").as_deref(), Some(r"c:\program files\app"));
        assert_eq!(normalize(r"C:\..\Windows"), None);
        assert_eq!(normalize(r"C:\PROGRA~1\App"), None);
        assert_eq!(normalize(r"\\server\share\App"), None);
        assert_eq!(normalize(r"Program Files\App"), None);
        assert_eq!(normalize("%ProgramFiles%\\App"), None);
    }

    #[test]
    fn protected_places_are_refused_in_every_spelling() {
        let r = roots();
        for path in [
            r"C:\",
            r"C:",
            r"D:\Games",
            r"C:\Windows",
            r"C:\WINDOWS\System32\drivers",
            r"c:/windows/",
            r"C:\Program Files",
            r"C:\Program Files\",
            r"C:\PROGRA~1",
            r"C:\PROGRA~1\COMMON~1",
            r"C:\Users\me\DOCUME~1\App",
            r"C:\Program Files\App\...\",
            r"C:\Program Files (x86)\Common Files",
            r"C:\Program Files\App\..",
            r"C:\Program Files\App\..\..\Windows\System32",
            r"C:\ProgramData",
            r"C:\ProgramData\Microsoft",
            r"C:\Users",
            r"C:\Users\me",
            r"C:\Users\other",
            r"C:\Users\other\AppData\Local\App",
            r"C:\Users\Public\Documents\App",
            r"C:\Users\Public",
            r"E:\Cloud\OneDrive",
            r"E:\Cloud",
            r"C:\Users\me\Documents",
            r"C:\Users\me\Downloads.",
            r"C:\Users\me\AppData",
            r"C:\Users\me\AppData\Roaming",
            r"C:\Users\me\AppData\Local\Microsoft",
            r"C:\Users\me\AppData\Local\Programs",
            r"\\server\share\App",
            r"relative\path",
            "",
        ] {
            assert!(protected(path, &r), "{path:?} should be protected");
        }
    }

    #[test]
    fn ordinary_app_folders_are_allowed() {
        let r = roots();
        for path in [
            r"C:\Program Files\7-Zip",
            r"C:\Program Files (x86)\Vendor\App",
            r"C:\Users\me\AppData\Roaming\App",
            r"C:\Users\me\AppData\Local\Programs\App",
            r"C:\ProgramData\App",
            r"C:\Users\me\Documents\App Saves",
            r"D:\Games\App",
            r"C:\Users\Public\Desktop\App.lnk",
        ] {
            assert!(!protected(path, &r), "{path:?} should be allowed");
        }
    }

    #[test]
    fn empty_roots_do_not_unprotect_anything_broad() {
        let none = Roots::default();
        assert!(protected(r"C:\", &none));
        assert!(protected(r"C:\Windows", &none));
        assert!(!protected(r"C:\Program Files\App", &none));
    }

    fn app(name: &str, key: &str, location: Option<&str>, uninstall: Option<&str>) -> Program {
        Program {
            name: name.into(),
            version: None,
            publisher: Some("Vendor".into()),
            source: crate::uninstall::Source::Machine64,
            key: key.into(),
            install_location: location.map(String::from),
            uninstall_string: uninstall.map(String::from),
            quiet_uninstall_string: None,
            icon: None,
            estimated_size_kib: None,
            installed: None,
            installer: crate::uninstall::Installer::Unknown,
            hidden: false,
            no_remove: false,
            broken: false,
        }
    }

    #[test]
    fn shared_and_protected_folders_are_never_claimed_outright() {
        let r = roots();
        let one = app(
            "Photo Elements 2026",
            "one",
            Some(r"C:\Program Files\Vendor"),
            Some(r#""C:\Program Files\Vendor\One\un.exe" /x"#),
        );
        let two = app("Video Elements 2026", "two", Some(r"C:\Program Files\Vendor"), None);
        let system = app("Driver", "three", Some(r"C:\Windows\System32"), Some(r"C:\Windows\System32\un.exe"));
        let alone = app(
            "Solo",
            "four",
            Some(r"C:\Program Files\Solo\"),
            Some(r"C:\Program Files\Solo\uninstall.exe /S"),
        );

        // The vendor folder is shared; the uninstaller's own subfolder is not.
        let found = claims(&one, &[&two, &system, &alone], &r);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].sharer.as_deref(), Some("Video Elements 2026"));
        assert_eq!(
            (found[1].normal.as_str(), &found[1].sharer),
            (r"c:\program files\vendor\one", &None)
        );
        assert_eq!(found[1].evidence, Evidence::Likely);

        // Seen from the other side, the first app's uninstaller lives inside the folder.
        let found = claims(&two, &[&one, &system, &alone], &r);
        assert_eq!(found[0].sharer.as_deref(), Some("Photo Elements 2026"));

        // Anything under Windows is refused before it becomes a claim.
        assert!(claims(&system, &[&one, &two, &alone], &r).is_empty());

        // Install folder and uninstaller folder are the same place: one certain claim.
        let found = claims(&alone, &[&one, &two, &system], &r);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].evidence, &found[0].sharer), (Evidence::Certain, &None));
    }

    #[test]
    fn mentions_only_whole_folders() {
        let folders = vec![r"c:\program files\app".to_string()];
        assert!(mentions(r#""C:\Program Files\App\app.exe" --tray"#, &folders));
        assert!(mentions(r"C:/Program Files/App/bin/tool.exe", &folders));
        assert!(mentions(r"C:\Tools;C:\Program Files\App;C:\Other", &folders));
        assert!(mentions(r"v2.30|Action=Allow|App=C:\Program Files\App\app.exe|Name=App|", &folders));
        assert!(!mentions(r"C:\Program Files\App2\app.exe", &folders));
        assert!(!mentions(r"C:\Program Files\Apple\x.exe", &folders));
        assert!(!mentions(r"C:\Program Files\Other\app.exe", &folders));
        assert!(!mentions("anything", &[]));
    }

    #[test]
    fn short_names() {
        assert_eq!(short_name("7-Zip 25.01 (x64)"), "7-Zip");
        assert_eq!(short_name("Adobe Photoshop Elements 2026"), "Adobe Photoshop Elements");
        assert_eq!(short_name("AnyDesk"), "AnyDesk");
        assert_eq!(short_name("Python 3.14.0 (64-bit)"), "Python");
        assert_eq!(short_name("2048"), "2048");
    }
}
