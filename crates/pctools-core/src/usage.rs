//! Finds what is actually using the space.
//!
//! "Disk full" is rarely solved by a temp clean. It is solved by finding the
//! 60 GB of old virtual machine images somebody forgot about. This walks a
//! tree once and reports the largest top-level folders and the largest files.
//!
//! Unreadable folders are skipped and counted rather than failing the scan: a
//! scan of C:\ always meets folders the current user cannot enter, and the 95%
//! it could read is far more useful than an error. Symbolic links and
//! junctions are not followed, so the walk cannot loop or count twice.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

/// Shared between the scan and whoever is watching it. Every field can be
/// read while the scan runs; set `cancel` to stop it early.
#[derive(Debug, Default)]
pub struct ScanProgress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
    /// Percent done in tenths (0 to 1000) for tools that report it, such
    /// as DISM and SFC.
    pub permille: std::sync::atomic::AtomicU32,
    /// What is running now, for the progress line.
    pub step: std::sync::Mutex<String>,
}

impl ScanProgress {
    pub fn set_step(&self, step: &str) {
        if let Ok(mut s) = self.step.lock() {
            *s = step.to_string();
        }
        self.permille.store(0, Ordering::Relaxed);
    }

    pub fn step(&self) -> String {
        self.step.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UsageEntry {
    pub path: PathBuf,
    pub size: u64,
    /// Files counted under a folder; `None` for a single file.
    pub file_count: Option<u64>,
}

/// How a scan found its numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// Opened every folder in turn.
    #[default]
    FolderWalk,
    /// Read the NTFS file table straight from the drive.
    FileTable,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskUsage {
    pub root: PathBuf,
    pub total_bytes: u64,
    pub total_files: u64,
    pub largest_folders: Vec<UsageEntry>,
    pub largest_files: Vec<UsageEntry>,
    /// Folders that could not be opened (usually access denied).
    pub skipped_folders: u64,
    pub cancelled: bool,
    pub duration_ms: u64,
    pub source: Source,
    /// What changed since the last complete scan of the same folder.
    pub growth: Option<crate::growth::Growth>,
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// How many entries to keep in each list.
    pub top: usize,
    /// Ignore anything smaller than this. Defaults to 10 MB.
    pub minimum_size: u64,
    /// Directories read at the same time.
    pub threads: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            top: 20,
            minimum_size: 10 * 1024 * 1024,
            threads: default_threads(),
        }
    }
}

#[derive(Default)]
struct Tally {
    bytes: u64,
    files: u64,
    skipped: u64,
    large_files: Vec<UsageEntry>,
}

impl Tally {
    fn merge(&mut self, other: Tally) {
        self.bytes += other.bytes;
        self.files += other.files;
        self.skipped += other.skipped;
        self.large_files.extend(other.large_files);
    }
}

/// Directories waiting to be read, each tagged with the top-level folder it
/// belongs to. Every worker takes from and adds to the same queue, so one
/// huge folder (AppData, usually) is spread over all threads instead of
/// keeping one busy while the rest sit idle.
pub(crate) struct WorkQueue {
    dirs: Mutex<Vec<(PathBuf, usize)>>,
    ready: Condvar,
    /// Directories queued or being read. Zero means the walk is finished.
    pending: AtomicUsize,
}

impl WorkQueue {
    pub(crate) fn new(dirs: Vec<(PathBuf, usize)>) -> Self {
        Self {
            pending: AtomicUsize::new(dirs.len()),
            dirs: Mutex::new(dirs),
            ready: Condvar::new(),
        }
    }

    pub(crate) fn next(&self, cancel: &AtomicBool) -> Option<(PathBuf, usize)> {
        let mut dirs = self.dirs.lock().unwrap();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(item) = dirs.pop() {
                return Some(item);
            }
            if self.pending.load(Ordering::Acquire) == 0 {
                return None;
            }
            dirs = self.ready.wait_timeout(dirs, Duration::from_millis(20)).unwrap().0;
        }
    }

    pub(crate) fn push(&self, found: Vec<(PathBuf, usize)>) {
        if found.is_empty() {
            return;
        }
        self.pending.fetch_add(found.len(), Ordering::AcqRel);
        self.dirs.lock().unwrap().extend(found);
        self.ready.notify_all();
    }

    pub(crate) fn finished_one(&self) {
        if self.pending.fetch_sub(1, Ordering::AcqRel) == 1 {
            // Take the lock so a worker between its checks cannot miss this.
            let _guard = self.dirs.lock().unwrap();
            self.ready.notify_all();
        }
    }
}

