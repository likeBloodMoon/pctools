//! Moves leftovers out of the way instead of deleting them, and puts them back.
//!
//! Every step is written to a manifest before and after it happens, so a crash
//! or power cut never leaves the record behind reality.

use std::path::{Path, PathBuf};

use serde::Serialize;

use super::leftovers::{Roots, protected};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Hive {
    CurrentUser,
    LocalMachine,
    /// `HKEY_USERS`; the key path starts with the user's SID.
    Users,
}

/// One thing that can be quarantined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum Item {
    Path {
        path: String,
    },
    Key {
        hive: Hive,
        path: String,
        view32: bool,
    },
    Value {
        hive: Hive,
        path: String,
        view32: bool,
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum State {
    /// Written down but not moved yet. Seen after a crash mid-move.
    Pending,
    Moved,
    Restored,
    Failed(String),
}

impl State {
    /// Failed for lack of rights, so worth retrying as administrator.
    pub fn is_denied(&self) -> bool {
        matches!(self, State::Failed(reason) if reason.starts_with("Access denied"))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    pub item: Item,
    /// What the user was shown, e.g. the folder path or "HKEY_CURRENT_USER\Software\App".
    pub label: String,
    /// Where it is kept: a path for files and folders, a `.reg` file for keys,
    /// the saved type and bytes for values.
    pub stored: String,
    pub state: State,
}

#[derive(Debug, Clone, Serialize)]
pub struct Session {
    pub dir: PathBuf,
    /// The app these leftovers belonged to.
    pub app: String,
    pub entries: Vec<Entry>,
}

/// True when the item must never be touched. Checked when it is offered,
/// immediately before it is moved, and again before it is put back.
pub fn refused(item: &Item, roots: &Roots) -> bool {
    match item {
        // Once as written, once as it is on disk: a link or junction on the
        // way can make an ordinary-looking path end in a protected place.
        Item::Path { path } => protected(path, roots) || resolved(path).is_some_and(|real| protected(&real, roots)),
        item if super::recipe::owns(item) => false,
        Item::Key { path, .. } => {
            let parts = key_parts(path);
            let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
            !(removable_key(path) || class_key(&parts))
        }
        Item::Value { path, .. } => !startup_key(path),
    }
}

/// Whether the item is no longer there, because it went with another one: a
/// file inside a folder, or a key Windows shows in both registry views.
pub fn gone(item: &Item, keys: &dyn Keys) -> bool {
    match item {
        Item::Path { path } => std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
        Item::Key { hive, path, view32 } => !keys.key_exists(*hive, path, *view32),
        Item::Value { hive, path, view32, name } => {
            matches!(keys.read_value(*hive, path, *view32, name), Ok(None))
        }
    }
}

/// The path with every link followed, for as much of it as exists.
fn resolved(path: &str) -> Option<String> {
    let path = Path::new(path);
    let mut missing = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = std::fs::canonicalize(at) {
            let whole = missing.iter().rev().fold(real, |p: PathBuf, name| p.join(name));
            return Some(whole.to_string_lossy().into_owned());
        }
        missing.push(at.file_name()?);
        at = at.parent()?;
    }
}

/// The registry, as far as quarantine needs it.
pub trait Keys {
    fn key_exists(&self, hive: Hive, path: &str, view32: bool) -> bool;
    /// Writes the key with everything in it to a `.reg` file.
    fn save_key(&self, hive: Hive, path: &str, view32: bool, file: &str) -> Result<(), String>;
    fn delete_key(&self, hive: Hive, path: &str, view32: bool) -> Result<(), String>;
    /// Reads a `.reg` file back in.
    fn load_key(&self, view32: bool, file: &str) -> Result<(), String>;
    /// The value's type and bytes as text, or None when there is none.
    fn read_value(&self, hive: Hive, path: &str, view32: bool, name: &str) -> Result<Option<String>, String>;
    fn write_value(&self, hive: Hive, path: &str, view32: bool, name: &str, saved: &str) -> Result<(), String>;
    fn delete_value(&self, hive: Hive, path: &str, view32: bool, name: &str) -> Result<(), String>;
}

/// What a session moves with, and what it may not touch.
pub struct Rules<'a> {
    pub keys: &'a dyn Keys,
    pub refuse: &'a dyn Fn(&Item) -> bool,
}

const REFUSED: &str = "Protected location. PC Tools never touches it.";

/// Whether a `.reg` file only writes inside the one key it was saved from.
/// It lies in a folder other programs can write to, and may be read back in
/// with administrator rights.
pub fn only_writes_inside(text: &str, hive: Hive, path: &str) -> bool {
    let root = match hive {
        Hive::CurrentUser => "hkey_current_user",
        Hive::LocalMachine => "hkey_local_machine",
        Hive::Users => "hkey_users",
    };
    let plain = |p: &str| p.to_lowercase().replace("\\wow6432node\\", "\\");
    let own = plain(&format!("{root}\\{path}"));
    let mut keys = 0;
    // Lines inside a long binary value never start with a bracket.
    for line in text.lines().filter(|l| l.starts_with('[')) {
        let Some(key) = line.trim_end().strip_prefix('[').and_then(|l| l.strip_suffix(']')).map(plain) else {
            return false;
        };
        if key != own && !key.strip_prefix(&own).is_some_and(|rest| rest.starts_with('\\')) {
            return false;
        }
        keys += 1;
    }
    keys > 0
}

