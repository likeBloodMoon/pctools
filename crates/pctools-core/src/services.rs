//! Optional Windows services that can be switched off, and the ones that
//! never may be.
//!
//! Only services on the list below can be changed, each with what it does
//! and what stops working without it. The first change saves the original
//! start type in `services-backup.json`, and "Restore" puts it back.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartType {
    Automatic,
    AutomaticDelayed,
    Manual,
    Disabled,
}

impl StartType {
    pub fn label(self) -> &'static str {
        match self {
            StartType::Automatic => "Automatic",
            StartType::AutomaticDelayed => "Automatic (delayed)",
            StartType::Manual => "Manual",
            StartType::Disabled => "Disabled",
        }
    }
}

#[derive(Debug)]
pub struct OptionalService {
    pub id: &'static str,
    pub title: &'static str,
    /// Service names; one switch can cover a family (the Xbox services).
    pub names: &'static [&'static str],
    pub what: &'static str,
    /// What stops working when it is disabled.
    pub cost: &'static str,
}

pub const OPTIONAL: &[OptionalService] = &[
    OptionalService {
        id: "telemetry",
        title: "Connected User Experiences and Telemetry",
        names: &["DiagTrack"],
        what: "Collects and sends diagnostic data to Microsoft.",
        cost: "Nothing you will notice. Windows Update and the Store keep working.",
    },
    OptionalService {
        id: "error-reporting",
        title: "Windows Error Reporting",
        names: &["WerSvc"],
        what: "Sends crash reports to Microsoft.",
        cost: "Crash reports are no longer sent. The event log and PC Tools' crash history still record crashes.",
    },
    OptionalService {
        id: "search-indexing",
        title: "Windows Search indexing",
        names: &["WSearch"],
        what: "Keeps an index of your files so search finds them instantly.",
        cost: "Searching file contents in Explorer and Outlook becomes slow. App and settings search in Start still works.",
    },
    OptionalService {
        id: "sysmain",
        title: "SysMain (Superfetch)",
        names: &["SysMain"],
        what: "Preloads apps you use often into spare memory.",
        cost: "Apps can start a little slower, mostly noticeable on hard disks rather than SSDs.",
    },
    OptionalService {
        id: "print-spooler",
        title: "Print Spooler",
        names: &["Spooler"],
        what: "Sends documents to printers.",
        cost: "No printing at all, including \"Microsoft Print to PDF\". Only for PCs that never print.",
    },
    OptionalService {
        id: "fax",
        title: "Fax",
        names: &["Fax"],
        what: "Sends and receives faxes through a fax modem.",
        cost: "Faxing from Windows.",
    },
    OptionalService {
        id: "maps",
        title: "Downloaded Maps Manager",
        names: &["MapsBroker"],
        what: "Updates offline maps for the Maps app.",
        cost: "Offline maps stop updating.",
    },
    OptionalService {
        id: "geolocation",
        title: "Geolocation",
        names: &["lfsvc"],
        what: "Tells apps where the PC is.",
        cost: "Location for every app, Find My Device, and the Wi-Fi scan on PC Tools' Network page.",
    },
    OptionalService {
        id: "xbox",
        title: "Xbox services",
        names: &["XblAuthManager", "XblGameSave", "XboxNetApiSvc", "XboxGipSvc"],
        what: "Xbox sign-in, cloud saves, Xbox Live networking and Xbox accessory settings.",
        cost: "Game Pass and Microsoft Store games that use Xbox sign-in or cloud saves, and updates for Xbox controllers.",
    },
    OptionalService {
        id: "parental-controls",
        title: "Parental Controls",
        names: &["WpcMonSvc"],
        what: "Enforces Microsoft Family Safety limits.",
        cost: "Family Safety screen-time and content limits on this PC.",
    },
    OptionalService {
        id: "retail-demo",
        title: "Retail Demo",
        names: &["RetailDemo"],
        what: "Runs the shop display mode.",
        cost: "Nothing outside a shop.",
    },
    OptionalService {
        id: "insider",
        title: "Windows Insider Service",
        names: &["wisvc"],
        what: "Runs Windows Insider preview builds.",
        cost: "Joining or staying in the Insider programme.",
    },
];

/// Services no switch in PC Tools may ever touch: security, updates,
/// networking, sign-in, audio, and the plumbing everything else needs.
pub const NEVER: &[&str] = &[
    "WinDefend",
    "WdNisSvc",
    "Sense",
    "SecurityHealthService",
    "wscsvc",
    "mpssvc",
    "BFE",
    "SgrmBroker",
    "wuauserv",
    "WaaSMedicSvc",
    "UsoSvc",
    "BITS",
    "DoSvc",
    "TrustedInstaller",
    "CryptSvc",
    "KeyIso",
    "VaultSvc",
    "SamSs",
    "Netlogon",
    "RpcSs",
    "RpcEptMapper",
    "DcomLaunch",
    "LSM",
    "Power",
    "PlugPlay",
    "EventLog",
    "Winmgmt",
    "Schedule",
    "ProfSvc",
    "gpsvc",
    "Themes",
    "AudioSrv",
    "AudioEndpointBuilder",
    "Dhcp",
    "Dnscache",
    "nsi",
    "NlaSvc",
    "netprofm",
    "LanmanWorkstation",
    "WlanSvc",
    "Wcmsvc",
    "iphlpsvc",
    "AppXSvc",
    "ClipSVC",
    "StateRepository",
    "msiserver",
    "sppsvc",
    "TokenBroker",
    "wlidsvc",
    "TabletInputService",
    "TextInputManagementService",
    "WbioSrvc",
    "EFS",
    "BDESVC",
    "TimeBrokerSvc",
    "SystemEventsBroker",
    "CoreMessagingRegistrar",
    "BrokerInfrastructure",
    "UserManager",
    "camsvc",
    "DeviceInstall",
    "DispBrokerDesktopSvc",
];

pub fn find(id: &str) -> Option<&'static OptionalService> {
    OPTIONAL.iter().find(|s| s.id.eq_ignore_ascii_case(id))
}

/// Original start types by service name, as first seen by PC Tools.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServiceBackups(pub BTreeMap<String, StartType>);

impl ServiceBackups {
    pub fn default_path() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("PCTools")
            .join("services-backup.json")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_allowlist_never_meets_the_refusal_list() {
        let mut ids = std::collections::BTreeSet::new();
        for s in OPTIONAL {
            assert!(ids.insert(s.id), "duplicate {}", s.id);
            for n in s.names {
                assert!(!NEVER.iter().any(|x| x.eq_ignore_ascii_case(n)), "{n} is on both lists");
            }
            assert!(!s.cost.is_empty() && !s.what.is_empty());
        }
        assert_eq!(find("XBOX").unwrap().names.len(), 4);
    }

    #[test]
    fn backups_round_trip() {
        let path = std::env::temp_dir().join(format!("pctools-svc-{}.json", std::process::id()));
        let mut b = ServiceBackups::default();
        b.0.insert("DiagTrack".into(), StartType::AutomaticDelayed);
        b.save(&path).unwrap();
        assert_eq!(ServiceBackups::load(&path).0, b.0);
        std::fs::remove_file(path).unwrap();
    }
}
