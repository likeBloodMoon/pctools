//! Finds files whose bytes are identical. Reads and reports; never deletes,
//! moves or links anything.
//!
//! Candidates are narrowed cheaply: only files of the same size can match,
//! then only those whose first and last few KB match. The verdict itself
//! comes from reading the files side by side and comparing every byte, so a
//! hash collision can never make two different files look the same.
//!
//! Names that are hard links to one file are that file, not copies of it:
//! they are listed together and count once. A file whose data is not on
//! this PC (a cloud placeholder) is never opened for reading, and a file
//! that changes while it is read is left out rather than judged.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs::Metadata;
use std::hash::{DefaultHasher, Hasher};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use serde::Serialize;

use crate::usage::{ScanProgress, WorkQueue, default_threads};

/// Bytes read from each end of a file to tell same-size files apart.
const SAMPLE: u64 = 4096;
/// Files read side by side at once. Larger sets are hashed first.
const SIDE_BY_SIDE: usize = 16;
/// Read buffers for one comparison, shared between its files.
const BUDGET: u64 = 8 << 20;
const MIN_BLOCK: u64 = 64 << 10;
const MAX_BLOCK: u64 = 1 << 20;

/// Files smaller than this are left out unless asked otherwise.
pub const DEFAULT_MINIMUM: u64 = 1 << 20;

#[derive(Debug, Clone)]
pub struct Options {
    /// Files smaller than this are not compared. Empty files never are.
    pub minimum_size: u64,
    /// Folders not to look in, with everything under them.
    pub leave_out: Vec<PathBuf>,
    /// Folders listed at the same time.
    pub threads: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            minimum_size: DEFAULT_MINIMUM,
            leave_out: Vec::new(),
            threads: default_threads(),
        }
    }
}

/// A file's identity on its volume: two names with the same id are hard
/// links to one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileId {
    pub volume: u64,
    pub file: u128,
}

/// What the file system says about a file, read without reading its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub id: FileId,
    pub size: u64,
    /// Last write time, in the platform's own units; only compared.
    pub modified: i128,
    /// Names the file has on its volume, wherever they are.
    pub links: u64,
}

/// What is behind a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    File(Facts),
    /// A file Windows compressed (CompactOS). Seen only when the name itself
    /// is opened: its real bytes come only through Windows' filter, and a
    /// handle that shows this reads the raw, compressed stream.
    Compressed(Facts),
    /// The data is somewhere else, such as a cloud placeholder.
    NotHere,
    /// A link, a junction or another special entry: not followed, not read.
    Special,
    /// The file system gives no file ID, so hard links can't be told from
    /// copies (some network shares).
    NoId,
}

/// What the finder needs from the file system. pctools-win has the Windows
/// one, which knows cloud files; [`StdFiles`] is std alone.
pub trait FileSystem: Sync {
    type File: Read + Seek;
    /// Whether a folder listing marks this entry's data as somewhere else.
    /// Must not open anything.
    fn not_on_this_pc(&self, listed: &Metadata) -> bool;
    /// What is behind a name, without reading data or following a link.
    fn identify(&self, path: &Path) -> io::Result<Found>;
    /// Opens a file's data: through Windows' filter if `identify` said it
    /// is compressed, otherwise as the name itself. Must never start a
    /// download.
    fn open(&self, path: &Path, compressed: bool) -> io::Result<Self::File>;
    /// What an open file is now.
    fn state(&self, file: &Self::File) -> io::Result<Found>;
    /// Every name the file behind `path` has on its volume.
    fn all_names(&self, path: &Path) -> io::Result<Vec<PathBuf>>;
}

/// The file system through std. Enough on Linux, where hard links are
/// told apart by device and inode and there are no cloud placeholders.
#[cfg(unix)]
pub struct StdFiles;

#[cfg(unix)]
impl StdFiles {
    fn found(meta: &Metadata) -> Found {
        use std::os::unix::fs::MetadataExt;
        if !meta.file_type().is_file() {
            return Found::Special;
        }
        Found::File(Facts {
            id: FileId {
                volume: meta.dev(),
                file: meta.ino() as u128,
            },
            size: meta.len(),
            modified: meta.mtime() as i128 * 1_000_000_000 + meta.mtime_nsec() as i128,
            links: meta.nlink(),
        })
    }
}

#[cfg(unix)]
impl FileSystem for StdFiles {
    type File = std::fs::File;