fn key_parts(path: &str) -> Vec<String> {
    let mut parts: Vec<String> = path.split('\\').filter(|p| !p.is_empty()).map(str::to_lowercase).collect();
    // Under HKEY_USERS the path starts with the SID; the rules apply to the rest.
    if parts.first().is_some_and(|first| first.starts_with("s-1-")) {
        parts.remove(0);
    }
    if parts.get(1).is_some_and(|p| p == "wow6432node") {
        parts.remove(1);
    }
    parts
}

/// Whole keys may be removed only where an app keeps its own: `Software\<Vendor>...`,
/// its `Uninstall` entry and its `App Paths` entry. Everything else is refused.
fn removable_key(path: &str) -> bool {
    const SHARED: [&str; 8] = [
        "microsoft",
        "classes",
        "policies",
        "clients",
        "odbc",
        "registeredapplications",
        "windows",
        "wow6432node",
    ];
    let parts = key_parts(path);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    match parts.as_slice() {
        [
            "software",
            "microsoft",
            "windows",
            "currentversion",
            "uninstall" | "app paths",
            _entry,
        ] => true,
        ["software", vendor, ..] if parts.len() >= 2 => !SHARED.contains(vendor),
        _ => false,
    }
}

/// Single values may be removed only from the keys that start programs with
/// Windows, the shell-extension approval list and an extension's "Open with" list.
fn startup_key(path: &str) -> bool {
    let parts = key_parts(path);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    matches!(
        parts.as_slice(),
        ["software", "microsoft", "windows", "currentversion", "run" | "runonce"]
            | ["software", "microsoft", "windows", "currentversion", "shell extensions", "approved"]
    ) || matches!(parts.as_slice(), ["software", "classes", ext, "openwithprogids"] if ext.starts_with('.') && ext.len() > 1)
}

/// Class names Windows itself and many programs share. Never removed whole.
pub fn shared_class(name: &str) -> bool {
    const SHARED: [&str; 40] = [
        "*",
        "clsid",
        "interface",
        "typelib",
        "appid",
        "applications",
        "directory",
        "folder",
        "drive",
        "allfilesystemobjects",
        "systemfileassociations",
        "mime",
        "protocols",
        "local settings",
        "wow6432node",
        "unknown",
        "network",
        "printers",
        "exefile",
        "lnkfile",
        "batfile",
        "cmdfile",
        "comfile",
        "dllfile",
        "inffile",
        "regfile",
        "msi.package",
        "http",
        "https",
        "mailto",
        "ftp",
        "htmlfile",
        "txtfile",
        "inifile",
        "mhtmlfile",
        "urlfile",
        "jpegfile",
        "pngfile",
        "giffile",
        "zip",
    ];
    let name = name.to_lowercase();
    name.is_empty()
        || name.starts_with('.')
        || SHARED.contains(&name.as_str())
        || name.starts_with("windows.")
        || name.starts_with("microsoft.")
        || name.starts_with("appx")
}

fn guid(text: &str) -> bool {
    let inner = text.strip_prefix('{').and_then(|t| t.strip_suffix('}'));
    inner.is_some_and(|t| {
        t.len() == 36
            && t.chars().enumerate().all(|(i, c)| {
                if [8, 13, 18, 23].contains(&i) {
                    c == '-'
                } else {
                    c.is_ascii_hexdigit()
                }
            })
    })
}

/// Class keys an app registers for itself: its components, file types,
/// "Open with" entry and right-click handlers.
fn class_key(parts: &[&str]) -> bool {
    match parts {
        ["software", "classes", "clsid", id] => guid(id),
        ["software", "classes", "applications", exe] => exe.ends_with(".exe") && exe.len() > 4,
        ["software", "classes", progid] => !shared_class(progid),
        ["software", "classes", rest @ ..] => {
            let handler = |base: &[&str], tail: &[&str]| {
                matches!(tail, ["shellex", "contextmenuhandlers" | "dragdrophandlers" | "propertysheethandlers", name] if !name.is_empty())
                    && matches!(
                        base,
                        ["*"] | ["directory"] | ["directory", "background"] | ["folder"] | ["drive"] | ["allfilesystemobjects"]
                    )
            };
            (rest.len() == 4 && handler(&rest[..1], &rest[1..])) || (rest.len() == 5 && handler(&rest[..2], &rest[2..]))
        }
        _ => false,
    }
}

/// Where sessions are kept: in the account's own folder on this PC, also in
/// technician mode, because what is moved stays on its drive. Leftovers on
/// other drives go to a folder on their own drive so the move is a rename.
pub fn home(roots: &Roots) -> PathBuf {
    Path::new(&roots.local).join("PCTools").join("Quarantine")
}

