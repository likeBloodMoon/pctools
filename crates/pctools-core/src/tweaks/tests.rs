use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use super::catalogue::{TWEAKS, find};
use super::*;

type Keys = BTreeSet<(Hive, String)>;
type Values = BTreeMap<(Hive, String, String), Value>;

/// A registry in memory. Keys are case-insensitive, as in Windows.
#[derive(Default)]
struct Fake {
    keys: Mutex<Keys>,
    values: Mutex<Values>,
    /// Writes to this value are silently ignored, as a protected key would be.
    ignore: Option<&'static str>,
    /// Writes to this value are refused, as Windows 11 refuses Widgets.
    refuse: Option<&'static str>,
}

fn k(key: &str) -> String {
    key.to_lowercase()
}

impl Fake {
    fn put(&self, hive: Hive, key: &str, name: &str, v: Value) {
        self.set(hive, key, name, &v).unwrap();
    }
}

impl Registry for Fake {
    fn get(&self, hive: Hive, key: &str, name: &str) -> Result<Option<Value>, String> {
        Ok(self.values.lock().unwrap().get(&(hive, k(key), k(name))).cloned())
    }
    fn key_exists(&self, hive: Hive, key: &str) -> bool {
        self.keys.lock().unwrap().contains(&(hive, k(key)))
    }
    fn key_is_empty(&self, hive: Hive, key: &str) -> bool {
        let (key, under) = (k(key), format!("{}\\", k(key)));
        self.key_exists(hive, &key)
            && !self.keys.lock().unwrap().iter().any(|(h, x)| *h == hive && x.starts_with(&under))
            && !self.values.lock().unwrap().keys().any(|(h, x, _)| *h == hive && *x == key)
    }
    fn set(&self, hive: Hive, key: &str, name: &str, value: &Value) -> Result<(), String> {
        if self.refuse == Some(name) {
            return Err("Access is denied. (os error 5)".into());
        }
        let parts: Vec<&str> = key.split('\\').collect();
        for n in 1..=parts.len() {
            self.keys.lock().unwrap().insert((hive, k(&parts[..n].join("\\"))));
        }
        if self.ignore != Some(name) {
            self.values.lock().unwrap().insert((hive, k(key), k(name)), value.clone());
        }
        Ok(())
    }
    fn delete_value(&self, hive: Hive, key: &str, name: &str) -> Result<(), String> {
        self.values.lock().unwrap().remove(&(hive, k(key), k(name)));
        Ok(())
    }
    fn delete_key(&self, hive: Hive, key: &str) -> Result<(), String> {
        let prefix = k(key);
        let under = |x: &str| x == prefix || x.starts_with(&format!("{prefix}\\"));
        self.keys.lock().unwrap().retain(|(h, x)| !(*h == hive && under(x)));
        self.values.lock().unwrap().retain(|(h, x, _), _| !(*h == hive && under(x)));
        Ok(())
    }
}

fn snapshot(f: &Fake) -> (Keys, Values) {
    (f.keys.lock().unwrap().clone(), f.values.lock().unwrap().clone())
}

#[test]
fn on_then_off_restores_exactly_what_was_there() {
    let reg = Fake::default();
    let adv = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    // One value set to something unusual, the other never set at all.
    reg.put(Hive::User, adv, "Start_IrisRecommendations", Value::Dword(7));
    let before = snapshot(&reg);
    let t = find("start-suggestions").unwrap();
    let mut backups = Backups::default();

    let preview = set(&reg, t, true, Mode::Preview, false, &mut backups);
    assert_eq!(preview.status, Status::Success);
    assert_eq!(preview.changes.len(), 5);
    // The title is the change: its state is applied or not, never "on".
    assert_eq!(preview.detail, format!("Would apply: {} (5 changes).", t.title));
    assert!(preview.changes.iter().any(|c| c.what == "from 7 to 0"), "{:?}", preview.changes);
    assert_eq!(snapshot(&reg), before, "a preview writes nothing");
    assert!(backups.0.is_empty());

    let r = set(&reg, t, true, Mode::Apply, false, &mut backups);
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    assert!(r.detail.starts_with(&format!("Applied: {}.", t.title)), "{}", r.detail);
    assert_eq!(state(&reg, t).unwrap(), State::On);
    assert!(backups.0.contains_key(t.id));

    let again = set(&reg, t, true, Mode::Apply, false, &mut backups);
    assert_eq!((again.status, again.detail.as_str()), (Status::Skipped, "Already applied."));
    let preview = set(&reg, t, false, Mode::Preview, false, &mut backups);
    assert!(
        preview.detail.starts_with(&format!("Would revert: {}", t.title)),
        "{}",
        preview.detail
    );

    let r = set(&reg, t, false, Mode::Apply, false, &mut backups);
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    assert_eq!(
        snapshot(&reg),
        before,
        "undo puts back the 7 and removes what was added, keys included"
    );
    assert!(backups.0.is_empty());
}

