//! The duplicate finder on a real Windows file system: a hard link, a file
//! marked offline, a symbolic link, an odd name, a long path, and files
//! Windows compressed. Makes and removes a temporary folder; nothing else
//! is touched.

#![cfg(windows)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use pctools_core::duplicates::Options;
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
    let compressed = std::fs::metadata(root.join("one.bin")).unwrap().file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0;
    println!("compressed as a reparse point: {compressed}");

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
