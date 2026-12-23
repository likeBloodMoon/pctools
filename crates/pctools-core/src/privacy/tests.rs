use super::*;
use std::path::PathBuf;

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pctools-privacy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn put(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccc";
const D: &str = "dddddddddddddddddddddddddddddddd";

#[test]
fn chromium_extensions_with_their_powers_and_origin() {
    let dir = folder("chromium");
    let p = dir.join("Default");
    let unpacked = dir.join("My extension");
    let settings = format!(
        r#"{{"extensions":{{"settings":{{
        "{A}":{{"location":1,"from_webstore":true,"path":"{A}/1.0_0","disable_reasons":[]}},
        "{B}":{{"location":4,"path":{unpacked:?}}},
        "{C}":{{"location":5,"path":"{C}/1"}},
        "{D}":{{"location":7,"path":"{D}/2_0","disable_reasons":1}},
        "gone":{{"location":1}}
        }}}}}}"#
    );
    put(p.join("Secure Preferences"), &settings);
    put(p.join("Preferences"), "{}");
    put(
        p.join(format!("Extensions/{A}/1.0_0/manifest.json")),
        r#"{"name":"__MSG_appName__","default_locale":"en","version":"1.0",
        "permissions":["cookies","storage","webRequest"],"host_permissions":["<all_urls>"]}"#,
    );
    put(
        p.join(format!("Extensions/{A}/1.0_0/_locales/en/messages.json")),
        r#"{"APPNAME":{"message":"Ad blocker"}}"#,
    );
    put(
        unpacked.join("manifest.json"),
        "\u{feff}{\"name\":\"Mine\",\"version\":\"0.1\",\"content_scripts\":[{\"matches\":[\"https://*/*\"]}]}",
    );
    put(p.join(format!("Extensions/{C}/1/manifest.json")), r#"{"name":"Built in"}"#);
    put(
        p.join(format!("Extensions/{D}/2_0/manifest.json")),
        r#"{"name":"Work","version":"2","permissions":["https://intranet.example/*"]}"#,
    );

    let mut all = chromium("Chrome", &dir);
    sort_extensions(&mut all);
    let short: Vec<_> = all.iter().map(|e| (e.name.as_str(), e.enabled, e.origin)).collect();
    assert_eq!(
        short,
        [
            ("Mine", Some(true), Some(Origin::OutsideStore)),
            ("Ad blocker", Some(true), None),
            ("Work", Some(false), Some(Origin::ByPolicy)),
        ]
    );
    assert_eq!(all[0].powers, [Power::AllSites]);
    assert_eq!(all[1].powers, [Power::AllSites, Power::Cookies, Power::Traffic]);
    assert!(all[2].powers.is_empty(), "one site isn't every site");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn unreadable_settings_leave_the_files_and_claim_nothing() {
    let dir = folder("files");
    put(dir.join("Preferences"), "not json");
    for v in ["1.0_0", "1.2_0"] {
        put(
            dir.join(format!("Extensions/{A}/{v}/manifest.json")),
            &format!(r#"{{"name":"X","version":"{v}"}}"#),
        );
    }
    put(
        dir.join(format!("Extensions/{B}/1/manifest.json")),
        r#"{"name":"Dark","theme":{},"version":"1"}"#,
    );
    let all = chromium("Opera", &dir);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!((all[0].version.as_str(), all[0].enabled, all[0].origin), ("1.2_0", None, None));
    assert!(chromium("Chrome", &dir.join("nothing here")).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_name_never_leads_out_of_the_extension() {
    let m: Value = serde_json::from_str(r#"{"name":"__MSG_a__","default_locale":"../../x"}"#).unwrap();
    assert_eq!(localized(Path::new("/tmp"), &m), None);
}

#[test]
fn stores_are_told_from_look_alikes() {
    let store = |url: &str| from_a_store(&serde_json::json!({ "update_url": url }));
    assert!(store("https://clients2.google.com/service/update2/crx"));
    assert!(store("https://edge.microsoft.com/extensionwebstorebase/v1/crx"));
    assert!(!store("https://google.com.evil.example/crx") && !store("https://notgoogle.com/") && !store(""));
}

#[test]
fn firefox_extensions() {
    let dir = folder("firefox");
    put(
        dir.join("abc.default-release/extensions.json"),
        r#"{"addons":[
        {"id":"u@x","type":"extension","location":"app-profile","active":true,"version":"3","signedState":2,
         "defaultLocale":{"name":"uBlock"},"userPermissions":{"permissions":["webRequest"],"origins":["<all_urls>"]},
         "optionalPermissions":{"permissions":["history"],"origins":[]}},
        {"id":"s@mozilla","type":"extension","location":"app-builtin","active":true},
        {"id":"t@x","type":"theme","location":"app-profile","active":true},
        {"id":"r@x","type":"extension","location":"winreg-app-global","active":false,"signedState":2}]}"#,
    );
    let all = firefox(&dir);
    assert_eq!(all.len(), 2, "{all:?}");
    assert_eq!(all[0].name, "uBlock");
    assert_eq!(all[0].powers, [Power::AllSites, Power::Traffic], "not what it may still ask for");
    assert_eq!((all[1].name.as_str(), all[1].origin), ("r@x", Some(Origin::ByProgram)));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn uses_name_the_app_and_say_when_it_is_still_on() {
    // 2026-12-23 00:00:00 UTC.
    let t = (1_797_984_000 + 11_644_473_600) * 10_000_000;
    let zoom = Use::from_key(Sensor::Camera, "C:#Users#k#AppData#Zoom.exe", false, t, t + 600_000_000).unwrap();
    assert_eq!(
        (zoom.app.as_str(), zoom.path.as_deref()),
        ("Zoom.exe", Some(r"C:\Users\k\AppData\Zoom.exe"))
    );
    assert_eq!(zoom.started.timestamp(), 1_797_984_000);
    assert_eq!((zoom.stopped.unwrap() - zoom.started).num_seconds(), 60);
    let on = Use::from_key(Sensor::Camera, "Microsoft.WindowsCamera_8wekyb3d8bbwe", true, t - 1, 0).unwrap();
    assert_eq!((on.app.as_str(), &on.path, on.stopped), ("Microsoft.WindowsCamera", &None, None));
    assert!(Use::from_key(Sensor::Location, "x", true, 0, 0).is_none(), "allowed, never used");
    assert_eq!(filetime(u64::MAX).map(|_| ()), Some(()), "no overflow");
    let mut both = [zoom, on];
    sort_uses(&mut both);
    assert_eq!(both[0].app, "Microsoft.WindowsCamera", "still on comes first");
}