fn drive_home(path: &str, home: &Path) -> PathBuf {
    let drive = |p: &str| p.get(..2).map(str::to_ascii_lowercase);
    match (drive(path), drive(&home.to_string_lossy())) {
        (Some(item), Some(system)) if item != system && item.ends_with(':') => PathBuf::from(format!(r"{}\PCTools.Quarantine", &path[..2])),
        _ => home.to_path_buf(),
    }
}

impl Session {
    /// Starts a session in `home/<id>`.
    pub fn create(home: &Path, id: &str, app: &str) -> Result<Self, String> {
        let dir = home.join(id);
        std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create the quarantine folder: {e}"))?;
        let session = Self {
            dir,
            app: app.to_string(),
            entries: Vec::new(),
        };
        session.save()?;
        Ok(session)
    }

    pub fn load(dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(dir.join("manifest.tsv")).ok()?;
        let mut session = Self {
            dir: dir.to_path_buf(),
            app: String::new(),
            entries: Vec::new(),
        };
        for line in text.lines() {
            let fields: Vec<String> = line.split('\t').map(unescape).collect();
            match fields.as_slice() {
                [tag, app] if tag == "app" => session.app = app.clone(),
                [tag, rest @ ..] if tag == "entry" => session.entries.push(decode(rest)?),
                _ => {}
            }
        }
        Some(session)
    }

    /// Rewrites the manifest through a temporary file, so it is never half-written.
    fn save(&self) -> Result<(), String> {
        let mut text = format!("app\t{}\n", escape(&self.app));
        for entry in &self.entries {
            text.push_str(&encode(entry));
            text.push('\n');
        }
        let (file, temp) = (self.dir.join("manifest.tsv"), self.dir.join("manifest.tmp"));
        std::fs::write(&temp, text)
            .and_then(|()| std::fs::rename(&temp, &file))
            .map_err(|e| format!("Could not write the quarantine record: {e}"))
    }

    /// Moves one item into quarantine. `rules` holds the last safety check.
    pub fn take(&mut self, item: Item, label: &str, rules: &Rules) -> Result<(), String> {
        let index = self.plan(item, label, rules)?;
        self.execute(index, rules)
    }

    /// Writes the item down as pending without moving it yet.
    pub fn plan(&mut self, item: Item, label: &str, rules: &Rules) -> Result<usize, String> {
        if (rules.refuse)(&item) {
            return Err(REFUSED.into());
        }
        let number = self.entries.len() + 1;
        let stored = match &item {
            Item::Path { path } => {
                let name = Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let home = self.dir.parent().unwrap_or(&self.dir);
                let id = self.dir.file_name().unwrap_or_default();
                drive_home(path, home)
                    .join(id)
                    .join(format!("{number:03} {name}"))
                    .to_string_lossy()
                    .into_owned()
            }
            Item::Key { .. } => self.dir.join(format!("{number:03}.reg")).to_string_lossy().into_owned(),
            Item::Value { .. } => String::new(),
        };
        self.entries.push(Entry {
            item,
            label: label.to_string(),
            stored,
            state: State::Pending,
        });
        self.save()?;
        Ok(self.entries.len() - 1)
    }

    /// Moves one pending entry. The safety check runs again here, because the
    /// record may have been written by a different, unelevated process.
    pub fn execute(&mut self, index: usize, rules: &Rules) -> Result<(), String> {
        let entry = self.entries.get_mut(index).ok_or("No such entry")?;
        if entry.state != State::Pending {
            return Ok(());
        }
        if (rules.refuse)(&entry.item) {
            entry.state = State::Failed(REFUSED.into());
            self.save()?;
            return Err(REFUSED.into());
        }
        let moved = self.move_away(index, rules.keys);
        self.entries[index].state = match &moved {
            Ok(()) => State::Moved,
            Err(reason) => State::Failed(reason.clone()),
        };
        self.save()?;
        moved
    }

    fn move_away(&mut self, index: usize, keys: &dyn Keys) -> Result<(), String> {
        let Entry { item, stored, .. } = self.entries[index].clone();
        match &item {
            Item::Path { path } => move_path(path, &stored),
            Item::Key { hive, path, view32 } => {
                keys.save_key(*hive, path, *view32, &stored)?;
                // Checked now with the same eyes that read it back in later.
                if !std::fs::read(&stored).is_ok_and(|b| only_writes_inside(&reg_text(&b), *hive, path)) {
                    return Err("It could not be backed up in full, so it was left alone".into());
                }
                keys.delete_key(*hive, path, *view32)
            }
            Item::Value { hive, path, view32, name } => {
                let saved = keys.read_value(*hive, path, *view32, name)?.ok_or("It is no longer there")?;
                // On disk before it is gone from the registry.
                self.entries[index].stored = saved;
                self.save()?;
                keys.delete_value(*hive, path, *view32, name)
            }
        }
    }

    /// Entries that failed only for lack of administrator rights.
    pub fn denied(&self) -> usize {
        self.entries.iter().filter(|entry| entry.state.is_denied()).count()
    }

