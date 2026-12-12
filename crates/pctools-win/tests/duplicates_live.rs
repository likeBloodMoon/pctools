//! The duplicate finder on a real Windows file system: a hard link, a file
//! marked offline, a symbolic link, an odd name, a long path, and files
//! Windows compressed (CompactOS). Makes and removes a temporary folder; nothing else
//! is touched.

#![cfg(windows)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use std::sync::Mutex;

use pctools_core::duplicates::{FileSystem, Found, Options};
use pctools_core::usage::ScanProgress;
use pctools_win::duplicates::WinFiles;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, GetCompressedFileSizeW, GetShortPathNameW, LockFile,
    SetFileAttributesW,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::FSCTL_GET_EXTERNAL_BACKING;
use windows::core::HSTRING;

fn fresh(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("pctools-dupes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn put(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn finds_exactly_the_copies() {
    let root = fresh("live");
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let mut other = bytes.clone();
    other[150_000] ^= 1;

    put(&root.join("a.bin"), &bytes);
    put(&root.join("sub").join("b.bin"), &bytes);
    std::fs::hard_link(root.join("a.bin"), root.join("sub").join("a-link.bin")).unwrap();
    // Same size, same first and last KB, one byte apart in the middle.
    put(&root.join("c.bin"), &other);
    // Marked as not on this PC, the way an archive or cloud would: counted,
    // never opened.
    let offline = root.join("offline.bin");
    put(&offline, &bytes);
    // SAFETY: a valid path string for the call.
    unsafe { SetFileAttributesW(&HSTRING::from(offline.as_os_str()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
    assert_ne!(std::fs::metadata(&offline).unwrap().file_attributes() & FILE_ATTRIBUTE_OFFLINE.0, 0);
    // A name that isn't valid Unicode (a lone surrogate), as NTFS allows.
    let odd = OsString::from_wide(&[0x64, 0xD800, 0x2E, 0x62, 0x69, 0x6E]);
    put(&root.join("odd").join(&odd), &bytes);
    // Well past 260 characters.
    let mut deep = root.clone();
    for i in 0..5 {
        deep = deep.join(format!("{i}-{}", "x".repeat(60)));
    }
    let long = deep.join("long.bin");
    put(&long, &bytes);
    assert!(long.as_os_str().len() > 300);
    // A symbolic link to a copy: not followed. Needs a privilege the runner
    // has as admin; elsewhere it may not be made.
    let link = std::os::windows::fs::symlink_file(root.join("a.bin"), root.join("link.bin")).is_ok();
    // A folder to leave out, named in other letter case.
    put(&root.join("Keep").join("kept.bin"), &bytes);
    let options = Options {
        minimum_size: 1,
        leave_out: vec![PathBuf::from(root.to_string_lossy().to_uppercase()).join("KEEP")],
        ..Options::default()
    };

    let started = std::time::Instant::now();
    let d = pctools_win::duplicates::find(&root, &options, &ScanProgress::default()).unwrap();
    println!(
        "{:.2} s: {}",
        started.elapsed().as_secs_f32(),
        serde_json::to_string_pretty(&d).unwrap()
    );

    assert_eq!(d.groups.len(), 1);
    let g = &d.groups[0];
    assert_eq!(g.size, 300_000);
    assert_eq!(g.files.len(), 4, "a (with its link), b, the odd name and the long path");
    let linked = g
        .files
        .iter()
        .find(|m| m.names.len() == 2)
        .expect("the hard link is listed with its file");
    assert_eq!(linked.links, 2);
    assert!(linked.names.iter().any(|n| n.ends_with("a.bin")) && linked.names.iter().any(|n| n.ends_with("a-link.bin")));
    assert!(g.files.iter().any(|m| m.names[0] == long));
    assert!(g.files.iter().any(|m| m.names[0].file_name() == Some(odd.as_os_str())));
    assert_eq!(d.wasted, 3 * 300_000);
    assert_eq!(d.skipped.not_on_this_pc, 1);
    assert_eq!(d.skipped.special, u64::from(link));
    assert_eq!((d.skipped.unreadable, d.skipped.changed, d.skipped.folders), (0, 0, 0));
    assert_eq!(d.left_out, vec![root.join("Keep")]);
    // The offline file is still marked so: it wasn't read.
    assert_ne!(std::fs::metadata(&offline).unwrap().file_attributes() & FILE_ATTRIBUTE_OFFLINE.0, 0);

    std::fs::remove_dir_all(&root).unwrap();
}

/// Compresses files the way CompactOS does. False, with the reason
/// printed, when `compact` couldn't.
fn compact(files: &[PathBuf]) -> bool {
    let out = std::process::Command::new(pctools_win::process::windows_tool("compact.exe"))
        .args(["/c", "/exe:xpress4k"])
        .args(files)
        .output()
        .unwrap();
    println!("compact: {}", String::from_utf8_lossy(&out.stdout));
    if !out.status.success() {
        println!("compact couldn't compress here ({}); nothing to test", out.status);
    }
    out.status.success()
}

fn names_in(d: &pctools_core::duplicates::Duplicates) -> Vec<Vec<OsString>> {
    d.groups
        .iter()
        .map(|g| g.files.iter().map(|m| m.names[0].file_name().unwrap().to_owned()).collect())
        .collect()
}

/// What a file takes on the disk, or None if it can't be read.
fn on_disk(path: &Path) -> Option<u64> {
    let mut high = 0u32;
    // SAFETY: a valid path string, and `high` is writable.
    let low = unsafe { GetCompressedFileSizeW(&HSTRING::from(path.as_os_str()), Some(&mut high)) };
    (low != u32::MAX).then_some((high as u64) << 32 | low as u64)
}

/// Asks Windows' overlay filter whether it keeps the file's bytes
/// elsewhere: how many bytes it answered with, or the error.
fn external_backing(file: &std::fs::File) -> Result<u32, windows::core::HRESULT> {
    use std::os::windows::io::AsRawHandle;
    let mut out = [0u8; 256];
    let mut returned = 0u32;
    // SAFETY: the output buffer is valid and writable for its length.
    unsafe {
        DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            FSCTL_GET_EXTERNAL_BACKING,
            None,
            0,
            Some(out.as_mut_ptr().cast()),
            out.len() as u32,
            Some(&mut returned),
            None,
        )
    }
    .map(|()| returned)
    .map_err(|e| e.code())
}

/// Compressed for certain: it takes less room than its size, or Windows'
/// overlay filter says it keeps the bytes elsewhere.
fn is_compressed(path: &Path, size: u64) -> bool {
    on_disk(path).is_some_and(|n| n < size) || std::fs::File::open(path).is_ok_and(|f| external_backing(&f).is_ok())
}

/// Everything a compressed file looks like from each kind of handle, printed
/// so that a failing run says why: what the overlay filter answers, and what
/// a handle opened as the name itself and a normal handle read and report.
fn describe(path: &Path, expected: &[u8]) {
    use std::io::{Read, Seek};
    use std::os::windows::fs::OpenOptionsExt;
    println!("{}: {} bytes, {:?} on disk", path.display(), expected.len(), on_disk(path));
    println!("  identify: {:?}", WinFiles.identify(path));
    for (how, flags) in [
        (
            "as the name itself, no recall",
            FILE_FLAG_OPEN_REPARSE_POINT.0 | FILE_FLAG_OPEN_NO_RECALL.0,
        ),
        ("normally", 0),
    ] {
        let Ok(mut f) = std::fs::OpenOptions::new().read(true).custom_flags(flags).open(path) else {
            println!("  {how}: can't open");
            continue;
        };
        let backing = external_backing(&f);
        let meta = f.metadata().map(|m| (m.len(), format!("{:#x}", m.file_attributes())));
        // From the middle, where the test's bytes aren't zeros: a sparse,
        // raw stream would read zeros there.
        let at = expected.len() / 2;
        let mut got = [0u8; 16];
        let read = f
            .seek(std::io::SeekFrom::Start(at as u64))
            .and_then(|_| f.read(&mut got))
            .map_err(|e| e.kind());
        println!(
            "  {how}: external backing {backing:?}, size and attributes {meta:?}, bytes at {at}: {read:?} {got:?}, as written: {}",
            read.is_ok_and(|n| got[..n] == expected[at..at + n])
        );
    }
}

/// Files Windows compressed with `compact /exe` show no reparse point; only
/// its overlay filter knows them. Identical ones match each other and a
/// plain copy, one a byte apart doesn't, and none is counted as changed.
#[test]
fn compressed_files_are_compared_by_their_real_bytes() {
    let root = fresh("wof");
    let bytes: Vec<u8> = (0..400_000u32).map(|i| (i / 1000) as u8).collect();
    let mut other = bytes.clone();
    other[200_000] ^= 1;
    let packed = [root.join("one.bin"), root.join("two.bin"), root.join("three.bin")];
    for (path, b) in packed.iter().zip([&bytes, &bytes, &other]) {
        put(path, b);
    }
    // Compressed for certain only if they take less room than their size.
    if !compact(&packed) || !packed.iter().all(|p| is_compressed(p, 400_000)) {
        println!("the files weren't compressed here; nothing to test");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }
    // Written after compact ran, so it stays a plain file.
    put(&root.join("plain.bin"), &bytes);
    describe(&packed[0], &bytes);
    describe(&root.join("plain.bin"), &bytes);

    let options = Options {
        minimum_size: 1,
        ..Options::default()
    };
    let d = pctools_win::duplicates::find(&root, &options, &ScanProgress::default()).unwrap();
    println!("{}", serde_json::to_string_pretty(&d).unwrap());
    assert_eq!(names_in(&d), [["one.bin", "plain.bin", "two.bin"]]);
    assert_eq!(d.skipped, Default::default(), "none counted as changed");
    std::fs::remove_dir_all(&root).unwrap();
}

/// Locks a file's first bytes so that any read of them through another
/// handle fails: a test can then tell "opened" from "read".
fn lock_start(file: &std::fs::File) {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: the handle is open for the call; the lock goes with it.
    unsafe { LockFile(HANDLE(file.as_raw_handle()), 0, 0, 4096, 0) }.unwrap();
}

/// WinFiles, except that right after the victim is identified its name is
/// taken by a symbolic link to `target`. What identify said is kept.
struct Swapped {
    victim: PathBuf,
    target: PathBuf,
    seen: Mutex<Option<Found>>,
}

impl FileSystem for Swapped {
    type File = std::fs::File;

    fn not_on_this_pc(&self, listed: &std::fs::Metadata) -> bool {
        WinFiles.not_on_this_pc(listed)
    }

    fn identify(&self, path: &Path) -> std::io::Result<Found> {
        let found = WinFiles.identify(path)?;
        if path == self.victim {
            *self.seen.lock().unwrap() = Some(found);
            std::fs::remove_file(path).unwrap();
            std::os::windows::fs::symlink_file(&self.target, path).unwrap();
        }
        Ok(found)
    }

    fn open(&self, path: &Path, backed: bool) -> std::io::Result<std::fs::File> {
        WinFiles.open(path, backed)
    }

    fn state(&self, file: &std::fs::File) -> std::io::Result<Found> {
        WinFiles.state(file)
    }

    fn all_names(&self, path: &Path) -> std::io::Result<Vec<PathBuf>> {
        WinFiles.all_names(path)
    }
}

/// A link that takes a file's name between the look at it and the reading
/// is opened as the link itself and never followed: had it been followed,
/// its missing target would make it unreadable instead of changed.
#[test]
fn a_link_put_in_a_files_place_is_never_followed() {
    let root = fresh("swap");
    let bytes: Vec<u8> = (0..100_000u32).map(|i| (i % 249) as u8).collect();
    for name in ["a.bin", "b.bin", "victim.bin"] {
        put(&root.join(name), &bytes);
    }
    if std::os::windows::fs::symlink_file(root.join("a.bin"), root.join("probe")).is_err() {
        println!("symbolic links can't be made here; nothing to test");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }
    std::fs::remove_file(root.join("probe")).unwrap();
    let options = Options {
        minimum_size: 1,
        threads: 1,
        ..Options::default()
    };
    let fs = Swapped {
        victim: std::path::absolute(root.join("victim.bin")).unwrap(),
        target: root.join("gone.bin"),
        seen: Mutex::new(None),
    };
    let d = pctools_core::duplicates::find(&root, &options, &fs, &ScanProgress::default()).unwrap();
    println!("{}", serde_json::to_string_pretty(&d).unwrap());
    let names: Vec<_> = d.groups[0]
        .files
        .iter()
        .map(|m| m.names[0].file_name().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["a.bin", "b.bin"], "plain files still read with the new flags");
    assert_eq!((d.skipped.changed, d.skipped.unreadable), (1, 0));
    std::fs::remove_dir_all(&root).unwrap();
}

/// Every name of a hard-linked file is found, also one the listing showed
/// at an old size, and names outside the folder are told apart.
#[test]
fn every_name_of_a_hard_linked_file_is_found() {
    let root = fresh("names");
    let outside = fresh("names-outside");
    let bytes: Vec<u8> = (0..200_000u32).map(|i| (i % 241) as u8).collect();
    put(&root.join("a.bin"), &bytes[..150_000]);
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::hard_link(root.join("a.bin"), root.join("sub").join("b.bin")).unwrap();
    std::fs::hard_link(root.join("a.bin"), outside.join("c.bin")).unwrap();
    // Written through a.bin only: NTFS may still list sub\b.bin at the old
    // size, which no other file has.
    let mut f = std::fs::OpenOptions::new().append(true).open(root.join("a.bin")).unwrap();
    std::io::Write::write_all(&mut f, &bytes[150_000..]).unwrap();
    drop(f);
    put(&root.join("copy.bin"), &bytes);
    let listed = std::fs::read_dir(root.join("sub"))
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .metadata()
        .unwrap()
        .len();
    println!("sub\\b.bin is listed at {listed} bytes (really {})", bytes.len());

    let options = Options {
        minimum_size: 1,
        ..Options::default()
    };
    let d = pctools_win::duplicates::find(&root, &options, &ScanProgress::default()).unwrap();
    println!("{}", serde_json::to_string_pretty(&d).unwrap());
    let real = |p: &Path| std::fs::canonicalize(p).unwrap();
    let linked = d.groups[0].files.iter().find(|m| m.links == 3).expect("the linked file");
    let mut names: Vec<_> = linked.names.iter().map(|n| real(n)).collect();
    names.sort();
    assert_eq!(names, [real(&root.join("a.bin")), real(&root.join("sub").join("b.bin"))]);
    let elsewhere: Vec<_> = linked.elsewhere.iter().map(|n| real(n)).collect();
    assert_eq!(elsewhere, [real(&outside.join("c.bin"))]);
    assert!(linked.names.iter().all(|n| n.starts_with(&root)), "written from the root as given");
    assert_eq!(d.groups[0].files.len(), 2);
    assert_eq!(d.wasted, 200_000, "the linked file lives on outside: keep it, remove the copy");
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_dir_all(&outside).unwrap();
}

/// A link that takes a compressed file's name between the look at it and
/// the reading: whichever way the file is opened (as the name itself, or
/// through the filter if Windows says it keeps the bytes elsewhere), the
/// link's target is never read. Its first bytes are locked, so a read would
/// have made it unreadable; the checks before the first byte make it
/// changed.
#[test]
fn a_link_put_in_a_compressed_files_place_is_not_read() {
    let root = fresh("swap-packed");
    let elsewhere = fresh("swap-packed-target");
    let bytes: Vec<u8> = (0..300_000u32).map(|i| (i / 1000) as u8).collect();
    for name in ["a.bin", "b.bin", "victim.bin"] {
        put(&root.join(name), &bytes);
    }
    let target = elsewhere.join("target.bin");
    put(&target, &bytes);
    let probe = root.join("probe");
    let can_link = std::os::windows::fs::symlink_file(&target, &probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    if !can_link || !compact(&[root.join("victim.bin")]) {
        println!("symbolic links or compact aren't available here; nothing to test");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&elsewhere);
        return;
    }
    let held = std::fs::File::open(&target).unwrap();
    lock_start(&held);
    let fs = Swapped {
        victim: std::path::absolute(root.join("victim.bin")).unwrap(),
        target: target.clone(),
        seen: Mutex::new(None),
    };
    let options = Options {
        minimum_size: 1,
        threads: 1,
        ..Options::default()
    };
    let d = pctools_core::duplicates::find(&root, &options, &fs, &ScanProgress::default()).unwrap();
    println!("{}", serde_json::to_string_pretty(&d).unwrap());
    println!("identify said {:?} before the swap", fs.seen.lock().unwrap());
    assert_eq!(names_in(&d), [["a.bin", "b.bin"]]);
    assert_eq!((d.skipped.changed, d.skipped.unreadable), (1, 0), "the target was never read");
    drop(held);
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_dir_all(&elsewhere).unwrap();
}

/// A path's short 8.3 form, if the volume keeps them.
fn short(path: &Path) -> Option<PathBuf> {
    let long = HSTRING::from(path.as_os_str());
    let mut buf = vec![0u16; 1024];
    // SAFETY: the buffer is valid and writable for its stated length.
    let n = unsafe { GetShortPathNameW(&long, Some(&mut buf)) } as usize;
    let s = PathBuf::from(OsString::from_wide(&buf[..n.min(buf.len())]));
    (n > 0 && n < buf.len() && s != path).then_some(s)
}

/// Makes a junction with cmd's mklink, which needs no special rights.
fn junction(link: &Path, target: &Path) -> bool {
    std::process::Command::new(pctools_win::process::windows_tool("cmd.exe"))
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Other spellings of a folder to leave out: its short 8.3 name, a junction
/// to it, the long-path and device forms of the root. Each still leaves it
/// out, and the walk never goes in through a junction.
#[test]
fn a_left_out_folder_is_left_out_however_it_is_spelled() {
    let root = fresh("spelled");
    let bytes: Vec<u8> = (0..50_000u32).map(|i| (i % 239) as u8).collect();
    put(&root.join("a.bin"), &bytes);
    put(&root.join("b.bin"), &bytes);
    let keep = root.join("KeepThisFolderOut");
    put(&keep.join("k.bin"), &bytes);
    let run = |root: &Path, leave_out: &Path| {
        let options = Options {
            minimum_size: 1,
            leave_out: vec![leave_out.to_path_buf()],
            ..Options::default()
        };
        pctools_win::duplicates::find(root, &options, &ScanProgress::default())
    };
    let expect_left_out = |d: &pctools_core::duplicates::Duplicates, how: &str| {
        println!(
            "{how}: groups {:?}, left out {:?}, skipped {:?}",
            names_in(d),
            d.left_out,
            d.skipped
        );
        assert_eq!(names_in(d), [["a.bin", "b.bin"]], "{how}");
        assert_eq!(d.left_out.len(), 1, "{how}");
    };

    match short(&keep) {
        Some(s) => {
            println!("short name: {}", s.display());
            expect_left_out(&run(&root, &s).unwrap(), "left out by its 8.3 name");
            assert!(run(&s, &keep).unwrap().root_left_out(), "searched by its 8.3 name");
        }
        None => println!("this volume keeps no 8.3 names; skipping those"),
    }

    let outside = fresh("spelled-junction");
    let into_root = root.join("door");
    let into_keep = outside.join("door");
    if junction(&into_root, &keep) && junction(&into_keep, &keep) {
        let d = run(&root, &keep).unwrap();
        expect_left_out(&d, "a junction inside the root");
        assert_eq!(d.skipped.special, 1, "the junction is passed over, not followed");
        assert!(run(&into_keep, &keep).unwrap().root_left_out(), "searched through a junction");
    } else {
        println!("junctions can't be made here; skipping those");
    }
    // The junction inside the root is gone before the other spellings run.
    let _ = std::fs::remove_dir(&into_root);

    let verbatim = PathBuf::from(format!(r"\\?\{}", root.display()));
    expect_left_out(&run(&verbatim, &keep).unwrap(), "the long-path form of the root");
    let device = PathBuf::from(format!(r"\\.\{}", root.display()));
    match run(&device, &keep) {
        Ok(d) => expect_left_out(&d, "the device form of the root"),
        Err(e) => println!("the device form can't be listed here ({e}); skipping it"),
    }

    let _ = std::fs::remove_dir(&into_keep);
    std::fs::remove_dir_all(&outside).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
}

/// A hard-linked file with more names than the listing found is asked for
/// all of them: a name that isn't valid Unicode and one past 260 characters
/// come back right, and none is added twice.
#[test]
fn every_name_comes_back_exactly() {
    let root = fresh("allnames");
    let outside = fresh("allnames-outside");
    let bytes: Vec<u8> = (0..120_000u32).map(|i| (i % 233) as u8).collect();
    let a = root.join("a.bin");
    put(&a, &bytes);
    put(&root.join("copy.bin"), &bytes);
    let odd = root.join("odd").join(OsString::from_wide(&[0x6C, 0xDC00, 0x2E, 0x62, 0x69, 0x6E]));
    let mut deep = root.clone();
    for i in 0..5 {
        deep = deep.join(format!("{i}-{}", "y".repeat(60)));
    }
    let long = deep.join("long.bin");
    std::fs::create_dir_all(odd.parent().unwrap()).unwrap();
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::hard_link(&a, &odd).unwrap();
    std::fs::hard_link(&a, &long).unwrap();
    // A name outside makes the finder ask for every name.
    std::fs::hard_link(&a, outside.join("c.bin")).unwrap();
    assert!(long.as_os_str().len() > 300);

    let options = Options {
        minimum_size: 1,
        ..Options::default()
    };
    let d = pctools_win::duplicates::find(&root, &options, &ScanProgress::default()).unwrap();
    println!("{}", serde_json::to_string_pretty(&d).unwrap());
    let real = |p: &Path| std::fs::canonicalize(p).unwrap();
    let linked = d.groups[0].files.iter().find(|m| m.links == 4).expect("the linked file");
    let mut names: Vec<_> = linked.names.iter().map(|n| real(n)).collect();
    names.sort();
    let mut want = vec![real(&a), real(&odd), real(&long)];
    want.sort();
    assert_eq!(names, want, "each inside name once, odd and long ones included");
    assert!(linked.names.iter().all(|n| n.starts_with(&root)), "written from the root as given");
    let elsewhere: Vec<_> = linked.elsewhere.iter().map(|n| real(n)).collect();
    assert_eq!(elsewhere, [real(&outside.join("c.bin"))]);
    assert!(
        !linked.elsewhere[0].as_os_str().to_string_lossy().starts_with(r"\\?\"),
        "shown without the long-path prefix"
    );
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_dir_all(&outside).unwrap();
}
