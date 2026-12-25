//! Windows settings that are a registry value or two away: privacy, ads,
//! AI features, Explorer, the taskbar. Each tweak can be previewed, turned
//! on, and turned back off.
//!
//! Turning a tweak off puts back exactly what was there before PC Tools
//! first turned it on, including deleting values and keys that did not
//! exist. A key it created goes only once nothing else has put anything in it. Those earlier values are saved in `tweaks-backup.json`. A tweak
//! that was turned on some other way has no saved values; turning it off
//! then writes Windows' defaults.
//!
//! Security settings (Defender, SmartScreen, the firewall, UAC) are not
//! tweaks and never will be: a test refuses any catalogue entry that
//! touches them.

pub mod catalogue;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::action::{ActionResult, Change, Mode, Status};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Hive {
    /// HKEY_CURRENT_USER
    User,
    /// HKEY_LOCAL_MACHINE: needs administrator rights to change.
    Machine,
}

impl Hive {
    pub fn short(self) -> &'static str {
        match self {
            Hive::User => "HKCU",
            Hive::Machine => "HKLM",
        }
    }
}

/// The two value types tweaks use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Value {
    Dword(u32),
    Str(String),
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Dword(n) => write!(f, "{n}"),
            Value::Str(s) => write!(f, "\"{s}\""),
        }
    }
}

/// What a setting should be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Dword(u32),
    Str(&'static str),
    /// The value is not set.
    Absent,
    /// This key (a parent of the setting's key, or the key itself) does not
    /// exist. Used where the key's mere presence changes behaviour.
    NoKey(&'static str),
}

impl Want {
    /// The value in words: "1", "\"Deny\"", "not set", "key removed".
    pub fn label(self) -> String {
        match self {
            Want::Absent => "not set".into(),
            Want::NoKey(_) => "key removed".into(),
            w => w.value().map(|v| v.to_string()).unwrap_or_default(),
        }
    }

    fn value(self) -> Option<Value> {
        match self {
            Want::Dword(n) => Some(Value::Dword(n)),
            Want::Str(s) => Some(Value::Str(s.into())),
            Want::Absent | Want::NoKey(_) => None,
        }
    }
}

/// One registry value a tweak sets. `name` "" is the key's default value.
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    pub hive: Hive,
    pub key: &'static str,
    pub name: &'static str,
    pub on: Want,
    /// Windows' default, used to turn the tweak off when nothing was saved.
    pub off: Want,
}

impl Setting {
    pub fn path(&self) -> String {
        let name = if self.name.is_empty() { "(default)" } else { self.name };
        format!("{}\\{}\\{name}", self.hive.short(), self.key)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Category {
    Privacy,
    Ads,
    Ai,
    Explorer,
    Menu,
    Taskbar,
    Sound,
    Gaming,
    Look,
    System,
}

impl Category {
    pub const ALL: [Category; 10] = [
        Category::Privacy,
        Category::Ads,
        Category::Ai,
        Category::Explorer,
        Category::Menu,
        Category::Taskbar,
        Category::Sound,
        Category::Gaming,
        Category::Look,
        Category::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Privacy => "Privacy",
            Category::Ads => "Ads and suggestions",
            Category::Ai => "AI features",
            Category::Explorer => "File Explorer",
            Category::Menu => "Right-click menu",
            Category::Taskbar => "Taskbar and Start",
            Category::Sound => "Sound and Bluetooth",
            Category::Gaming => "Gaming and input",
            Category::Look => "Look and feel",
            Category::System => "System",
        }
    }
}

/// When a change shows up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum After {
    Now,
    /// Explorer has to restart (the taskbar blinks).
    Explorer,
    SignOut,
    Restart,
}

impl After {
    /// In a word or two, for a tile.
    pub fn short(self) -> &'static str {
        match self {
            After::Now => "Right away",
            After::Explorer => "Explorer restart",
            After::SignOut => "Sign-out",
            After::Restart => "Restart",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            After::Now => "Takes effect right away",
            After::Explorer => "Takes effect when Explorer restarts",
            After::SignOut => "Takes effect after you sign out",
            After::Restart => "Takes effect after a restart",
        }
    }
}

#[derive(Debug)]
pub struct Tweak {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub category: Category,
    pub settings: &'static [Setting],
    pub after: After,
    /// Group-policy values that Windows Home ignores.
    pub pro_only: bool,
}

impl Tweak {
    pub fn needs_admin(&self) -> bool {
        self.settings.iter().any(|s| s.hive == Hive::Machine)
    }
}

