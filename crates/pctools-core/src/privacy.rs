//! What can watch and what did: which apps Windows says used the camera, the
//! microphone and the location, and what every browser extension is allowed
//! to do. Read-only, and nothing leaves the PC.
//!
//! Extensions are read from the browsers' own files. A browser writes those
//! as it likes, so anything missing reads as unknown and is never guessed.

use std::path::Path;

use chrono::{DateTime, Local, TimeZone};
use serde::Serialize;
use serde_json::Value;

// ------------------------------------------------- camera, microphone, … ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Sensor {
    Camera,
    Microphone,
    Location,
}

impl Sensor {
    pub const ALL: [Sensor; 3] = [Sensor::Camera, Sensor::Microphone, Sensor::Location];

    /// Windows' name for it, a key under `ConsentStore`.
    pub fn key(self) -> &'static str {
        match self {
            Sensor::Camera => "webcam",
            Sensor::Microphone => "microphone",
            Sensor::Location => "location",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Sensor::Camera => "Camera",
            Sensor::Microphone => "Microphone",
            Sensor::Location => "Location",
        }
    }
}

/// The last time one app used one of them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Use {
    pub sensor: Sensor,
    pub app: String,
    /// The program's path; none for a Store app.
    pub path: Option<String>,
    pub started: DateTime<Local>,
    /// None while the app is still using it.
    pub stopped: Option<DateTime<Local>>,
}

/// Windows' 100 ns ticks since 1601; 0 means never.
pub fn filetime(ticks: u64) -> Option<DateTime<Local>> {
    let secs = i64::try_from(ticks / 10_000_000).ok()? - 11_644_473_600;
    (ticks > 0).then(|| Local.timestamp_opt(secs, 0).single()).flatten()
}

impl Use {
    /// From a key under `ConsentStore\<sensor>`: a package family name, or
    /// under `NonPackaged` a path with # for \. None if it never ran.
    pub fn from_key(sensor: Sensor, key: &str, packaged: bool, start: u64, stop: u64) -> Option<Self> {
        let path = (!packaged).then(|| key.replace('#', "\\"));
        let app = match &path {
            Some(p) => p.rsplit('\\').next().unwrap_or(p).to_string(),
            None => key.split('_').next().unwrap_or(key).to_string(),
        };
        Some(Self {
            sensor,
            app,
            path,
            started: filetime(start)?,
            stopped: filetime(stop),
        })
    }
}

/// Still in use first, then the latest.
pub fn sort_uses(uses: &mut [Use]) {
    uses.sort_by(|a, b| {
        let key = |u: &Use| (u.stopped.is_some(), std::cmp::Reverse(u.started));
        (a.sensor, key(a)).cmp(&(b.sensor, key(b)))
    });
}

// ------------------------------------------------------------ extensions ---

/// Something an extension may do that is worth knowing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Power {
    AllSites,
    Debugger,
    Proxy,
    Programs,
    Extensions,
    Screen,
    Clipboard,
    Cookies,
    History,
    Traffic,
    Downloads,
}

impl Power {
    pub fn label(self) -> &'static str {
        match self {
            Power::AllSites => "read and change every website",
            Power::Debugger => "take full control of tabs",
            Power::Proxy => "redirect your connection",
            Power::Programs => "talk to a program on this PC",
            Power::Extensions => "manage other extensions",
            Power::Screen => "record the screen",
            Power::Clipboard => "read the clipboard",
            Power::Cookies => "read cookies",
            Power::History => "read your history",
            Power::Traffic => "see web requests",
            Power::Downloads => "manage downloads",
        }
    }

    fn of(permission: &str) -> Option<Self> {
        Some(match permission {
            "debugger" => Power::Debugger,
            "proxy" => Power::Proxy,
            "nativeMessaging" => Power::Programs,
            "management" => Power::Extensions,
            "desktopCapture" | "tabCapture" => Power::Screen,
            "clipboardRead" => Power::Clipboard,
            "cookies" => Power::Cookies,
            "history" => Power::History,
            "webRequest" | "webRequestBlocking" => Power::Traffic,
            "downloads" => Power::Downloads,
            p if every_site(p) => Power::AllSites,
            _ => return None,
        })
    }
}

