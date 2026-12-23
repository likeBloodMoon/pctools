//! The uninstaller on a real Windows. Listing runs everywhere; anything that
//! removes needs `PCTOOLS_DESTRUCTIVE_TESTS=1` (CI's throwaway runner).

#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use pctools_core::journal::Undo;
use pctools_core::steps::Steps;
use pctools_core::uninstall::leftovers::{Depth, Evidence, Leftover};
use pctools_core::uninstall::plan::Plan;
use pctools_core::uninstall::{Installer, Program, Source};
use pctools_win::uninstall::{self, Outcome};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

fn destructive() -> bool {
    std::env::var("PCTOOLS_DESTRUCTIVE_TESTS").as_deref() == Ok("1")
}

/// One removal at a time: each scans what the others change.
fn my_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

fn remove(p: &Program) -> Outcome {
    let steps = Steps::echoing();
    let plan = uninstall::plan(p, true);
    println!("{}: {plan:?}", p.name);
    uninstall::run(p, &plan, true, &AtomicBool::new(false), &steps)
}

#[test]
fn programs_list_with_their_plans() {
    let _turn = my_turn();
    let t = Instant::now();
    let all = uninstall::programs().unwrap();
    println!("{} entries in {} ms", all.len(), t.elapsed().as_millis());
    let t = Instant::now();
    let facts = uninstall::facts(&all);
    println!("facts in {} ms", t.elapsed().as_millis());
    assert_eq!(facts.len(), all.len());
    let t = Instant::now();
    let sizes = uninstall::sizes(&all);
    println!("sizes of {} in {} ms", sizes.iter().flatten().count(), t.elapsed().as_millis());
    assert!(all.iter().any(|p| p.source == Source::Machine64) && all.iter().any(|p| p.source == Source::Store));
    // Only on the public runner, whose programs are no secret.
    if destructive() {
        for p in all.iter().filter(|p| !p.hidden) {
            println!("  {} {:?} [{:?}] {:?}", p.name, p.version, p.installer, uninstall::plan(p, true));
        }
    }
    let mut icons = 0;
    uninstall::icons(&all[..all.len().min(40)], 32, |_, i| {
        assert_eq!(i.rgba.len(), i.width * i.height * 4);
        icons += 1;
    });
    println!("{icons} icons for the first 40");

    // Previewing changes nothing, and nothing under Windows is ever offered.
    let windows = std::env::var("SystemRoot").unwrap().to_lowercase() + "\\";
    for p in all.iter().filter(|p| !p.hidden && p.source != Source::Store).take(15) {
        let t = Instant::now();
        let found = uninstall::leftovers(p, &uninstall::without(&all, p), Depth::Deep);
        println!("  {}: {} leftovers in {} ms", p.name, found.len(), t.elapsed().as_millis());
        assert!(
            found.iter().all(|l| !l.movable() || !l.path.to_lowercase().starts_with(&windows)),
            "{found:?}"
        );
    }
}

