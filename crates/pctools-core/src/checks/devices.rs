//! Devices with a problem: the ones Device Manager marks with a yellow
//! triangle, with Windows' error code explained in plain words.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemDevice {
    pub name: String,
    /// Device Manager's group: "Display", "USB", "Net"…
    pub class: String,
    /// Windows' ConfigManagerErrorCode, the "Code 43" in Device Manager.
    pub code: u32,
    pub device_id: String,
}

/// Is this code something to fix, or a state someone chose?
pub fn needs_attention(code: u32) -> bool {
    !matches!(code, 0 | 14 | 21 | 22 | 29 | 45 | 47)
}

/// What a code means and what usually fixes it.
pub fn explain(code: u32) -> &'static str {
    match code {
        1 => "It isn't set up correctly. Reinstall or update its driver.",
        3 => "Its driver may be damaged, or Windows is short of memory. Update or reinstall the driver.",
        10 => "It can't start. Usually the driver: update it from the maker, or roll back a recent update.",
        12 => "It can't get the resources it needs. Disable another device or update the firmware (BIOS).",
        14 => "It works after a restart.",
        18 => "Its driver needs installing again.",
        19 => "Its settings in the registry are damaged. Uninstall it in Device Manager and restart.",
        21 => "Windows is removing it.",
        22 => "It was disabled in Device Manager.",
        24 => "It isn't there, isn't working, or has no driver.",
        28 => "It has no driver. Install one from the maker, or let Windows Update find it.",
        29 => "It is switched off in the firmware (BIOS) settings.",
        31 => "Windows can't load its driver. Update or reinstall the driver.",
        32 => "Its driver is set not to start.",
        37 => "Its driver failed to start. Update or reinstall it.",
        39 => "Its driver is missing or damaged. Reinstall it.",
        40 => "Its driver's registry entry is missing or wrong. Reinstall the driver.",
        41 => "The driver loaded but can't find the device. Check it is connected, then reinstall the driver.",
        43 => "Windows stopped it because it reported a problem. Often the driver or a loose connection: reconnect it, update the driver.",
        45 => "It isn't connected right now.",
        47 => "It was prepared for safe removal. Unplug it and plug it back in.",
        48 => "Its driver is blocked because it is known to cause problems. Get a newer driver from the maker.",
        49 => "The registry is too large for more devices. Remove devices you no longer use.",
        52 => "Windows can't check its driver's signature. Get a signed driver from the maker.",
        _ => "Windows reports a problem with it. Updating or reinstalling its driver fixes most of these.",
    }
}

/// The devices worth showing, most serious first; disconnected ones left out.
pub fn worth_showing(mut devices: Vec<ProblemDevice>) -> Vec<ProblemDevice> {
    devices.retain(|d| d.code != 0 && d.code != 45);
    devices.sort_by_key(|d| (!needs_attention(d.code), d.class.clone(), d.name.clone()));
    devices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(name: &str, code: u32) -> ProblemDevice {
        ProblemDevice {
            name: name.into(),
            class: "USB".into(),
            code,
            device_id: String::new(),
        }
    }

    #[test]
    fn sorting_and_filtering() {
        let list = worth_showing(vec![d("Disabled pad", 22), d("Gone", 45), d("Broken", 43), d("Fine", 0)]);
        let names: Vec<_> = list.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["Broken", "Disabled pad"]);
        assert!(needs_attention(43) && !needs_attention(22));
        assert!(explain(43).contains("reported a problem"));
        assert!(explain(9999).contains("driver"));
    }
}
