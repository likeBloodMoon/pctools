use super::*;
#[cfg(unix)]
use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

/// std alone, on any system: Unix's device and inode, or on Windows an ID
/// made from the file's real path. The tests make hard links only on Unix.
struct Plain;

struct PlainFile {
    inner: fs::File,
    path: PathBuf,
}

impl Read for PlainFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.inner.read(buf)
    }
}

impl Seek for PlainFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

impl Plain {
    fn found(meta: &Metadata, path: &Path) -> Found {
        if !meta.is_file() {
            return Found::Special;
        }
        #[cfg(unix)]
        let (id, links) = {
            use std::os::unix::fs::MetadataExt;
            let _ = path;
            (
                FileId {
                    volume: meta.dev(),
                    file: meta.ino() as u128,
                },
                meta.nlink(),
            )
        };
        #[cfg(not(unix))]
        let (id, links) = {
            let mut h = DefaultHasher::new();
            h.write(fs::canonicalize(path).unwrap_or_default().as_os_str().as_encoded_bytes());
            (
                FileId {
                    volume: 0,
                    file: h.finish() as u128,
                },
                1,
            )
        };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as i128);
        Found::File(Facts {
            id,
            size: meta.len(),
            modified,
            links,
        })
    }
}

impl FileSystem for Plain {
    type File = PlainFile;

    fn not_on_this_pc(&self, _listed: &Metadata) -> bool {
        false
    }

    fn identify(&self, path: &Path) -> io::Result<Found> {
        Ok(Self::found(&fs::symlink_metadata(path)?, path))
    }

    fn open(&self, path: &Path) -> io::Result<PlainFile> {
        Ok(PlainFile {
            inner: fs::File::open(path)?,
            path: path.to_path_buf(),
        })
    }

    fn state(&self, file: &PlainFile) -> io::Result<Found> {
        Ok(Self::found(&file.inner.metadata()?, &file.path))
    }

    fn all_names(&self, _path: &Path) -> io::Result<Vec<PathBuf>> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        fs::canonicalize(path)
    }

    /// Its size: the tests that need less on disk say so with the fake.
    fn on_disk(&self, path: &Path) -> Option<u64> {
        fs::symlink_metadata(path).ok().map(|m| m.len())
    }
}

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
    find(root, &options(minimum, 2), &Plain, &ScanProgress::default()).unwrap()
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

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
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
            &Plain,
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
    let d = find(&root, &o, &Plain, &ScanProgress::default()).unwrap();
    assert_eq!(names(&d), vec![vec![vec!["c"], vec!["a"]]], "WindowsApps is not inside Windows");
    assert_eq!(d.left_out, vec![root.join("Windows")]);

    // Searching inside a folder that is left out finds nothing and names
    // the folder it is in.
    let d = find(&root.join("Windows"), &o, &Plain, &ScanProgress::default()).unwrap();
    assert!(d.groups.is_empty() && d.root_left_out);
    assert_eq!(d.left_out, vec![root.join("WINDOWS")]);
    fs::remove_dir_all(root).unwrap();
}

/// A root deep inside the Recycle Bin is left out for the Recycle Bin's
/// reason, not the system folders'.
#[test]
fn a_root_inside_a_left_out_folder_gets_that_folders_reason() {
    let base = temp("binroot");
    let bin = base.join("$Recycle.Bin");
    let root = bin.join("S-1-5-21-1000");
    put(&root, "a", &content(32, 4000));
    put(&root, "b", &content(32, 4000));
    let o = Options {
        leave_out: vec![base.join("Windows"), bin.clone()],
        ..options(1, 1)
    };
    let d = find(&root, &o, &Plain, &ScanProgress::default()).unwrap();
    assert!(d.root_left_out);
    assert_eq!(d.left_out, vec![bin]);
    assert_eq!(why_left_out(&d.left_out[0]), "it holds files you deleted");
    fs::remove_dir_all(base).unwrap();
}

