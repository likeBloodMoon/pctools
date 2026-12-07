//! The file-deleting engine behind every cleanup action.
//!
//! One walk serves both modes: in [`Mode::Preview`] it counts what it would
//! delete, in [`Mode::Apply`] it deletes the same files. A preview therefore
//! cannot promise something the real run will not do.
//!
//! Safety rules, enforced here rather than trusted to each action:
//! - A target that is a filesystem root, or one of the protected folders
//!   (Windows, Program Files, the user profile and so on), is refused.
//! - A target that is itself a link or junction is refused, and links inside
//!   a target are never followed: the walk never leaves the folder it was
//!   given. Each folder's real path is checked before it is entered, and
//!   when deleting as admin on Windows it is held open while it is worked
//!   on, so it cannot be swapped for a junction halfway. Removing a whole folder removes the link entries inside it.
//! - Files newer than a target's minimum age are kept. On Windows that is
//!   the newer of the modified and created times, because a copied or
//!   unpacked file keeps its old modified time.
//! - A file that is in use is left in place and counted, not treated as an
//!   error. Read-only files are made writable and deleted.

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use serde::Serialize;

use crate::action::{ActionContext, Mode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TargetKind {
    /// Everything inside the folder; the folder itself stays.
    Contents,
    /// The folder and everything in it.
    Folder,
    /// One file.
    File,
    /// Files directly in the folder (not below it) whose lower-case name
    /// starts with one of the given prefixes and ends with the suffix.
    Matching {
        prefixes: &'static [&'static str],
        suffix: &'static str,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanTarget {
    /// Shown in previews: "Your temp folder", "Chrome (Default)".
    pub label: String,
    pub path: PathBuf,
    pub kind: TargetKind,
    /// Files modified more recently than this are kept.
    pub min_age: Duration,
    /// Skipped, with a note, when not running as administrator.
    pub needs_admin: bool,
}

impl CleanTarget {
    pub fn new(label: impl Into<String>, path: impl Into<PathBuf>, kind: TargetKind) -> Self {
        Self {
            label: label.into(),
            path: path.into(),
            kind,
            min_age: Duration::ZERO,
            needs_admin: false,
        }
    }

    pub fn contents(label: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self::new(label, path, TargetKind::Contents)
    }

    pub fn older_than(mut self, age: Duration) -> Self {
        self.min_age = age;
        self
    }

    pub fn admin(mut self) -> Self {
        self.needs_admin = true;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum LocationState {
    Done,
    /// The path does not exist on this PC. Normal: not everyone has Brave.
    Missing,
    NeedsAdmin,
    /// The safety rules refused this target. Indicates a bug in an action.
    Refused(String),
    /// The folder exists but could not be opened.
    Unreadable,
}

#[derive(Debug, Clone, Serialize)]
pub struct LocationReport {
    pub label: String,
    pub path: PathBuf,
    pub state: LocationState,
    /// Files deleted (Apply) or that would be deleted (Preview).
    pub files: u64,
    pub bytes: u64,
    /// In use, so left in place. Only known in Apply mode.
    pub locked: u64,
    /// Newer than the target's minimum age, so kept.
    pub kept_recent: u64,
    /// Links and junctions inside the target, left alone.
    pub links_skipped: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CleanReport {
    pub locations: Vec<LocationReport>,
}

impl CleanReport {
    pub fn files(&self) -> u64 {
        self.locations.iter().map(|l| l.files).sum()
    }
    pub fn bytes(&self) -> u64 {
        self.locations.iter().map(|l| l.bytes).sum()
    }
    pub fn locked(&self) -> u64 {
        self.locations.iter().map(|l| l.locked).sum()
    }
    pub fn kept_recent(&self) -> u64 {
        self.locations.iter().map(|l| l.kept_recent).sum()
    }
    pub fn with_state(&self, state: &LocationState) -> usize {
        self.locations.iter().filter(|l| &l.state == state).count()
    }
    pub fn refused(&self) -> impl Iterator<Item = &LocationReport> {
        self.locations.iter().filter(|l| matches!(l.state, LocationState::Refused(_)))
    }
}

// ------------------------------------------------------------- safety ---

/// Folders a cleanup target may never be. Read from the environment, so the
/// list is right for this PC whatever the drive letter or language.
pub fn protected_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = [
        "SystemRoot",
        "windir",
        "USERPROFILE",
        "HOME",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "ProgramData",
        "LOCALAPPDATA",
        "APPDATA",
        "PUBLIC",
        "ALLUSERSPROFILE",
        "OneDrive",
    ]
    .iter()
    .filter_map(std::env::var_os)
    .map(PathBuf::from)
    .collect();
    if let Some(system) = std::env::var_os("SystemRoot").map(PathBuf::from) {
        roots.push(system.join("System32"));
        roots.push(system.join("SysWOW64"));
        if let Some(drive) = system.parent() {
            roots.push(drive.join("Users"));
        }
    }
    roots
}

/// Lower-case, forward slashes, no trailing separator: a comparable form that
/// treats `C:\Windows\` and `c:/windows` as the same folder on Windows.
fn normalize(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    let s = s.trim_end_matches('/');
    if cfg!(windows) { s.to_lowercase() } else { s.to_string() }
}

/// Why a target may not be cleaned, or `None` if it may.
pub fn refusal(path: &Path, protected: &[PathBuf]) -> Option<String> {
    if !path.is_absolute() {
        return Some("not an absolute path".into());
    }
    if !path.components().any(|c| matches!(c, Component::Normal(_))) {
        return Some("a drive or filesystem root".into());
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Some("contains '..'".into());
    }
    // Compare real paths (8.3 short names expanded), and refuse the folder
    // itself or anything above it: emptying AppData empties LOCALAPPDATA.
    let real = |p: &Path| normalize(&fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));
    let wanted = real(path);
    if protected
        .iter()
        .map(|p| real(p))
        .any(|p| p == wanted || p.starts_with(&format!("{wanted}/")))
    {
        return Some("a protected system or user folder".into());
    }
    if fs::symlink_metadata(path).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        return Some("a link or junction".into());
    }
    None
}

// ------------------------------------------------------------ the walk ---

#[derive(Default)]
struct Tally {
    files: AtomicU64,
    bytes: AtomicU64,
    locked: AtomicU64,
    kept_recent: AtomicU64,
    links_skipped: AtomicU64,
}

struct Walk<'a> {
    mode: Mode,
    ctx: &'a ActionContext,
    /// Files and folders newer than this are kept.
    keep_after: Option<SystemTime>,
    /// The target's real path; every folder entered must still be inside it.
    root: PathBuf,
    /// The whole target goes, so link entries inside it are removed (never followed).
    remove_links: bool,
    tally: Tally,
}