/// A made-up program with everything a real one leaves: installed, removed
/// with its own uninstaller, cleared up, put back, and cleared for good.
#[test]
fn a_program_goes_comes_back_and_goes_for_good() {
    if !destructive() {
        return;
    }
    let _turn = my_turn();
    let var = |n: &str| PathBuf::from(std::env::var(n).unwrap());
    let home = var("ProgramFiles").join("PCT Testware");
    let data = var("APPDATA").join("PCT Testware");
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let system = var("SystemRoot").join("System32");

    std::fs::create_dir_all(home.join("sub")).unwrap();
    std::fs::write(home.join("tool.exe"), b"MZ").unwrap();
    std::fs::write(home.join("sub").join("rest.dat"), b"left behind").unwrap();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("settings.ini"), b"[a]").unwrap();
    // Its uninstaller hands over to a second process that ends later, as
    // real ones do, and removes nothing but its entry.
    let script = home.join("remove.cmd");
    std::fs::write(
        &script,
        format!(
            "@echo off\r\nping -n 3 127.0.0.1 >nul\r\n\"{}\" delete \"HKLM\\{UNINSTALL}\\PCT_Testware\" /f /reg:32\r\n",
            system.join("reg.exe").display()
        ),
    )
    .unwrap();
    let (entry, _) = hklm
        .create_subkey_with_flags(
            format!(r"{UNINSTALL}\PCT_Testware"),
            KEY_READ | winreg::enums::KEY_WRITE | KEY_WOW64_32KEY,
        )
        .unwrap();
    entry.set_value("DisplayName", &"PCT Testware 1.0").unwrap();
    entry.set_value("Publisher", &"PCT").unwrap();
    entry.set_value("InstallLocation", &home.to_string_lossy().as_ref()).unwrap();
    entry
        .set_value(
            "UninstallString",
            &format!(
                "\"{}\" /c start /b cmd.exe /c \"\"{}\"\"",
                system.join("cmd.exe").display(),
                script.display()
            ),
        )
        .unwrap();
    let (settings, _) = hkcu.create_subkey(r"Software\PCT\PCT Testware\Deep").unwrap();
    settings.set_value("Number", &7u32).unwrap();
    settings.set_value("Text", &"Grüße [nicht ein Schlüssel]").unwrap();
    let (run, _) = hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run").unwrap();
    run.set_value("PCT Testware", &format!("\"{}\" --tray", home.join("tool.exe").display()))
        .unwrap();

    let all = uninstall::programs().unwrap();
    let me = all.iter().find(|p| p.name == "PCT Testware 1.0").expect("listed").clone();
    assert_eq!(
        (&me.source, me.broken, &me.installer),
        (&Source::Machine32, false, &Installer::Unknown)
    );
    let t = Instant::now();
    assert_eq!(remove(&me), Outcome::Removed);
    assert!(t.elapsed().as_millis() > 1500, "waited for the second process");

    let after = uninstall::programs().unwrap();
    assert!(!after.iter().any(|p| p.name == me.name));
    let found = uninstall::leftovers(&me, &after, Depth::Deep);
    for l in &found {
        println!("  {:?} {} ({})", l.evidence, l.path, l.reason);
    }
    let has = |part: &str, e: Evidence| found.iter().any(|l| l.evidence == e && l.path.contains(part));
    assert!(has("Program Files\\PCT Testware", Evidence::Certain));
    assert!(has("Run → PCT Testware", Evidence::Certain));
    assert!(has("Roaming\\PCT Testware", Evidence::Likely));
    assert!(has("Software\\PCT\\PCT Testware", Evidence::Likely));

    let gone = |yes: bool| {
        assert_eq!(!home.exists(), yes);
        assert_eq!(!data.exists(), yes);
        assert_eq!(hkcu.open_subkey(r"Software\PCT\PCT Testware").is_err(), yes);
        assert_eq!(run.get_value::<String, _>("PCT Testware").is_err(), yes);
    };
    let clear = |found: &[Leftover]| {
        let (r, undo) = uninstall::clear(&me.name, found, &Steps::echoing());
        println!("{:?} {}", r.status, r.detail);
        assert_eq!(r.changes.len(), found.iter().filter(|l| l.movable()).count(), "{r:?}");
        let Some(Undo::Quarantine { session }) = undo else {
            panic!("no way back")
        };
        session
    };
    let id = clear(&found);
    gone(true);
    assert!(uninstall::sessions().iter().any(|s| s.app == me.name && s.bytes() > 0));

    let r = uninstall::put_back(&id);
    println!("{:?} {}", r.status, r.detail);
    gone(false);
    assert_eq!(std::fs::read(home.join("sub").join("rest.dat")).unwrap(), b"left behind");
    let back = hkcu.open_subkey(r"Software\PCT\PCT Testware\Deep").unwrap();
    assert_eq!(back.get_value::<u32, _>("Number").unwrap(), 7);
    assert_eq!(back.get_value::<String, _>("Text").unwrap(), "Grüße [nicht ein Schlüssel]");
    assert!(uninstall::sessions().iter().all(|s| s.app != me.name));

    let id = clear(&uninstall::leftovers(&me, &after, Depth::Deep));
    let r = uninstall::delete(&id);
    println!("{:?} {}", r.status, r.detail);
    gone(true);
    assert!(uninstall::sessions().iter().all(|s| s.app != me.name));
    assert!(!uninstall::put_back(&id).detail.contains("put back."));
    let _ = hkcu.delete_subkey_all(r"Software\PCT");
}

/// A link inside an ordinary folder must not lead quarantine into Windows.
#[test]
fn a_junction_does_not_open_a_way_into_windows() {
    if !destructive() {
        return;
    }
    let roots = uninstall::roots();
    println!("{roots:?}");
    // Not %TEMP%, whose short name ("RUNNER~1") is refused by itself.
    let base = PathBuf::from(&roots.local).join("pct-junction");
    let _ = std::fs::remove_dir(base.join("way"));
    std::fs::create_dir_all(&base).unwrap();
    let target = Path::new(&roots.windows).join("System32");
    let made = std::process::Command::new(target.join("cmd.exe"))
        .args(["/c", "mklink", "/J"])
        .arg(base.join("way"))
        .arg(&target)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let item = |p: PathBuf| pctools_core::uninstall::quarantine::Item::Path {
        path: p.to_string_lossy().into_owned(),
    };
    use pctools_core::uninstall::quarantine::refused;
    assert!(refused(&item(base.join("way").join("drivers")), &roots));
    assert!(!refused(&item(base.clone()), &roots));
    std::fs::remove_dir(base.join("way")).unwrap();
    std::fs::remove_dir(&base).unwrap();
}