#[test]
fn keys_created_by_a_tweak_are_removed_by_its_undo() {
    let reg = Fake::default();
    reg.put(Hive::User, r"Software\Classes", "x", Value::Dword(1));
    let before = snapshot(&reg);
    let t = find("classic-context-menu").unwrap();
    let mut b = Backups::default();
    assert_eq!(set(&reg, t, true, Mode::Apply, false, &mut b).status, Status::Success);
    assert!(reg.key_exists(
        Hive::User,
        r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32"
    ));
    assert_eq!(b.0[t.id][0].created.as_deref(), Some(r"Software\Classes\CLSID"));
    assert_eq!(set(&reg, t, false, Mode::Apply, false, &mut b).status, Status::Success);
    assert_eq!(snapshot(&reg), before);
}

#[test]
fn undo_keeps_what_others_put_in_a_key_it_created() {
    let reg = Fake::default();
    reg.put(Hive::User, r"Software\Classes", "x", Value::Dword(1));
    let mut b = Backups::default();
    let (copy, mv) = (find("copy-to-folder").unwrap(), find("move-to-folder").unwrap());

    // The first one creates the parents both of them live under.
    for t in [copy, mv] {
        assert_eq!(set(&reg, t, true, Mode::Apply, false, &mut b).status, Status::Success);
    }
    let other = r"Software\Classes\AllFilesystemObjects\shellex\ContextMenuHandlers\Another program";
    reg.put(Hive::User, other, "", Value::Str("{1}".into()));

    let r = set(&reg, copy, false, Mode::Apply, false, &mut b);
    assert_eq!(r.status, Status::Success, "{}", r.detail);
    assert_eq!(state(&reg, copy).unwrap(), State::Off);
    assert!(!reg.key_exists(Hive::User, copy.settings[0].key), "its own key goes");
    assert_eq!(state(&reg, mv).unwrap(), State::On, "the other tweak is untouched");
    assert!(reg.key_exists(Hive::User, other), "so is another program's entry");

    // With nothing else in them, the shared parents go too.
    reg.delete_key(Hive::User, other).unwrap();
    assert_eq!(set(&reg, mv, false, Mode::Apply, false, &mut b).status, Status::Success);
    assert!(!reg.key_exists(Hive::User, r"Software\Classes\AllFilesystemObjects\shellex\ContextMenuHandlers"));
    assert!(reg.key_exists(Hive::User, r"Software\Classes"));
}

#[test]
fn tweaks_applied_together_come_off_without_a_trace_in_any_order() {
    let reg = Fake::default();
    reg.put(Hive::User, r"Software\Classes", "x", Value::Dword(1));
    reg.put(Hive::Machine, "SYSTEM", "x", Value::Dword(1));
    // The one tweak that takes a value away, as Windows 11 has it.
    let notepad = &find("classic-notepad").unwrap().settings[0];
    reg.put(notepad.hive, notepad.key, notepad.name, Value::Str(String::new()));
    let before = snapshot(&reg);
    for reverse in [false, true] {
        let mut b = Backups::default();
        for t in TWEAKS {
            let r = set(&reg, t, true, Mode::Apply, true, &mut b);
            assert_eq!(r.status, Status::Success, "{}: {}", t.id, r.detail);
        }
        let mut order: Vec<_> = TWEAKS.iter().collect();
        if reverse {
            order.reverse();
        }
        for (n, t) in order.iter().enumerate() {
            let r = set(&reg, t, false, Mode::Apply, true, &mut b);
            assert_eq!(r.status, Status::Success, "{}: {}", t.id, r.detail);
            for other in &order[n + 1..] {
                assert_eq!(state(&reg, other).unwrap(), State::On, "{} undid {}", t.id, other.id);
            }
        }
        assert_eq!(snapshot(&reg), before, "reverse: {reverse}");
    }
}

#[test]
fn a_setting_windows_guards_says_so_and_leaves_nothing_behind() {
    let reg = Fake {
        refuse: Some("AllowNewsAndInterests"),
        ..Fake::default()
    };
    let mut b = Backups::default();
    let r = set(&reg, find("widgets").unwrap(), true, Mode::Apply, true, &mut b);
    assert_eq!(r.status, Status::Failed);
    assert!(r.detail.contains("(os error 5)") && r.detail.ends_with(PROTECTED), "{}", r.detail);
    assert!(b.0.is_empty(), "nothing changed, so there is nothing to undo");
}