    fn not_on_this_pc(&self, _listed: &Metadata) -> bool {
        false
    }

    fn identify(&self, path: &Path) -> io::Result<Found> {
        Ok(Self::found(&std::fs::symlink_metadata(path)?))
    }

    fn open(&self, path: &Path, _compressed: bool) -> io::Result<std::fs::File> {
        std::fs::File::open(path)
    }

    fn state(&self, file: &std::fs::File) -> io::Result<Found> {
        Ok(Self::found(&file.metadata()?))
    }

    /// Unix keeps no list of a file's names.
    fn all_names(&self, _path: &Path) -> io::Result<Vec<PathBuf>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// One file in a group.
#[derive(Debug, Clone, Serialize)]
pub struct Member {
    /// Its names inside the folder searched. More than one means hard
    /// links: the same file, not copies.
    #[serde(serialize_with = "lossy_all")]
    pub names: Vec<PathBuf>,
    /// Names it has in all. More than `names` means it lives on under
    /// other names, so removing these would free nothing.
    pub links: u64,
    /// Its other names, outside the folder searched or in a folder left out.
    /// Empty while `links` is more than `names` when the file system can't
    /// list them.
    #[serde(serialize_with = "lossy_all")]
    pub elsewhere: Vec<PathBuf>,
}

impl Member {
    fn freeable(&self) -> bool {
        self.links <= self.names.len() as u64
    }
}

/// Files with the same bytes.
#[derive(Debug, Clone, Serialize)]
pub struct Group {
    /// Size of each one.
    pub size: u64,
    pub files: Vec<Member>,
    /// What keeping one and removing the others would free.
    pub wasted: u64,
}

impl Group {
    /// Sorts the files and works out what removing all but one frees.
    pub fn new(size: u64, mut files: Vec<Member>) -> Self {
        for f in &mut files {
            f.names.sort();
            f.elsewhere.sort();
        }
        files.sort_by(|a, b| a.names.cmp(&b.names));
        // Keep a file with names elsewhere if there is one: removing its
        // names here would free nothing anyway.
        let freeable = files.iter().filter(|f| f.freeable()).count() as u64;
        let removable = freeable.min(files.len() as u64 - 1);
        Self {
            size,
            wasted: size.saturating_mul(removable),
            files,
        }
    }
}

/// What was passed over, and why.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Skipped {
    /// Files and folders whose data is only in the cloud or offline. They
    /// are not opened, so nothing is downloaded.
    pub not_on_this_pc: u64,
    /// Links, junctions and other special entries, never followed.
    pub special: u64,
    /// Files that could not be opened or read, often because a program
    /// holds them.
    pub unreadable: u64,
    /// Files that changed while they were being read.
    pub changed: u64,
    /// Folders that could not be opened.
    pub folders: u64,
    /// Files on a drive that gives no file IDs, where hard links can't be
    /// told from copies.
    pub no_id: u64,
}

impl Skipped {
    fn add(&mut self, other: Skipped) {
        self.not_on_this_pc += other.not_on_this_pc;
        self.special += other.special;
        self.unreadable += other.unreadable;
        self.changed += other.changed;
        self.folders += other.folders;
        self.no_id += other.no_id;
    }

    fn count(&mut self, why: Lost) {
        match why {
            Lost::NotHere => self.not_on_this_pc += 1,
            Lost::Unreadable => self.unreadable += 1,
            Lost::Changed => self.changed += 1,
            Lost::Stopped => {}
        }
    }

