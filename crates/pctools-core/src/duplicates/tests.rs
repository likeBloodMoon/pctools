use super::*;
use std::collections::BTreeSet;
use std::fs;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

fn temp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("pctools-dupes-{name}-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn put(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    path
}

/// Bytes that differ from any other seed in their first block.
fn content(seed: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| seed.wrapping_mul(31).wrapping_add((i % 251) as u8)).collect()
}

fn options(minimum: u64, threads: usize) -> Options {
    Options {
        minimum_size: minimum,
        leave_out: Vec::new(),
        threads,
    }
}

fn run(root: &Path, minimum: u64) -> Duplicates {
    find(root, &options(minimum, 2), &StdFiles, &ScanProgress::default()).unwrap()
}

/// Each group as its sorted file names, for comparing with what is expected.
fn names(d: &Duplicates) -> Vec<Vec<Vec<String>>> {
    d.groups
        .iter()
        .map(|g| {
            g.files
                .iter()
                .map(|m| {
                    m.names
                        .iter()
                        .map(|n| n.file_name().unwrap().to_string_lossy().into_owned())
                        .collect()
                })
                .collect()
        })
        .collect()
}

#[test]
fn identical_files_make_one_group() {
    let root = temp("same");
    let bytes = content(1, 50_000);
    put(&root, "a.bin", &bytes);
    put(&root, "sub/b.bin", &bytes);
    put(&root, "sub/deeper/c.bin", &bytes);
    put(&root, "other.bin", &content(2, 50_000));
    let d = run(&root, 1);
    assert_eq!(names(&d), vec![vec![vec!["a.bin"], vec!["b.bin"], vec!["c.bin"]]]);
    assert_eq!((d.group_count, d.copies, d.wasted), (1, 3, 100_000));
    assert_eq!(d.groups[0].size, 50_000);
    assert_eq!(d.files, 4);
    assert_eq!(d.skipped, Skipped::default());
    assert!(!d.cancelled);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn same_size_different_content_is_not_a_duplicate() {
    let root = temp("differ");
    put(&root, "a", &content(1, 20_000));
    put(&root, "b", &content(2, 20_000));
    // Small enough to be compared without a sample first.
    put(&root, "c", b"hello");
    put(&root, "d", b"world");
    let d = run(&root, 1);
    assert!(d.groups.is_empty());
    assert_eq!((d.group_count, d.wasted), (0, 0));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn one_byte_anywhere_tells_files_apart() {
    for at in [0usize, 4095, 4096, 100_000, 150_000, 199_999] {
        let root = temp("onebyte");
        let bytes = content(3, 200_000);
        let mut other = bytes.clone();
        other[at] ^= 1;
        put(&root, "a", &bytes);
        put(&root, "b", &other);
        put(&root, "c", &bytes);
        let d = run(&root, 1);
        assert_eq!(names(&d), vec![vec![vec!["a"], vec!["c"]]], "byte {at}");
        fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn hard_links_are_one_file() {
    let root = temp("links");
    let bytes = content(4, 30_000);
    let a = put(&root, "a", &bytes);
    fs::hard_link(&a, root.join("a-link")).unwrap();
    // Names of one file alone are not duplicates.
    let d = run(&root, 1);
    assert!(d.groups.is_empty(), "{:?}", d.groups);
    // With a real copy, the file and its link are one member with two names.
    put(&root, "copy", &bytes);
    let d = run(&root, 1);
    assert_eq!(names(&d), vec![vec![vec!["a", "a-link"], vec!["copy"]]]);
    assert_eq!(d.groups[0].files[0].links, 2);
    assert_eq!((d.copies, d.wasted), (2, 30_000), "the linked file counts once");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_hard_link_inside_an_n_way_group() {
    let root = temp("nway");
    let bytes = content(5, 10_000);
    for n in ["1", "2", "3", "4"] {
        put(&root, n, &bytes);
    }
    fs::create_dir_all(root.join("dir")).unwrap();
    fs::hard_link(root.join("3"), root.join("3b")).unwrap();
    fs::hard_link(root.join("3"), root.join("dir/3c")).unwrap();
    let d = run(&root, 1);
    // Names sort by full path, so dir/3c comes after 3 and 3b.
    assert_eq!(names(&d), vec![vec![vec!["1"], vec!["2"], vec!["3", "3b", "3c"], vec!["4"]]]);
    assert_eq!((d.copies, d.wasted), (4, 30_000));
    assert_eq!(d.groups[0].files[2].links, 3);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn two_hard_link_sets_with_the_same_bytes() {
    let root = temp("twosets");
    let bytes = content(6, 9000);
    put(&root, "a", &bytes);
    put(&root, "b", &bytes);
    fs::hard_link(root.join("a"), root.join("a2")).unwrap();
    fs::hard_link(root.join("b"), root.join("b2")).unwrap();
    let d = run(&root, 1);
    assert_eq!(names(&d), vec![vec![vec!["a", "a2"], vec!["b", "b2"]]]);
    assert_eq!((d.copies, d.wasted), (2, 9000));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_name_outside_the_folder_means_nothing_is_freed_by_that_copy() {
    let outside = temp("outside");
    let root = temp("inside");
    let bytes = content(7, 8000);
    let a = put(&root, "a", &bytes);
    put(&root, "b", &bytes);
    fs::hard_link(&a, outside.join("a-elsewhere")).unwrap();
    let d = run(&root, 1);
    let g = &d.groups[0];
    assert_eq!(g.files.len(), 2);
    assert_eq!(g.files[0].links, 2);
    // Keep a (it lives on elsewhere), remove b: still 8000 back.
    assert_eq!(g.wasted, 8000);
    let b = root.join("b");
    fs::hard_link(&b, outside.join("b-elsewhere")).unwrap();
    let d = run(&root, 1);
    assert_eq!(d.groups[0].wasted, 0, "both copies live on outside the folder");
    assert_eq!(d.wasted, 0);
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(outside).unwrap();
}

#[test]
fn empty_files_are_never_duplicates() {
    let root = temp("empty");
    put(&root, "a", b"");
    put(&root, "b", b"");
    let d = run(&root, 0);
    assert!(d.groups.is_empty());
    assert_eq!(d.minimum_size, 1);
    assert_eq!(d.files, 0);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_minimum_size_is_inclusive() {
    let root = temp("minimum");
    put(&root, "a", &content(8, 100));
    put(&root, "b", &content(8, 100));
    assert!(run(&root, 101).groups.is_empty());
    assert_eq!(run(&root, 100).groups.len(), 1);
    assert_eq!(DEFAULT_MINIMUM, 1 << 20);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn links_are_not_followed() {
    let root = temp("symlinks");
    let bytes = content(9, 5000);
    let a = put(&root, "a", &bytes);
    std::os::unix::fs::symlink(&a, root.join("to-a")).unwrap();
    std::os::unix::fs::symlink(&root, root.join("loop")).unwrap();
    let d = run(&root, 1);
    assert!(d.groups.is_empty(), "a link to a file is not a copy of it");
    assert_eq!(d.skipped.special, 2);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_missing_folder_is_an_error() {
    assert!(
        find(
            Path::new("/definitely/not/here"),
            &Options::default(),
            &StdFiles,
            &ScanProgress::default()
        )
        .is_err()
    );
}

#[test]
fn folders_to_leave_out() {
    let root = temp("leaveout");
    let bytes = content(10, 4000);
    put(&root, "a", &bytes);
    put(&root, "Windows/b", &bytes);
    put(&root, "WindowsApps/c", &bytes);
    let mut o = options(1, 2);
    o.leave_out = vec![root.join("WINDOWS")];
    let d = find(&root, &o, &StdFiles, &ScanProgress::default()).unwrap();
    assert_eq!(names(&d), vec![vec![vec!["c"], vec!["a"]]], "WindowsApps is not inside Windows");
    assert_eq!(d.left_out, vec![root.join("Windows")]);

    // Searching inside a folder that is left out finds nothing and says why.
    let d = find(&root.join("Windows"), &o, &StdFiles, &ScanProgress::default()).unwrap();
    assert!(d.groups.is_empty());
    assert_eq!(d.left_out, vec![root.join("Windows")]);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn within_compares_whole_folder_names_in_any_case() {
    let w = |a: &str, b: &str| within(Path::new(a), Path::new(b));
    assert!(w("/x/Windows", "/x/windows"));
    assert!(w("/x/Windows/System32", "/x/WINDOWS/"));
    assert!(!w("/x/WindowsApps", "/x/Windows"));
    assert!(!w("/x", "/x/Windows"));
    assert!(w("/anything", "/"));
    assert!(w(r"\\?\C:/Windows/x", "c:/windows"));
    assert_eq!(folder_key(Path::new("/a/")), b"/a");
    assert_eq!(folder_key(Path::new("/")), b"/");
    assert_eq!(folder_key(Path::new("C:///")), b"C:/");
}

#[test]
fn a_cancelled_search_says_so_and_claims_nothing() {
    let root = temp("cancel");
    put(&root, "a", &content(11, 5000));
    put(&root, "b", &content(11, 5000));
    let progress = ScanProgress::default();
    progress.cancel.store(true, Ordering::Relaxed);
    let d = find(&root, &options(1, 2), &StdFiles, &progress).unwrap();
    assert!(d.cancelled);
    assert!(d.groups.is_empty());
    fs::remove_dir_all(root).unwrap();
}

// ----------------------------------------------------- a file system with
// failures put in on purpose.

/// Something to do to a named file the first time it is read.
type OnRead = Option<(&'static str, Box<dyn FnOnce() + Send>)>;

#[derive(Default)]
struct Fake {
    /// Listed files of this size are marked as only in the cloud.
    cloud_size: Option<u64>,
    /// Names that turn into cloud placeholders after listing.
    cloud_later: Vec<&'static str>,
    /// Names whose data is dehydrated once opened.
    cloud_when_open: Vec<&'static str>,
    cannot_open: Vec<&'static str>,
    /// Names whose state reports a new write time after their first read.
    touched: Vec<&'static str>,
    /// Runs once, on the first read of the named file.
    on_read: Mutex<OnRead>,
    /// Runs before the first file is identified, after the listing.
    before_identify: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Folder deleted when the first folder is listed, after its listing
    /// entry was read and before it is opened.
    vanish: Mutex<Option<PathBuf>>,
    stop: Option<&'static AtomicBool>,
    opened: Mutex<Vec<String>>,
    read_from: Mutex<Vec<String>>,
}

struct FakeFile {
    inner: fs::File,
    name: String,
    read: bool,
    cloud: bool,
    touched: bool,
}

fn base(path: &Path) -> String {
    path.file_name().unwrap().to_string_lossy().into_owned()
}

impl Fake {
    fn hook(&self, name: &str) {
        let mut hook = self.on_read.lock().unwrap();
        if hook.as_ref().is_some_and(|(n, _)| *n == name) {
            let (_, f) = hook.take().unwrap();
            f();
        }
    }
}

impl Read for FakeFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read = true;
        self.inner.read(buf)
    }
}

impl Seek for FakeFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

impl FileSystem for Fake {
    type File = FakeFile;

    fn not_on_this_pc(&self, listed: &Metadata) -> bool {
        if listed.is_dir()
            && let Some(dir) = self.vanish.lock().unwrap().take()
        {
            fs::remove_dir_all(dir).unwrap();
        }
        self.cloud_size == Some(listed.len())
    }

    fn identify(&self, path: &Path) -> io::Result<Found> {
        if let Some(f) = self.before_identify.lock().unwrap().take() {
            f();
        }
        if self.cloud_later.contains(&base(path).as_str()) {
            return Ok(Found::NotHere);
        }
        StdFiles.identify(path)
    }

    fn open(&self, path: &Path) -> io::Result<FakeFile> {
        let name = base(path);
        self.opened.lock().unwrap().push(name.clone());
        if self.cannot_open.contains(&name.as_str()) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(FakeFile {
            inner: fs::File::open(path)?,
            cloud: self.cloud_when_open.contains(&name.as_str()),
            touched: self.touched.contains(&name.as_str()),
            name,
            read: false,
        })
    }

    fn state(&self, file: &FakeFile) -> io::Result<Found> {
        if file.cloud {
            return Ok(Found::NotHere);
        }
        let mut found = StdFiles.state(&file.inner)?;
        if let Found::File(f) = &mut found
            && file.touched
            && file.read
        {
            f.modified += 1;
        }
        if file.read {
            self.read_from.lock().unwrap().push(file.name.clone());
            self.hook(&file.name);
            if let Some(stop) = self.stop {
                stop.store(true, Ordering::Relaxed);
            }
        }
        Ok(found)
    }
}

fn run_fake(root: &Path, fake: &Fake) -> Duplicates {
    find(root, &options(1, 1), fake, &ScanProgress::default()).unwrap()
}

#[test]
fn cloud_files_are_counted_and_never_opened() {
    let root = temp("cloud");
    let bytes = content(12, 777_777);
    put(&root, "online-1", &bytes);
    put(&root, "online-2", &bytes);
    put(&root, "local-1", &content(13, 9000));
    put(&root, "local-2", &content(13, 9000));
    put(&root, "later", &content(13, 9000));
    put(&root, "dehydrated", &content(13, 9000));
    let fake = Fake {
        cloud_size: Some(777_777),
        cloud_later: vec!["later"],
        cloud_when_open: vec!["dehydrated"],
        ..Fake::default()
    };
    let d = run_fake(&root, &fake);
    assert_eq!(names(&d), vec![vec![vec!["local-1"], vec!["local-2"]]]);
    assert_eq!(d.skipped.not_on_this_pc, 4);
    let opened = fake.opened.lock().unwrap();
    assert!(!opened.iter().any(|n| n.starts_with("online") || n == "later"), "{opened:?}");
    assert!(
        !fake.read_from.lock().unwrap().iter().any(|n| n == "dehydrated"),
        "a file that went back to the cloud is checked before its first byte"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unreadable_files_are_counted() {
    let root = temp("unreadable");
    let bytes = content(14, 9000);
    put(&root, "a", &bytes);
    put(&root, "b", &bytes);
    put(&root, "locked", &bytes);
    let fake = Fake {
        cannot_open: vec!["locked"],
        ..Fake::default()
    };
    let d = run_fake(&root, &fake);
    assert_eq!(names(&d), vec![vec![vec!["a"], vec!["b"]]]);
    assert_eq!(d.skipped.unreadable, 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_file_touched_while_read_gets_no_verdict() {
    let root = temp("touched");
    let bytes = content(15, 9000);
    put(&root, "a", &bytes);
    put(&root, "b", &bytes);
    let fake = Fake {
        touched: vec!["b"],
        ..Fake::default()
    };
    let d = run_fake(&root, &fake);
    assert!(d.groups.is_empty());
    assert_eq!(d.skipped.changed, 1);
    fs::remove_dir_all(root).unwrap();
}

/// Real changes on disk in the middle of reading: the file grows, shrinks,
/// or gets other bytes of the same length.
#[test]
fn a_file_changed_on_disk_mid_read_gets_no_verdict() {
    type Change = fn(&Path);
    let changes: [(&str, Change); 3] = [
        ("grows", |p| {
            let mut f = fs::OpenOptions::new().append(true).open(p).unwrap();
            std::io::Write::write_all(&mut f, b"more").unwrap();
        }),
        ("shrinks", |p| {
            fs::OpenOptions::new().write(true).open(p).unwrap().set_len(10).unwrap()
        }),
        ("rewritten", |p| {
            // A later write time than the first look, whatever the clock's
            // resolution.
            std::thread::sleep(std::time::Duration::from_millis(20));
            fs::write(p, content(99, 3_000_000)).unwrap();
        }),
    ];
    for (what, change) in changes {
        let root = temp(what);
        let bytes = content(16, 3_000_000);
        put(&root, "a", &bytes);
        let b = put(&root, "b", &bytes);
        put(&root, "c", &bytes);
        let fake = Fake::default();
        *fake.on_read.lock().unwrap() = Some(("b", Box::new(move || change(&b))));
        let d = run_fake(&root, &fake);
        assert_eq!(names(&d), vec![vec![vec!["a"], vec!["c"]]], "{what}");
        assert_eq!(d.skipped.changed, 1, "{what}");
        fs::remove_dir_all(root).unwrap();
    }
}

/// A file written through one of its names between the listing and the
/// comparison: on NTFS the listing can show its other names at the old
/// size. They are compared at the size they really have.
#[test]
fn hard_links_listed_at_an_old_size_are_compared_at_the_real_one() {
    let root = temp("stale");
    let old = content(22, 6000);
    let a = put(&root, "a", &old);
    fs::hard_link(&a, root.join("a2")).unwrap();
    put(&root, "old-copy", &old);
    let mut grown = old.clone();
    grown.extend_from_slice(b"grown");
    put(&root, "grown-copy", &grown);
    let fake = Fake::default();
    *fake.before_identify.lock().unwrap() = Some(Box::new(move || {
        let mut f = fs::OpenOptions::new().append(true).open(&a).unwrap();
        std::io::Write::write_all(&mut f, b"grown").unwrap();
    }));
    let d = run_fake(&root, &fake);
    assert_eq!(names(&d), vec![vec![vec!["a", "a2"], vec!["grown-copy"]]]);
    assert_eq!(d.groups[0].files[0].links, 2);
    assert_eq!(d.groups[0].size, 6005);
    assert_eq!(d.skipped, Skipped::default());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_folder_that_vanishes_mid_search_is_counted() {
    let root = temp("vanish");
    let bytes = content(17, 5000);
    put(&root, "a", &bytes);
    put(&root, "b", &bytes);
    put(&root, "gone/c", &bytes);
    let fake = Fake::default();
    *fake.vanish.lock().unwrap() = Some(root.join("gone"));
    let d = run_fake(&root, &fake);
    assert_eq!(names(&d), vec![vec![vec!["a"], vec!["b"]]]);
    assert_eq!(d.skipped.folders, 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn stop_during_a_comparison_gives_no_verdict_for_it() {
    static STOP: AtomicBool = AtomicBool::new(false);
    let root = temp("stopmid");
    let bytes = content(18, 5_000_000);
    put(&root, "a", &bytes);
    put(&root, "b", &bytes);
    let fake = Fake {
        stop: Some(&STOP),
        ..Fake::default()
    };
    let progress = ScanProgress::default();
    // The fake raises its own flag; mirror it into the search's.
    let d = std::thread::scope(|s| {
        s.spawn(|| {
            while !STOP.load(Ordering::Relaxed) {
                std::thread::yield_now();
            }
            progress.cancel.store(true, Ordering::Relaxed);
        });
        find(&root, &options(1, 1), &fake, &progress).unwrap()
    });
    assert!(d.cancelled);
    assert!(d.groups.is_empty(), "a comparison cut short is no verdict");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn unreadable_folders_are_counted() {
    use std::os::unix::fs::PermissionsExt;
    let root = temp("noperm");
    let bytes = content(19, 5000);
    put(&root, "a", &bytes);
    put(&root, "b", &bytes);
    put(&root, "closed/c", &bytes);
    let closed = root.join("closed");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    // As root, permissions stop nothing; there is nothing to test.
    let blocked = fs::read_dir(&closed).is_err();
    let d = run(&root, 1);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
    if blocked {
        assert_eq!(d.skipped.folders, 1);
        assert_eq!(names(&d), vec![vec![vec!["a"], vec!["b"]]]);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn odd_and_long_names() {
    use std::os::unix::ffi::OsStrExt;
    let root = temp("names");
    let bytes = content(20, 6000);
    let odd = std::ffi::OsStr::from_bytes(b"bad-\xff\xfe-name");
    fs::write(root.join(odd), &bytes).unwrap();
    put(&root, "Árvíztűrő tükörfúrógép 文件.bin", &bytes);
    // Well past Windows' old 260-character limit.
    let mut deep = root.clone();
    for i in 0..6 {
        deep = deep.join(format!("{i}-{}", "x".repeat(60)));
    }
    let long = put(&deep, "long.bin", &bytes);
    assert!(long.as_os_str().len() > 400);
    let d = run(&root, 1);
    assert_eq!(d.groups.len(), 1);
    assert_eq!(d.groups[0].files.len(), 3);
    let json = serde_json::to_value(&d).unwrap();
    let listed: Vec<String> = json["groups"][0]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["names"][0].as_str().unwrap().to_string())
        .collect();
    assert!(listed.iter().any(|n| n.ends_with("bad-\u{FFFD}\u{FFFD}-name")), "{listed:?}");
    assert!(listed.iter().any(|n| n.ends_with("tükörfúrógép 文件.bin")));
    assert!(listed.iter().any(|n| n.ends_with("long.bin")));
    fs::remove_dir_all(root).unwrap();
}

/// Sparse files: their size is real, their bytes cost no disk.
#[test]
fn files_over_four_gigabytes() {
    let root = temp("huge");
    let size = (4u64 << 30) + 4097;
    for name in ["a", "b", "c"] {
        fs::File::create(root.join(name)).unwrap().set_len(size).unwrap();
    }
    // c differs in its very last byte.
    let mut c = fs::OpenOptions::new().write(true).open(root.join("c")).unwrap();
    c.seek(SeekFrom::Start(size - 1)).unwrap();
    std::io::Write::write_all(&mut c, b"x").unwrap();
    let d = run(&root, DEFAULT_MINIMUM);
    assert_eq!(names(&d), vec![vec![vec!["a"], vec!["b"]]]);
    assert_eq!(d.wasted, size);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn thousands_of_same_size_files_stay_quick() {
    let root = temp("thousands");
    let size = 3 * SAMPLE as usize;
    // 3000 different files, then 40 copies of one: more than are read side
    // by side, so they go through the whole-file hash and the rounds.
    for i in 0..3000u32 {
        let mut b = vec![0u8; size];
        b[..4].copy_from_slice(&i.to_le_bytes());
        put(&root, &format!("d{}/f{i}", i % 30), &b);
    }
    let same = content(21, size);
    for i in 0..40 {
        put(&root, &format!("same/{i:02}"), &same);
    }
    let started = Instant::now();
    let d = run(&root, 1);
    assert!(started.elapsed().as_secs() < 30, "{:?}", started.elapsed());
    assert_eq!(d.groups.len(), 1);
    assert_eq!(d.groups[0].files.len(), 40);
    assert_eq!(d.wasted, 39 * size as u64);
    assert_eq!(d.files, 3040);
    fs::remove_dir_all(root).unwrap();
}

/// The rounds, with whole-file hashes that agree by force: files that
/// differ must still come apart.
#[test]
fn rounds_split_files_a_hash_could_not() {
    let root = temp("rounds");
    let mut files = Vec::new();
    // 20 of one kind, 15 of another, 3 loners, interleaved.
    for i in 0..38u8 {
        let seed = if i < 3 { 100 + i } else { i % 2 };
        let path = put(&root, &format!("{i:02}"), &content(seed, 70_000));
        let Ok(Found::File(facts)) = StdFiles.identify(&path) else {
            panic!()
        };
        files.push(Candidate { names: vec![path], facts });
    }
    let mut lost = vec![None; files.len()];
    let progress = ScanProgress::default();
    let mut classes = in_rounds(&StdFiles, &files, (0..files.len()).collect(), &mut lost, &progress);
    for c in &mut classes {
        c.sort();
    }
    classes.sort();
    let odd: Vec<usize> = (3..38).filter(|i| i % 2 == 1).collect();
    let even: Vec<usize> = (3..38).filter(|i| i % 2 == 0).collect();
    let mut want = vec![even, odd];
    want.sort();
    assert_eq!(classes, want);
    assert!(lost.iter().all(Option::is_none));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn compare_with_an_anchor_returns_what_differs() {
    let root = temp("anchor");
    let mut files = Vec::new();
    for (i, seed) in [1u8, 1, 2, 1, 3].iter().enumerate() {
        let path = put(&root, &format!("{i}"), &content(*seed, 300_000));
        let Ok(Found::File(facts)) = StdFiles.identify(&path) else {
            panic!()
        };
        files.push(Candidate { names: vec![path], facts });
    }
    let mut lost = vec![None; files.len()];
    let (same, mut differ) = compare(&StdFiles, &files, &[0, 1, 2, 3, 4], Some(0), &mut lost, &ScanProgress::default());
    differ.sort();
    assert_eq!(same, vec![vec![0, 1, 3]]);
    assert_eq!(differ, vec![2, 4]);
    fs::remove_dir_all(root).unwrap();
}

// ------------------------------------------- properties over many trees

/// A small deterministic generator (no crate): a tree of folders with files
/// drawn from a few contents and sizes, some hard-linked.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// One distinct file: all its names.
type Names = BTreeSet<PathBuf>;

/// Returns the tree and the sets of distinct files that should be found:
/// those with the same size and bytes, two or more.
fn generated_tree(seed: u64) -> (PathBuf, Vec<BTreeSet<Names>>) {
    let root = temp(&format!("gen{seed}"));
    let mut rng = Rng(seed);
    let sizes = [1u64, 100, 4096, 8192, 8193, 20_000, 70_001];
    // Each distinct file: its names and what it holds.
    let mut made: Vec<(Names, (u64, u8))> = Vec::new();
    for i in 0..(20 + rng.below(60)) {
        let dir = root.join(format!("d{}", rng.below(5))).join(format!("e{}", rng.below(3)));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("f{i}"));
        if !made.is_empty() && rng.below(6) == 0 {
            // A hard link to an earlier file: the same file, not a copy.
            let pick = rng.below(made.len() as u64) as usize;
            let (names, _) = &mut made[pick];
            fs::hard_link(names.first().unwrap(), &path).unwrap();
            names.insert(path);
            continue;
        }
        let size = sizes[rng.below(sizes.len() as u64) as usize];
        let mut kind = rng.below(3) as u8;
        let mut bytes = content(kind, size as usize);
        // Sometimes the same first and last KB, different middle.
        if size > 2 * SAMPLE && rng.below(3) == 0 {
            bytes[size as usize / 2] ^= 0x55;
            kind += 10;
        }
        fs::write(&path, bytes).unwrap();
        made.push((BTreeSet::from([path]), (size, kind)));
    }
    let mut by: HashMap<(u64, u8), BTreeSet<Names>> = HashMap::new();
    for (names, what) in made {
        by.entry(what).or_default().insert(names);
    }
    (root, by.into_values().filter(|s| s.len() > 1).collect())
}

#[test]
fn properties_hold_on_generated_trees() {
    for seed in 0..40 {
        let (root, mut want) = generated_tree(seed);
        want.sort();
        let mut first: Option<String> = None;
        for threads in [1, 3, 8] {
            let d = find(&root, &options(1, threads), &StdFiles, &ScanProgress::default()).unwrap();
            // Every distinct file with the same bytes, and nothing else.
            let mut got: Vec<BTreeSet<Names>> = d
                .groups
                .iter()
                .map(|g| g.files.iter().map(|m| m.names.iter().cloned().collect()).collect())
                .collect();
            got.sort();
            assert_eq!(got, want, "seed {seed}, {threads} threads");
            // Reclaimable space is size times (distinct files - 1), summed.
            let sum: u64 = d.groups.iter().map(|g| g.size * (g.files.len() as u64 - 1)).sum();
            assert_eq!(d.wasted, sum, "seed {seed}");
            assert!(d.groups.iter().all(|g| g.wasted == g.size * (g.files.len() as u64 - 1)));
            assert_eq!(d.copies, d.groups.iter().map(|g| g.files.len() as u64).sum::<u64>());
            // No name in two places.
            let all: Vec<&PathBuf> = d.groups.iter().flat_map(|g| g.files.iter().flat_map(|m| &m.names)).collect();
            let unique: BTreeSet<&PathBuf> = all.iter().copied().collect();
            assert_eq!(all.len(), unique.len(), "seed {seed}");
            // Every link is inside the tree, so each member has them all.
            for m in d.groups.iter().flat_map(|g| &g.files) {
                assert_eq!(m.links, m.names.len() as u64);
            }
            // Largest waste first.
            assert!(d.groups.windows(2).all(|w| w[0].wasted >= w[1].wasted));
            // The same output whatever the thread count.
            let mut shown = d.clone();
            shown.duration_ms = 0;
            let json = serde_json::to_string(&shown).unwrap();
            match &first {
                None => first = Some(json),
                Some(f) => assert_eq!(f, &json, "seed {seed}, {threads} threads"),
            }
        }
        fs::remove_dir_all(root).unwrap();
    }
}

#[test]
fn reasons_read_as_sentences_in_both_numbers() {
    assert!(Skipped::default().reasons().is_empty());
    let one = Skipped {
        not_on_this_pc: 1,
        special: 1,
        unreadable: 1,
        changed: 1,
        folders: 1,
    };
    assert_eq!(
        one.reasons(),
        [
            "1 file or folder only in the cloud or offline was not opened, so nothing was downloaded",
            "1 link or special file was not followed",
            "1 file could not be read, often because a program has it open",
            "1 file changed while it was being read and was left out",
            "1 folder could not be opened",
        ]
    );
    let many = Skipped {
        not_on_this_pc: 214,
        folders: 3,
        ..Skipped::default()
    };
    assert_eq!(
        many.reasons(),
        [
            "214 files or folders only in the cloud or offline were not opened, so nothing was downloaded",
            "3 folders could not be opened",
        ]
    );
}