/// When a file last arrived or changed.
fn newest(meta: &fs::Metadata) -> Option<SystemTime> {
    let modified = meta.modified().ok();
    if cfg!(windows) {
        modified.max(meta.created().ok())
    } else {
        modified
    }
}

/// Opens a folder so it cannot be renamed, moved or replaced while it is
/// held (no FILE_SHARE_DELETE), without following it if it is a link.
#[cfg(windows)]
fn hold(dir: &Path) -> Option<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let f = fs::OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
        .open(dir)
        .ok()?;
    (!f.metadata().ok()?.file_type().is_symlink()).then_some(f)
}

#[cfg(not(windows))]
fn hold(dir: &Path) -> Option<fs::Metadata> {
    fs::symlink_metadata(dir).ok().filter(|m| !m.file_type().is_symlink())
}

impl Walk<'_> {
    fn recent(&self, meta: &fs::Metadata) -> bool {
        matches!((self.keep_after, newest(meta)), (Some(cutoff), Some(t)) if t > cutoff)
    }

    /// Confirms `dir` is not a link and is still inside the target. When
    /// deleting as admin it is also held open, which is when a swap would
    /// matter: a standard user could aim an elevated cleanup at System32.
    /// A preview holds nothing, so other programs are never blocked by one.
    fn enter(&self, dir: &Path) -> Option<impl Sized> {
        let held = if self.mode == Mode::Apply && self.ctx.is_admin {
            Some(hold(dir)?)
        } else {
            None
        };
        if held.is_none() && fs::symlink_metadata(dir).ok()?.file_type().is_symlink() {
            return None;
        }
        fs::canonicalize(dir).ok().filter(|real| real.starts_with(&self.root))?;
        Some(held)
    }

    fn link(&self, path: &Path) {
        if self.remove_links && self.mode == Mode::Apply {
            // Removes the link entry only; what it points at is untouched.
            let _ = fs::remove_dir(path).or_else(|_| fs::remove_file(path));
        } else if !self.remove_links {
            self.tally.links_skipped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn file(&self, path: &Path, meta: &fs::Metadata) {
        if self.recent(meta) {
            self.tally.kept_recent.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let len = meta.len();
        if self.mode == Mode::Apply && !delete_file(path) {
            self.tally.locked.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.tally.files.fetch_add(1, Ordering::Relaxed);
        self.tally.bytes.fetch_add(len, Ordering::Relaxed);
        self.ctx.progress.files.fetch_add(1, Ordering::Relaxed);
        self.ctx.progress.bytes.fetch_add(len, Ordering::Relaxed);
    }

    /// Empties `dir` depth-first and, if `remove_self`, removes it. Iterative,
    /// so a deep tree cannot overflow a worker thread's stack.
    fn dir(&self, dir: &Path, remove_self: bool) {
        let mut stack = vec![(dir.to_path_buf(), false)];
        while let Some((current, expanded)) = stack.pop() {
            if self.ctx.cancelled() {
                return;
            }
            if expanded {
                // Fails harmlessly when something inside was kept or locked.
                // A folder made recently (an installer's) stays even if empty.
                let fresh = fs::metadata(&current).map(|m| self.recent(&m)).unwrap_or(true);
                if self.mode == Mode::Apply && (remove_self || current != dir) && !fresh {
                    let _ = fs::remove_dir(&current);
                }
                continue;
            }
            // Unreadable, or no longer inside the target: leave it alone.
            let Some(_held) = self.enter(&current) else { continue };
            let Ok(entries) = fs::read_dir(&current) else { continue };
            stack.push((current.clone(), true));
            for entry in entries.flatten() {
                let Ok(file_type) = entry.file_type() else { continue };
                if file_type.is_symlink() {
                    self.link(&entry.path());
                } else if file_type.is_dir() {
                    stack.push((entry.path(), false));
                } else if let Ok(meta) = entry.metadata() {
                    self.file(&entry.path(), &meta);
                }
            }
        }
    }

    /// Top-level entries are shared out over threads; each subfolder is then
    /// walked by one thread.
    fn dir_parallel(&self, dir: &Path, remove_self: bool) -> bool {
        let Some(held) = self.enter(dir) else { return false };
        let entries: Vec<fs::DirEntry> = match fs::read_dir(dir) {
            Ok(entries) => entries.flatten().collect(),
            Err(_) => return false,
        };
        let mut subdirs = Vec::new();
        for entry in &entries {
            if self.ctx.cancelled() {
                return true;
            }
            let Ok(file_type) = entry.file_type() else { continue };
            if file_type.is_symlink() {
                self.link(&entry.path());
            } else if file_type.is_dir() {
                subdirs.push(entry.path());
            } else if let Ok(meta) = entry.metadata() {
                self.file(&entry.path(), &meta);
            }
        }
        let next = AtomicUsize::new(0);
        let threads = crate::usage::default_threads().min(subdirs.len()).max(1);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(sub) = subdirs.get(i) else { break };
                        self.dir(sub, true);
                    }
                });
            }
        });
        drop(held);
        if self.mode == Mode::Apply && remove_self {
            let _ = fs::remove_dir(dir);
        }
        true
    }

    fn matching(&self, dir: &Path, prefixes: &[&str], suffix: &str) -> bool {
        let Ok(entries) = fs::read_dir(dir) else { return false };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if !name.ends_with(suffix) || !prefixes.iter().any(|p| name.starts_with(p)) {
                continue;
            }
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                self.file(&entry.path(), &meta);
            }
        }
        true
    }
}