    /// One line per reason, for the window and the command line alike.
    pub fn reasons(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut add = |n: u64, one: &str, many: &str| {
            if n > 0 {
                out.push(format!("{n} {}", if n == 1 { one } else { many }));
            }
        };
        add(
            self.not_on_this_pc,
            "file or folder only in the cloud or offline was not opened, so nothing was downloaded",
            "files or folders only in the cloud or offline were not opened, so nothing was downloaded",
        );
        add(
            self.special,
            "link or special file was not followed",
            "links or special files were not followed",
        );
        add(
            self.unreadable,
            "file could not be read, often because a program has it open",
            "files could not be read, often because a program has them open",
        );
        add(
            self.changed,
            "file changed while it was being read and was left out",
            "files changed while they were being read and were left out",
        );
        add(self.folders, "folder could not be opened", "folders could not be opened");
        add(
            self.no_id,
            "file on a drive that can't tell hard links from copies was not compared",
            "files on a drive that can't tell hard links from copies were not compared",
        );
        out
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Duplicates {
    #[serde(serialize_with = "lossy")]
    pub root: PathBuf,
    pub minimum_size: u64,
    /// Largest waste first.
    pub groups: Vec<Group>,
    /// Over every group, also when `groups` is cut short for display.
    pub group_count: u64,
    pub copies: u64,
    pub wasted: u64,
    /// Names of files at or over the minimum size that were looked at.
    pub files: u64,
    pub skipped: Skipped,
    /// Folders not searched because Windows and programs keep copies there
    /// on purpose.
    #[serde(serialize_with = "lossy_all")]
    pub left_out: Vec<PathBuf>,
    pub cancelled: bool,
    pub duration_ms: u64,
}

impl Duplicates {
    /// The folder searched is itself one of those left out.
    pub fn root_left_out(&self) -> bool {
        self.left_out.first() == Some(&self.root) && self.files == 0
    }
}

/// Why a folder is left out, to finish "left out because …".
pub fn why_left_out(folder: &Path) -> &'static str {
    // The last name, split at either separator as Windows does, so sample
    // paths read the same on any system.
    let path = folder.to_string_lossy().to_lowercase();
    match path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default() {
        "$recycle.bin" => "it holds files you deleted",
        "system volume information" => "only Windows uses it",
        _ => "Windows and programs keep copies there on purpose, and removing one breaks them",
    }
}

/// The folders left out, gathered under their reason, in order.
pub fn left_out_by_reason(folders: &[PathBuf]) -> Vec<(&'static str, Vec<&Path>)> {
    let mut out: Vec<(&'static str, Vec<&Path>)> = Vec::new();
    for f in folders {
        let why = why_left_out(f);
        match out.iter_mut().find(|(w, _)| *w == why) {
            Some((_, list)) => list.push(f),
            None => out.push((why, vec![f])),
        }
    }
    out
}

/// A path without Windows' long-path prefix, the way people write it.
fn plain(path: &Path) -> PathBuf {
    use std::path::{Component, Prefix};
    let mut parts = path.components();
    let start = match parts.next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::VerbatimDisk(d) => PathBuf::from(format!("{}:\\", d as char)),
            Prefix::VerbatimUNC(server, share) => {
                let mut s = std::ffi::OsString::from(r"\\");
                s.push(server);
                s.push(r"\");
                s.push(share);
                s.push(r"\");
                PathBuf::from(s)
            }
            _ => return path.to_path_buf(),
        },
        _ => return path.to_path_buf(),
    };
    parts.filter(|c| matches!(c, Component::Normal(_))).fold(start, |p, c| p.join(c))
}

fn lossy<S: serde::Serializer>(path: &Path, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&path.to_string_lossy())
}

fn lossy_all<S: serde::Serializer>(paths: &[PathBuf], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(paths.iter().map(|p| p.to_string_lossy()))
}

/// Why a candidate dropped out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lost {
    NotHere,
    Unreadable,
    Changed,
    /// Stop was pressed; not counted.
    Stopped,
}

fn read_error(e: io::Error) -> Lost {
    // Shorter than it said it was: it changed under us.
    if e.kind() == io::ErrorKind::UnexpectedEof {
        Lost::Changed
    } else {
        Lost::Unreadable
    }
}

/// A path as compared with the folders to leave out: no long-path prefix,
/// one kind of separator, no trailing one. `windows` takes `\` and `/`
/// both as separators and keeps a drive root's (`C:\`); it is passed in so
/// the Windows forms are tested everywhere.
fn folder_key(path: &[u8], windows: bool) -> Vec<u8> {
    let sep = if windows { b'\\' } else { b'/' };
    let mut b: Vec<u8> = if windows {
        let b: Vec<u8> = path.iter().map(|&c| if c == b'/' { b'\\' } else { c }).collect();
        if let Some(unc) = b.strip_prefix(br"\\?\UNC\") {
            [br"\\".as_slice(), unc].concat()
        } else {
            b.strip_prefix(br"\\?\").map_or(b.clone(), <[u8]>::to_vec)
        }
    } else {
        path.to_vec()
    };
    while b.len() > 1 && b.last() == Some(&sep) && !(windows && b.len() == 3 && b[1] == b':') {
        b.pop();
    }
    b
}

/// `path` is `folder` or inside it. Letter case is ignored, as Windows does.
fn within_as(path: &[u8], folder: &[u8], windows: bool) -> bool {
    let sep = if windows { b'\\' } else { b'/' };
    let (p, f) = (folder_key(path, windows), folder_key(folder, windows));
    p.len() >= f.len() && p[..f.len()].eq_ignore_ascii_case(&f) && (p.len() == f.len() || p[f.len()] == sep || f.last() == Some(&sep))
}

fn within(path: &Path, folder: &Path) -> bool {
    within_as(
        path.as_os_str().as_encoded_bytes(),
        folder.as_os_str().as_encoded_bytes(),
        cfg!(windows),
    )
}

#[derive(Default)]
struct Listed {
    files: Vec<(PathBuf, u64)>,
    skipped: Skipped,
    left_out: Vec<PathBuf>,
}

/// Where the search starts: the root as given (made absolute), the same
/// folder's real path, and the folders to leave out in both forms.
struct Roots<'a> {
    given: &'a Path,
    real: &'a Path,
    leave_out: Vec<PathBuf>,
}