/// `<all_urls>`, `*://*/*`, `https://*/*`: a host pattern with no host.
fn every_site(pattern: &str) -> bool {
    pattern == "<all_urls>"
        || ["*://", "http://", "https://"]
            .iter()
            .any(|scheme| pattern.strip_prefix(scheme).is_some_and(|rest| rest.starts_with("*/")))
}

/// How it got into the browser, where that is worth a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Origin {
    /// Loaded from a folder or file, past the browser's store.
    OutsideStore,
    /// Put there by another program, through the registry or a file.
    ByProgram,
    /// Forced by a policy: normal on a work PC, a warning sign at home.
    ByPolicy,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Origin::OutsideStore => "Not from the store",
            Origin::ByProgram => "Added by a program",
            Origin::ByPolicy => "Forced by a policy",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Extension {
    pub browser: String,
    /// The browser's folder name for the profile.
    pub profile: String,
    pub id: String,
    pub name: String,
    pub version: String,
    /// None when the browser's settings couldn't be read.
    pub enabled: Option<bool>,
    pub origin: Option<Origin>,
    pub powers: Vec<Power>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Overview {
    pub uses: Vec<Use>,
    /// Worth a look first, then by how much they may do.
    pub extensions: Vec<Extension>,
    /// What couldn't be read, in words.
    pub unread: Vec<String>,
}

pub fn sort_extensions(list: &mut [Extension]) {
    list.sort_by_key(|e| {
        (
            e.enabled == Some(false),
            e.origin.is_none(),
            !e.powers.contains(&Power::AllSites),
            std::cmp::Reverse(e.powers.len()),
            e.name.to_lowercase(),
            e.browser.clone(),
            e.profile.clone(),
        )
    });
}

fn read_json(path: &Path) -> Option<Value> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

fn words(v: &Value) -> impl Iterator<Item = &str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str)
}

fn powers<'a>(permissions: impl Iterator<Item = &'a str>) -> Vec<Power> {
    let mut out: Vec<Power> = permissions.filter_map(Power::of).collect();
    out.sort();
    out.dedup();
    out
}

fn folders(dir: &Path) -> Vec<std::path::PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(|p| p.is_dir()).collect()
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Every extension of a Chromium browser, given its `User Data` folder, or
/// for Opera the folder that is the profile itself.
pub fn chromium(browser: &str, user_data: &Path) -> Vec<Extension> {
    let mut profiles = folders(user_data);
    profiles.push(user_data.to_path_buf());
    profiles.retain(|p| p.join("Preferences").is_file());
    let mut out = Vec::new();
    for profile in profiles {
        // The first holds the extensions on Windows; both are plain JSON.
        let settings: Vec<Value> = ["Secure Preferences", "Preferences"]
            .iter()
            .filter_map(|f| read_json(&profile.join(f)))
            .filter_map(|mut v| Some(v.get_mut("extensions")?.get_mut("settings")?.take()))
            .filter(Value::is_object)
            .collect();
        let mut seen = std::collections::BTreeSet::new();
        for (id, entry) in settings.iter().filter_map(Value::as_object).flatten() {
            // Parts of the browser itself, not something anyone added.
            if matches!(entry["location"].as_u64(), Some(5 | 10)) || !seen.insert(id.clone()) {
                continue;
            }
            // Relative to the profile's folder; absolute when unpacked.
            let Some(path) = entry["path"].as_str() else { continue };
            let dir = profile.join("Extensions").join(path);
            out.extend(read_json(&dir.join("manifest.json")).and_then(|m| from_manifest(browser, &profile, id, &dir, &m, Some(entry))));
        }
        // Settings that couldn't be read still leave the files.
        for dir in folders(&profile.join("Extensions")) {
            let id = name_of(&dir);
            if !settings.is_empty() || id.len() != 32 {
                continue;
            }
            let Some(version) = folders(&dir).into_iter().max() else { continue };
            out.extend(read_json(&version.join("manifest.json")).and_then(|m| from_manifest(browser, &profile, &id, &version, &m, None)));
        }
    }
    out
}

