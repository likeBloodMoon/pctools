//! Defender, Security Center products, firewall, BitLocker, UAC, SmartScreen
//! and a pending restart. Read-only, always: there is deliberately no
//! counterpart anywhere in PC Tools that changes any of these.
//!
//! Each part is best-effort. A Home edition has no BitLocker, a server has no
//! Security Center, and a missing part must not hide the others.

use anyhow::Result;
use serde::Deserialize;

use pctools_core::model::{BitLockerVolume, DefenderStatus, FirewallProfile, SecurityStatus};

use crate::codes;

use super::{query_in, reg};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct MpComputerStatus {
    real_time_protection_enabled: Option<bool>,
    antivirus_enabled: Option<bool>,
    antivirus_signature_age: Option<u32>,
    antivirus_signature_version: Option<String>,
}

#[derive(Deserialize)]
struct SecurityCenterProduct {
    #[serde(rename = "displayName")]
    display_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EncryptableVolume {
    drive_letter: Option<String>,
    protection_status: Option<u32>,
}

pub fn security_status() -> Result<SecurityStatus> {
    let defender = query_in::<MpComputerStatus>(
        "ROOT\\Microsoft\\Windows\\Defender",
        "SELECT RealTimeProtectionEnabled, AntivirusEnabled, AntivirusSignatureAge, AntivirusSignatureVersion FROM MSFT_MpComputerStatus",
    )
    .ok()
    .and_then(|v| v.into_iter().next())
    .map(|s| DefenderStatus {
        real_time_protection: s.real_time_protection_enabled.unwrap_or(false),
        antivirus_enabled: s.antivirus_enabled.unwrap_or(false),
        signature_age_days: s.antivirus_signature_age,
        signature_version: s.antivirus_signature_version.unwrap_or_default(),
    });

    let products = |class: &str| -> Vec<String> {
        query_in::<SecurityCenterProduct>("ROOT\\SecurityCenter2", &format!("SELECT displayName FROM {class}"))
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.display_name)
            .collect()
    };

    // Needs admin. `None` means "could not tell", which is not a finding.
    let bitlocker = query_in::<EncryptableVolume>(
        "ROOT\\CIMV2\\Security\\MicrosoftVolumeEncryption",
        "SELECT DriveLetter, ProtectionStatus FROM Win32_EncryptableVolume",
    )
    .ok()
    .map(|volumes| {
        volumes
            .into_iter()
            .filter_map(|v| {
                Some(BitLockerVolume {
                    mount_point: v.drive_letter?,
                    protection_status: codes::bitlocker_protection(v.protection_status.unwrap_or(2)).into(),
                })
            })
            .collect()
    });

    let hklm = reg::hklm();
    let uac_enabled = reg::dword(&hklm, "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System", "EnableLUA").map(|v| v == 1);

    let smart_screen = codes::smart_screen(
        reg::dword(&hklm, "SOFTWARE\\Policies\\Microsoft\\Windows\\System", "EnableSmartScreen"),
        reg::string(
            &hklm,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Explorer",
            "SmartScreenEnabled",
        )
        .as_deref(),
    );

    let reboot_pending = [
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Component Based Servicing\\RebootPending",
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired",
    ]
    .iter()
    .any(|key| reg::key_exists(&hklm, key));

    let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());

    Ok(SecurityStatus {
        defender,
        antivirus_products: products("AntiVirusProduct"),
        firewall_products: products("FirewallProduct"),
        firewall: firewall_profiles(),
        bitlocker,
        uac_enabled,
        smart_screen,
        reboot_pending,
        findings: Vec::new(),
        grade: String::new(),
    }
    .assess(&system_drive))
}

/// Firewall state from the registry, with group policy taking precedence
/// over the local setting, which is how Windows itself resolves it.
fn firewall_profiles() -> Vec<FirewallProfile> {
    let hklm = reg::hklm();
    let local = "SYSTEM\\CurrentControlSet\\Services\\SharedAccess\\Parameters\\FirewallPolicy";
    let policy = "SOFTWARE\\Policies\\Microsoft\\WindowsFirewall";
    // (display name, local key, policy keys)
    let profiles = [
        ("Domain", "DomainProfile", &["DomainProfile"][..]),
        ("Private", "StandardProfile", &["PrivateProfile", "StandardProfile"][..]),
        ("Public", "PublicProfile", &["PublicProfile"][..]),
    ];

    profiles
        .iter()
        .filter_map(|(name, local_key, policy_keys)| {
            let from_policy = policy_keys
                .iter()
                .find_map(|k| reg::dword(&hklm, &format!("{policy}\\{k}"), "EnableFirewall"));
            let enabled = match from_policy {
                Some(v) => Some(v == 1),
                None => reg::dword(&hklm, &format!("{local}\\{local_key}"), "EnableFirewall").map(|v| v == 1),
            }?;
            Some(FirewallProfile {
                name: (*name).into(),
                enabled,
                from_policy: from_policy.is_some(),
            })
        })
        .collect()
}