impl Roots<'_> {
    /// Whether `path`, under the root as given, is a folder to leave out,
    /// written either way. The walk never follows a link, so the real path
    /// of anything it lists is the real root plus the same names.
    fn left_out(&self, path: &Path) -> bool {
        let real = self.real.join(path.strip_prefix(self.given).unwrap_or(path));
        self.leave_out.iter().any(|f| within(path, f) || within(&real, f))
    }
}

fn list<F: FileSystem>(queue: &WorkQueue, roots: &Roots, options: &Options, fs: &F, progress: &ScanProgress) -> Listed {
    let mut out = Listed::default();
    let minimum = options.minimum_size.max(1);
    while let Some((dir, _)) = queue.next(&progress.cancel) {
        let mut found = Vec::new();
        match std::fs::read_dir(&dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let (Ok(kind), Ok(meta)) = (entry.file_type(), entry.metadata()) else {
                        continue;
                    };
                    let path = entry.path();
                    if kind.is_symlink() {
                        out.skipped.special += 1;
                    } else if kind.is_dir() {
                        if fs.not_on_this_pc(&meta) {
                            out.skipped.not_on_this_pc += 1;
                        } else if roots.left_out(&path) {
                            out.left_out.push(path);
                        } else {
                            found.push((path, 0));
                        }
                    } else if !kind.is_file() {
                        out.skipped.special += 1;
                    } else {
                        progress.files.fetch_add(1, Ordering::Relaxed);
                        progress.bytes.fetch_add(meta.len(), Ordering::Relaxed);
                        if meta.len() < minimum {
                            continue;
                        }
                        if fs.not_on_this_pc(&meta) {
                            out.skipped.not_on_this_pc += 1;
                        } else {
                            out.files.push((path, meta.len()));
                        }
                    }
                }
            }
            Err(_) => out.skipped.folders += 1,
        }
        queue.push(found);
        queue.finished_one();
    }
    out
}

