//! Reading winget's upgrade table and its exit codes.
//!
//! winget has no machine-readable output for upgrades, so this reads the
//! table it prints. The row of dashes under the header is the anchor, the
//! same in every display language, and the columns start where the header's
//! words do. Widths count East Asian characters as two columns, as the
//! console does. Names and ids that winget cut short end in "…"; ids are
//! completed from `winget export` where that is unambiguous.

use serde::Serialize;

use crate::action::Status;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppUpgrade {
    pub name: String,
    pub id: String,
    pub version: String,
    pub available: String,
    pub source: String,
}

impl AppUpgrade {
    /// An id winget cut short can't be passed back to it.
    pub fn id_complete(&self) -> bool {
        !self.id.ends_with('…')
    }
}

/// Console columns a character takes.
fn width(c: char) -> usize {
    match c as u32 {
        0x1100..=0x115F
        | 0x2E80..=0xA4CF
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6
        | 0x1F300..=0x1F64F
        | 0x20000..=0x3FFFD => 2,
        _ => 1,
    }
}

/// The text between console columns `from` and `to`.
fn slice(line: &str, from: usize, to: Option<usize>) -> String {
    let mut col = 0;
    let mut out = String::new();
    for c in line.chars() {
        if col >= from && to.is_none_or(|t| col < t) {
            out.push(c);
        }
        col += width(c);
    }
    out.trim().to_string()
}

/// What a line looks like once the spinner and progress bar that winget
/// redraws with carriage returns are gone.
fn settled(line: &str) -> String {
    let last = line.rsplit('\r').next().unwrap_or("");
    last.chars().filter(|c| !c.is_control()).collect()
}

pub fn parse_upgrades(text: &str) -> Vec<AppUpgrade> {
    let lines: Vec<String> = text.split('\n').map(settled).collect();
    let Some(dash) = lines
        .iter()
        .position(|l| l.trim_end().len() >= 8 && l.trim_end().chars().all(|c| c == '-'))
    else {
        return Vec::new();
    };
    let Some(header) = dash.checked_sub(1).map(|i| &lines[i]) else {
        return Vec::new();
    };
    let mut starts = Vec::new();
    let (mut col, mut prev_space) = (0, true);
    for c in header.chars() {
        if c != ' ' && prev_space {
            starts.push(col);
        }
        prev_space = c == ' ';
        col += width(c);
    }
    if starts.len() < 4 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for line in &lines[dash + 1..] {
        if line.trim().is_empty() {
            break; // the summary line and any second table come after
        }
        let field = |i: usize| slice(line, starts[i], starts.get(i + 1).copied());
        let row = AppUpgrade {
            name: field(0),
            id: field(1),
            version: field(2),
            available: field(3),
            source: if starts.len() > 4 { field(4) } else { String::new() },
        };
        if !row.id.is_empty() && !row.available.is_empty() {
            out.push(row);
        }
    }
    out
}

/// Every package id in a `winget export` file.
pub fn exported_ids(json: &str) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    v["Sources"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["Packages"].as_array().into_iter().flatten())
        .filter_map(|p| p["PackageIdentifier"].as_str().map(str::to_string))
        .collect()
}

/// Completes cut-short ids when exactly one known id starts the same way.
pub fn complete_ids(rows: &mut [AppUpgrade], known: &[String]) {
    for row in rows.iter_mut().filter(|r| !r.id_complete()) {
        let stem = row.id.trim_end_matches('…');
        let mut matches = known.iter().filter(|k| k.starts_with(stem));
        if let (Some(only), None) = (matches.next(), matches.next()) {
            row.id = only.clone();
        }
    }
}

