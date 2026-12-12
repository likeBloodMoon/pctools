//! What the Wi-Fi drops guide reads: whether there is Wi-Fi at all, the
//! power plan's Wi-Fi setting, the adapter's driver and state, and the
//! disconnects and returns from sleep Windows logged. Read-only; when a
//! part can't be read, the reason goes into the notes.

use serde::Deserialize;
use windows::Win32::Foundation::{ERROR_SUCCESS, HLOCAL, LocalFree};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, PowerGetActiveScheme, PowerReadACValueIndex, PowerReadDCValueIndex, SYSTEM_POWER_STATUS,
};
use windows::core::GUID;

use pctools_core::drivers::Driver;
use pctools_core::guide::{WifiReading, parse_disconnect, parse_standby};
use pctools_core::net::{AdapterKind, NetProbe};

use super::{eventlog, query_in, wql};

/// The power plan's "Wireless Adapter Settings" group and its "Power Saving
/// Mode" setting, as Microsoft gives them for powercfg (KB 928152).
const WIRELESS_SUBGROUP: GUID = GUID::from_u128(0x19cbb8fa_5279_450e_9fac_8a3d5fedd0c1);
const POWER_SAVING_MODE: GUID = GUID::from_u128(0x12bbebe6_58d6_4636_95bb_3217ef867c1a);