/// Finds identical files under `root`. Read-only.
pub fn find<F: FileSystem>(root: &Path, options: &Options, fs: &F, progress: &ScanProgress) -> io::Result<Duplicates> {
    let started = Instant::now();
    // Every path is the root plus names, so it is made absolute once: on
    // Windows that also turns `C:`, `.`, `..` and `/` into the form the
    // folders to leave out are in.
    let root = &std::path::absolute(root)?;
    let mut result = Duplicates {
        root: root.to_path_buf(),
        minimum_size: options.minimum_size.max(1),
        groups: Vec::new(),
        group_count: 0,
        copies: 0,
        wasted: 0,
        files: 0,
        skipped: Skipped::default(),
        left_out: Vec::new(),
        cancelled: false,
        duration_ms: 0,
    };
    // Checked before anything is read, so a missing folder is an error.
    std::fs::read_dir(root)?;
    // Short 8.3 names, junctions and device paths reach the same folders
    // by other spellings; the real paths settle it. A root
    // whose real path can't be had isn't searched: a folder to leave out
    // could hide behind it.
    let real_root = std::fs::canonicalize(root)
        .map_err(|e| io::Error::new(e.kind(), format!("can't tell which folder {} really is: {e}", root.display())))?;
    let mut leave_out = options.leave_out.clone();
    leave_out.extend(options.leave_out.iter().filter_map(|f| std::fs::canonicalize(f).ok()));
    let roots = Roots {
        given: root,
        real: &real_root,
        leave_out,
    };
    if roots.left_out(root) {
        result.left_out.push(root.to_path_buf());
        return Ok(result);
    }

    progress.set_step("Listing files");
    let queue = WorkQueue::new(vec![(root.to_path_buf(), 0)]);
    let listed: Vec<Listed> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..options.threads.max(1))
            .map(|_| s.spawn(|| list(&queue, &roots, options, fs, progress)))
            .collect();
        workers.into_iter().map(|w| w.join().unwrap_or_default()).collect()
    });
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for l in listed {
        result.files += l.files.len() as u64;
        result.skipped.add(l.skipped);
        result.left_out.extend(l.left_out);
        for (path, size) in l.files {
            by_size.entry(size).or_default().push(path);
        }
    }
    result.left_out.sort();
    // Only sizes shared by two names are worth opening; the biggest first,
    // so a scan that is stopped has found what matters most.
    let mut sizes: Vec<(u64, &[PathBuf])> = by_size
        .iter()
        .filter(|(_, names)| names.len() > 1)
        .map(|(size, names)| (*size, names.as_slice()))
        .collect();
    sizes.sort_unstable_by_key(|s| std::cmp::Reverse(s.0));

    progress.set_step("Comparing files of the same size");
    progress.files.store(0, Ordering::Relaxed);
    progress.bytes.store(0, Ordering::Relaxed);
    // NTFS updates a file's size only in the folder entry it was written
    // through, so a listing can show another hard link of it at an old
    // size. Such names are compared again at their real size afterwards.
    let moved = Mutex::new(Vec::new());
    let mut by_result: HashMap<u64, (Vec<Group>, Skipped)> = compare_sizes(fs, &sizes, options.threads, Some(&moved), progress);
    let moved = moved.into_inner().unwrap_or_default();
    let mut again: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for (path, size) in &moved {
        if *size >= result.minimum_size {
            // The names listed at that size, less those that moved on.
            again
                .entry(*size)
                .or_insert_with(|| {
                    let listed = by_size.get(size).map_or(&[][..], Vec::as_slice);
                    listed.iter().filter(|n| !moved.iter().any(|(m, _)| m == *n)).cloned().collect()
                })
                .push(path.clone());
        }
    }
    let again: Vec<(u64, &[PathBuf])> = again.iter().map(|(size, names)| (*size, names.as_slice())).collect();
    by_result.extend(compare_sizes(fs, &again, options.threads, None, progress));
    for (groups, skipped) in by_result.into_values() {
        result.groups.extend(groups);
        result.skipped.add(skipped);
    }
    // A file with more names than were found: the listing missed some (a
    // folder it couldn't open, a stale size) or they are elsewhere. Asking
    // for all of them says which.
    for group in &mut result.groups {
        if group.files.iter().all(|m| m.links <= m.names.len() as u64) {
            continue;
        }
        for m in &mut group.files {
            if m.links <= m.names.len() as u64 {
                continue;
            }
            let Ok(all) = fs.all_names(&m.names[0]) else { continue };
            // Compared by real path: the listing keeps the root as typed,
            // short 8.3 names included, and the file system answers with
            // long ones.
            let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            let have: Vec<PathBuf> = m.names.iter().map(|n| real(n)).collect();
            for name in all {
                let r = real(&name);
                if have.iter().any(|h| within(h, &r) && within(&r, h)) {
                    continue;
                }
                let inside = within(&r, &real_root) && !roots.leave_out.iter().any(|f| within(&name, f) || within(&r, f));
                // Names inside are written from the root as given, like the
                // ones the listing found.
                match r.strip_prefix(&real_root) {
                    Ok(rel) if inside => m.names.push(root.join(rel)),
                    _ if inside => m.names.push(plain(&r)),
                    _ => m.elsewhere.push(plain(&r)),
                }
            }
        }
        *group = Group::new(group.size, std::mem::take(&mut group.files));
    }
    result.groups.sort_by(|a, b| {
        b.wasted
            .cmp(&a.wasted)
            .then(b.size.cmp(&a.size))
            .then_with(|| a.files[0].names.cmp(&b.files[0].names))
    });
    result.group_count = result.groups.len() as u64;
    result.copies = result.groups.iter().map(|g| g.files.len() as u64).sum();
    result.wasted = result.groups.iter().fold(0u64, |sum, g| sum.saturating_add(g.wasted));
    result.cancelled = progress.cancel.load(Ordering::Relaxed);
    result.duration_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}