/// Edge: removed with the recipe, put back, and it still answers.
#[test]
fn edge_goes_and_comes_back() {
    if !destructive() {
        return;
    }
    let _turn = my_turn();
    let x86 = std::env::var("ProgramFiles(x86)").unwrap();
    let exe = PathBuf::from(&x86).join(r"Microsoft\Edge\Application\msedge.exe");
    let webview = PathBuf::from(&x86).join(r"Microsoft\EdgeWebView");
    let had_webview = webview.exists();
    if !exe.exists() {
        println!("Edge is not on this runner");
        return;
    }
    // The runner has the enterprise package, whose entry has another key;
    // the browser's own files are the same.
    let all = uninstall::programs().unwrap();
    let own = all.iter().find(|p| p.key == "Microsoft Edge");
    let had_entry = own.is_some();
    let mut edge = own.or(all.iter().find(|p| p.name == "Microsoft Edge")).unwrap().clone();
    if !had_entry {
        edge.key = "Microsoft Edge".into();
        edge.uninstall_string = Some(format!(
            r#""{x86}\Microsoft\Edge\Application\1\Installer\setup.exe" --uninstall --msedge"#
        ));
        edge.no_remove = true;
        edge.installer = pctools_core::uninstall::Installer::Unknown;
        edge.source = pctools_core::uninstall::Source::Machine32;
    }
    assert!(
        matches!(uninstall::plan(&edge, true), Plan::Recipe(_)),
        "{:?}",
        uninstall::plan(&edge, true)
    );
    let size = std::fs::metadata(&exe).unwrap().len();

    // Where Edge's own uninstaller agrees, as here, the recipe never gets to
    // quarantine. So first the same items through it and back.
    edge_through_quarantine(&PathBuf::from(&x86).join(r"Microsoft\Edge"));
    assert_eq!(std::fs::metadata(&exe).unwrap().len(), size);

    let outcome = remove(&edge);
    println!("{outcome:?}");
    assert!(outcome.removed(), "{outcome:?}");
    assert!(!exe.exists());
    assert_eq!(webview.exists(), had_webview, "WebView2 stays");
    let (_, undo) = uninstall::journal(&edge, &outcome);
    let Some(Undo::Quarantine { session }) = undo else {
        println!("Edge's own uninstaller did it; nothing to put back");
        return;
    };
    let r = uninstall::put_back(&session);
    println!("{:?} {}", r.status, r.detail);
    assert_eq!(r.status, pctools_core::action::Status::Success, "{}", r.detail);
    assert_eq!(std::fs::metadata(&exe).unwrap().len(), size);
    assert_eq!(uninstall::programs().unwrap().iter().any(|p| p.key == "Microsoft Edge"), had_entry);
}

fn edge_through_quarantine(folder: &Path) {
    use pctools_core::uninstall::leftovers::{Evidence, Kind, Leftover};
    use pctools_core::uninstall::quarantine::{Hive, Item};
    use pctools_core::uninstall::recipe::EDGE_KEYS;
    let reg = |key: &str, view32: bool| {
        let out = std::process::Command::new("reg")
            .args(["query", &format!(r"HKLM\{key}"), "/s", if view32 { "/reg:32" } else { "/reg:64" }])
            .output()
            .unwrap();
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let files = || {
        let mut all = Vec::new();
        let mut dirs = vec![folder.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let m = e.metadata().unwrap();
                if m.is_dir() {
                    dirs.push(e.path());
                }
                all.push((e.path(), m.len()));
            }
        }
        all.sort();
        all
    };
    let mut keys = Vec::new();
    for key in EDGE_KEYS {
        for view32 in [false, true] {
            if view32 && key.starts_with(r"SOFTWARE\Classes") {
                continue;
            }
            if let Some(text) = reg(key, view32) {
                keys.push((key, view32, text));
            }
        }
    }
    let before = files();
    println!("Edge: {} files and folders, {} registry keys", before.len(), keys.len());
    assert!(before.len() > 50 && keys.len() > 3);
    let item = |path: String, kind, item| Leftover {
        path,
        kind,
        evidence: Evidence::Certain,
        reason: String::new(),
        bytes: 0,
        has_documents: false,
        item: Some(item),
    };
    let path = folder.to_string_lossy().into_owned();
    let mut chosen = vec![item(path.clone(), Kind::Folder, Item::Path { path })];
    for (key, view32, _) in &keys {
        let key = Item::Key {
            hive: Hive::LocalMachine,
            path: key.to_string(),
            view32: *view32,
        };
        chosen.push(item(format!("{key:?}"), Kind::RegistryKey, key));
    }
    let (r, undo) = uninstall::clear("Microsoft Edge", &chosen, &Steps::echoing());
    println!("{:?} {}", r.status, r.detail);
    assert_eq!(r.status, pctools_core::action::Status::Success, "{}", r.detail);
    assert!(!folder.exists());
    for (key, view32, _) in &keys {
        assert!(reg(key, *view32).is_none(), "{key} is still there");
    }
    let Some(Undo::Quarantine { session }) = undo else {
        panic!("no way back");
    };
    let r = uninstall::put_back(&session);
    println!("{:?} {}", r.status, r.detail);
    assert_eq!(r.status, pctools_core::action::Status::Success, "{}", r.detail);
    assert_eq!(files(), before);
    for (key, view32, text) in &keys {
        assert_eq!(reg(key, *view32).as_ref(), Some(text), "{key}");
    }
}
