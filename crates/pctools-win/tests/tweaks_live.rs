//! Tweaks, services and startup switches against the real registry and
//! service manager. Reads always; changes only with
//! PCTOOLS_DESTRUCTIVE_TESTS=1, which CI sets on its throwaway runner.

#![cfg(windows)]

use pctools_core::action::{Mode, Status};
use pctools_core::services::{ServiceBackups, StartType};
use pctools_core::tweaks::{self, Backups, Registry, State, Want, catalogue::TWEAKS};
use pctools_win::servicectl::{self, Target};
use pctools_win::{WinRegistry, WindowsProbe, is_elevated};

const REG: WinRegistry = WinRegistry;

/// Tests run side by side but share one real registry, so the ones that
/// change tweaks take turns. (The app never runs two changes at once.)
fn my_turn() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

fn destructive() -> bool {
    std::env::var("PCTOOLS_DESTRUCTIVE_TESTS").as_deref() == Ok("1")
}

#[test]
fn every_tweak_reads_and_previews() {
    for t in TWEAKS {
        let s = tweaks::state(&REG, t).unwrap_or_else(|e| panic!("{}: {e}", t.id));
        let p = tweaks::set(&REG, t, s != State::On, Mode::Preview, false, &mut Backups::default());
        println!("{:<24} {:?}: {}", t.id, s, p.detail);
        assert_ne!(p.status, Status::Failed, "{}: {}", t.id, p.detail);
    }
}

/// Every value and key a tweak could touch, as it is now.
fn snapshot(t: &tweaks::Tweak) -> Vec<String> {
    t.settings
        .iter()
        .map(|s| {
            let key = match s.off {
                Want::NoKey(k) => format!(" key {}", REG.key_exists(s.hive, k)),
                _ => String::new(),
            };
            format!("{} = {:?}{key}", s.path(), REG.get(s.hive, s.key, s.name).unwrap())
        })
        .collect()
}

#[test]
fn every_tweak_turns_on_and_back_off_exactly() {
    let _turn = my_turn();
    if !destructive() {
        println!("skipped: set PCTOOLS_DESTRUCTIVE_TESTS=1 to run");
        return;
    }
    let admin = is_elevated();
    let mut backups = Backups::default();
    for t in TWEAKS.iter().filter(|t| admin || !t.needs_admin()) {
        let before = snapshot(t);
        let was = tweaks::state(&REG, t).unwrap();
        if was == State::On {
            continue;
        }
        let on = tweaks::set(&REG, t, true, Mode::Apply, admin, &mut backups);
        // Windows 11 guards the Widgets policy against every program.
        if t.id == "widgets" && on.detail.ends_with(tweaks::PROTECTED) {
            assert_eq!(snapshot(t), before, "refused, and nothing changed");
            println!("{:<24} refused by this Windows", t.id);
            continue;
        }
        assert_eq!(on.status, Status::Success, "{}: {}", t.id, on.detail);
        assert_eq!(tweaks::state(&REG, t).unwrap(), State::On, "{}", t.id);
        let off = tweaks::set(&REG, t, false, Mode::Apply, admin, &mut backups);
        assert_eq!(off.status, Status::Success, "{}: {}", t.id, off.detail);
        assert_eq!(snapshot(t), before, "{} did not restore exactly", t.id);
        println!("{:<24} on and off, restored", t.id);
    }
    assert!(backups.0.is_empty());
}

#[test]
fn tweaks_that_share_a_key_come_off_separately() {
    let _turn = my_turn();
    if !destructive() {
        return;
    }
    let menu: Vec<_> = TWEAKS
        .iter()
        .filter(|t| t.category == tweaks::Category::Menu && tweaks::state(&REG, t).unwrap() == State::Off)
        .collect();
    let before: Vec<_> = menu.iter().map(|t| snapshot(t)).collect();
    let mut b = Backups::default();
    for t in &menu {
        let r = tweaks::set(&REG, t, true, Mode::Apply, false, &mut b);
        assert_eq!(r.status, Status::Success, "{}: {}", t.id, r.detail);
    }
    for (n, t) in menu.iter().enumerate() {
        let r = tweaks::set(&REG, t, false, Mode::Apply, false, &mut b);
        assert_eq!(r.status, Status::Success, "{}: {}", t.id, r.detail);
        for other in &menu[n + 1..] {
            assert_eq!(tweaks::state(&REG, other).unwrap(), State::On, "{} undid {}", t.id, other.id);
        }
    }
    let after: Vec<_> = menu.iter().map(|t| snapshot(t)).collect();
    assert_eq!(after, before);
}

