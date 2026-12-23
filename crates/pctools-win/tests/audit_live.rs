//! Live checks for 0.9's readers: signatures, the autostart audit, drivers
//! and a driver backup. The backup only copies driver packages into a temp
//! folder; nothing on the PC changes.

#![cfg(windows)]

use pctools_core::autostart::Signature;

#[test]
fn signatures_are_read() {
    // Signed in the file itself, by a known publisher.
    let git = r"C:\Program Files\Git\cmd\git.exe";
    if std::path::Path::new(git).exists() {
        let s = pctools_win::signature_of(git);
        println!("git: {s:?}");
        assert!(matches!(&s, Signature::Signed(by) if !by.is_empty()), "{s:?}");
    }
    let edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
    if std::path::Path::new(edge).exists() {
        let s = pctools_win::signature_of(edge);
        println!("edge: {s:?}");
        assert!(matches!(&s, Signature::Signed(by) if by.contains("Microsoft")), "{s:?}");
    }
    // Environment variables and bare names resolve; Windows files aren't
    // checked one by one.
    assert_eq!(pctools_win::signature_of(r"%windir%\system32\notepad.exe"), Signature::WindowsFile);
    assert_eq!(pctools_win::signature_of("cmd.exe"), Signature::WindowsFile);
    // A file with no signature at all.
    let fake = std::env::temp_dir().join("pctools-unsigned-test.exe");
    std::fs::write(&fake, b"MZ not really a program").unwrap();
    let s = pctools_win::signature_of(&fake.to_string_lossy());
    println!("fake: {s:?}");
    assert!(matches!(s, Signature::Unsigned | Signature::Invalid(_)), "{s:?}");
    let _ = std::fs::remove_file(&fake);
    assert_eq!(pctools_win::signature_of(r"C:\no\such\program.exe"), Signature::Missing);
}

#[test]
fn autostart_audit_runs() {
    let t = std::time::Instant::now();
    let a = pctools_win::autostart_audit().unwrap();
    println!("audit in {:?}: {} entries, {} flagged", t.elapsed(), a.entries.len(), a.flagged());
    for e in a.entries.iter().take(40) {
        println!(
            "  {:?} {:<50} {:<40} {:?} {:?}",
            e.kind,
            e.name,
            e.signature.label(),
            e.flags,
            e.notes
        );
    }
    assert!(!a.entries.is_empty(), "a Windows PC always has something that starts by itself");
    assert!(t.elapsed().as_secs() < 120);
}

#[test]
fn drivers_list_and_backup() {
    let list = pctools_win::drivers::list().unwrap();
    println!("{} drivers", list.len());
    for d in list.iter().take(15) {
        println!(
            "  {:<45} {:<12} {:<16} {:?} {} {}",
            d.device, d.class, d.version, d.date, d.signer, d.inf
        );
    }
    assert!(list.len() > 10);
    assert!(list.iter().any(|d| d.date.is_some()), "driver dates are read");
    let dir = std::env::temp_dir().join(format!("pctools-driver-backup-{}", std::process::id()));
    let saved = pctools_win::drivers::backup(&dir).unwrap();
    let third_party = list.iter().filter(|d| d.third_party()).count();
    println!("backed up {saved} .inf files; {third_party} devices use third-party drivers");
    if third_party > 0 {
        assert!(saved > 0, "third-party drivers exist, so the backup has some");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Reads this account's record and browsers. Prints counts, not names: the
/// log is public.
#[test]
fn privacy_overview_reads() {
    let t = std::time::Instant::now();
    let o = pctools_win::privacy::overview();
    println!(
        "{} uses, {} extensions, unread {:?}, {:?}",
        o.uses.len(),
        o.extensions.len(),
        o.unread,
        t.elapsed()
    );
    for u in &o.uses {
        assert!(!u.app.is_empty() && u.stopped.is_none_or(|s| s >= u.started), "{u:?}");
    }

    // An app's use, written the way Windows does, reads back.
    if std::env::var("PCTOOLS_DESTRUCTIVE_TESTS").as_deref() != Ok("1") {
        return;
    }
    let root = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam\NonPackaged";
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let name = "C:#pctools-test#camera test.exe";
    let (k, _) = hkcu.create_subkey(format!(r"{root}\{name}")).unwrap();
    let ticks = (chrono::Local::now().timestamp() as u64 + 11_644_473_600) * 10_000_000;
    k.set_value("LastUsedTimeStart", &ticks).unwrap();
    k.set_value("LastUsedTimeStop", &0u64).unwrap();
    let o = pctools_win::privacy::overview();
    let found = o.uses.iter().find(|u| u.app == "camera test.exe").cloned();
    hkcu.delete_subkey_all(format!(r"{root}\{name}")).unwrap();
    let u = found.expect("the use is listed");
    assert_eq!(u.path.as_deref(), Some(r"C:\pctools-test\camera test.exe"));
    assert!(u.stopped.is_none(), "still on: {u:?}");
}