/// winget's exit code in words: status, text, restart needed.
pub fn outcome(code: Option<i32>, output: &str) -> (Status, String, bool) {
    let text = |s: &str| s.to_string();
    match code {
        Some(0) => {
            let restart = output.to_lowercase().contains("restart");
            (
                Status::Success,
                text(if restart {
                    "Updated. Restart Windows to finish."
                } else {
                    "Updated."
                }),
                restart,
            )
        }
        None => (Status::Failed, text("winget did not finish and was stopped."), false),
        Some(c) => match c as u32 {
            0x8A15002B => (Status::Success, text("Already up to date."), false),
            0x8A150101 => (Status::Warning, text("The app is open. Close it and try again."), false),
            0x8A150102 => (
                Status::Warning,
                text("Another installation is running. Try again when it has finished."),
                false,
            ),
            0x8A150109 => (Status::Success, text("Updated. Restart Windows to finish."), true),
            0x8A15010A => (Status::Warning, text("Windows needs a restart before this can be updated."), true),
            0x8A15010C | 0x8A150077 => (Status::Warning, text("Cancelled."), false),
            0x8A150011 => (
                Status::Failed,
                text("The download did not match its published checksum, so it was not installed."),
                false,
            ),
            0x8A150010 => (
                Status::Failed,
                text("No installer for this PC's Windows version or processor."),
                false,
            ),
            0x8A15003A | 0x8A15010F => (Status::Failed, text("Blocked by a policy on this PC."), false),
            0x8A150050 => (
                Status::Warning,
                text("winget can't tell which version is installed; update it from the app itself."),
                false,
            ),
            c => (Status::Failed, format!("winget failed with code 0x{c:08X}."), false),
        },
    }
}

/// What `winget show` says about an app's newest version: its fields as
/// winget labels them, in the display language, with web links apart.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AppInfo {
    pub fields: Vec<(String, String)>,
    pub links: Vec<(String, String)>,
}

/// Longest text kept for one field; release notes can run for pages.
const FIELD_MAX: usize = 1200;

