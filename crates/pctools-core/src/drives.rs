//! What a drive is underneath its letter, and keeping it optimised: TRIM
//! for an SSD, defragmenting for a hard disk, both done by Windows' own
//! optimiser (defrag.exe), which picks the right one for the drive.

use chrono::{DateTime, Local};

/// What the storage under a drive letter is, as Windows' optimiser sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Media {
    /// No seek penalty: flash, so TRIM rather than defragmenting.
    Ssd,
    /// Seek penalty: a spinning disk, which defragmenting helps.
    Hdd,
    Unknown,
}

impl Media {
    pub fn from_seek_penalty(penalty: Option<bool>) -> Self {
        match penalty {
            Some(false) => Media::Ssd,
            Some(true) => Media::Hdd,
            None => Media::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Media::Ssd => "SSD",
            Media::Hdd => "Hard disk",
            Media::Unknown => "Unknown",
        }
    }
}

/// The facts behind a drive letter, read when its row is opened.
#[derive(Debug, Clone, Default)]
pub struct VolumeDetails {
    pub drive: String,
    pub label: String,
    pub file_system: String,
    /// "Fixed", "Removable", "Network", "CD/DVD", "RAM disk".
    pub kind: String,
    pub cluster_bytes: Option<u64>,
    /// The volume serial, as `vol` prints it: "1A2B-3C4D".
    pub volume_serial: Option<String>,
    pub compressed: bool,
    pub read_only: bool,
    pub seek_penalty: Option<bool>,
    pub trim_enabled: Option<bool>,
    pub model: Option<String>,
    pub device_serial: Option<String>,
    /// "NVMe", "SATA", "USB", ...
    pub bus: Option<String>,
    pub disk_number: Option<u32>,
    pub partition_number: Option<u32>,
    pub holds_windows: bool,
    pub page_file: Option<u64>,
    pub hibernation_file: Option<u64>,
    /// Windows' optimiser's last successful run on this drive.
    pub last_optimised: Option<Optimised>,
}

impl VolumeDetails {
    pub fn media(&self) -> Media {
        Media::from_seek_penalty(self.seek_penalty)
    }

    /// Whether Windows' optimiser has anything to do here: a fixed NTFS or
    /// ReFS drive. USB sticks, network drives and FAT drives are left alone.
    pub fn can_optimise(&self) -> Result<(), &'static str> {
        if self.kind != "Fixed" {
            return Err("Only drives inside the PC are optimised; USB sticks and network drives gain nothing from it.");
        }
        if !matches!(self.file_system.as_str(), "NTFS" | "ReFS") {
            return Err("Windows optimises NTFS and ReFS drives only.");
        }
        if self.read_only {
            return Err("The drive is read-only.");
        }
        Ok(())
    }

    /// One sentence on what optimising does on this drive.
    pub fn what_optimising_does(&self) -> &'static str {
        match self.media() {
            Media::Ssd => {
                "Tells the SSD which blocks are free (TRIM), so it keeps writing at full speed. Takes seconds to a few minutes; nothing is moved."
            }
            Media::Hdd => {
                "Moves the pieces of fragmented files together, so the disk reads them in one sweep. Can take from minutes to over an hour; you can keep working."
            }
            Media::Unknown => "Windows picks TRIM or defragmenting, whichever fits the drive.",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Optimised {
    pub time: Option<DateTime<Local>>,
    /// "retrim", "defragmentation", "boot optimization", "slab consolidation".
    pub what: String,
}

/// Every `<Data>` value of an event, in order, named or not.
fn data_values(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<Data") {
        rest = &rest[start + 5..];
        let Some(open_end) = rest.find('>') else { break };
        if rest[..open_end].ends_with('/') {
            out.push(String::new());
            rest = &rest[open_end + 1..];
            continue;
        }
        rest = &rest[open_end + 1..];
        let Some(close) = rest.find("</Data>") else { break };
        out.push(rest[..close].trim().to_string());
        rest = &rest[close + 7..];
    }
    out
}

/// Windows' optimiser writes event 258 ("The storage optimizer successfully
/// completed retrim on Local Disk (C:)") after each run. Returns the run if
/// the event is about `drive` ("C:").
pub fn parse_optimised(xml: &str, drive: &str) -> Option<Optimised> {
    let (id, time) = crate::boot::header(xml);
    if id != 258 || !xml.to_ascii_lowercase().contains("defrag") {
        return None;
    }
    let values = data_values(xml);
    let target = format!("({})", drive.trim_end_matches('\\').to_ascii_uppercase());
    if !values.iter().any(|v| v.to_ascii_uppercase().contains(&target)) {
        return None;
    }
    let what = values
        .iter()
        .find(|v| !v.contains('(') && !v.is_empty())
        .cloned()
        .unwrap_or_else(|| "optimization".into());
    Some(Optimised { time, what })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: u32, a: &str, b: &str) -> String {
        format!(
            r#"<Event><System><Provider Name="Microsoft-Windows-Defrag"/><EventID>{id}</EventID><TimeCreated SystemTime="2026-12-01T10:00:00.0000000Z"/></System><EventData><Data>{a}</Data><Data>{b}</Data></EventData></Event>"#
        )
    }

    #[test]
    fn optimiser_events_name_the_drive_and_what_was_done() {
        let e = event(258, "retrim", "Windows (C:)");
        let got = parse_optimised(&e, "C:").unwrap();
        assert_eq!(got.what, "retrim");
        assert!(got.time.is_some());
        assert!(parse_optimised(&e, "D:").is_none(), "another drive");
        assert!(parse_optimised(&event(257, "retrim", "(C:)"), "C:").is_none(), "another event");
        let named = r#"<Event><System><Provider Name="Microsoft-Windows-Defrag"/><EventID>258</EventID></System><EventData><Data Name="param1">defragmentation</Data><Data Name="param2">Data (e:)</Data></EventData></Event>"#;
        assert_eq!(parse_optimised(named, "E:").unwrap().what, "defragmentation");
    }

    #[test]
    fn only_fixed_ntfs_or_refs_drives_are_optimised() {
        let mut d = VolumeDetails {
            kind: "Fixed".into(),
            file_system: "NTFS".into(),
            ..Default::default()
        };
        assert!(d.can_optimise().is_ok());
        d.file_system = "exFAT".into();
        assert!(d.can_optimise().is_err());
        d.file_system = "ReFS".into();
        d.kind = "Removable".into();
        assert!(d.can_optimise().is_err());
    }

    #[test]
    fn seek_penalty_decides_the_kind() {
        assert_eq!(Media::from_seek_penalty(Some(false)), Media::Ssd);
        assert_eq!(Media::from_seek_penalty(Some(true)), Media::Hdd);
        assert_eq!(Media::from_seek_penalty(None), Media::Unknown);
        assert!(
            VolumeDetails {
                seek_penalty: Some(false),
                ..Default::default()
            }
            .what_optimising_does()
            .contains("TRIM")
        );
    }
}
