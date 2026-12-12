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

use pctools_core::guide::{WifiReading, parse_disconnect};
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
    let Some(interface) = r.status.as_ref().map(|s| s.interface.clone()) else {
        return r;
    };
    power(&mut r);
    // The WLAN API names the interface; the adapter list gives its GUID,
    // which leads to the device and its driver.
    match adapters.iter().find(|a| a.kind == AdapterKind::WiFi && a.description == interface) {
        Some(a) => device(&a.id, &mut r),
        None => r
            .notes
            .push("The Wi-Fi adapter couldn't be matched to its device, so its driver wasn't read.".into()),
    }
    let ms = u64::from(days) * 86_400_000;
    match eventlog::query(
        "Microsoft-Windows-WLAN-AutoConfig/Operational",
        &format!(
            "*[System[Provider[@Name='Microsoft-Windows-WLAN-AutoConfig'] and EventID=8003 and TimeCreated[timediff(@SystemTime) <= {ms}]]]"
        ),
        MAX_DISCONNECTS,
    ) {
        Ok(events) => {
            if events.len() >= MAX_DISCONNECTS {
                note(&mut r.notes, format!("Only the newest {MAX_DISCONNECTS} disconnects were read."));
            }
            r.disconnects = Some(events.iter().filter_map(|x| parse_disconnect(x)).collect());
        }
        Err(e) => note(&mut r.notes, format!("Windows' Wi-Fi log couldn't be read: {e:#}")),
    }
    match eventlog::query(
        "System",
        &format!(
            "*[System[Provider[@Name='Microsoft-Windows-Power-Troubleshooter'] and EventID=1 and TimeCreated[timediff(@SystemTime) <= {ms}]]]"
        ),
        1000,
    ) {
        Ok(events) => r.wakes = Some(events.iter().filter_map(|x| pctools_core::sleep::parse_wake(x)).collect()),
        Err(e) => note(&mut r.notes, format!("The sleep history couldn't be read: {e:#}")),
    }
    r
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

/// The adapter's driver and Windows' problem code for it, through the
/// device instance ID that the adapter's GUID leads to.
fn device(guid: &str, r: &mut WifiReading) {
    let id = query_in::<NetworkAdapter>(
        "ROOT\\CIMV2",
        &format!("SELECT PNPDeviceID FROM Win32_NetworkAdapter WHERE GUID = '{}'", wql(guid)),
    )
    .map(|rows| rows.into_iter().find_map(|a| a.pnp_device_id));
    let id = match id {
        Ok(Some(id)) => id,
        Ok(None) => {
            r.notes
                .push("Windows didn't say which device the Wi-Fi adapter is, so its driver wasn't read.".into());
            return;
        }
        Err(e) => {
            note(&mut r.notes, format!("The Wi-Fi adapter's device couldn't be read: {e:#}"));
            return;
        }
    };
    match super::device_driver(&id) {
        Ok(d) => r.driver = d,
        Err(e) => note(&mut r.notes, format!("The Wi-Fi adapter's driver couldn't be read: {e:#}")),
    }
    match query_in::<PnpEntity>(
        "ROOT\\CIMV2",
        &format!("SELECT ConfigManagerErrorCode FROM Win32_PnPEntity WHERE DeviceID = '{}'", wql(&id)),
    ) {
        Ok(rows) => r.problem = rows.into_iter().find_map(|d| d.config_manager_error_code),
        Err(e) => note(&mut r.notes, format!("The Wi-Fi adapter's state couldn't be read: {e:#}")),
    }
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

    /// Any adapter will do to follow the way from its GUID to its device:
    /// CI runners have a wired one and no Wi-Fi.
    #[test]
    fn an_adapter_leads_to_its_driver_and_state() {
        let adapters = super::super::WindowsNet.adapters().expect("adapters");
        let a = adapters
            .iter()
            .find(|a| a.up && a.kind != AdapterKind::Loopback)
            .expect("an adapter that is up");
        let mut r = WifiReading::default();
        device(&a.id, &mut r);
        println!(
            "{} ({}): {:?}, problem {:?}, notes {:?}",
            a.description, a.id, r.driver, r.problem, r.notes
        );
        assert!(r.notes.is_empty(), "{:?}", r.notes);
        assert_eq!(r.problem, Some(0));
        assert!(r.driver.is_some_and(|d| !d.device.is_empty()));
    }
}