/// The registry, as tweaks need it. Windows implements it with winreg;
/// tests use a map.
pub trait Registry: Sync {
    fn get(&self, hive: Hive, key: &str, name: &str) -> Result<Option<Value>, String>;
    fn key_exists(&self, hive: Hive, key: &str) -> bool;
    /// The key exists and holds no values and no keys.
    fn key_is_empty(&self, hive: Hive, key: &str) -> bool;
    /// Creates the key (and its parents) if needed.
    fn set(&self, hive: Hive, key: &str, name: &str, value: &Value) -> Result<(), String>;
    /// Succeeds if the value is already gone.
    fn delete_value(&self, hive: Hive, key: &str, name: &str) -> Result<(), String>;
    /// Deletes the key and everything under it. Succeeds if already gone.
    fn delete_key(&self, hive: Hive, key: &str) -> Result<(), String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum State {
    On,
    Off,
    /// Some of its values are set, some are not.
    Partly,
}

fn matches(reg: &dyn Registry, s: &Setting, want: Want) -> Result<bool, String> {
    Ok(match want {
        Want::NoKey(key) => !reg.key_exists(s.hive, key),
        w => reg.get(s.hive, s.key, s.name)? == w.value(),
    })
}

pub fn state(reg: &dyn Registry, tweak: &Tweak) -> Result<State, String> {
    let mut on = 0;
    for s in tweak.settings {
        on += usize::from(matches(reg, s, s.on)?);
    }
    Ok(match on {
        0 => State::Off,
        n if n == tweak.settings.len() => State::On,
        _ => State::Partly,
    })
}

/// What one setting was before a tweak changed it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub hive: Hive,
    pub key: String,
    pub name: String,
    pub value: Option<Value>,
    /// The highest key on the path that did not exist yet. Undo deletes the
    /// keys from there down, as far as they are empty.
    pub created: Option<String>,
}

/// Saved values per tweak id, as stored in `tweaks-backup.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Backups(pub BTreeMap<String, Vec<Saved>>);

impl Backups {
    pub fn default_path() -> PathBuf {
        crate::data_dir().join("tweaks-backup.json")
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_vec_pretty(self).unwrap_or_default())
    }
}

/// The highest missing key on `key`'s path, if any part is missing.
fn first_missing(reg: &dyn Registry, hive: Hive, key: &str) -> Option<String> {
    let parts: Vec<&str> = key.split('\\').collect();
    (1..=parts.len()).map(|n| parts[..n].join("\\")).find(|k| !reg.key_exists(hive, k))
}

/// The highest key on `s`'s path that a tweak still applied had to create.
/// Tweaks that share such a key each remember it, so whichever is switched
/// off last removes it.
fn created_by_us(backups: &Backups, s: &Setting) -> Option<String> {
    let path = format!("{}\\", s.key.to_lowercase());
    let saved = backups.0.values().flatten().filter(|v| v.hive == s.hive);
    saved
        .filter_map(|v| v.created.as_ref())
        .filter(|top| path.starts_with(&format!("{}\\", top.to_lowercase())))
        .min_by_key(|top| top.len())
        .cloned()
}

fn shown(v: &Option<Value>) -> String {
    v.as_ref().map(Value::to_string).unwrap_or_else(|| "not set".into())
}

/// Removes `key` and its parents up to `top`, stopping at the first one that
/// holds anything: another tweak or another program may use the same parents.
fn prune(reg: &dyn Registry, hive: Hive, key: &str, top: &str) -> Result<(), String> {
    let mut key = key;
    while key.len() >= top.len() {
        if reg.key_exists(hive, key) {
            if !reg.key_is_empty(hive, key) {
                break;
            }
            reg.delete_key(hive, key)?;
        }
        let Some((parent, _)) = key.rsplit_once('\\') else { break };
        key = parent;
    }
    Ok(())
}