/// A week of disconnects is rarely more than a few hundred; past this
/// many only the newest are read, and a note says so.
const MAX_DISCONNECTS: usize = 5000;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NetworkAdapter {
    #[serde(rename = "PNPDeviceID")]
    pnp_device_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct PnpEntity {
    config_manager_error_code: Option<u32>,
}

pub fn wifi_reading(days: u32) -> WifiReading {
    let mut r = WifiReading {
        days,
        ..Default::default()
    };
    // The WLAN API answers nothing without its service, so an adapter in
    // Windows' own list tells "no Wi-Fi" from "Wi-Fi that isn't answering".
    let adapters = match super::WindowsNet.adapters() {
        Ok(a) => a,
        Err(e) => {
            note(&mut r.notes, format!("The network adapters couldn't be listed: {e:#}"));
            Vec::new()
        }
    };
    r.adapter_listed = adapters.iter().any(|a| a.kind == AdapterKind::WiFi);
    r.connected_by = pctools_core::net::primary_adapter(&adapters).map(|a| a.kind);
    r.status = match super::wifi_status() {
        Ok(s) => s,
        Err(e) => {
            note(&mut r.notes, format!("Wi-Fi couldn't be read: {e:#}"));
            None
        }
    };
    let Some(guid) = r.status.as_ref().map(|s| s.guid.clone()) else {
        return r;
    };
    power(&mut r);
    // The WLAN API gives the interface's GUID, the adapter list the same
    // GUID as its name, which leads to the device and its driver.
    let same = |id: &str| id.trim_matches(['{', '}']).eq_ignore_ascii_case(guid.trim_matches(['{', '}']));
    match adapters.iter().find(|a| same(&a.id)) {
        Some(a) => {
            let (driver, problem, notes) = adapter_device(&a.id);
            (r.driver, r.problem) = (driver, problem);
            r.notes.extend(notes);
        }
        None => r
            .notes
            .push("The Wi-Fi adapter couldn't be matched to its device, so its driver wasn't read.".into()),
    }
    disconnects(&mut r);
    let ms = u64::from(days) * 86_400_000;
    // Sleep from Power-Troubleshooter event 1, Modern Standby from
    // Kernel-Power event 507; both in the System log.
    let sleep = eventlog::query(
        "System",
        &format!(
            "*[System[Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and EventID=1 and TimeCreated[timediff(@SystemTime) <= {ms}]]]"
        ),
        1000,
    );
    let standby = eventlog::query(
        "System",
        &format!(
            "*[System[Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=507 and TimeCreated[timediff(@SystemTime) <= {ms}]]]"
        ),
        5000,
    );
    match (sleep, standby) {
        (Ok(sleep), Ok(standby)) => {
            let mut wakes: Vec<_> = sleep.iter().filter_map(|x| pctools_core::sleep::parse_wake(x)).collect();
            wakes.extend(standby.iter().filter_map(|x| parse_standby(x)));
            r.wakes = Some(wakes);
        }
        (Err(e), _) | (_, Err(e)) => note(&mut r.notes, format!("The sleep history couldn't be read: {e:#}")),
    }
    r
}

/// Disconnects over the days asked for, with how far back the log goes,
/// so a count covers only what the log holds. A log that is turned off or
/// can't be read leaves them uncounted.
fn disconnects(r: &mut WifiReading) {
    const LOG: &str = "Microsoft-Windows-WLAN-AutoConfig/Operational";
    match eventlog::enabled(LOG) {
        Ok(true) => {}
        Ok(false) => {
            note(
                &mut r.notes,
                "Windows' Wi-Fi log is turned off, so disconnects couldn't be counted".into(),
            );
            return;
        }
        Err(e) => {
            note(&mut r.notes, format!("Windows' Wi-Fi log couldn't be read: {e:#}"));
            return;
        }
    }
    let oldest = match eventlog::oldest(LOG) {
        Ok(x) => x.and_then(|x| pctools_core::boot::header(&x).1),
        Err(e) => {
            note(
                &mut r.notes,
                format!("How far back Windows' Wi-Fi log goes couldn't be read: {e:#}"),
            );
            return;
        }
    };
    let ms = u64::from(r.days) * 86_400_000;
    match eventlog::query(
        LOG,
        &format!(
            "*[System[Provider[@Name='Microsoft-Windows-WLAN-AutoConfig'] and EventID=8003 and TimeCreated[timediff(@SystemTime) <= {ms}]]]"
        ),
        MAX_DISCONNECTS,
    ) {
        Ok(events) => {
            let all: Vec<_> = events.iter().filter_map(|x| parse_disconnect(x)).collect();
            r.log_oldest = oldest;
            // Past the limit, the count covers only the newest ones.
            r.read_limit = (events.len() >= MAX_DISCONNECTS).then_some(MAX_DISCONNECTS);
            r.disconnects = Some(all);
        }
        Err(e) => note(&mut r.notes, format!("Windows' Wi-Fi log couldn't be read: {e:#}")),
    }
}

/// The plan's Wi-Fi power saving for both power sources, and whether
/// there is a battery for the second to matter.
fn power(r: &mut WifiReading) {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: a plain out-structure.
    if unsafe { GetSystemPowerStatus(&mut status) }.is_ok() {
        // 128 is "no system battery", 255 "unknown"; the rest are bits.
        r.battery = match status.BatteryFlag {
            255 => None,
            f => Some(f & 128 == 0),
        };
    }
    let mut active: *mut GUID = std::ptr::null_mut();
    // SAFETY: Windows allocates the GUID; it is copied, then freed with
    // LocalFree as the documentation says.
    let scheme = unsafe {
        if PowerGetActiveScheme(None, &mut active) != ERROR_SUCCESS || active.is_null() {
            r.notes.push("The power plan's Wi-Fi setting couldn't be read.".into());
            return;
        }
        let guid = *active;
        let _ = LocalFree(Some(HLOCAL(active.cast())));
        guid
    };
    let (mut ac, mut dc) = (0u32, 0u32);
    // SAFETY: the GUIDs live for the calls; each index is written only
    // when the call succeeds, which is checked before it is used.
    unsafe {
        if PowerReadACValueIndex(None, Some(&scheme), Some(&WIRELESS_SUBGROUP), Some(&POWER_SAVING_MODE), &mut ac) == ERROR_SUCCESS {
            r.power_saving_ac = Some(ac);
        }
        if PowerReadDCValueIndex(None, Some(&scheme), Some(&WIRELESS_SUBGROUP), Some(&POWER_SAVING_MODE), &mut dc) == ERROR_SUCCESS.0 {
            r.power_saving_dc = Some(dc);
        }
    }
    if r.power_saving_ac.is_none() && r.power_saving_dc.is_none() {
        r.notes.push("The power plan's Wi-Fi setting couldn't be read.".into());
    }
}

/// A network adapter's driver and Windows' problem code for it, through
/// the device instance ID its GUID leads to, and notes on what couldn't
/// be read.
pub(crate) fn adapter_device(guid: &str) -> (Option<Driver>, Option<u32>, Vec<String>) {
    let mut notes = Vec::new();
    let id = query_in::<NetworkAdapter>(
        "ROOT\\CIMV2",
        &format!("SELECT PNPDeviceID FROM Win32_NetworkAdapter WHERE GUID = '{}'", wql(guid)),
    )
    .map(|rows| rows.into_iter().find_map(|a| a.pnp_device_id));
    let id = match id {
        Ok(Some(id)) => id,
        Ok(None) => {
            notes.push("Windows didn't say which device the Wi-Fi adapter is, so its driver wasn't read.".into());
            return (None, None, notes);
        }
        Err(e) => {
            note(&mut notes, format!("The Wi-Fi adapter's device couldn't be read: {e:#}"));
            return (None, None, notes);
        }
    };
    let driver = super::device_driver(&id).unwrap_or_else(|e| {
        note(&mut notes, format!("The Wi-Fi adapter's driver couldn't be read: {e:#}"));
        None
    });
    let problem = match query_in::<PnpEntity>(
        "ROOT\\CIMV2",
        &format!("SELECT ConfigManagerErrorCode FROM Win32_PnPEntity WHERE DeviceID = '{}'", wql(&id)),
    ) {
        Ok(rows) => rows.into_iter().find_map(|d| d.config_manager_error_code),
        Err(e) => {
            note(&mut notes, format!("The Wi-Fi adapter's state couldn't be read: {e:#}"));
            None
        }
    };
    (driver, problem, notes)
}

/// Adds a sentence to the notes, ending it with a full stop once.
fn note(notes: &mut Vec<String>, text: String) {
    let stop = if text.ends_with('.') { "" } else { "." };
    notes.push(format!("{text}{stop}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_ids_are_quoted_for_wql() {
        assert_eq!(
            wql(r"PCI\VEN_8086&DEV_A0F0\3&11583659&0&A3"),
            r"PCI\\VEN_8086&DEV_A0F0\\3&11583659&0&A3"
        );
        assert_eq!(wql("it's"), r"it\'s");
    }

    /// The way from an adapter's GUID to its device, on the adapter the PC
    /// is connected through: CI runners have no Wi-Fi to try it on.
    #[test]
    fn an_adapter_leads_to_its_driver_and_state() {
        let adapters = super::super::WindowsNet.adapters().expect("adapters");
        let Some(a) = pctools_core::net::primary_adapter(&adapters) else {
            println!("not connected, nothing to follow");
            return;
        };
        let (driver, problem, notes) = adapter_device(&a.id);
        println!("{} ({}): {driver:?}, problem {problem:?}, notes {notes:?}", a.description, a.id);
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(problem, Some(0));
        assert!(driver.is_some_and(|d| !d.device.is_empty()));
    }
}
