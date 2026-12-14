//! The JSON that `pctools-cli --json` prints and `report --format json`
//! saves: one document, always in the same envelope.
//!
//! ```json
//! { "schema": 1, "command": "duplicates", "pctools": "0.10.0", "data": { … } }
//! ```
//!
//! A failure carries `"error": "…"` in place of `data`.
//!
//! A shape lists every field once, as its path and JSON type:
//!
//! ```text
//! data.groups[].copies[].path string
//! data.wasted number
//! ```
//!
//! Shapes live in `docs/json/`, where they double as the reference for
//! scripts. Under one schema number a field may be added, never removed,
//! renamed or given another type; [`missing`] finds what broke that.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

/// Goes up only when a field is removed, renamed or changes type.
pub const SCHEMA: u32 = 1;

#[derive(Serialize)]
pub struct Envelope<'a, T: Serialize + ?Sized> {
    pub schema: u32,
    pub command: &'a str,
    pub pctools: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<&'a T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<&'a str>,
}

impl<'a, T: Serialize + ?Sized> Envelope<'a, T> {
    pub fn data(command: &'a str, data: &'a T) -> Self {
        Self {
            schema: SCHEMA,
            command,
            pctools: crate::VERSION,
            data: Some(data),
            error: None,
        }
    }
}

impl<'a> Envelope<'a, ()> {
    pub fn error(command: &'a str, error: &'a str) -> Self {
        Self {
            schema: SCHEMA,
            command,
            pctools: crate::VERSION,
            data: None,
            error: Some(error),
        }
    }
}

/// The envelope as pretty-printed text.
pub fn to_string<T: Serialize + ?Sized>(envelope: &Envelope<'_, T>) -> String {
    serde_json::to_string_pretty(envelope).unwrap_or_default()
}

/// Every field of `value` as "path type", sorted. An empty array is
/// written `path[] empty`, so the fields that would be inside it are known
/// to be unseen rather than gone.
pub fn shape(value: &Value) -> Vec<String> {
    let mut out = BTreeSet::new();
    walk(value, String::new(), &mut out);
    out.into_iter().collect()
}

fn walk(value: &Value, path: String, out: &mut BTreeSet<String>) {
    let kind = match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(items) if items.is_empty() => {
            out.insert(format!("{path}[] empty"));
            return;
        }
        Value::Array(items) => {
            for item in items {
                walk(item, format!("{path}[]"), out);
            }
            return;
        }
        Value::Object(fields) if fields.is_empty() => "object",
        Value::Object(fields) => {
            for (key, item) in fields {
                let path = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
                walk(item, path, out);
            }
            return;
        }
    };
    out.insert(format!("{path} {kind}"));
}

/// The lines of `expected` that `actual` no longer has. A field that was
/// null on either side matches any type, and a field under an array that
/// is empty here, or under a null, can't be seen and is let through.
pub fn missing(expected: &str, actual: &[String]) -> Vec<String> {
    let mut seen: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for line in actual {
        if let Some((path, kind)) = line.rsplit_once(' ') {
            seen.entry(path).or_default().insert(kind);
        }
    }
    let unseeable = |path: &str| {
        path.match_indices(['.', '[']).map(|(i, _)| &path[..i]).any(|prefix| {
            seen.get(format!("{prefix}[]").as_str()).is_some_and(|k| k.contains("empty"))
                || seen.get(prefix).is_some_and(|k| k.contains("null"))
        })
    };
    expected
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter(|line| {
            let Some((path, kind)) = line.rsplit_once(' ') else { return true };
            let ok = match seen.get(path) {
                Some(kinds) => kind == "null" || kind == "empty" || kinds.contains(kind) || kinds.contains("null"),
                // An array that was empty then and has items now.
                None if kind == "empty" => seen.keys().any(|p| p.starts_with(path)),
                None => unseeable(path),
            };
            !ok
        })
        .map(String::from)
        .collect()
}

/// Checks `value` against the shape file, or with `PCTOOLS_BLESS=1` writes
/// it. The error names every promised field that is gone.
pub fn check<T: Serialize + ?Sized>(file: &Path, value: &T) -> Result<(), String> {
    let actual = shape(&serde_json::to_value(value).map_err(|e| e.to_string())?);
    if std::env::var_os("PCTOOLS_BLESS").is_some() {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let head = format!("# The JSON of `{name}`, schema 1: one field per line, path and type.\n");
        std::fs::write(file, head + &actual.join("\n") + "\n").map_err(|e| format!("{}: {e}", file.display()))?;
        return Ok(());
    }
    let expected = std::fs::read_to_string(file).map_err(|e| format!("{}: {e} (run with PCTOOLS_BLESS=1 to write it)", file.display()))?;
    let gone = missing(&expected, &actual);
    if gone.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} promises fields this JSON no longer has. Removing, renaming or retyping a field breaks scripts and needs schema 2:\n  {}",
            file.display(),
            gone.join("\n  ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn paths_and_types() {
        let v = json!({"a": 1, "b": {"c": "x", "d": null}, "e": [{"f": true}, {"f": false, "g": 2}], "h": [], "i": {}});
        assert_eq!(
            shape(&v),
            [
                "a number",
                "b.c string",
                "b.d null",
                "e[].f bool",
                "e[].g number",
                "h[] empty",
                "i object"
            ]
        );
    }

    #[test]
    fn added_fields_pass_removed_and_retyped_ones_fail() {
        let before = shape(&json!({"a": 1, "b": "x"})).join("\n");
        assert!(missing(&before, &shape(&json!({"a": 1, "b": "x", "new": 3}))).is_empty());
        assert_eq!(missing(&before, &shape(&json!({"a": 1}))), ["b string"]);
        assert_eq!(missing(&before, &shape(&json!({"a": "1", "b": "x"}))), ["a number"]);
    }

    #[test]
    fn what_cant_be_seen_is_let_through() {
        let before = "list[].name string\nopt.inner number\nmaybe string\nlater[] empty";
        let now = shape(&json!({"list": [], "opt": null, "maybe": null, "later": [{"x": 1}]}));
        assert!(missing(before, &now).is_empty(), "{:?}", missing(before, &now));
        // ...but a field that is simply absent is not.
        assert_eq!(missing("list[].name string", &shape(&json!({"other": 1}))), ["list[].name string"]);
        assert_eq!(missing("# comment\n\n", &[]), Vec::<String>::new());
    }
}
