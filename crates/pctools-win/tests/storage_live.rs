//! The file table scan against the folder walk on a real drive. Read-only.

#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::time::Instant;

use pctools_core::usage::{self, DiskUsage, ScanOptions, ScanProgress, Source};
use pctools_win::storage::scan_file_table;

fn both(root: &Path) -> (DiskUsage, DiskUsage) {
    let options = ScanOptions::default();
    let t = Instant::now();
    let table = scan_file_table(root, &options, &ScanProgress::default()).expect("file table scan");
    let table_secs = t.elapsed().as_secs_f32();
    let t = Instant::now();
    let walk = usage::scan(root, &options, &ScanProgress::default()).unwrap();
    println!(
        "{}: file table {} files, {} bytes in {table_secs:.2} s; walk {} files, {} bytes in {:.2} s, {} folders skipped",
        root.display(),
        table.total_files,
        table.total_bytes,
        walk.total_files,
        walk.total_bytes,
        t.elapsed().as_secs_f32(),
        walk.skipped_folders
    );
    (table, walk)
}

fn close(a: u64, b: u64, percent: u64) -> bool {
    a.abs_diff(b) * 100 <= a.max(b) * percent
}

#[test]
fn file_table_agrees_with_the_walk() {
    if !pctools_win::is_elevated() {
        return;
    }
    let windir = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()));
    for root in [windir.join("System32"), PathBuf::from(r"C:\Program Files")] {
        let (table, walk) = both(&root);
        assert_eq!(table.source, Source::FileTable);
        // They can't match exactly: the walk skips folders it can't open,
        // which the table still sees, and files written in the last few
        // seconds may not have reached the table on disk yet.
        assert!(
            close(table.total_files, walk.total_files, 5),
            "file counts differ under {}",
            root.display()
        );
        assert!(
            close(table.total_bytes, walk.total_bytes, 5),
            "sizes differ under {}",
            root.display()
        );
        // The walk's biggest folder is among the table's biggest, with the
        // same path. Not always first: the table also counts folders the
        // walk can't open, such as System32\config with the registry.
        if let Some(b) = walk.largest_folders.first() {
            let name = b.path.to_string_lossy().to_lowercase();
            assert!(
                table
                    .largest_folders
                    .iter()
                    .take(3)
                    .any(|a| a.path.to_string_lossy().to_lowercase() == name),
                "{name} isn't among the file table's three biggest under {}",
                root.display()
            );
        }
        // Every path it names is real (some sit in folders even an admin
        // can't open, which is fine).
        for f in table.largest_files.iter().take(5) {
            let found = std::fs::metadata(&f.path).map_err(|e| e.kind());
            assert_ne!(found.err(), Some(std::io::ErrorKind::NotFound), "{}", f.path.display());
        }
    }
}

#[test]
fn whole_drive_in_seconds() {
    if !pctools_win::is_elevated() {
        return;
    }
    let t = Instant::now();
    let u = scan_file_table(Path::new(r"C:\"), &ScanOptions::default(), &ScanProgress::default()).unwrap();
    println!(
        "C:\\ from the file table: {} files, {} bytes in {:.2} s",
        u.total_files,
        u.total_bytes,
        t.elapsed().as_secs_f32()
    );
    for f in u.largest_folders.iter().take(5) {
        println!("  folder {:>14}  {}", f.size, f.path.display());
    }
    for f in u.largest_files.iter().take(5) {
        println!("  file   {:>14}  {}", f.size, f.path.display());
    }
    assert!(u.total_files > 10_000);
    // Usually about 13 s on a GitHub runner; a busy runner has taken 30.
    // A folder walk takes many minutes, so a minute still tells them apart.
    assert!(t.elapsed().as_secs() < 60, "the file table scan should take seconds");
    if std::env::var("PCTOOLS_SLOW_TESTS").as_deref() == Ok("1") {
        let t = Instant::now();
        let walk = usage::scan(Path::new(r"C:\"), &ScanOptions::default(), &ScanProgress::default()).unwrap();
        println!(
            "C:\\ walked: {} files, {} bytes in {:.2} s, {} folders skipped",
            walk.total_files,
            walk.total_bytes,
            t.elapsed().as_secs_f32(),
            walk.skipped_folders
        );
    }
}

/// The second scan only reads what changed, and sees a file made in
/// between. Makes and removes one temporary file.
#[test]
fn a_rescan_catches_up_from_the_change_journal() {
    if !pctools_win::is_elevated() {
        return;
    }
    let options = ScanOptions::default();
    let t = Instant::now();
    let first = scan_file_table(Path::new(r"C:\"), &options, &ScanProgress::default()).unwrap();
    let full = t.elapsed();
    let dir = std::env::temp_dir().join(format!("pctools-usn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("big.bin"), vec![7u8; 30 << 20]).unwrap();
    let t = Instant::now();
    let again = scan_file_table(Path::new(r"C:\"), &options, &ScanProgress::default()).unwrap();
    let quick = t.elapsed();
    let folder = scan_file_table(&dir, &options, &ScanProgress::default()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "full read {:.2} s ({} files), catch-up {:.3} s ({} files); new folder: {} files, {} bytes",
        full.as_secs_f32(),
        first.total_files,
        quick.as_secs_f32(),
        again.total_files,
        folder.total_files,
        folder.total_bytes
    );
    assert_eq!((folder.total_files, folder.total_bytes), (1, 30 << 20));
    // Other tests in this run may already have read C:, so compare with a
    // plain limit rather than with the first scan.
    assert!(quick.as_secs_f32() < 3.0, "the catch-up should take a moment, not a full read");
    assert!(close(again.total_files, first.total_files, 1));
}

#[test]
fn windows_old_says_whether_there_is_one() {
    use pctools_core::winspace::{Kind, Previous};
    let ctx = pctools_core::action::ActionContext::new(true);
    let item = pctools_win::actions::windows_old_item(&ctx);
    println!("windows.old: {item:?}");
    assert_eq!(item.kind, Kind::OldWindows);
    // A CI runner has never had a feature update, so it has none.
    if !std::path::Path::new(&format!(
        "{}\\Windows.old",
        std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
    ))
    .exists()
    {
        assert_eq!(item.previous, Some(Previous::None));
        assert_eq!(item.bytes, Some(0));
        assert!(item.cleanable_now());
    } else {
        assert!(matches!(item.previous, Some(Previous::TooYoung { .. } | Previous::Removable)));
    }
}