#[test]
fn off_without_a_backup_writes_windows_defaults() {
    let reg = Fake::default();
    let t = find("file-extensions").unwrap();
    reg.put(Hive::User, t.settings[0].key, "HideFileExt", Value::Dword(0)); // turned on elsewhere
    assert_eq!(state(&reg, t).unwrap(), State::On);
    let mut b = Backups::default();
    let p = set(&reg, t, false, Mode::Preview, false, &mut b);
    assert!(
        p.detail
            .ends_with("Nothing was saved when it was applied, so Windows' defaults are used."),
        "{}",
        p.detail
    );
    assert_eq!(set(&reg, t, false, Mode::Apply, false, &mut b).status, Status::Success);
    assert_eq!(
        reg.get(Hive::User, t.settings[0].key, "HideFileExt").unwrap(),
        Some(Value::Dword(1))
    );

    // A key-presence tweak turned on elsewhere: off removes the key.
    let t = find("classic-context-menu").unwrap();
    reg.put(Hive::User, t.settings[0].key, "", Value::Str(String::new()));
    assert_eq!(set(&reg, t, false, Mode::Apply, false, &mut b).status, Status::Success);
    assert!(!reg.key_exists(Hive::User, r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}"));
    assert!(reg.key_exists(Hive::User, r"Software\Classes\CLSID"));
}

#[test]
fn machine_tweaks_need_admin_and_a_second_on_keeps_the_first_backup() {
    let reg = Fake::default();
    let t = find("long-paths").unwrap();
    reg.put(Hive::Machine, t.settings[0].key, "LongPathsEnabled", Value::Dword(0));
    let mut b = Backups::default();
    assert!(t.needs_admin());
    assert_eq!(
        set(&reg, t, true, Mode::Preview, false, &mut b).status,
        Status::Success,
        "previews work without admin"
    );
    let r = set(&reg, t, true, Mode::Apply, false, &mut b);
    assert_eq!(r.status, Status::Failed);
    assert!(b.0.is_empty(), "nothing saved when nothing changed");

    assert_eq!(set(&reg, t, true, Mode::Apply, true, &mut b).status, Status::Success);
    // Turned back off by hand, then on again: the backup still holds the original.
    reg.put(Hive::Machine, t.settings[0].key, "LongPathsEnabled", Value::Dword(0));
    assert_eq!(set(&reg, t, true, Mode::Apply, true, &mut b).status, Status::Success);
    assert_eq!(b.0[t.id][0].value, Some(Value::Dword(0)));
}

#[test]
fn a_write_windows_ignores_is_reported() {
    let reg = Fake {
        ignore: Some("TaskbarAl"),
        ..Default::default()
    };
    let t = find("taskbar-left").unwrap();
    let r = set(&reg, t, true, Mode::Apply, false, &mut Backups::default());
    assert_eq!(r.status, Status::Warning, "{}", r.detail);
}

#[test]
fn partly_on_counts_as_neither() {
    let reg = Fake::default();
    let t = find("recall").unwrap();
    reg.put(Hive::Machine, t.settings[0].key, t.settings[0].name, Value::Dword(0));
    assert_eq!(state(&reg, t).unwrap(), State::Partly);
}

#[test]
fn backups_round_trip_through_json() {
    let dir = std::env::temp_dir().join(format!("pctools-tweaks-{}", std::process::id()));
    let path = dir.join("tweaks-backup.json");
    let mut b = Backups::default();
    b.0.insert(
        "x".into(),
        vec![Saved {
            hive: Hive::User,
            key: "A\\B".into(),
            name: "".into(),
            value: Some(Value::Str("v".into())),
            created: None,
        }],
    );
    b.save(&path).unwrap();
    assert_eq!(Backups::load(&path).0, b.0);
    assert!(Backups::load(&dir.join("missing.json")).0.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_catalogue_is_sound() {
    let mut ids = BTreeSet::new();
    for t in TWEAKS {
        assert!(ids.insert(t.id), "duplicate id {}", t.id);
        assert!(t.id.chars().all(|c| c.is_ascii_lowercase() || c == '-'), "{}", t.id);
        assert!(!t.settings.is_empty() && t.description.len() > 20, "{}", t.id);
        for s in t.settings {
            assert_ne!(s.on, s.off, "{}: on and off are the same", t.id);
            assert!(!s.key.starts_with('\\') && !s.key.ends_with('\\'), "{}", t.id);
            if let Want::NoKey(key) = s.on {
                panic!("{}: NoKey as the on state ({key}) is not supported", t.id);
            }
            if let Want::NoKey(key) = s.off {
                assert!(s.key.to_lowercase().starts_with(&key.to_lowercase()), "{}", t.id);
            }
        }
    }
    assert!(TWEAKS.len() >= 30);
    for c in Category::ALL {
        assert!(TWEAKS.iter().any(|t| t.category == c), "{c:?} is empty");
    }
}

#[test]
fn no_tweak_touches_security() {
    // Defender, SmartScreen, the firewall, UAC, BitLocker, Windows Update and
    // the lock screen password are reported elsewhere and never changed.
    let banned = [
        "windows defender",
        "smartscreen",
        "firewall",
        "enablelua",
        "consentprompt",
        "promptonsecuredesktop",
        "bitlocker",
        r"\fve",
        "windowsupdate",
        "spynet",
        "mpengine",
        "lsa",
        "credssp",
        "hvci",
        "deviceguard",
    ];
    for t in TWEAKS {
        for s in t.settings {
            let text = format!("{}\\{}", s.key, s.name).to_lowercase();
            for b in banned {
                assert!(!text.contains(b), "{} touches {b}: {text}", t.id);
            }
        }
    }
}