enum Step<'a> {
    Write(&'a Setting, Value),
    Delete(&'a Setting),
    /// Deletes the value, then the keys created for it (from this one down).
    Prune(&'a Setting, String),
    DeleteKey(Hive, String),
}

/// How Windows' error 5 ends, in any display language.
const ACCESS_DENIED: &str = "(os error 5)";
/// Newer builds of Windows 11 guard a few settings, such as Widgets, against
/// every program, administrator or not. PC Tools doesn't work around that.
pub const PROTECTED: &str = " This version of Windows doesn't let programs change this setting. Change it in Windows' Settings instead.";

/// Turns `tweak` on or off. In Preview nothing is written and the result
/// lists every value's before and after. `backups` is updated in Apply;
/// the caller saves it.
pub fn set(reg: &dyn Registry, tweak: &Tweak, on: bool, mode: Mode, is_admin: bool, backups: &mut Backups) -> ActionResult {
    let mut result = ActionResult::simple(tweak.id, mode, Status::Success, "");
    let current = match state(reg, tweak) {
        Ok(s) => s,
        Err(e) => {
            result.status = Status::Failed;
            result.detail = format!("Could not read the current settings: {e}");
            return result;
        }
    };
    if current == if on { State::On } else { State::Off } {
        result.status = Status::Skipped;
        result.detail = if on {
            "Already applied."
        } else {
            "Not applied, so there is nothing to revert."
        }
        .into();
        return result;
    }

    // Work out every step first, so a preview shows exactly what a run does.
    let saved = if on { None } else { backups.0.get(tweak.id).cloned() };
    let mut steps = Vec::new();
    let mut deleted_keys: Vec<(Hive, String)> = Vec::new();
    for s in tweak.settings {
        let before = reg.get(s.hive, s.key, s.name).unwrap_or(None);
        let (after, step) = match (&saved, if on { s.on } else { s.off }) {
            // Off with a backup: exactly what was there.
            (Some(list), _) => match list.iter().find(|v| v.hive == s.hive && v.key == s.key && v.name == s.name) {
                Some(v) => match (&v.value, &v.created) {
                    (Some(value), _) => (Some(value.clone()), Step::Write(s, value.clone())),
                    (None, Some(created)) => (None, Step::Prune(s, created.clone())),
                    (None, None) => (None, Step::Delete(s)),
                },
                None => continue,
            },
            (None, Want::NoKey(key)) => (None, Step::DeleteKey(s.hive, key.into())),
            (None, Want::Absent) => (None, Step::Delete(s)),
            (None, want) => {
                let value = want.value().expect("a value");
                (Some(value.clone()), Step::Write(s, value))
            }
        };
        let keys_left = matches!(&step, Step::Prune(_, top) if reg.key_exists(s.hive, top));
        if before == after && !keys_left && !matches!(step, Step::DeleteKey(..)) {
            continue;
        }
        if let Step::DeleteKey(hive, key) = &step {
            if !reg.key_exists(*hive, key) || deleted_keys.contains(&(*hive, key.clone())) {
                continue;
            }
            deleted_keys.push((*hive, key.clone()));
            result.changes.push(Change {
                target: format!("{}\\{key}", hive.short()),
                what: "remove key".into(),
                bytes: None,
            });
        } else {
            result.changes.push(Change {
                target: s.path(),
                what: format!("from {} to {}", shown(&before), shown(&after)),
                bytes: None,
            });
        }
        steps.push(step);
    }

    // The title names a change, so "turn on" before it read as a double
    // negative ("Would turn on Turn off the advertising ID").
    let verb = if on { "apply" } else { "revert" };
    if mode == Mode::Preview {
        result.detail = format!(
            "Would {verb}: {} ({}).",
            tweak.title,
            crate::format::count(result.changes.len() as u64, "change")
        );
        if !on && saved.is_none() {
            result
                .detail
                .push_str(" Nothing was saved when it was applied, so Windows' defaults are used.");
        }
        return result;
    }
    if tweak.needs_admin() && !is_admin {
        result.status = Status::Failed;
        result.detail = crate::cleanup::NEEDS_ADMIN.into();
        return result;
    }

    // Save the current values before the first change, never overwriting an
    // older save: undo should reach back to before PC Tools touched anything.
    let first_save = on && !backups.0.contains_key(tweak.id);
    if first_save {
        let list = tweak
            .settings
            .iter()
            .map(|s| Saved {
                hive: s.hive,
                key: s.key.into(),
                name: s.name.into(),
                value: reg.get(s.hive, s.key, s.name).unwrap_or(None),
                created: created_by_us(backups, s).or_else(|| first_missing(reg, s.hive, s.key)),
            })
            .collect();
        backups.0.insert(tweak.id.into(), list);
    }

    let mut failed = Vec::new();
    for step in &steps {
        let r = match step {
            Step::Write(s, v) => reg.set(s.hive, s.key, s.name, v),
            Step::Delete(s) => reg.delete_value(s.hive, s.key, s.name),
            Step::Prune(s, top) => reg
                .delete_value(s.hive, s.key, s.name)
                .and_then(|()| prune(reg, s.hive, s.key, top)),
            Step::DeleteKey(hive, key) => reg.delete_key(*hive, key),
        };
        if let Err(e) = r {
            failed.push(e);
        }
    }
    // Read every change back: Windows can refuse a write without an error.
    let took = steps.iter().all(|step| match step {
        Step::Write(s, v) => reg.get(s.hive, s.key, s.name).ok().flatten().as_ref() == Some(v),
        Step::Delete(s) | Step::Prune(s, _) => reg.get(s.hive, s.key, s.name).ok().flatten().is_none(),
        Step::DeleteKey(hive, key) => !reg.key_exists(*hive, key),
    });
    if let Some(e) = failed.first() {
        result.status = Status::Failed;
        result.detail = format!("Could not {verb}: {}. {e}", tweak.title);
        if e.contains(ACCESS_DENIED) {
            result.detail.push_str(PROTECTED);
        }
        // Refused before anything changed, so there is nothing to undo.
        if first_save && state(reg, tweak) == Ok(current) && failed.len() == steps.len() {
            backups.0.remove(tweak.id);
        }
    } else if !took {
        result.status = Status::Warning;
        result.detail = format!("{}: the values were written, but Windows reads them back differently.", tweak.title);
    } else {
        if !on {
            backups.0.remove(tweak.id);
        }
        result.detail = format!(
            "{}: {}. {}.",
            if on { "Applied" } else { "Reverted" },
            tweak.title,
            tweak.after.label()
        );
    }
    result
}

#[cfg(test)]
mod tests;