/// Deletes one file, clearing the read-only flag if that is what stops it.
fn delete_file(path: &Path) -> bool {
    if fs::remove_file(path).is_ok() {
        return true;
    }
    if let Ok(meta) = fs::metadata(path) {
        let mut permissions = meta.permissions();
        if permissions.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            if fs::set_permissions(path, permissions).is_ok() {
                return fs::remove_file(path).is_ok();
            }
        }
    }
    false
}

/// Cleans (or, in Preview, measures) every target, in order.
pub fn clean(targets: &[CleanTarget], mode: Mode, ctx: &ActionContext) -> CleanReport {
    clean_with(targets, mode, ctx, &protected_roots(), SystemTime::now())
}

/// [`clean`] with the protected list and the clock passed in, for tests.
pub fn clean_with(targets: &[CleanTarget], mode: Mode, ctx: &ActionContext, protected: &[PathBuf], now: SystemTime) -> CleanReport {
    let mut report = CleanReport::default();
    // The same folder can be reached by two names (TEMP is often a short
    // 8.3 path). Clean it once, or a preview would count it twice.
    let mut seen = std::collections::HashSet::new();
    for target in targets {
        let key = fs::canonicalize(&target.path).unwrap_or_else(|_| target.path.clone());
        if !seen.insert(key) {
            continue;
        }
        let mut location = LocationReport {
            label: target.label.clone(),
            path: target.path.clone(),
            state: LocationState::Done,
            files: 0,
            bytes: 0,
            locked: 0,
            kept_recent: 0,
            links_skipped: 0,
        };

        if let Some(reason) = refusal(&target.path, protected) {
            location.state = LocationState::Refused(reason);
            report.locations.push(location);
            continue;
        }
        if fs::symlink_metadata(&target.path).is_err() {
            location.state = LocationState::Missing;
            report.locations.push(location);
            continue;
        }
        if target.needs_admin && !ctx.is_admin {
            location.state = LocationState::NeedsAdmin;
            report.locations.push(location);
            continue;
        }

        let walk = Walk {
            mode,
            ctx,
            keep_after: (target.min_age > Duration::ZERO).then(|| now - target.min_age),
            root: fs::canonicalize(&target.path).unwrap_or_else(|_| target.path.clone()),
            remove_links: target.kind == TargetKind::Folder,
            tally: Tally::default(),
        };
        let readable = match target.kind {
            TargetKind::Contents => walk.dir_parallel(&target.path, false),
            TargetKind::Folder => walk.dir_parallel(&target.path, true),
            TargetKind::File => match fs::metadata(&target.path) {
                Ok(meta) if meta.is_file() => {
                    walk.file(&target.path, &meta);
                    true
                }
                _ => false,
            },
            TargetKind::Matching { prefixes, suffix } => walk.matching(&target.path, prefixes, suffix),
        };

        let t = &walk.tally;
        location.files = t.files.load(Ordering::Relaxed);
        location.bytes = t.bytes.load(Ordering::Relaxed);
        location.locked = t.locked.load(Ordering::Relaxed);
        location.kept_recent = t.kept_recent.load(Ordering::Relaxed);
        location.links_skipped = t.links_skipped.load(Ordering::Relaxed);
        if !readable {
            location.state = LocationState::Unreadable;
        }
        report.locations.push(location);
        if ctx.cancelled() {
            break;
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    const HOUR: Duration = Duration::from_secs(3600);

    struct TempTree(PathBuf);
    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn tree(name: &str) -> TempTree {
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("pctools-clean-{name}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(root.join("cache/a/b")).unwrap();
        fs::write(root.join("cache/top.tmp"), vec![0u8; 100]).unwrap();
        fs::write(root.join("cache/a/one.tmp"), vec![0u8; 200]).unwrap();
        fs::write(root.join("cache/a/b/two.tmp"), vec![0u8; 300]).unwrap();
        TempTree(root)
    }

    fn age(path: &Path, by: Duration) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - by)
            .unwrap();
    }

    fn ctx() -> ActionContext {
        ActionContext::new(false)
    }

    fn run(targets: &[CleanTarget], mode: Mode) -> CleanReport {
        clean_with(targets, mode, &ctx(), &[], SystemTime::now())
    }

    #[test]
    fn preview_counts_and_changes_nothing() {
        let t = tree("preview");
        let target = CleanTarget::contents("cache", t.0.join("cache"));
        let report = run(&[target], Mode::Preview);
        assert_eq!((report.files(), report.bytes()), (3, 600));
        assert!(t.0.join("cache/a/b/two.tmp").exists(), "preview must not delete");
        assert!(t.0.join("cache/top.tmp").exists());
    }

    #[test]
    fn apply_deletes_exactly_what_preview_promised() {
        let t = tree("apply");
        let target = CleanTarget::contents("cache", t.0.join("cache"));
        let preview = run(std::slice::from_ref(&target), Mode::Preview);
        let applied = run(&[target], Mode::Apply);
        assert_eq!((applied.files(), applied.bytes()), (preview.files(), preview.bytes()));
        assert!(t.0.join("cache").exists(), "Contents keeps the folder itself");
        assert_eq!(
            fs::read_dir(t.0.join("cache")).unwrap().count(),
            0,
            "and empties it, subfolders included"
        );
    }

    #[test]
    fn folder_kind_removes_the_folder_too() {
        let t = tree("folder");
        let report = run(&[CleanTarget::new("old", t.0.join("cache"), TargetKind::Folder)], Mode::Apply);
        assert_eq!(report.files(), 3);
        assert!(!t.0.join("cache").exists());
    }

    #[test]
    fn recent_files_are_kept() {
        let t = tree("recent");
        age(&t.0.join("cache/top.tmp"), 48 * HOUR);
        age(&t.0.join("cache/a/one.tmp"), 48 * HOUR);
        let target = CleanTarget::contents("temp", t.0.join("cache")).older_than(24 * HOUR);
        let report = run(&[target], Mode::Apply);
        assert!(t.0.join("cache/a/b/two.tmp").exists(), "the fresh file stays");
        if cfg!(windows) {
            // Created a moment ago, whatever the modified time says: an
            // installer's copied files look exactly like this.
            assert_eq!((report.files(), report.kept_recent()), (0, 3));
        } else {
            assert_eq!((report.files(), report.bytes(), report.kept_recent()), (2, 300, 1));
            assert!(!t.0.join("cache/a/one.tmp").exists());
        }
    }

    #[test]
    fn single_file_and_matching_targets() {
        let t = tree("match");
        let dir = t.0.join("explorer");
        fs::create_dir_all(dir.join("sub")).unwrap();
        for name in ["thumbcache_256.db", "IconCache_16.db", "thumbcache_idx.txt", "other.db"] {
            fs::write(dir.join(name), b"1234").unwrap();
        }
        fs::write(dir.join("sub/thumbcache_1.db"), b"1234").unwrap();
        let matching = CleanTarget::new(
            "thumbs",
            &dir,
            TargetKind::Matching {
                prefixes: &["thumbcache_", "iconcache_"],
                suffix: ".db",
            },
        );
        let file = CleanTarget::new("dump", t.0.join("cache/top.tmp"), TargetKind::File);
        let report = run(&[matching, file], Mode::Apply);
        assert_eq!(report.locations[0].files, 2, "case-insensitive, top level only, .db only");
        assert!(dir.join("other.db").exists() && dir.join("thumbcache_idx.txt").exists() && dir.join("sub/thumbcache_1.db").exists());
        assert_eq!(report.locations[1].files, 1);
        assert!(!t.0.join("cache/top.tmp").exists());
    }

    #[test]
    fn read_only_files_are_deleted() {
        let t = tree("readonly");
        let file = t.0.join("cache/top.tmp");
        let mut p = fs::metadata(&file).unwrap().permissions();
        p.set_readonly(true);
        fs::set_permissions(&file, p).unwrap();
        let report = run(&[CleanTarget::new("ro", &file, TargetKind::File)], Mode::Apply);
        assert_eq!(report.files(), 1);
        assert!(!file.exists());
    }

    #[test]
    fn missing_and_admin_targets_are_reported_not_failed() {
        let t = tree("states");
        let missing = CleanTarget::contents("Brave", t.0.join("nope"));
        let admin = CleanTarget::contents("System temp", t.0.join("cache")).admin();
        let report = run(&[missing, admin], Mode::Apply);
        assert_eq!(report.locations[0].state, LocationState::Missing);
        assert_eq!(report.locations[1].state, LocationState::NeedsAdmin);
        assert!(t.0.join("cache/top.tmp").exists(), "admin-only target untouched without admin");

        let report = clean_with(
            &[CleanTarget::contents("System temp", t.0.join("cache")).admin()],
            Mode::Apply,
            &ActionContext::new(true),
            &[],
            SystemTime::now(),
        );
        assert_eq!(report.files(), 3, "and cleaned with admin");
    }

    #[test]
    fn protected_and_root_paths_are_refused() {
        let t = tree("refuse");
        let protected = vec![t.0.join("cache")];
        for (path, why) in [
            (t.0.join("cache"), "protected"),
            (t.0.join("cache/"), "protected"),
            (PathBuf::from(if cfg!(windows) { "C:\\" } else { "/" }), "root"),
            (PathBuf::from("relative/path"), "absolute"),
            (t.0.join("cache/../cache"), ".."),
        ] {
            let report = clean_with(
                &[CleanTarget::contents("x", &path)],
                Mode::Apply,
                &ctx(),
                &protected,
                SystemTime::now(),
            );
            match &report.locations[0].state {
                LocationState::Refused(reason) => assert!(reason.contains(why), "{path:?}: {reason}"),
                other => panic!("{path:?} was not refused: {other:?}"),
            }
        }
        assert!(t.0.join("cache/a/b/two.tmp").exists());

        // A folder above a protected one would empty it too.
        let report = clean_with(
            &[CleanTarget::contents("x", t.0.join("cache"))],
            Mode::Apply,
            &ctx(),
            &[t.0.join("cache/a")],
            SystemTime::now(),
        );
        assert!(matches!(report.locations[0].state, LocationState::Refused(_)));
        assert!(t.0.join("cache/top.tmp").exists());
    }

    #[test]
    fn the_environment_protects_the_home_folder() {
        let protected = protected_roots();
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            assert!(refusal(Path::new(&home), &protected).is_some());
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_are_never_followed_or_cleaned_through() {
        let t = tree("links");
        let outside = t.0.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("precious.txt"), b"keep me").unwrap();
        std::os::unix::fs::symlink(&outside, t.0.join("cache/link-to-outside")).unwrap();
        std::os::unix::fs::symlink(outside.join("precious.txt"), t.0.join("cache/file-link")).unwrap();

        let report = run(&[CleanTarget::contents("cache", t.0.join("cache"))], Mode::Apply);
        assert_eq!(report.files(), 3);
        assert_eq!(report.locations[0].links_skipped, 2);
        assert!(outside.join("precious.txt").exists(), "nothing behind a link is touched");

        // A target that is itself a link is refused outright.
        std::os::unix::fs::symlink(&outside, t.0.join("target-link")).unwrap();
        let report = run(&[CleanTarget::contents("link", t.0.join("target-link"))], Mode::Apply);
        assert!(matches!(report.locations[0].state, LocationState::Refused(_)));
        assert!(outside.join("precious.txt").exists());

        // Removing a whole folder removes the link entries, not their targets.
        let report = run(&[CleanTarget::new("old", t.0.join("cache"), TargetKind::Folder)], Mode::Apply);
        assert_eq!(report.locations[0].links_skipped, 0);
        assert!(!t.0.join("cache").exists(), "nothing left behind");
        assert!(outside.join("precious.txt").exists());
    }

    #[test]
    fn many_files_in_many_folders() {
        let t = tree("many");
        let root = t.0.join("big");
        for d in 0..40 {
            let dir = root.join(format!("d{d}/nested/deeper"));
            fs::create_dir_all(&dir).unwrap();
            for f in 0..25 {
                fs::write(dir.join(format!("{f}.bin")), vec![1u8; f]).unwrap();
            }
        }
        let preview = run(&[CleanTarget::contents("big", &root)], Mode::Preview);
        assert_eq!(preview.files(), 1000);
        let applied = run(&[CleanTarget::contents("big", &root)], Mode::Apply);
        assert_eq!((applied.files(), applied.bytes()), (preview.files(), preview.bytes()));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }

    #[test]
    fn the_same_folder_by_two_names_is_counted_once() {
        let t = tree("twice");
        let a = CleanTarget::contents("one", t.0.join("cache"));
        let b = CleanTarget::contents("two", t.0.join("cache").join("."));
        let report = run(&[a.clone(), b, a], Mode::Preview);
        assert_eq!(report.files(), 3);
        assert_eq!(report.locations.len(), 1);
    }

    #[test]
    fn a_cancelled_run_stops() {
        let t = tree("cancel");
        let c = ctx();
        c.progress.cancel.store(true, Ordering::Relaxed);
        let report = clean_with(
            &[CleanTarget::contents("cache", t.0.join("cache"))],
            Mode::Apply,
            &c,
            &[],
            SystemTime::now(),
        );
        assert_eq!(report.files(), 0);
        assert!(t.0.join("cache/a/b/two.tmp").exists());
    }
}
