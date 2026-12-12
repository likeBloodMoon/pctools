//! The duplicate finder on a real Windows file system: a hard link, a file
//! marked offline, a symbolic link, an odd name, a long path, and files
//! Windows compressed. Makes and removes a temporary folder; nothing else
//! is touched.

#![cfg(windows)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use pctools_core::duplicates::{Facts, FileSystem, Found, Options};
use pctools_core::usage::ScanProgress;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT, SetFileAttributesW};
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

/// Files Windows compressed with `compact /exe` are reparse points whose
/// bytes only Windows' filter hands over. Read through it, identical ones
/// match and ones a byte apart don't.
#[test]
fn compressed_files_are_compared_by_their_real_bytes() {
    let root = fresh("wof");
    let bytes: Vec<u8> = (0..400_000u32).map(|i| (i / 1000) as u8).collect();
    let mut other = bytes.clone();
    other[200_000] ^= 1;
    for (name, b) in [("one.bin", &bytes), ("two.bin", &bytes), ("three.bin", &other)] {
        put(&root.join(name), b);
    }
    let out = std::process::Command::new(pctools_win::process::windows_tool("compact.exe"))
        .args(["/c", "/exe:xpress4k", "/q"])
        .arg(root.join("*.bin"))
        .output()
        .unwrap();
    println!("compact: {}", String::from_utf8_lossy(&out.stdout));
    // The runner is an NTFS admin session, where compact always works; a
    // test that passed on plain files would prove nothing here.
    for name in ["one.bin", "two.bin", "three.bin"] {
        let attributes = std::fs::metadata(root.join(name)).unwrap().file_attributes();
        assert_ne!(attributes & FILE_ATTRIBUTE_REPARSE_POINT.0, 0, "{name} wasn't compressed");
    }

    let d = pctools_win::duplicates::find(
        &root,
        &Options {
            minimum_size: 1,
            ..Options::default()
        },
        &ScanProgress::default(),
    )
    .unwrap();
    println!("{}", serde_json::to_string_pretty(&d).unwrap());
    assert_eq!(d.groups.len(), 1);
    let names: Vec<_> = d.groups[0]
        .files
        .iter()
        .map(|m| m.names[0].file_name().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["one.bin", "two.bin"]);
    assert_eq!(d.skipped, Default::default());
    std::fs::remove_dir_all(&root).unwrap();
}

/// WinFiles, except that right after `victim.bin` is identified its name is
/// taken by a symbolic link to a file that doesn't exist.
struct Swapped(PathBuf);

impl FileSystem for Swapped {
    type File = std::fs::File;

    fn not_on_this_pc(&self, listed: &std::fs::Metadata) -> bool {
        pctools_win::duplicates::WinFiles.not_on_this_pc(listed)
    }

    fn identify(&self, path: &Path) -> std::io::Result<Found> {
        let found = pctools_win::duplicates::WinFiles.identify(path)?;
        if path == self.0 {
            std::fs::remove_file(path).unwrap();
            std::os::windows::fs::symlink_file(path.with_file_name("gone.bin"), path).unwrap();
        }
        Ok(found)
    }

    fn open(&self, path: &Path, facts: &Facts) -> std::io::Result<std::fs::File> {
        pctools_win::duplicates::WinFiles.open(path, facts)
    }

    fn state(&self, file: &std::fs::File) -> std::io::Result<Found> {
        pctools_win::duplicates::WinFiles.state(file)
    }

    fn all_names(&self, path: &Path) -> std::io::Result<Vec<PathBuf>> {
        pctools_win::duplicates::WinFiles.all_names(path)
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
    let victim = std::path::absolute(root.join("victim.bin")).unwrap();
    let d = pctools_core::duplicates::find(&root, &options, &Swapped(victim), &ScanProgress::default()).unwrap();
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
    assert_eq!(d.groups[0].files.len(), 2);
    assert_eq!(d.wasted, 200_000, "the linked file lives on outside: keep it, remove the copy");
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_dir_all(&outside).unwrap();
}