/// Prints the name Windows gives each menu entry the tweaks add or hide.
/// Entries of Store apps are registered per package and have none here.
#[test]
fn shell_extensions_the_menu_tweaks_name() {
    let classes = winreg::RegKey::predef(winreg::enums::HKEY_CLASSES_ROOT);
    for t in TWEAKS.iter().filter(|t| t.category == tweaks::Category::Menu) {
        for s in t.settings {
            let id = if s.name.starts_with('{') {
                s.name
            } else {
                s.key.rsplit('\\').next().unwrap()
            };
            if id.starts_with('{') {
                let name: Option<String> = classes.open_subkey(format!("CLSID\\{id}")).and_then(|k| k.get_value("")).ok();
                println!("{:<24} {id} {name:?}", t.id);
                if t.id.ends_with("-to-folder") {
                    assert!(name.is_some(), "{} is not in Windows", t.id);
                }
            }
        }
    }
}

#[test]
fn a_service_is_disabled_and_restored() {
    for s in pctools_core::services::OPTIONAL {
        println!("{:<18} {:?}", s.id, servicectl::states(s));
    }
    // The first optional service that is installed and not already disabled
    // (the CI image ships with telemetry off).
    let Some(svc) = pctools_core::services::OPTIONAL.iter().find(|s| {
        servicectl::states(s)
            .first()
            .and_then(|(_, st)| *st)
            .is_some_and(|(start, _)| start != StartType::Disabled)
    }) else {
        println!("no optional service to test with");
        return;
    };
    let before = servicectl::states(svc);
    println!("testing with {}: {before:?}", svc.id);
    let preview = servicectl::change(svc, Target::Disabled, Mode::Preview, false, &mut ServiceBackups::default());
    assert_ne!(preview.status, Status::Failed, "{}", preview.detail);
    if !destructive() || !is_elevated() || before[0].1.is_none() {
        return;
    }
    let mut b = ServiceBackups::default();
    let r = servicectl::change(svc, Target::Disabled, Mode::Apply, true, &mut b);
    println!("{r:#?}");
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    let (start, running) = servicectl::states(svc)[0].1.unwrap();
    assert_eq!(start, StartType::Disabled);
    assert!(!running, "a disabled service is stopped too");
    let r = servicectl::change(svc, Target::Restore, Mode::Apply, true, &mut b);
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    assert_eq!(
        servicectl::states(svc)[0].1.map(|s| s.0),
        before[0].1.map(|s| s.0),
        "start type restored"
    );
    assert!(b.0.is_empty());
}

#[test]
fn a_startup_entry_switches_off_and_on_like_task_manager() {
    use pctools_core::probe::SystemProbe;
    if !destructive() {
        return;
    }
    let run = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
        .unwrap()
        .0;
    let name = format!("PCToolsTest{}", std::process::id());
    run.set_value(&name, &r"C:\Windows\notepad.exe").unwrap();
    let find = || WindowsProbe.startup_items().unwrap().into_iter().find(|i| i.name == name).unwrap();

    let item = find();
    assert!(item.enabled);
    let toggle = item.toggle.clone().expect("Run entries can be switched");
    pctools_win::set_startup_enabled(&toggle, false).unwrap();
    assert!(!find().enabled);
    pctools_win::set_startup_enabled(&toggle, true).unwrap();
    assert!(find().enabled);
    assert!(find().command.contains("notepad"), "the entry itself is never touched");

    run.delete_value(&name).unwrap();
    let approved = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey_with_flags(&toggle.key, winreg::enums::KEY_WRITE)
        .unwrap();
    approved.delete_value(&toggle.name).unwrap();
}

#[test]
fn undo_from_the_journal_puts_a_tweak_back_exactly() {
    let _turn = my_turn();
    use pctools_core::journal::{self, Journal};
    use pctools_core::log::Logger;
    if !destructive() {
        return;
    }
    let admin = is_elevated();
    let Some(t) = TWEAKS
        .iter()
        .find(|t| (admin || !t.needs_admin()) && tweaks::state(&REG, t).unwrap() == State::Off)
    else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("pctools-undo-{}", std::process::id()));
    let logger = Logger::at(None).with_journal(Some(Journal::at(dir.join("journal.jsonl"))));
    let before = snapshot(t);

    // Turn it on the way the app does: with its backup saved, and journaled.
    let path = Backups::default_path();
    let mut backups = Backups::load(&path);
    let r = tweaks::set(&REG, t, true, Mode::Apply, admin, &mut backups);
    backups.save(&path).unwrap();
    let (title, undo) = journal::tweak(t, true);
    logger.record(&r, &title, undo);
    let entry = logger.journal().unwrap().read().undoable()[0].clone();

    let undoer = pctools_win::journal::Undoer {
        registry: &REG,
        service_lookup: &servicectl::state,
        is_admin: admin,
    };
    let u = undoer.undo(&entry, &logger);
    println!("{}: {:?} {}", t.id, u.status, u.detail);
    assert_eq!(u.status, Status::Success, "{}", u.detail);
    assert_eq!(snapshot(t), before, "{}: undo must restore every value exactly", t.id);
    let read = logger.journal().unwrap().read();
    assert!(read.is_undone(entry.seq) && read.undoable().is_empty());

    // Undoing again finds it already back and changes nothing.
    let again = undoer.undo(&entry, &logger);
    assert_eq!(again.status, Status::Skipped, "{}", again.detail);
    let _ = std::fs::remove_dir_all(dir);
}