    /// Marks the access-denied entries as pending again, for a retry with more rights.
    pub fn requeue_denied(&mut self) -> Result<(), String> {
        for entry in self.entries.iter_mut().filter(|entry| entry.state.is_denied()) {
            entry.state = State::Pending;
        }
        self.save()
    }

    /// Runs everything still pending. Returns how many entries did not make it.
    pub fn finish(&mut self, rules: &Rules) -> usize {
        (0..self.entries.len()).filter(|&index| self.execute(index, rules).is_err()).count()
    }

    /// How many entries can be put back.
    pub fn held(&self) -> usize {
        self.entries.iter().filter(|e| e.state == State::Moved).count()
    }

    /// Puts everything back. Returns what could not be, with why.
    pub fn restore_all(&mut self, rules: &Rules) -> Vec<(String, String)> {
        let mut failed = Vec::new();
        // The last thing moved goes back first.
        for index in (0..self.entries.len()).rev() {
            if matches!(self.entries[index].state, State::Moved | State::Pending)
                && let Err(why) = self.restore(index, rules)
            {
                failed.push((self.entries[index].label.clone(), why));
            }
        }
        failed
    }

    /// Puts one entry back where it was. Refuses to overwrite anything that has appeared there since.
    pub fn restore(&mut self, index: usize, rules: &Rules) -> Result<(), String> {
        const TAKEN: &str = "Something else is at the original location now";
        let entry = self.entries.get(index).ok_or("No such entry")?;
        if !matches!(entry.state, State::Moved | State::Pending) {
            return Err("Nothing to restore for this entry".into());
        }
        // The record lies where other programs can write.
        if (rules.refuse)(&entry.item) {
            return Err(REFUSED.into());
        }
        // A crash between "written down" and "moved" leaves the thing in
        // place: that is already restored.
        let pending = entry.state == State::Pending;
        let keys = rules.keys;
        match &entry.item {
            Item::Path { path } => {
                let kept = self.own_place(&entry.stored).ok_or(REFUSED)?;
                if Path::new(path).exists() {
                    if !pending || kept.exists() {
                        return Err(TAKEN.into());
                    }
                } else {
                    move_path(&kept.to_string_lossy(), path)?;
                }
            }
            Item::Key { hive, path, view32 } => {
                if keys.key_exists(*hive, path, *view32) {
                    if !pending {
                        return Err(TAKEN.into());
                    }
                } else {
                    let file = self.own_place(&entry.stored).ok_or(REFUSED)?;
                    let bytes = std::fs::read(&file).map_err(|e| format!("The saved key could not be read: {e}"))?;
                    if !only_writes_inside(&reg_text(&bytes), *hive, path) {
                        return Err("The saved key was changed by something else, so it was not read back in".into());
                    }
                    keys.load_key(*view32, &file.to_string_lossy())?;
                }
            }
            Item::Value { hive, path, view32, name } => match keys.read_value(*hive, path, *view32, name) {
                Ok(Some(now)) if now == entry.stored || pending => {}
                Ok(Some(_)) => return Err(TAKEN.into()),
                _ => keys.write_value(*hive, path, *view32, name, &entry.stored)?,
            },
        }
        self.entries[index].state = State::Restored;
        self.save()
    }

    /// The folders this session may keep things in: its own, and the one on
    /// `path`'s drive.
    fn own_place(&self, stored: &str) -> Option<PathBuf> {
        let stored = PathBuf::from(stored);
        let id = self.dir.file_name()?;
        let other = drive_home(&stored.to_string_lossy(), self.dir.parent()?).join(id);
        let parent = stored.parent()?;
        (parent == self.dir || parent == other).then_some(stored)
    }

    /// Space the quarantined files take.
    pub fn bytes(&self) -> u64 {
        self.entries
            .iter()
            .filter(|e| e.state == State::Moved && matches!(e.item, Item::Path { .. }))
            .filter_map(|e| self.own_place(&e.stored))
            .map(|p| match p.symlink_metadata() {
                Ok(m) if m.is_file() => m.len(),
                Ok(m) if m.is_dir() => super::facts::folder_size(&p.to_string_lossy(), 200_000).0,
                _ => 0,
            })
            .sum()
    }

    /// Deletes the session and what it holds, for good. Only its own folders
    /// are touched, whatever the record says.
    pub fn delete(self) -> Result<(), String> {
        let id = self.dir.file_name().ok_or(REFUSED)?.to_owned();
        let home = self.dir.parent().ok_or(REFUSED)?.to_path_buf();
        let mut places = vec![self.dir.clone()];
        for e in &self.entries {
            let place = drive_home(&e.stored, &home).join(&id);
            if self.own_place(&e.stored).is_some() && !places.contains(&place) {
                places.push(place);
            }
        }
        // The record goes last, so a stop halfway leaves it listed.
        for place in places.iter().rev().filter(|p| p.exists()) {
            std::fs::remove_dir_all(place).map_err(|e| format!("Could not delete {}: {e}", place.display()))?;
        }
        Ok(())
    }
}