/// A sensible thread count for directory walking: the work is I/O-bound,
/// so a few more threads than cores keeps an SSD busy.
pub fn default_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(4, 16)
}

/// Walks `root` and reports where the space went. Read-only.
pub fn scan(root: &Path, options: &ScanOptions, progress: &ScanProgress) -> std::io::Result<DiskUsage> {
    let started = Instant::now();
    let mut top_dirs = Vec::new();
    let mut loose = Tally::default();

    // Loose files directly under the root are easy to miss and occasionally
    // the whole answer: an ISO on the desktop, a forgotten database dump.
    for entry in std::fs::read_dir(root)?.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            top_dirs.push(entry.path());
        } else if let Ok(meta) = entry.metadata() {
            count_file(&mut loose, entry.path(), meta.len(), options, progress);
        }
    }

    let queue = WorkQueue::new(top_dirs.iter().cloned().enumerate().map(|(i, d)| (d, i)).collect());

    let per_thread: Vec<HashMap<usize, Tally>> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..options.threads.max(1))
            .map(|_| s.spawn(|| worker(&queue, options, progress)))
            .collect();
        workers.into_iter().map(|w| w.join().unwrap_or_default()).collect()
    });

    let mut by_top: HashMap<usize, Tally> = HashMap::new();
    for tallies in per_thread {
        for (top, tally) in tallies {
            by_top.entry(top).or_default().merge(tally);
        }
    }

    let mut usage = DiskUsage {
        root: root.to_path_buf(),
        total_bytes: loose.bytes,
        total_files: loose.files,
        largest_folders: Vec::new(),
        largest_files: loose.large_files,
        skipped_folders: 0,
        cancelled: progress.cancel.load(Ordering::Relaxed),
        duration_ms: 0,
        source: Source::FolderWalk,
        growth: None,
    };

    for (top, tally) in by_top {
        usage.total_bytes += tally.bytes;
        usage.total_files += tally.files;
        usage.skipped_folders += tally.skipped;
        usage.largest_files.extend(tally.large_files);
        if tally.bytes >= options.minimum_size {
            usage.largest_folders.push(UsageEntry {
                path: top_dirs[top].clone(),
                size: tally.bytes,
                file_count: Some(tally.files),
            });
        }
    }

    for list in [&mut usage.largest_folders, &mut usage.largest_files] {
        list.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
        list.truncate(options.top);
    }
    usage.duration_ms = started.elapsed().as_millis() as u64;
    Ok(usage)
}

fn count_file(tally: &mut Tally, path: PathBuf, len: u64, options: &ScanOptions, progress: &ScanProgress) {
    tally.bytes += len;
    tally.files += 1;
    progress.files.fetch_add(1, Ordering::Relaxed);
    progress.bytes.fetch_add(len, Ordering::Relaxed);
    if len >= options.minimum_size {
        tally.large_files.push(UsageEntry {
            path,
            size: len,
            file_count: None,
        });
    }
}