/// Compares each set of same-size names, on a few threads. The groups and
/// what was skipped, by size.
fn compare_sizes<F: FileSystem>(
    fs: &F,
    sizes: &[(u64, &[PathBuf])],
    threads: usize,
    moved: Option<&Mutex<Vec<(PathBuf, u64)>>>,
    progress: &ScanProgress,
) -> HashMap<u64, (Vec<Group>, Skipped)> {
    // Reading whole files from many threads at once makes a hard disk seek
    // between them; a few keep an SSD busy.
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads.clamp(1, 4))
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    while let Some((size, names)) = sizes.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if progress.cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        let mut skipped = Skipped::default();
                        let groups = same_size(fs, *size, names, moved, progress, &mut skipped);
                        out.push((*size, (groups, skipped)));
                    }
                    out
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
    })
}

/// A file to compare: its names here and what it was when first looked at.
struct Candidate {
    names: Vec<PathBuf>,
    facts: Facts,
    /// How its data is opened; decided once, not compared.
    compressed: bool,
}

/// The groups among names listed with `size` bytes. A hard-linked name that
/// turns out to have another size goes to `moved`, if given, to be compared
/// at that size; any other is counted as changed.
fn same_size<F: FileSystem>(
    fs: &F,
    size: u64,
    names: &[PathBuf],
    moved: Option<&Mutex<Vec<(PathBuf, u64)>>>,
    progress: &ScanProgress,
    skipped: &mut Skipped,
) -> Vec<Group> {
    // Hard links are one file: one candidate with several names.
    let mut files: Vec<Candidate> = Vec::new();
    let mut by_id: HashMap<FileId, usize> = HashMap::new();
    for name in names {
        progress.files.fetch_add(1, Ordering::Relaxed);
        match fs.identify(name) {
            Ok(found @ (Found::File(facts) | Found::Compressed(facts))) if facts.size == size => match by_id.entry(facts.id) {
                Entry::Occupied(e) => files[*e.get()].names.push(name.clone()),
                Entry::Vacant(e) => {
                    e.insert(files.len());
                    files.push(Candidate {
                        names: vec![name.clone()],
                        facts,
                        compressed: matches!(found, Found::Compressed(_)),
                    });
                }
            },
            Ok(Found::File(facts) | Found::Compressed(facts)) => match moved.map(|m| m.lock()) {
                Some(Ok(mut m)) if facts.links > 1 => m.push((name.clone(), facts.size)),
                _ => skipped.changed += 1,
            },
            Ok(Found::NotHere) => skipped.not_on_this_pc += 1,
            Ok(Found::Special) => skipped.special += 1,
            Ok(Found::NoId) => skipped.no_id += 1,
            Err(_) => skipped.unreadable += 1,
        }
    }
    if files.len() < 2 {
        return Vec::new();
    }

    let mut lost: Vec<Option<Lost>> = vec![None; files.len()];
    let all: Vec<usize> = (0..files.len()).collect();
    let buckets = if size > 2 * SAMPLE {
        split_by(&all, &mut lost, |i| sample(fs, &files[i], progress))
    } else {
        vec![all]
    };
    let mut classes = Vec::new();
    for bucket in buckets {
        if bucket.len() <= SIDE_BY_SIDE {
            classes.extend(compare(fs, &files, &bucket, None, &mut lost, progress).0);
        } else {
            for same_hash in split_by(&bucket, &mut lost, |i| digest(fs, &files[i], progress)) {
                classes.extend(in_rounds(fs, &files, same_hash, &mut lost, progress));
            }
        }
    }
    for why in lost.into_iter().flatten() {
        skipped.count(why);
    }
    classes
        .into_iter()
        .map(|class| {
            let members = class
                .into_iter()
                .map(|i| Member {
                    names: files[i].names.clone(),
                    links: files[i].facts.links,
                    elsewhere: Vec::new(),
                })
                .collect();
            Group::new(size, members)
        })
        .collect()
}

/// Sorts `set` by a key that equal files share, keeping only keys two or
/// more files have. A file whose key can't be read is marked lost.
fn split_by(set: &[usize], lost: &mut [Option<Lost>], key: impl Fn(usize) -> Result<u64, Lost>) -> Vec<Vec<usize>> {
    let mut by: HashMap<u64, Vec<usize>> = HashMap::new();
    for &i in set {
        match key(i) {
            Ok(k) => by.entry(k).or_default().push(i),
            Err(why) => lost[i] = Some(why),
        }
    }
    by.into_values().filter(|b| b.len() > 1).collect()
}