/// Where a drive can't say what its folders really are, the search goes
/// on with the paths as written unless a folder to leave out is on the same
/// drive, where another spelling could reach it.
#[test]
fn a_root_whose_real_path_is_unknown() {
    let root = temp("noreal");
    put(&root, "a", &content(33, 4000));
    put(&root, "b", &content(33, 4000));
    let fake = Fake {
        no_real_path: vec![root.clone()],
        ..Fake::default()
    };
    // Nothing to leave out: searched as written.
    let d = find(&root, &options(1, 1), &fake, &ScanProgress::default()).unwrap();
    assert_eq!(names(&d), vec![vec![vec!["a"], vec!["b"]]]);
    // A folder to leave out on the same drive (on Unix, one tree): refused,
    // and said plainly.
    let o = Options {
        leave_out: vec![root.join("Windows")],
        ..options(1, 1)
    };
    let e = find(&root, &o, &fake, &ScanProgress::default()).unwrap_err();
    assert_eq!(
        e.to_string(),
        "Windows couldn't say which folder this really is, so it isn't searched: a Windows folder could be behind it"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn drives_as_windows_names_them() {
    let same = |a: &str, b: &str| same_drive_as(a.as_bytes(), b.as_bytes(), true);
    assert!(same(r"C:\Users\me", r"c:\Windows"));
    assert!(same(r"\\?\C:\Users", r"C:\Windows"));
    assert!(!same(r"R:\", r"C:\Windows"));
    assert!(same(r"\\srv\share\x", r"\\SRV\Share"));
    assert!(!same(r"\\srv\share\x", r"\\srv\other\x"));
    assert!(!same(r"\\srv\share", r"C:\Windows"));
    assert!(same_drive_as(b"/mnt/ram", b"/usr", false), "Unix is one tree");
}

#[test]
fn within_compares_whole_folder_names_in_any_case() {
    let unix = |a: &str, b: &str| within_as(a.as_bytes(), b.as_bytes(), false);
    assert!(unix("/x/Windows", "/x/windows"));
    assert!(unix("/x/Windows/System32", "/x/WINDOWS/"));
    assert!(!unix("/x/WindowsApps", "/x/Windows"));
    assert!(!unix("/x", "/x/Windows"));
    assert!(unix("/anything", "/"));
    assert!(!unix(r"/x\y", "/x/y"), "a backslash is part of a Unix name");
    assert_eq!(folder_key(b"/a/", false), b"/a");
    assert_eq!(folder_key(b"/", false), b"/");
}

/// The forms Windows paths come in. Run everywhere: the separators and the
/// drive root are passed in, not taken from the system running the test.
#[test]
fn within_knows_windows_paths() {
    let win = |a: &str, b: &str| within_as(a.as_bytes(), b.as_bytes(), true);
    assert!(win(r"C:\Windows", r"C:\Windows"));
    assert!(win(r"C:\WINDOWS\System32\drivers", r"C:\Windows"));
    assert!(win(r"c:\windows\", r"C:\Windows"));
    assert!(win(r"C:/Windows/System32", r"C:\Windows"), "forward slashes");
    assert!(win(r"C:\Windows", r"C:/Windows/"));
    assert!(win(r"\\?\C:\Windows\x", r"C:\Windows"), "long-path prefix");
    assert!(win(r"C:\Windows\x", r"\\?\c:\windows"));
    assert!(win(r"C:\Users\me", r"C:\"), "everything is inside a drive root");
    assert!(win(r"C:\", r"C:\"));
    assert!(win(r"\\server\share\photos", r"\\SERVER\share"), "network share");
    assert!(win(r"\\?\UNC\server\share\photos", r"\\server\share"));
    assert!(!win(r"C:\Windows2", r"C:\Windows"));
    assert!(!win(r"C:\WindowsApps\x", r"C:\Windows"));
    assert!(!win(r"C:\Program Files (x86)", r"C:\Program Files"));
    assert!(!win(r"D:\Windows", r"C:\Windows"));
    assert!(!win(r"\\server\shared", r"\\server\share"));
    assert_eq!(folder_key(br"C:\", true), br"C:\");
    assert_eq!(folder_key(br"C:\\", true), br"C:\");
    assert_eq!(folder_key(br"C:/Windows/", true), br"C:\Windows");
    assert_eq!(folder_key(br"\\?\C:\Windows", true), br"C:\Windows");
    assert_eq!(folder_key(br"\\?\UNC\srv\share\", true), br"\\srv\share");
}

/// The root as typed is made absolute before anything is compared, so a
/// left-out folder can't be reached by spelling its path another way.
#[test]
fn a_left_out_folder_is_left_out_however_the_root_is_written() {
    let root = temp("spelling");
    let bytes = content(24, 4000);
    put(&root, "a", &bytes);
    put(&root, "Windows/b", &bytes);
    let mut o = options(1, 2);
    o.leave_out = vec![root.join("Windows")];
    let mut spellings = vec![root.join("."), PathBuf::from(format!("{}/", root.display()))];
    // Windows forms: forward slashes, and a parent step.
    if cfg!(windows) {
        spellings.push(PathBuf::from(root.to_string_lossy().replace('\\', "/")));
        spellings.push(root.join("Windows").join(".."));
    }
    for spelled in spellings {
        let d = find(&spelled, &o, &Plain, &ScanProgress::default()).unwrap();
        assert!(d.groups.is_empty(), "{}: {:?}", spelled.display(), names(&d));
        assert_eq!(d.left_out.len(), 1, "{}", spelled.display());
    }
    fs::remove_dir_all(root).unwrap();
}

/// Another spelling of a folder to leave out, as a link to it: the real
/// paths settle it, for the root and for folders inside it. Windows' own
/// spellings (8.3 names, junctions, subst, device paths) are in the live
/// test; they resolve through the same real path.
#[cfg(unix)]
#[test]
fn folders_to_leave_out_are_known_by_their_real_path() {
    let base = temp("realpath");
    let real = base.join("real");
    put(&real, "a", &content(31, 4000));
    put(&real, "Windows/b", &content(31, 4000));
    std::os::unix::fs::symlink(&real, base.join("alias")).unwrap();
    std::os::unix::fs::symlink(real.join("Windows"), base.join("windows-alias")).unwrap();
    // Left out by its real path, searched through the alias.
    let o = Options {
        leave_out: vec![real.join("Windows")],
        ..options(1, 1)
    };
    let d = find(&base.join("alias"), &o, &Plain, &ScanProgress::default()).unwrap();
    assert_eq!(d.left_out, vec![base.join("alias").join("Windows")]);
    assert!(d.groups.is_empty());
    // Left out by an alias, searched by the real path.
    let o = Options {
        leave_out: vec![base.join("windows-alias")],
        ..options(1, 1)
    };
    let d = find(&real, &o, &Plain, &ScanProgress::default()).unwrap();
    assert_eq!(d.left_out, vec![real.join("Windows")]);
    // The root itself, reached through an alias.
    let o = Options {
        leave_out: vec![real.join("Windows")],
        ..options(1, 1)
    };
    let d = find(&base.join("windows-alias"), &o, &Plain, &ScanProgress::default()).unwrap();
    assert!(d.root_left_out);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn each_kind_of_left_out_folder_has_its_reason() {
    assert_eq!(why_left_out(Path::new("/x/$Recycle.Bin")), "it holds files you deleted");
    assert_eq!(why_left_out(Path::new(r"C:\$Recycle.Bin\")), "it holds files you deleted");
    assert_eq!(why_left_out(Path::new("/x/System Volume Information")), "only Windows uses it");
    assert!(why_left_out(Path::new("/x/Windows")).starts_with("Windows and programs keep copies"));
    assert!(why_left_out(Path::new("/x/ProgramData")).starts_with("Windows and programs keep copies"));
    let folders = [
        PathBuf::from("/x/ProgramData"),
        PathBuf::from("/x/$Recycle.Bin"),
        PathBuf::from("/x/Windows"),
    ];
    let grouped = left_out_by_reason(&folders);
    assert_eq!(grouped.len(), 2);
    assert_eq!(grouped[0].1, [Path::new("/x/ProgramData"), Path::new("/x/Windows")]);
    assert_eq!(grouped[1], ("it holds files you deleted", vec![Path::new("/x/$Recycle.Bin")]));
}

#[cfg(windows)]
#[test]
fn long_path_prefixes_are_dropped_for_showing() {
    assert_eq!(plain(Path::new(r"\\?\C:\Users\me\a.txt")), Path::new(r"C:\Users\me\a.txt"));
    assert_eq!(plain(Path::new(r"\\?\UNC\srv\share\a.txt")), Path::new(r"\\srv\share\a.txt"));
    assert_eq!(plain(Path::new(r"C:\Users")), Path::new(r"C:\Users"));
}

#[test]
fn a_root_that_is_left_out_says_so() {
    let root = temp("rootout");
    put(&root, "a", &content(25, 4000));
    put(&root, "b", &content(25, 4000));
    let o = Options {
        leave_out: vec![root.clone()],
        ..options(1, 1)
    };
    let d = find(&root, &o, &Plain, &ScanProgress::default()).unwrap();
    assert!(d.root_left_out);
    assert!(!run(&root, 1).root_left_out);
    fs::remove_dir_all(root).unwrap();
}

/// A name the listing showed at an old size no other file has is never
/// opened with its file; asking the file system for every name of the file
/// finds it, and tells the rest apart as elsewhere.
#[test]
fn names_the_listing_missed_are_found_by_asking() {
    let root = temp("missed");
    let outside = temp("missed-outside");
    let bytes = content(26, 7000);
    put(&root, "a", &bytes);
    put(&root, "copy", &bytes);
    // Real paths, so they compare as Windows' answers would (other bytes:
    // here they are only names).
    put(&root, "sub/b", b"b");
    put(&outside, "c", b"c");
    let fake = Fake {
        // As Windows would answer for a file with three names: two here,
        // one in another folder.
        names_of: vec![("a", vec![root.join("a"), root.join("sub").join("b"), outside.join("c")])],
        ..Fake::default()
    };
    // The fake says a has three links; the listing found one name.
    let d = find(&root, &options(1, 1), &Linked(&fake, 3), &ScanProgress::default()).unwrap();
    let a = &d.groups[0].files[0];
    assert_eq!(a.names, vec![root.join("a"), root.join("sub").join("b")]);
    // Shown by its real path, which on Windows can differ from the one
    // written (the runner's temp folder is an 8.3 name).
    let real: Vec<PathBuf> = a.elsewhere.iter().map(|p| fs::canonicalize(p).unwrap()).collect();
    assert_eq!(real, vec![fs::canonicalize(outside.join("c")).unwrap()]);
    // Its third name lives on elsewhere: keep a, remove the copy.
    assert_eq!(d.groups[0].wasted, 7000);

    // Where the names can't be listed, nothing is claimed about where they are.
    let d = find(&root, &options(1, 1), &Linked(&Fake::default(), 3), &ScanProgress::default()).unwrap();
    let a = &d.groups[0].files[0];
    assert_eq!((a.names.len(), a.links), (1, 3));
    assert!(a.elsewhere.is_empty());
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(outside).unwrap();
}

/// A file system that says the file named `a` has this many links.
struct Linked<'a>(&'a Fake, u64);

impl FileSystem for Linked<'_> {
    type File = FakeFile;

    fn not_on_this_pc(&self, listed: &Metadata) -> bool {
        self.0.not_on_this_pc(listed)
    }

    fn identify(&self, path: &Path) -> io::Result<Found> {
        Ok(self.links(path, self.0.identify(path)?))
    }

    fn open(&self, path: &Path) -> io::Result<FakeFile> {
        self.0.open(path)
    }

    fn state(&self, file: &FakeFile) -> io::Result<Found> {
        Ok(self.links(&PathBuf::from(&file.name), self.0.state(file)?))
    }

    fn all_names(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        self.0.all_names(path)
    }

    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        self.0.real_path(path)
    }

    fn on_disk(&self, path: &Path) -> Option<u64> {
        self.0.on_disk(path)
    }
}

impl Linked<'_> {
    fn links(&self, path: &Path, found: Found) -> Found {
        match found {
            Found::File(mut f) if base(path) == "a" => {
                f.links = self.1;
                Found::File(f)
            }
            other => other,
        }
    }
}

/// Space freed is space on disk: a compressed copy frees what it takes,
/// and the copy kept is the one that takes the least. A size on disk that
/// can't be read counts in full, and the result says it is the most.
#[test]
fn the_space_freed_is_what_the_copies_take_on_disk() {
    let root = temp("ondisk");
    let bytes = content(30, 9000);
    for n in ["packed", "packed-too", "plain"] {
        put(&root, n, &bytes);
    }
    let fake = Fake {
        on_disk: vec![("packed", Some(1000)), ("packed-too", Some(1000))],
        ..Fake::default()
    };
    let d = run_fake(&root, &fake);
    assert_eq!(names(&d), vec![vec![vec!["packed"], vec!["packed-too"], vec!["plain"]]]);
    // Keep one packed copy; removing the plain one and the other frees
    // 9000 + 1000.
    assert_eq!((d.groups[0].wasted, d.wasted), (10_000, 10_000));
    assert!(!d.estimated && !d.groups[0].estimated);
    assert_eq!(d.groups[0].files[0].on_disk, Some(1000));

    let fake = Fake {
        on_disk: vec![("packed", Some(1000)), ("packed-too", None)],
        ..Fake::default()
    };
    let d = run_fake(&root, &fake);
    assert_eq!(d.wasted, 18_000, "the unknown one counts in full: 9000 + 9000");
    assert!(d.estimated && d.groups[0].estimated);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn files_with_no_file_id_are_counted_apart() {
    let root = temp("noid");
    let bytes = content(27, 5000);
    for n in ["a", "b", "share"] {
        put(&root, n, &bytes);
    }
    let fake = Fake {
        no_id: vec!["share"],
        ..Fake::default()
    };
    let d = run_fake(&root, &fake);
    assert_eq!(names(&d), vec![vec![vec!["a"], vec!["b"]]]);
    assert_eq!(d.skipped.no_id, 1);
    assert_eq!(d.skipped.unreadable, 0, "it isn't a file a program holds");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_cancelled_search_says_so_and_claims_nothing() {
    let root = temp("cancel");
    put(&root, "a", &content(11, 5000));
    put(&root, "b", &content(11, 5000));
    let progress = ScanProgress::default();
    progress.cancel.store(true, Ordering::Relaxed);
    let d = find(&root, &options(1, 2), &Plain, &progress).unwrap();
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
    /// Names that turn out to be on a drive with no file IDs.
    no_id: Vec<&'static str>,
    /// Every name of a file, by one of its names, as Windows would list them.
    names_of: Vec<(&'static str, Vec<PathBuf>)>,
    /// Presses Stop on a given read.
    stop: Option<Arc<StopAt>>,
    /// What these names take on the disk, instead of their size.
    on_disk: Vec<(&'static str, Option<u64>)>,
    /// Names whose real path can't be found.
    no_real_path: Vec<PathBuf>,
    opened: Mutex<Vec<String>>,
    read_from: Mutex<Vec<String>>,
}

/// Presses Stop on the `at`th read of any file, counting from 1.
struct StopAt {
    at: usize,
    reads: AtomicUsize,
    progress: Arc<ScanProgress>,
}

impl StopAt {
    fn new(at: usize, progress: &Arc<ScanProgress>) -> Option<Arc<Self>> {
        Some(Arc::new(Self {
            at,
            reads: AtomicUsize::new(0),
            progress: Arc::clone(progress),
        }))
    }
}

struct FakeFile {
    stop: Option<Arc<StopAt>>,
    inner: PlainFile,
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
        if let Some(stop) = &self.stop
            && stop.reads.fetch_add(1, Ordering::Relaxed) + 1 == stop.at
        {
            stop.progress.cancel.store(true, Ordering::Relaxed);
        }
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
        if self.no_id.contains(&base(path).as_str()) {
            return Ok(Found::NoId);
        }
        Plain.identify(path)
    }

    fn open(&self, path: &Path) -> io::Result<FakeFile> {
        let name = base(path);
        self.opened.lock().unwrap().push(name.clone());
        if self.cannot_open.contains(&name.as_str()) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(FakeFile {
            stop: self.stop.clone(),
            inner: Plain.open(path)?,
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
        let mut found = Plain.state(&file.inner)?;
        if let Found::File(f) = &mut found
            && file.touched
            && file.read
        {
            f.modified += 1;
        }
        if file.read {
            self.read_from.lock().unwrap().push(file.name.clone());
            self.hook(&file.name);
        }
        Ok(found)
    }

    fn all_names(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        let name = base(path);
        self.names_of
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, all)| all.clone())
            .ok_or_else(|| io::ErrorKind::Unsupported.into())
    }

    fn real_path(&self, path: &Path) -> io::Result<PathBuf> {
        if self.no_real_path.iter().any(|p| p == path) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        Plain.real_path(path)
    }

    fn on_disk(&self, path: &Path) -> Option<u64> {
        match self.on_disk.iter().find(|(n, _)| *n == base(path)) {
            Some((_, n)) => *n,
            None => Plain.on_disk(path),
        }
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
#[cfg(unix)]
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

/// Two files written through after the listing, the first growing to the
/// size the second was listed at: the second round must not mistake the
/// second's names, already moved on, for changed files.
#[cfg(unix)]
#[test]
fn two_files_with_stale_sizes_that_meet() {
    let root = temp("stale2");
    let a = put(&root, "a", &content(28, 6000));
    fs::hard_link(&a, root.join("a2")).unwrap();
    let y = put(&root, "y", &content(29, 6005));
    fs::hard_link(&y, root.join("y2")).unwrap();
    put(&root, "copy-a", &[content(28, 6000), b"grown".to_vec()].concat());
    put(&root, "copy-y", &[content(29, 6005), b"grown".to_vec()].concat());
    let fake = Fake::default();
    *fake.before_identify.lock().unwrap() = Some(Box::new(move || {
        for f in [&a, &y] {
            let mut f = fs::OpenOptions::new().append(true).open(f).unwrap();
            std::io::Write::write_all(&mut f, b"grown").unwrap();
        }
    }));
    let d = run_fake(&root, &fake);
    assert_eq!(
        names(&d),
        vec![vec![vec!["copy-y"], vec!["y", "y2"]], vec![vec!["a", "a2"], vec!["copy-a"]]]
    );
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
    let root = temp("stopmid");
    let bytes = content(18, 5_000_000);
    put(&root, "a", &bytes);
    put(&root, "b", &bytes);
    let progress = Arc::new(ScanProgress::default());
    // Two reads for each sample, then Stop on the comparison's first block.
    let fake = Fake {
        stop: StopAt::new(5, &progress),
        ..Fake::default()
    };
    let d = find(&root, &options(1, 1), &fake, &progress).unwrap();
    assert!(d.cancelled);
    assert!(d.groups.is_empty(), "a comparison cut short is no verdict");
    fs::remove_dir_all(root).unwrap();
}

/// More copies than are read side by side go round in rounds; Stop between
/// rounds must not leave a group with copies missing.
#[test]
fn stop_between_rounds_gives_no_partial_group() {
    let root = temp("stoprounds");
    let same = content(23, 3 * SAMPLE as usize);
    for i in 0..40 {
        put(&root, &format!("{i:02}"), &same);
    }
    // Each file is read twice for its sample and twice for its hash (the
    // last read finds the end), so the rounds start after read 160. They
    // compare one file with the other 39 in three rounds of at most 16,
    // each file read once and then to its end: 84 reads in all.
    for after in (161..=244).step_by(3) {
        let progress = Arc::new(ScanProgress::default());
        let fake = Fake {
            stop: StopAt::new(after, &progress),
            ..Fake::default()
        };
        let d = find(&root, &options(1, 1), &fake, &progress).unwrap();
        assert!(d.cancelled, "stopped after {after}");
        assert!(
            d.groups.iter().all(|g| g.files.len() == 40),
            "stopped after {after}: {:?}",
            d.groups.iter().map(|g| g.files.len()).collect::<Vec<_>>()
        );
    }
    let d = run(&root, 1);
    assert_eq!(d.groups[0].files.len(), 40);
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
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
    let root = temp("names");
    let bytes = content(20, 6000);
    // Not valid UTF-8; Windows' own odd names are in the live test.
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        fs::write(root.join(std::ffi::OsStr::from_bytes(b"bad-\xff\xfe-name")), &bytes).unwrap();
    }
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
    assert_eq!(d.groups[0].files.len(), if cfg!(unix) { 3 } else { 2 });
    let json = serde_json::to_value(&d).unwrap();
    let listed: Vec<String> = json["groups"][0]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["names"][0].as_str().unwrap().to_string())
        .collect();
    if cfg!(unix) {
        assert!(listed.iter().any(|n| n.ends_with("bad-\u{FFFD}\u{FFFD}-name")), "{listed:?}");
    }
    assert!(listed.iter().any(|n| n.ends_with("tükörfúrógép 文件.bin")));
    assert!(listed.iter().any(|n| n.ends_with("long.bin")));
    fs::remove_dir_all(root).unwrap();
}

/// Sparse files: their size is real, their bytes cost no disk.
#[cfg(unix)]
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
        let Ok(Found::File(facts)) = Plain.identify(&path) else { panic!() };
        files.push(Candidate { names: vec![path], facts });
    }
    let mut lost = vec![None; files.len()];
    let progress = ScanProgress::default();
    let mut classes = in_rounds(&Plain, &files, (0..files.len()).collect(), &mut lost, &progress);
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
        let Ok(Found::File(facts)) = Plain.identify(&path) else { panic!() };
        files.push(Candidate { names: vec![path], facts });
    }
    let mut lost = vec![None; files.len()];
    let (same, mut differ) = compare(&Plain, &files, &[0, 1, 2, 3, 4], Some(0), &mut lost, &ScanProgress::default());
    differ.sort();
    assert_eq!(same, vec![vec![0, 1, 3]]);
    assert_eq!(differ, vec![2, 4]);
    fs::remove_dir_all(root).unwrap();
}

// ------------------------------------------- properties over many trees

/// A small deterministic generator (no crate): a tree of folders with files
/// drawn from a few contents and sizes, some hard-linked.
#[cfg(unix)]
struct Rng(u64);

#[cfg(unix)]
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
#[cfg(unix)]
type Names = BTreeSet<PathBuf>;

/// Returns the tree and the sets of distinct files that should be found:
/// those with the same size and bytes, two or more.
#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn properties_hold_on_generated_trees() {
    for seed in 0..40 {
        let (root, mut want) = generated_tree(seed);
        want.sort();
        let mut first: Option<String> = None;
        for threads in [1, 3, 8] {
            let d = find(&root, &options(1, threads), &Plain, &ScanProgress::default()).unwrap();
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
        no_id: 1,
    };
    assert_eq!(
        one.reasons(),
        [
            "1 file or folder only in the cloud or offline was not opened, so nothing was downloaded",
            "1 link or special file was not followed",
            "1 file could not be read, often because a program has it open",
            "1 file changed while it was being read and was left out",
            "1 folder could not be opened",
            "1 file on a drive that can't tell hard links from copies was not compared",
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