/// A `.reg` file's text: Windows writes them as UTF-16.
fn reg_text(bytes: &[u8]) -> String {
    match bytes {
        [0xff, 0xfe, rest @ ..] => {
            let wide: Vec<u16> = rest.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
            String::from_utf16_lossy(&wide)
        }
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn move_path(from: &str, to: &str) -> Result<(), String> {
    if let Some(parent) = Path::new(to).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Could not prepare the destination: {e}"))?;
    }
    if Path::new(to).exists() {
        return Err("The destination already exists".into());
    }
    std::fs::rename(from, to).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "Access denied. It needs administrator rights or is in use.".to_string(),
        std::io::ErrorKind::NotFound => "It is no longer there".to_string(),
        _ => format!("Could not move it: {e}"),
    })
}

/// Every session under `home`, newest first.
pub fn sessions(home: &Path) -> Vec<Session> {
    let mut found: Vec<Session> = std::fs::read_dir(home)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Session::load(&entry.path()))
        .collect();
    found.sort_by(|a, b| b.dir.cmp(&a.dir));
    found
}

fn escape(field: &str) -> String {
    field.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

fn unescape(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn encode(entry: &Entry) -> String {
    let state = match &entry.state {
        State::Pending => "pending".to_string(),
        State::Moved => "moved".to_string(),
        State::Restored => "restored".to_string(),
        State::Failed(reason) => format!("failed:{reason}"),
    };
    let hive = |hive: &Hive| match hive {
        Hive::CurrentUser => "hkcu",
        Hive::LocalMachine => "hklm",
        Hive::Users => "hku",
    };
    let bit = |view32: &bool| if *view32 { "32" } else { "64" };
    let item: Vec<&str> = match &entry.item {
        Item::Path { path } => vec!["path", path],
        Item::Key { hive: h, path, view32 } => vec!["key", hive(h), path, bit(view32)],
        Item::Value {
            hive: h,
            path,
            view32,
            name,
        } => vec!["value", hive(h), path, bit(view32), name],
    };
    let fields = ["entry", &state, &entry.label, &entry.stored].into_iter().chain(item);
    fields.map(escape).collect::<Vec<_>>().join("\t")
}

fn decode(fields: &[String]) -> Option<Entry> {
    let [state, label, stored, kind, rest @ ..] = fields else {
        return None;
    };
    let state = match state.as_str() {
        "pending" => State::Pending,
        "moved" => State::Moved,
        "restored" => State::Restored,
        other => State::Failed(other.strip_prefix("failed:")?.to_string()),
    };
    let hive = |name: &str| match name {
        "hkcu" => Some(Hive::CurrentUser),
        "hklm" => Some(Hive::LocalMachine),
        "hku" => Some(Hive::Users),
        _ => None,
    };
    let item = match (kind.as_str(), rest) {
        ("path", [path]) => Item::Path { path: path.clone() },
        ("key", [h, path, bits]) => Item::Key {
            hive: hive(h)?,
            path: path.clone(),
            view32: bits == "32",
        },
        ("value", [h, path, bits, name]) => Item::Value {
            hive: hive(h)?,
            path: path.clone(),
            view32: bits == "32",
            name: name.clone(),
        },
        _ => return None,
    };
    Some(Entry {
        item,
        label: label.clone(),
        stored: stored.clone(),
        state,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh scratch folder for one test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pctools-quarantine-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A registry in memory: values by path and name, keys by path.
    #[derive(Default)]
    struct Memory(std::cell::RefCell<std::collections::BTreeMap<String, String>>);

    impl Keys for Memory {
        fn key_exists(&self, _: Hive, path: &str, _: bool) -> bool {
            self.0.borrow().contains_key(path)
        }
        fn save_key(&self, _: Hive, path: &str, _: bool, file: &str) -> Result<(), String> {
            std::fs::write(file, format!("[HKEY_CURRENT_USER\\{path}]\n")).map_err(|e| e.to_string())
        }
        fn delete_key(&self, _: Hive, path: &str, _: bool) -> Result<(), String> {
            self.0.borrow_mut().remove(path).map(|_| ()).ok_or("missing".into())
        }
        fn load_key(&self, _: bool, file: &str) -> Result<(), String> {
            let text = std::fs::read_to_string(file).unwrap();
            let key = text
                .trim()
                .trim_start_matches("[HKEY_CURRENT_USER\\")
                .trim_end_matches(']')
                .to_string();
            self.0.borrow_mut().insert(key, String::new());
            Ok(())
        }
        fn read_value(&self, _: Hive, path: &str, _: bool, name: &str) -> Result<Option<String>, String> {
            Ok(self.0.borrow().get(&format!("{path}|{name}")).cloned())
        }
        fn write_value(&self, _: Hive, path: &str, _: bool, name: &str, saved: &str) -> Result<(), String> {
            self.0.borrow_mut().insert(format!("{path}|{name}"), saved.into());
            Ok(())
        }
        fn delete_value(&self, _: Hive, path: &str, _: bool, name: &str) -> Result<(), String> {
            self.0.borrow_mut().remove(&format!("{path}|{name}"));
            Ok(())
        }
    }

    fn with<R>(refuse: &dyn Fn(&Item) -> bool, f: impl FnOnce(&Rules) -> R) -> R {
        f(&Rules {
            keys: &Memory::default(),
            refuse,
        })
    }

    fn allow<R>(f: impl FnOnce(&Rules) -> R) -> R {
        with(&|_| false, f)
    }

    #[test]
    fn registry_items_go_and_come_back() {
        let base = scratch("registry");
        let memory = Memory::default();
        let run = r"Software\Microsoft\Windows\CurrentVersion\Run";
        memory.0.borrow_mut().insert(r"Software\Demo".into(), String::new());
        memory.0.borrow_mut().insert(format!("{run}|Demo"), "1:6100".into());
        let rules = Rules {
            keys: &memory,
            refuse: &|_| false,
        };
        let key = Item::Key {
            hive: Hive::CurrentUser,
            path: r"Software\Demo".into(),
            view32: false,
        };
        let value = Item::Value {
            hive: Hive::CurrentUser,
            path: run.into(),
            view32: false,
            name: "Demo".into(),
        };
        let before = memory.0.borrow().clone();
        let mut s = Session::create(&base.join("q"), "s", "Demo").unwrap();
        s.take(key, "key", &rules).unwrap();
        s.take(value, "value", &rules).unwrap();
        assert!(memory.0.borrow().is_empty());

        // The program was installed again meanwhile: its new key is kept.
        memory.0.borrow_mut().insert(r"Software\Demo".into(), "new".into());
        let mut loaded = Session::load(&s.dir).unwrap();
        assert_eq!(loaded.restore_all(&rules).len(), 1);
        memory.0.borrow_mut().remove(r"Software\Demo");

        // A saved key somebody pointed elsewhere is not read in.
        let file = loaded.entries[0].stored.clone();
        let good = std::fs::read(&file).unwrap();
        std::fs::write(&file, r"[HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Services\Evil]").unwrap();
        assert!(loaded.restore(0, &rules).unwrap_err().contains("changed by something else"));
        std::fs::write(&file, good).unwrap();
        assert!(loaded.restore_all(&rules).is_empty());
        assert_eq!(*memory.0.borrow(), before);
    }

    #[test]
    fn what_went_with_something_else_is_gone() {
        let base = scratch("gone");
        let file = base.join("App").join("a.txt");
        std::fs::create_dir_all(base.join("App")).unwrap();
        std::fs::write(&file, b"a").unwrap();
        let memory = Memory::default();
        memory.0.borrow_mut().insert(r"Software\App".into(), String::new());
        let path = Item::Path {
            path: file.to_string_lossy().into_owned(),
        };
        let key = |path: &str| Item::Key {
            hive: Hive::CurrentUser,
            path: path.into(),
            view32: true,
        };
        assert!(!gone(&path, &memory) && !gone(&key(r"Software\App"), &memory));
        std::fs::remove_dir_all(base.join("App")).unwrap();
        assert!(gone(&path, &memory) && gone(&key(r"Software\Other"), &memory));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_reg_file_may_only_write_its_own_key() {
        let ok = |text: &str| only_writes_inside(text, Hive::LocalMachine, r"Software\Vendor\App");
        assert!(ok(
            "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\Vendor\\App]\r\n\"a\"=\"b\"\r\n\r\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\Vendor\\App\\Sub]\r\n"
        ));
        assert!(ok("[HKEY_LOCAL_MACHINE\\SOFTWARE\\WOW6432Node\\Vendor\\App]"));
        for bad in [
            "",
            "[HKEY_LOCAL_MACHINE\\SOFTWARE\\Vendor\\App2]",
            "[HKEY_LOCAL_MACHINE\\SOFTWARE\\Vendor]",
            "[HKEY_CURRENT_USER\\SOFTWARE\\Vendor\\App]",
            "[-HKEY_LOCAL_MACHINE\\SOFTWARE\\Vendor\\App]",
            "[HKEY_LOCAL_MACHINE\\SOFTWARE\\Vendor\\App]\n[HKEY_LOCAL_MACHINE\\SYSTEM\\Setup]",
        ] {
            assert!(!ok(bad), "{bad}");
        }
    }

    #[test]
    fn deleting_a_session_touches_only_its_own_folder() {
        let base = scratch("delete");
        let (app, other) = (base.join("App"), base.join("Other"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let mut s = Session::create(&base.join("q"), "s", "Demo").unwrap();
        allow(|r| s.take(path_item(&app), "App", r)).unwrap();
        // A record that names somebody else's folder as its own.
        s.entries[0].stored = other.to_string_lossy().into_owned();
        assert!(allow(|r| s.restore(0, r)).is_err());
        let dir = s.dir.clone();
        s.delete().unwrap();
        assert!(!dir.exists() && other.exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed_before_judging() {
        let base = scratch("links");
        let real = base.join("real");
        std::fs::create_dir_all(real.join("sub")).unwrap();
        std::os::unix::fs::symlink(&real, base.join("link")).unwrap();
        let seen = resolved(&base.join("link").join("sub").join("gone").to_string_lossy()).unwrap();
        assert_eq!(Path::new(&seen), std::fs::canonicalize(&real).unwrap().join("sub").join("gone"));
    }

    fn path_item(path: &Path) -> Item {
        Item::Path {
            path: path.to_string_lossy().into_owned(),
        }
    }

    #[test]
    fn folder_round_trip() {
        let base = scratch("round-trip");
        let app = base.join("App Data");
        std::fs::create_dir_all(app.join("cache")).unwrap();
        std::fs::write(app.join("cache").join("a.bin"), b"hello").unwrap();

        let mut session = Session::create(&base.join("q"), "20261213-230000", "Demo").unwrap();
        allow(|r| session.take(path_item(&app), "App Data", r)).unwrap();
        assert!(!app.exists());
        assert_eq!(session.entries[0].state, State::Moved);

        // What is on disk says the same as what is in memory.
        let loaded = Session::load(&session.dir).unwrap();
        assert_eq!((loaded.app.as_str(), loaded.entries.len()), ("Demo", 1));
        assert_eq!(loaded.entries[0].state, State::Moved);

        allow(|r| session.restore(0, r)).unwrap();
        assert_eq!(std::fs::read(app.join("cache").join("a.bin")).unwrap(), b"hello");
        assert_eq!(Session::load(&session.dir).unwrap().entries[0].state, State::Restored);
        assert!(allow(|r| session.restore(0, r)).is_err(), "restoring twice must be refused");
    }

    #[test]
    fn refused_items_are_not_touched_or_recorded() {
        let base = scratch("refused");
        let keep = base.join("keep");
        std::fs::create_dir_all(&keep).unwrap();
        let mut session = Session::create(&base.join("q"), "s", "Demo").unwrap();
        assert!(with(&|_| true, |r| session.take(path_item(&keep), "keep", r)).is_err());
        assert!(keep.exists());
        assert!(session.entries.is_empty());
    }

    #[test]
    fn restore_never_overwrites() {
        let base = scratch("conflict");
        let file = base.join("settings.ini");
        std::fs::write(&file, b"old").unwrap();
        let mut session = Session::create(&base.join("q"), "s", "Demo").unwrap();
        allow(|r| session.take(path_item(&file), "settings.ini", r)).unwrap();
        std::fs::write(&file, b"new").unwrap();
        assert!(allow(|r| session.restore(0, r)).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert_eq!(session.entries[0].state, State::Moved, "still safely in quarantine");
    }

    #[test]
    fn a_missing_item_fails_cleanly_and_the_rest_continue() {
        let base = scratch("missing");
        let real = base.join("real");
        std::fs::create_dir_all(&real).unwrap();
        let mut session = Session::create(&base.join("q"), "s", "Demo").unwrap();
        assert!(allow(|r| session.take(path_item(&base.join("gone")), "gone", r)).is_err());
        allow(|r| session.take(path_item(&real), "real", r)).unwrap();
        let loaded = Session::load(&session.dir).unwrap();
        assert!(matches!(loaded.entries[0].state, State::Failed(_)));
        assert_eq!(loaded.entries[1].state, State::Moved);
    }

    #[test]
    fn crash_between_record_and_move_is_recoverable() {
        // Simulate: the entry was written as pending, then the process died before the move.
        let base = scratch("crash");
        let folder = base.join("App");
        std::fs::create_dir_all(&folder).unwrap();
        let mut session = Session::create(&base.join("q"), "s", "Demo").unwrap();
        session.entries.push(Entry {
            item: path_item(&folder),
            label: "App".into(),
            stored: session.dir.join("001 App").to_string_lossy().into_owned(),
            state: State::Pending,
        });
        session.save().unwrap();

        let mut after_restart = Session::load(&session.dir).unwrap();
        assert_eq!(after_restart.entries[0].state, State::Pending);
        allow(|r| after_restart.restore(0, r)).unwrap();
        assert!(folder.exists(), "the folder never moved and is still there");
        assert_eq!(after_restart.entries[0].state, State::Restored);
    }

    #[test]
    fn a_planned_entry_is_checked_again_when_it_runs() {
        // The record is written by one process and may be carried out by another.
        let base = scratch("recheck");
        let folder = base.join("App");
        std::fs::create_dir_all(&folder).unwrap();
        let mut session = Session::create(&base.join("q"), "s", "Demo").unwrap();
        let index = allow(|r| session.plan(path_item(&folder), "App", r)).unwrap();

        let mut later = Session::load(&session.dir).unwrap();
        assert_eq!(with(&|_| true, |r| later.finish(r)), 1, "refused on the second check");
        assert!(folder.exists());
        assert!(matches!(later.entries[index].state, State::Failed(_)));
    }

    #[test]
    fn denied_entries_can_be_retried() {
        let base = scratch("denied");
        let folder = base.join("App");
        std::fs::create_dir_all(&folder).unwrap();
        let mut session = Session::create(&base.join("q"), "s", "Demo").unwrap();
        allow(|r| session.plan(path_item(&folder), "App", r)).unwrap();
        session.entries[0].state = State::Failed("Access denied. It needs administrator rights or is in use.".into());
        assert_eq!(session.denied(), 1);
        session.requeue_denied().unwrap();
        assert_eq!(allow(|r| session.finish(r)), 0);
        assert!(!folder.exists());
        assert!(allow(|r| session.restore_all(r)).is_empty());
        assert!(folder.exists());
    }

    #[test]
    fn manifest_survives_awkward_text() {
        let entry = Entry {
            item: Item::Value {
                hive: Hive::CurrentUser,
                path: r"Software\Microsoft\Windows\CurrentVersion\Run".into(),
                view32: false,
                name: "My\tApp\\Tray".into(),
            },
            label: "line one\nline two".into(),
            stored: "1:616263".into(),
            state: State::Failed("could not\topen".into()),
        };
        let fields: Vec<String> = encode(&entry).split('\t').map(unescape).collect();
        let back = decode(&fields[1..]).unwrap();
        assert_eq!(
            (back.item, back.label, back.stored, back.state),
            (entry.item, entry.label, entry.stored, entry.state)
        );
    }

    #[test]
    fn only_an_apps_own_keys_may_go() {
        for path in [
            r"Software\7-Zip",
            r"Software\Vendor\App",
            r"SOFTWARE\WOW6432Node\Vendor\App",
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\7-Zip",
            r"Software\Microsoft\Windows\CurrentVersion\App Paths\7zFM.exe",
            r"S-1-5-21-1-2-3-1001\Software\Vendor",
        ] {
            assert!(removable_key(path), "{path} should be removable");
        }
        for path in [
            "",
            "Software",
            r"Software\Microsoft",
            r"Software\Microsoft\Windows",
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall",
            r"Software\Microsoft\Windows\CurrentVersion\Run",
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\App\Sub",
            r"Software\Classes\.txt",
            r"Software\Policies\Vendor",
            r"Software\WOW6432Node",
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run",
            r"SYSTEM\CurrentControlSet\Services\App",
            r"S-1-5-21-1-2-3-1001\Software\Microsoft",
            r"S-1-5-21-1-2-3-1001",
        ] {
            assert!(!removable_key(path), "{path} must be refused");
        }
        assert!(startup_key(r"Software\Microsoft\Windows\CurrentVersion\Run"));
        assert!(startup_key(r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\RunOnce"));
        assert!(!startup_key(r"Software\Microsoft\Windows\CurrentVersion\Policies"));
        assert!(!startup_key(r"Software\Vendor\App"));
    }

    #[test]
    fn sessions_list_newest_first() {
        let home = scratch("sessions");
        Session::create(&home, "20261212-080000", "Older").unwrap();
        Session::create(&home, "20261213-230000", "Newer").unwrap();
        let names: Vec<String> = sessions(&home).into_iter().map(|s| s.app).collect();
        assert_eq!(names, ["Newer", "Older"]);
    }

    #[test]
    fn class_keys_only_in_their_exact_shapes() {
        let ok = |p: &str| class_key(&key_parts(p).iter().map(String::as_str).collect::<Vec<_>>());
        assert!(ok(r"Software\Classes\CLSID\{0F1E2D3C-4B5A-6978-8796-A5B4C3D2E1F0}"));
        assert!(!ok(r"Software\Classes\CLSID\notaguid"));
        assert!(!ok(r"Software\Classes\CLSID"));
        assert!(ok(r"Software\Classes\Applications\tool.exe"));
        assert!(!ok(r"Software\Classes\Applications"));
        assert!(ok(r"Software\Classes\Acme.Document.1"));
        for shared in ["Directory", "exefile", ".txt", "*", "Windows.Photos", "CLSID", "Microsoft.Foo"] {
            assert!(!ok(&format!(r"Software\Classes\{shared}")), "{shared}");
        }
        assert!(ok(r"Software\Classes\*\shellex\ContextMenuHandlers\AcmeMenu"));
        assert!(ok(r"Software\Classes\Directory\Background\shellex\ContextMenuHandlers\AcmeMenu"));
        assert!(!ok(r"Software\Classes\*\shellex\ContextMenuHandlers"));
        assert!(!ok(r"Software\Classes\exefile\shellex\ContextMenuHandlers\X"));
        assert!(!ok(r"Software\Classes\Acme.Document.1\shell"));
    }

    #[test]
    fn class_values_only_in_their_lists() {
        assert!(startup_key(r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Approved"));
        assert!(startup_key(r"Software\Classes\.acme\OpenWithProgids"));
        assert!(!startup_key(r"Software\Classes\.\OpenWithProgids"));
        assert!(!startup_key(r"Software\Classes\Acme\OpenWithProgids"));
        assert!(!startup_key(r"Software\Classes\.acme"));
    }
}
