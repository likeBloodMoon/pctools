//! Whether the PC has Microsoft's 2023 Secure Boot certificates. The 2011
//! ones expired in June and October 2026: a PC without the new ones still
//! starts and installs Windows updates, but gets no more fixes for the
//! parts that run before Windows.
//!
//! Windows reports its progress in the registry, which anyone can read. As
//! administrator PC Tools also reads the firmware's own lists (db and KEK)
//! and looks for the certificates by name, which settles it.

use serde::Serialize;

/// The registry's account, under HKLM\SYSTEM\CurrentControlSet\Control\SecureBoot.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Servicing {
    /// "NotStarted", "InProgress" or "Updated".
    pub status: Option<String>,
    /// Non-zero when the last attempt failed.
    pub error: Option<u32>,
    /// 0: the new certificate isn't in db; 1: it is; 2: it is and the PC
    /// starts from the boot manager it signs.
    pub capable: Option<u32>,
}

/// Certificate names found in the firmware's lists, when they could be read.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Firmware {
    pub db: Vec<String>,
    pub kek: Vec<String>,
}

/// The names looked for, as they appear in each certificate's subject.
pub const WINDOWS_CA_2023: &str = "Windows UEFI CA 2023";
pub const KEK_2023: &str = "Microsoft Corporation KEK 2K CA 2023";
pub const UEFI_CA_2023: &str = "Microsoft UEFI CA 2023";
pub const OPTION_ROM_2023: &str = "Microsoft Option ROM UEFI CA 2023";
pub const WINDOWS_PCA_2011: &str = "Microsoft Windows Production PCA 2011";
pub const KEK_2011: &str = "Microsoft Corporation KEK CA 2011";
pub const UEFI_CA_2011: &str = "Microsoft Corporation UEFI CA 2011";

pub const DB_NAMES: &[&str] = &[WINDOWS_CA_2023, UEFI_CA_2023, OPTION_ROM_2023, WINDOWS_PCA_2011, UEFI_CA_2011];
pub const KEK_NAMES: &[&str] = &[KEK_2023, KEK_2011];

/// The names from `names` that occur in a firmware variable's raw bytes.
/// Certificates are stored as DER, where a subject's common name is plain
/// ASCII, so a byte search finds it without parsing X.509.
pub fn names_in(bytes: &[u8], names: &[&str]) -> Vec<String> {
    names
        .iter()
        .filter(|n| bytes.windows(n.len()).any(|w| w == n.as_bytes()))
        .map(|n| n.to_string())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum State {
    /// Secure Boot is off or the PC starts the old way (legacy BIOS).
    NotInUse,
    Updated,
    /// The Windows certificate is in, the rest is still to come.
    Partly(String),
    InProgress,
    /// Windows tried and the firmware refused; the code is the firmware's.
    Failed(u32),
    NotUpdated,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct SecureBootCerts {
    pub secure_boot: Option<bool>,
    pub servicing: Servicing,
    pub firmware: Option<Firmware>,
    pub state: State,
}

impl SecureBootCerts {
    pub fn new(secure_boot: Option<bool>, servicing: Servicing, firmware: Option<Firmware>) -> Self {
        let state = state(secure_boot, &servicing, firmware.as_ref());
        Self {
            secure_boot,
            servicing,
            firmware,
            state,
        }
    }

    pub fn sentence(&self) -> String {
        let how = if self.firmware.is_some() { " (read from the firmware)" } else { "" };
        match &self.state {
            State::NotInUse => "Secure Boot is off, so its certificates aren't in use.".into(),
            State::Updated => format!("Has Microsoft's 2023 certificates{how}."),
            State::Partly(what) => format!("Partly updated{how}: {what}"),
            State::InProgress => "Windows is putting the 2023 certificates in place; it finishes over the next restarts.".into(),
            State::Failed(code) => format!(
                "Windows couldn't add the 2023 certificates: the firmware answered 0x{code:08X}. A firmware (BIOS) update from the PC's maker usually fixes this."
            ),
            State::NotUpdated => format!(
                "Still on the 2011 certificates, which expired in 2026{how}. The PC starts normally but gets no more fixes for what runs before Windows."
            ),
            State::Unknown => "Windows doesn't report the certificate update on this PC.".into(),
        }
    }
}

fn state(secure_boot: Option<bool>, s: &Servicing, firmware: Option<&Firmware>) -> State {
    if secure_boot == Some(false) {
        return State::NotInUse;
    }
    if let Some(f) = firmware {
        let has = |list: &[String], name: &str| list.iter().any(|n| n == name);
        return match (has(&f.db, WINDOWS_CA_2023), has(&f.kek, KEK_2023)) {
            (true, true) => State::Updated,
            (true, false) => State::Partly("the new Windows certificate is in, the new key exchange key (KEK) isn't yet.".into()),
            (false, true) => State::Partly("the new key exchange key (KEK) is in, the new Windows certificate isn't yet.".into()),
            (false, false) => State::NotUpdated,
        };
    }
    if let Some(code) = s.error.filter(|c| *c != 0) {
        return State::Failed(code);
    }
    match (s.status.as_deref(), s.capable) {
        (Some("Updated"), _) | (_, Some(2)) => State::Updated,
        (_, Some(1)) => State::Partly("the new certificate is in, but the PC still starts from the old boot manager.".into()),
        (Some("InProgress"), _) => State::InProgress,
        (Some("NotStarted"), _) | (_, Some(0)) => State::NotUpdated,
        _ => State::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn servicing(status: Option<&str>, error: Option<u32>, capable: Option<u32>) -> Servicing {
        Servicing {
            status: status.map(String::from),
            error,
            capable,
        }
    }

    #[test]
    fn registry_states() {
        let s = |st, e, c| SecureBootCerts::new(Some(true), servicing(st, e, c), None).state;
        assert_eq!(s(Some("Updated"), None, None), State::Updated);
        assert_eq!(s(None, None, Some(2)), State::Updated);
        assert!(matches!(s(None, None, Some(1)), State::Partly(_)));
        assert_eq!(s(Some("InProgress"), Some(0), None), State::InProgress);
        assert_eq!(s(Some("InProgress"), Some(0x8007_0013), None), State::Failed(0x8007_0013));
        assert_eq!(s(Some("NotStarted"), None, None), State::NotUpdated);
        assert_eq!(s(None, None, None), State::Unknown);
        assert_eq!(
            SecureBootCerts::new(Some(false), servicing(Some("NotStarted"), None, None), None).state,
            State::NotInUse
        );
    }

    #[test]
    fn the_firmware_settles_it() {
        let mut der = b"\x30\x82\x05\x00...\x0c\x14".to_vec();
        der.extend_from_slice(WINDOWS_CA_2023.as_bytes());
        der.extend_from_slice(b"\x00\x01");
        der.extend_from_slice(WINDOWS_PCA_2011.as_bytes());
        let db = names_in(&der, DB_NAMES);
        assert_eq!(db, vec![WINDOWS_CA_2023.to_string(), WINDOWS_PCA_2011.to_string()]);
        let kek = names_in(KEK_2011.as_bytes(), KEK_NAMES);
        // The registry says done, the firmware says the KEK is still old.
        let c = SecureBootCerts::new(Some(true), servicing(Some("Updated"), None, None), Some(Firmware { db, kek }));
        assert!(matches!(c.state, State::Partly(_)), "{:?}", c.state);
        assert!(c.sentence().contains("read from the firmware"));
        let none = SecureBootCerts::new(Some(true), Servicing::default(), Some(Firmware::default()));
        assert_eq!(none.state, State::NotUpdated);
    }
}