/// Whether an open file is still what it was when first looked at.
fn unchanged<F: FileSystem>(fs: &F, file: &F::File, then: &Facts) -> Result<(), Lost> {
    match fs.state(file) {
        Ok(Found::File(now)) if now == *then => Ok(()),
        Ok(Found::NotHere) => Err(Lost::NotHere),
        // A data handle that shows the compression reads the raw stream,
        // not the file's bytes: refused like any other change.
        Ok(_) => Err(Lost::Changed),
        Err(_) => Err(Lost::Unreadable),
    }
}

/// Opens a candidate's data, but only if it is still the same file and its
/// data is still on this PC: checked before the first byte is read.
fn open<F: FileSystem>(fs: &F, c: &Candidate) -> Result<F::File, Lost> {
    let file = fs.open(&c.names[0], c.compressed).map_err(|_| Lost::Unreadable)?;
    unchanged(fs, &file, &c.facts)?;
    Ok(file)
}

/// After the last byte: nothing more to read, and the file is as it was.
fn finish<F: FileSystem>(fs: &F, file: &mut F::File, c: &Candidate) -> Result<(), Lost> {
    let mut byte = [0u8];
    match file.read(&mut byte) {
        Ok(0) => unchanged(fs, file, &c.facts),
        Ok(_) => Err(Lost::Changed),
        Err(e) => Err(read_error(e)),
    }
}

/// A hash of the first and last few KB.
fn sample<F: FileSystem>(fs: &F, c: &Candidate, progress: &ScanProgress) -> Result<u64, Lost> {
    if progress.cancel.load(Ordering::Relaxed) {
        return Err(Lost::Stopped);
    }
    let mut file = open(fs, c)?;
    let mut buf = [0u8; 2 * SAMPLE as usize];
    let (head, tail) = buf.split_at_mut(SAMPLE as usize);
    file.read_exact(head).map_err(read_error)?;
    file.seek(SeekFrom::Start(c.facts.size - SAMPLE)).map_err(read_error)?;
    file.read_exact(tail).map_err(read_error)?;
    unchanged(fs, &file, &c.facts)?;
    progress.bytes.fetch_add(2 * SAMPLE, Ordering::Relaxed);
    let mut h = DefaultHasher::new();
    h.write(&buf);
    Ok(h.finish())
}

/// A hash of the whole file, to sort a large set before comparing.
fn digest<F: FileSystem>(fs: &F, c: &Candidate, progress: &ScanProgress) -> Result<u64, Lost> {
    let mut file = open(fs, c)?;
    let mut buf = vec![0u8; MAX_BLOCK.min(c.facts.size) as usize];
    let mut h = DefaultHasher::new();
    let mut left = c.facts.size;
    while left > 0 {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err(Lost::Stopped);
        }
        let want = left.min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..want]).map_err(read_error)?;
        h.write(&buf[..want]);
        progress.bytes.fetch_add(want as u64, Ordering::Relaxed);
        left -= want as u64;
    }
    finish(fs, &mut file, c)?;
    Ok(h.finish())
}