fn worker(queue: &WorkQueue, options: &ScanOptions, progress: &ScanProgress) -> HashMap<usize, Tally> {
    let mut tallies: HashMap<usize, Tally> = HashMap::new();
    while let Some((dir, top)) = queue.next(&progress.cancel) {
        let tally = tallies.entry(top).or_default();
        let mut found = Vec::new();
        match std::fs::read_dir(&dir) {
            Ok(entries) => {
                for entry in entries.flatten() {
                    let Ok(file_type) = entry.file_type() else {
                        continue;
                    };
                    if file_type.is_symlink() {
                        continue;
                    }
                    if file_type.is_dir() {
                        found.push((entry.path(), top));
                    } else if let Ok(meta) = entry.metadata() {
                        count_file(tally, entry.path(), meta.len(), options, progress);
                    }
                }
            }
            Err(_) => tally.skipped += 1,
        }
        // Keep memory bounded on trees with many large files.
        if tally.large_files.len() > options.top * 8 {
            tally.large_files.sort_by_key(|f| std::cmp::Reverse(f.size));
            tally.large_files.truncate(options.top * 2);
        }
        queue.push(found);
        queue.finished_one();
    }
    tallies
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_tree() -> PathBuf {
        let root = std::env::temp_dir().join(format!("pctools-usage-{}-{}", std::process::id(), rand_suffix()));
        fs::create_dir_all(root.join("big/nested/deeper")).unwrap();
        fs::create_dir_all(root.join("small")).unwrap();
        fs::write(root.join("big/a.bin"), vec![0u8; 3000]).unwrap();
        fs::write(root.join("big/nested/deeper/b.bin"), vec![0u8; 5000]).unwrap();
        fs::write(root.join("small/c.txt"), vec![0u8; 10]).unwrap();
        fs::write(root.join("loose.iso"), vec![0u8; 4000]).unwrap();
        root
    }

    fn rand_suffix() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    #[test]
    fn finds_largest_folders_and_files() {
        let root = temp_tree();
        let options = ScanOptions {
            top: 10,
            minimum_size: 1000,
            threads: 2,
        };
        let progress = ScanProgress::default();
        let usage = scan(&root, &options, &progress).unwrap();

        assert_eq!(usage.total_bytes, 12_010);
        assert_eq!(usage.total_files, 4);
        assert_eq!(progress.files.load(Ordering::Relaxed), 4);

        assert_eq!(usage.largest_folders.len(), 1, "small/ is under the minimum");
        assert_eq!(usage.largest_folders[0].path, root.join("big"));
        assert_eq!(usage.largest_folders[0].size, 8000);
        assert_eq!(usage.largest_folders[0].file_count, Some(2));

        let files: Vec<_> = usage.largest_files.iter().map(|f| f.size).collect();
        assert_eq!(files, vec![5000, 4000, 3000]);
        assert!(!usage.cancelled);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn top_limits_the_lists() {
        let root = temp_tree();
        let options = ScanOptions {
            top: 1,
            minimum_size: 1,
            threads: 1,
        };
        let usage = scan(&root, &options, &ScanProgress::default()).unwrap();
        assert_eq!(usage.largest_files.len(), 1);
        assert_eq!(usage.largest_folders.len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_cancelled_scan_says_so() {
        let root = temp_tree();
        let progress = ScanProgress::default();
        progress.cancel.store(true, Ordering::Relaxed);
        let usage = scan(&root, &ScanOptions::default(), &progress).unwrap();
        assert!(usage.cancelled);
        assert!(usage.largest_folders.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_not_followed() {
        let root = temp_tree();
        std::os::unix::fs::symlink(root.join("big"), root.join("small/loop")).unwrap();
        let usage = scan(
            &root,
            &ScanOptions {
                top: 10,
                minimum_size: 1,
                threads: 2,
            },
            &ScanProgress::default(),
        )
        .unwrap();
        assert_eq!(usage.total_bytes, 12_010);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_missing_root_is_an_error() {
        assert!(scan(Path::new("/definitely/not/here"), &ScanOptions::default(), &ScanProgress::default()).is_err());
    }

    /// A plain recursive sum to check the parallel walk against.
    fn reference_size(path: &Path) -> (u64, u64) {
        let mut bytes = 0;
        let mut files = 0;
        for entry in fs::read_dir(path).unwrap().flatten() {
            let t = entry.file_type().unwrap();
            if t.is_dir() {
                let (b, f) = reference_size(&entry.path());
                bytes += b;
                files += f;
            } else if t.is_file() {
                bytes += entry.metadata().unwrap().len();
                files += 1;
            }
        }
        (bytes, files)
    }

    /// A lopsided tree: one deep, wide folder and several small ones, the
    /// shape of a real user profile.
    fn lopsided_tree(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pctools-{name}-{}-{}", std::process::id(), rand_suffix()));
        let mut seed: u64 = 42;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        fn build(dir: &Path, depth: u32, next: &mut dyn FnMut() -> usize) {
            fs::create_dir_all(dir).unwrap();
            for f in 0..(next() % 6) {
                fs::write(dir.join(format!("f{f}")), vec![1u8; next() % 5000]).unwrap();
            }
            if depth > 0 {
                for d in 0..(2 + next() % 3) {
                    build(&dir.join(format!("d{d}")), depth - 1, next);
                }
            }
        }
        build(&root.join("AppData"), 5, &mut next);
        for small in ["Documents", "Music", "empty"] {
            build(&root.join(small), 1, &mut next);
        }
        fs::write(root.join("loose.bin"), vec![0u8; 777]).unwrap();
        root
    }

    #[test]
    fn parallel_walk_matches_a_plain_recursive_sum_at_every_thread_count() {
        let root = lopsided_tree("parity");
        let (expected_bytes, expected_files) = reference_size(&root);
        let expected_appdata = reference_size(&root.join("AppData")).0;
        assert!(expected_files > 300, "tree should be big enough to exercise the queue");

        for threads in [1, 2, 3, 4, 8, 16] {
            // Repeat: a race would show up as an occasional wrong total.
            for _ in 0..5 {
                let options = ScanOptions {
                    top: 50,
                    minimum_size: 0,
                    threads,
                };
                let usage = scan(&root, &options, &ScanProgress::default()).unwrap();
                assert_eq!(usage.total_bytes, expected_bytes, "bytes with {threads} threads");
                assert_eq!(usage.total_files, expected_files, "files with {threads} threads");
                let appdata = usage.largest_folders.iter().find(|e| e.path.ends_with("AppData")).unwrap();
                assert_eq!(appdata.size, expected_appdata, "AppData attribution with {threads} threads");
                let folder_sum: u64 = usage.largest_folders.iter().map(|e| e.size).sum();
                assert_eq!(folder_sum + 777, expected_bytes, "top-level folders plus loose file add up");
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cancelling_mid_scan_stops_quickly_and_never_hangs() {
        let root = lopsided_tree("cancel");
        for _ in 0..20 {
            let progress = std::sync::Arc::new(ScanProgress::default());
            let watcher = {
                let progress = progress.clone();
                std::thread::spawn(move || {
                    while progress.files.load(Ordering::Relaxed) < 50 {
                        std::thread::yield_now();
                    }
                    progress.cancel.store(true, Ordering::Relaxed);
                })
            };
            let started = Instant::now();
            let usage = scan(
                &root,
                &ScanOptions {
                    top: 5,
                    minimum_size: 0,
                    threads: 4,
                },
                &progress,
            )
            .unwrap();
            watcher.join().unwrap();
            assert!(started.elapsed() < Duration::from_secs(5));
            // Either it finished before the cancel landed, or it says it was cut short.
            assert!(usage.cancelled || usage.total_files >= 50);
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_empty_root_scans_to_zero() {
        let root = std::env::temp_dir().join(format!("pctools-empty-{}-{}", std::process::id(), rand_suffix()));
        fs::create_dir_all(root.join("a/b/c")).unwrap();
        let usage = scan(&root, &ScanOptions::default(), &ScanProgress::default()).unwrap();
        assert_eq!((usage.total_bytes, usage.total_files), (0, 0));
        assert!(usage.largest_folders.is_empty() && usage.largest_files.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_folders_are_counted_and_skipped() {
        use std::os::unix::fs::PermissionsExt;
        let root = temp_tree();
        let small = root.join("small");
        fs::set_permissions(&small, fs::Permissions::from_mode(0o000)).unwrap();
        // Running as root, permissions do not stop anything; nothing to test.
        if fs::read_dir(&small).is_ok() {
            fs::set_permissions(&small, fs::Permissions::from_mode(0o755)).unwrap();
            fs::remove_dir_all(root).unwrap();
            return;
        }
        let usage = scan(
            &root,
            &ScanOptions {
                top: 10,
                minimum_size: 1,
                threads: 2,
            },
            &ScanProgress::default(),
        )
        .unwrap();
        fs::set_permissions(&small, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(usage.skipped_folders, 1);
        assert_eq!(usage.total_bytes, 12_000);
        fs::remove_dir_all(root).unwrap();
    }
}
