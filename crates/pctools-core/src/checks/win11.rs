//! Can this Windows 10 PC take Windows 11? Windows' own compatibility
//! appraiser leaves its verdict in the registry; PC Tools reads that, and
//! checks the parts it can see itself: TPM 2.0, UEFI with Secure Boot,
//! 4 GB of memory and a 64 GB system drive.

use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Win11 {
    /// The appraiser's verdict for the newest version it judged: its key
    /// ("GE25H2"), "Green"/"Yellow"/"Red", and its reasons when red.
    pub appraiser: Option<(String, String, Vec<String>)>,
    /// "2.0, 0, 1.38": the TPM's SpecVersion; None when unreadable (admin).
    pub tpm: Option<String>,
    pub uefi: Option<bool>,
    pub secure_boot: Option<bool>,
    pub memory: u64,
    pub system_drive: u64,
}

/// The appraiser's reason codes, in words.
pub fn reason(code: &str) -> String {
    let c = code.to_ascii_lowercase();
    let words = if c.starts_with("cpu") {
        "the processor isn't on Windows 11's list"
    } else if c.contains("tpm") {
        "no TPM 2.0"
    } else if c.contains("secureboot") || c.contains("uefi") {
        "Secure Boot or UEFI is missing"
    } else if c.contains("memory") || c == "ram" {
        "less than 4 GB of memory"
    } else if c.contains("systemdrive") || c.contains("disk") || c.contains("storage") {
        "the system drive is too small"
    } else if c.contains("dx") || c.contains("wddm") || c.contains("graphics") {
        "the graphics driver is too old"
    } else {
        return code.to_string();
    };
    words.to_string()
}

/// Splits the appraiser's RedReason ("CpuFms TPM UefiSecureBoot"); "None"
/// and empty mean none.
pub fn reasons(red_reason: &str) -> Vec<String> {
    red_reason
        .split([' ', ',', ';', '|'])
        .map(str::trim)
        .filter(|r| !r.is_empty() && !r.eq_ignore_ascii_case("none"))
        .map(reason)
        .collect()
}

/// Of the appraiser keys present, the one for the newest Windows version:
/// GE (Germanium, 24H2 on) over NI (22H2, 23H2) over CO (21H2), then by
/// the version after the prefix.
pub fn newest_key<'a>(keys: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let rank = |k: &str| {
        let family = match k.get(..2).map(|p| p.to_ascii_uppercase()) {
            Some(p) if p == "GE" => 3,
            Some(p) if p == "NI" => 2,
            Some(p) if p == "CO" => 1,
            _ => 0,
        };
        (family, k.get(2..).unwrap_or("").to_ascii_uppercase())
    };
    keys.into_iter().filter(|k| k.len() >= 4).max_by_key(|k| rank(k))
}

impl Win11 {
    /// What stands in the way, from the appraiser and PC Tools' own look;
    /// empty when nothing does.
    pub fn blockers(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some((_, verdict, why)) = &self.appraiser
            && verdict.eq_ignore_ascii_case("red")
        {
            out.extend(why.iter().cloned());
        }
        let mut add = |text: &str| {
            if !out.iter().any(|o| o == text) {
                out.push(text.to_string());
            }
        };
        if self.tpm.as_deref().is_some_and(|v| !v.trim_start().starts_with('2')) {
            add("no TPM 2.0");
        }
        if self.uefi == Some(false) {
            add("Secure Boot or UEFI is missing");
        }
        if self.memory > 0 && self.memory < 3_900_000_000 {
            add("less than 4 GB of memory");
        }
        if self.system_drive > 0 && self.system_drive < 64_000_000_000 {
            add("the system drive is too small");
        }
        out
    }

    pub fn sentence(&self) -> String {
        let b = self.blockers();
        if !b.is_empty() {
            return format!("Can't take Windows 11: {}.", b.join(", "));
        }
        match &self.appraiser {
            Some((_, v, _)) if v.eq_ignore_ascii_case("green") || v.eq_ignore_ascii_case("yellow") => {
                "Windows says this PC can take Windows 11. It is free: Settings, Windows Update.".into()
            }
            _ => "Nothing PC Tools can see stands in the way; Windows hasn't given its own verdict yet. The PC Health Check app gives it."
                .into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appraiser_and_own_checks() {
        assert_eq!(
            reasons("CpuFms TPM UefiSecureBoot"),
            [
                "the processor isn't on Windows 11's list",
                "no TPM 2.0",
                "Secure Boot or UEFI is missing"
            ]
        );
        assert!(reasons("None").is_empty());
        assert_eq!(newest_key(["CO21H2", "NI23H2", "GE24H2", "GE25H2", "x"]), Some("GE25H2"));
        let w = Win11 {
            appraiser: Some(("GE25H2".into(), "Red".into(), reasons("CpuFms TPM"))),
            tpm: Some("1.2, 2, 3".into()),
            uefi: Some(true),
            secure_boot: Some(true),
            memory: 8 << 30,
            system_drive: 256 << 30,
        };
        assert_eq!(w.blockers(), ["the processor isn't on Windows 11's list", "no TPM 2.0"]);
        let ok = Win11 {
            appraiser: Some(("GE25H2".into(), "Green".into(), vec![])),
            tpm: Some("2.0, 0, 1.38".into()),
            memory: 8 << 30,
            system_drive: 256 << 30,
            ..Default::default()
        };
        assert!(ok.blockers().is_empty());
        assert!(ok.sentence().starts_with("Windows says this PC can take Windows 11"));
    }
}