/// Reads the files in `set` side by side, block by block, and splits them
/// into sets with the same bytes. This is the verdict, so it compares bytes,
/// never hashes.
///
/// Without an anchor it returns every set of two or more and stops reading
/// a file as soon as it matches no other. With one, it follows only the
/// anchor's set: it returns that set (the anchor included, unless it was
/// lost) and, apart, the files that differed from it, read no further.
fn compare<F: FileSystem>(
    fs: &F,
    files: &[Candidate],
    set: &[usize],
    anchor: Option<usize>,
    lost: &mut [Option<Lost>],
    progress: &ScanProgress,
) -> (Vec<Vec<usize>>, Vec<usize>) {
    let size = files[set[0]].facts.size;
    let block = (BUDGET / set.len() as u64).clamp(MIN_BLOCK, MAX_BLOCK).min(size) as usize;
    let mut handles: Vec<Option<F::File>> = Vec::with_capacity(set.len());
    for &i in set {
        handles.push(match open(fs, &files[i]) {
            Ok(f) => Some(f),
            Err(why) => {
                lost[i] = Some(why);
                None
            }
        });
    }
    let mut buffers = vec![vec![0u8; block]; set.len()];
    // Positions in `set`, grouped by what has been read so far.
    let mut classes: Vec<Vec<usize>> = vec![(0..set.len()).filter(|&k| handles[k].is_some()).collect()];
    let anchor = anchor.and_then(|a| set.iter().position(|&i| i == a));
    let mut differ = Vec::new();
    let mut done = 0u64;
    while done < size {
        if progress.cancel.load(Ordering::Relaxed) {
            return (Vec::new(), Vec::new());
        }
        let want = (size - done).min(block as u64) as usize;
        for &k in classes.iter().flatten() {
            let Some(file) = handles[k].as_mut() else { continue };
            if let Err(e) = file.read_exact(&mut buffers[k][..want]) {
                lost[set[k]] = Some(read_error(e));
                handles[k] = None;
            } else {
                progress.bytes.fetch_add(want as u64, Ordering::Relaxed);
            }
        }
        let mut next: Vec<Vec<usize>> = Vec::new();
        for class in classes {
            let mut parts: Vec<Vec<usize>> = Vec::new();
            for k in class.into_iter().filter(|&k| handles[k].is_some()) {
                match parts.iter_mut().find(|p| buffers[p[0]][..want] == buffers[k][..want]) {
                    Some(p) => p.push(k),
                    None => parts.push(vec![k]),
                }
            }
            for part in parts {
                let follow = match anchor {
                    Some(a) => part.contains(&a),
                    None => part.len() > 1,
                };
                if follow {
                    next.push(part);
                } else {
                    for k in part {
                        handles[k] = None;
                        if anchor.is_some() {
                            differ.push(set[k]);
                        }
                    }
                }
            }
        }
        classes = next;
        done += want as u64;
        let more = match anchor {
            Some(_) => classes.first().is_some_and(|c| c.len() > 1),
            None => !classes.is_empty(),
        };
        if !more {
            break;
        }
    }
    if done < size {
        // Nothing left to compare with: no verdict to give.
        return (Vec::new(), differ);
    }
    let mut out = Vec::new();
    for class in classes {
        let mut same = Vec::new();
        for k in class {
            let Some(file) = handles[k].as_mut() else { continue };
            match finish(fs, file, &files[set[k]]) {
                Ok(()) => same.push(set[k]),
                Err(why) => lost[set[k]] = Some(why),
            }
        }
        if same.len() > 1 || (anchor.is_some() && !same.is_empty()) {
            out.push(same);
        }
    }
    (out, differ)
}

/// Sets too large to read side by side at once (whole-file hashes already
/// agree): one file is compared with the rest a few at a time; whatever
/// differs from it goes round again without it.
fn in_rounds<F: FileSystem>(
    fs: &F,
    files: &[Candidate],
    mut rest: Vec<usize>,
    lost: &mut [Option<Lost>],
    progress: &ScanProgress,
) -> Vec<Vec<usize>> {
    let mut classes = Vec::new();
    while rest.len() > 1 && !progress.cancel.load(Ordering::Relaxed) {
        if rest.len() <= SIDE_BY_SIDE {
            classes.extend(compare(fs, files, &rest, None, lost, progress).0);
            break;
        }
        let anchor = rest[0];
        let mut same = Vec::new();
        let mut differ = Vec::new();
        for chunk in rest[1..].chunks(SIDE_BY_SIDE - 1) {
            if lost[anchor].is_some() {
                differ.extend_from_slice(chunk);
                continue;
            }
            let set: Vec<usize> = std::iter::once(anchor).chain(chunk.iter().copied()).collect();
            let (class, other) = compare(fs, files, &set, Some(anchor), lost, progress);
            differ.extend(other);
            for c in class {
                if c.contains(&anchor) {
                    same.extend(c.into_iter().filter(|&i| i != anchor));
                } else {
                    // The anchor changed during this round, so these were
                    // matched against something that no longer holds.
                    differ.extend(c);
                }
            }
        }
        // A round cut short by Stop may have missed copies: no verdict.
        if progress.cancel.load(Ordering::Relaxed) {
            break;
        }
        // Matched while the anchor was unchanged, so equal to each other
        // even if the anchor changed later.
        if lost[anchor].is_none() {
            same.push(anchor);
        }
        if same.len() > 1 {
            classes.push(same);
        }
        rest = differ;
    }
    classes
}

#[cfg(test)]
mod tests;