/// Reads `winget show`'s "Label: value" lines. A line that starts with
/// spaces continues the field above it; a label with nothing after the
/// colon starts a block of such lines (Description, Release Notes, Tags).
/// The labels are winget's own words in the user's language, so nothing
/// depends on which they are.
pub fn parse_show(text: &str) -> AppInfo {
    let mut fields: Vec<(String, String)> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end();
        // Blank lines, and the spinner winget draws while it works.
        if line.trim().is_empty() || (line.trim_start().starts_with(['-', '\\', '|', '/']) && line.trim().len() <= 2) {
            continue;
        }
        let indented = line.starts_with([' ', '\t']);
        match line.split_once(':') {
            Some((label, value))
                if !indented && !label.trim().is_empty() && !label.contains("//") && !value.starts_with("//") && label.len() < 40 =>
            {
                fields.push((label.trim().to_string(), value.trim().to_string()));
            }
            _ if indented => {
                if let Some((_, v)) = fields.last_mut() {
                    if !v.is_empty() {
                        v.push('\n');
                    }
                    v.push_str(line.trim());
                }
            }
            // "Found Name [Id]" and other headings.
            _ => {}
        }
    }
    let mut links = Vec::new();
    fields.retain_mut(|(label, value)| {
        if value.starts_with("https://") && !value.contains(char::is_whitespace) {
            links.push((label.clone(), value.clone()));
            return false;
        }
        if value.chars().count() > FIELD_MAX {
            *value = value.chars().take(FIELD_MAX).collect::<String>() + "…";
        }
        !value.is_empty()
    });
    AppInfo { fields, links }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "   - \r   \\ \r   | \r\
Name                                   Id                                Version        Available      Source\n\
-------------------------------------------------------------------------------------------------------------\n\
Git                                    Git.Git                           2.47.0         2.47.1         winget\n\
Microsoft Visual Studio Code (User)    Microsoft.VisualStudioCode        1.95.1         1.96.0         winget\n\
Microsoft Visual C++ 2015-2022 Redist… Microsoft.VCRedist.2015+.x64      14.40.33810.0  14.42.34433.0  winget\n\
微信                                   Tencent.WeChat                    3.9.11         3.9.12         winget\n\
Some Very Long Application Name Here   Vendor.SomeVeryLongApplication…   1.0            2.0            winget\n\
5 upgrades available.\n\
\n\
The following packages have an upgrade available, but require explicit targeting for upgrade:\n\
Name   Id          Version Available Source\n\
-------------------------------------------\n\
Pinned Pinned.App  1.0     2.0       winget\n";

    #[test]
    fn reads_the_table_and_stops_before_the_pinned_one() {
        let rows = parse_upgrades(TABLE);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "Git.Git",
                "Microsoft.VisualStudioCode",
                "Microsoft.VCRedist.2015+.x64",
                "Tencent.WeChat",
                "Vendor.SomeVeryLongApplication…",
            ]
        );
        assert_eq!(rows[0].available, "2.47.1");
        assert_eq!(rows[1].name, "Microsoft Visual Studio Code (User)");
        assert_eq!(rows[3].name, "微信", "wide characters take two columns");
        assert_eq!(rows[3].version, "3.9.11");
        assert!(!rows[4].id_complete());
    }

    #[test]
    fn nothing_to_update() {
        assert!(parse_upgrades("No installed package found matching input criteria.\r\n").is_empty());
        assert!(parse_upgrades("").is_empty());
    }

    #[test]
    fn localized_headers_work() {
        let de =
            "Name  ID       Version Verfügbar Quelle\n----------------------------------------\nGit   Git.Git  2.47.0  2.47.1    winget\n";
        assert_eq!(parse_upgrades(de)[0].available, "2.47.1");
    }

    #[test]
    fn cut_short_ids_are_completed_only_when_unambiguous() {
        let json = r#"{"Sources":[{"Packages":[{"PackageIdentifier":"Vendor.SomeVeryLongApplicationName"},
            {"PackageIdentifier":"Other.AppA"},{"PackageIdentifier":"Other.AppB"}]}]}"#;
        let known = exported_ids(json);
        assert_eq!(known.len(), 3);
        let mut rows = parse_upgrades(TABLE);
        rows.push(AppUpgrade {
            id: "Other.App…".into(),
            ..rows[0].clone()
        });
        complete_ids(&mut rows, &known);
        assert_eq!(rows[4].id, "Vendor.SomeVeryLongApplicationName");
        assert_eq!(rows[5].id, "Other.App…", "two candidates: left alone");
    }

    #[test]
    fn exit_codes() {
        assert_eq!(outcome(Some(0), "Successfully installed").0, Status::Success);
        assert!(outcome(Some(0), "Restart your PC to finish installation.").2);
        assert_eq!(outcome(Some(0x8A150101u32 as i32), "").0, Status::Warning);
        assert_eq!(outcome(Some(0x8A150011u32 as i32), "").0, Status::Failed);
        assert!(outcome(Some(0x8A150109u32 as i32), "").2);
        assert_eq!(outcome(Some(5), "").1, "winget failed with code 0x00000005.");
        assert_eq!(outcome(None, "").0, Status::Failed);
    }

    #[test]
    fn show_output() {
        let text = [
            "Found Visual Studio Code [Microsoft.VisualStudioCode]",
            "Version: 1.107.0",
            "Publisher: Microsoft Corporation",
            "Publisher Url: https://code.visualstudio.com",
            "Description: Code editing. Redefined.",
            "Release Notes:",
            "  Bug fixes",
            "  Faster search",
            "Release Notes Url: https://code.visualstudio.com/updates/v1_107",
            "Installer:",
            "  Installer Type: inno",
            "  Installer Url: https://update.code.visualstudio.com/1.107.0/win32-x64-user/stable",
        ]
        .join("\r\n");
        let info = parse_show(&text);
        assert_eq!(info.fields[0], ("Version".into(), "1.107.0".into()));
        assert!(info.fields.contains(&("Release Notes".into(), "Bug fixes\nFaster search".into())));
        assert!(
            info.links
                .contains(&("Release Notes Url".into(), "https://code.visualstudio.com/updates/v1_107".into()))
        );
        // The installer block is kept as text, its link inside it.
        assert!(
            info.fields
                .iter()
                .any(|(l, v)| l == "Installer" && v.contains("Installer Type: inno"))
        );
        assert_eq!(parse_show(""), AppInfo::default());
    }
}