/// None for a theme or a web app, which can do nothing to a page.
fn from_manifest(browser: &str, profile: &Path, id: &str, dir: &Path, m: &Value, entry: Option<&Value>) -> Option<Extension> {
    if !m["theme"].is_null() || !m["app"].is_null() {
        return None;
    }
    let content = m["content_scripts"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|c| words(&c["matches"]));
    let asked = words(&m["permissions"]).chain(words(&m["host_permissions"])).chain(content);
    Some(Extension {
        browser: browser.into(),
        profile: name_of(profile),
        id: id.into(),
        name: localized(dir, m).unwrap_or_else(|| id.to_string()),
        version: m["version"].as_str().unwrap_or_default().into(),
        enabled: entry.map(|e| {
            let reasons = &e["disable_reasons"];
            let stopped = reasons.as_u64().is_some_and(|n| n != 0) || reasons.as_array().is_some_and(|a| !a.is_empty());
            !stopped && e["state"].as_u64() != Some(0)
        }),
        origin: entry.and_then(|e| match e["location"].as_u64()? {
            4 | 8 => Some(Origin::OutsideStore),
            2 | 3 | 6 => Some(Origin::ByProgram),
            7 | 9 => Some(Origin::ByPolicy),
            _ if e["from_webstore"].as_bool() == Some(false) && !from_a_store(m) => Some(Origin::OutsideStore),
            _ => None,
        }),
        powers: powers(asked),
    })
}

/// Edge's and Opera's own stores aren't "the web store" to Chromium.
fn from_a_store(m: &Value) -> bool {
    m["update_url"].as_str().is_some_and(|u| {
        let host = u.split("://").nth(1).unwrap_or_default().split('/').next().unwrap_or_default();
        ["google.com", "microsoft.com", "opera.com"]
            .iter()
            .any(|s| host == *s || host.ends_with(&format!(".{s}")))
    })
}

/// The name, looked up in the extension's own texts when it is a
/// placeholder such as `__MSG_appName__`.
fn localized(dir: &Path, m: &Value) -> Option<String> {
    let name = m["name"].as_str()?.trim();
    let Some(key) = name.strip_prefix("__MSG_").and_then(|n| n.strip_suffix("__")) else {
        return Some(name.to_string()).filter(|n| !n.is_empty());
    };
    let locale = m["default_locale"].as_str().unwrap_or("en");
    if locale.contains(['/', '\\', '.']) {
        return None;
    }
    let texts = read_json(&dir.join("_locales").join(locale).join("messages.json"))?;
    let (_, text) = texts.as_object()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(key))?;
    Some(text["message"].as_str()?.trim().to_string())
}

/// Every extension of Firefox, given its `Profiles` folder.
pub fn firefox(profiles: &Path) -> Vec<Extension> {
    let mut out = Vec::new();
    for profile in folders(profiles) {
        let Some(all) = read_json(&profile.join("extensions.json")) else {
            continue;
        };
        for a in all["addons"].as_array().into_iter().flatten() {
            let location = a["location"].as_str().unwrap_or_default();
            if a["type"] != "extension" || location.starts_with("app-builtin") || location.starts_with("app-system") {
                continue;
            }
            // What it has, not what it may still ask for.
            let has = &a["userPermissions"];
            let granted = words(&has["permissions"]).chain(words(&has["origins"]));
            let id = a["id"].as_str().unwrap_or_default();
            let name = a["defaultLocale"]["name"].as_str().unwrap_or(id);
            out.push(Extension {
                browser: "Firefox".into(),
                profile: name_of(&profile),
                id: id.into(),
                name: name.into(),
                version: a["version"].as_str().unwrap_or_default().into(),
                enabled: a["active"].as_bool(),
                origin: match location {
                    "app-temporary" => Some(Origin::OutsideStore),
                    "app-global" | "winreg-app-global" | "winreg-app-user" => Some(Origin::ByProgram),
                    // Mozilla's signature: 1 and up are good, 0 none, below broken.
                    _ if a["signedState"].as_i64().is_some_and(|s| s < 1) => Some(Origin::OutsideStore),
                    _ => None,
                },
                powers: powers(granted),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests;
