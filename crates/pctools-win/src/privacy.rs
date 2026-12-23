//! Reads what [`pctools_core::privacy`] shows: Windows' record of camera,
//! microphone and location use, and each browser's extensions.

use pctools_core::privacy::{self, Overview};

/// Where each Chromium browser keeps its profiles, under LocalAppData, or
/// Roaming for Opera.
const CHROMIUM: [(&str, &str, &str); 7] = [
    ("Chrome", "LOCALAPPDATA", "Google/Chrome/User Data"),
    ("Edge", "LOCALAPPDATA", "Microsoft/Edge/User Data"),
    ("Brave", "LOCALAPPDATA", "BraveSoftware/Brave-Browser/User Data"),
    ("Vivaldi", "LOCALAPPDATA", "Vivaldi/User Data"),
    ("Chromium", "LOCALAPPDATA", "Chromium/User Data"),
    ("Opera", "APPDATA", "Opera Software/Opera Stable"),
    ("Opera GX", "APPDATA", "Opera Software/Opera GX Stable"),
];

pub fn overview() -> Overview {
    let mut out = Overview::default();
    #[cfg(windows)]
    uses(&mut out);
    #[cfg(not(windows))]
    out.unread
        .push("Camera, microphone and location use is only recorded on Windows.".into());
    let base = |var: &str| std::env::var_os(var).map(std::path::PathBuf::from);
    for (name, var, path) in CHROMIUM {
        if let Some(b) = base(var) {
            out.extensions.extend(privacy::chromium(name, &b.join(path)));
        }
    }
    if let Some(b) = base("APPDATA") {
        out.extensions.extend(privacy::firefox(&b.join("Mozilla/Firefox/Profiles")));
    }
    privacy::sort_uses(&mut out.uses);
    privacy::sort_extensions(&mut out.extensions);
    out
}

#[cfg(windows)]
fn uses(out: &mut Overview) {
    use pctools_core::privacy::{Sensor, Use};
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, REG_QWORD};

    const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
    // SAFETY: takes nothing and only returns a number.
    let up = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let started = chrono::Local::now() - chrono::Duration::milliseconds(up as i64);
    let ticks = |k: &RegKey, name: &str| {
        let v = k.get_raw_value(name).ok().filter(|v| v.vtype == REG_QWORD)?;
        Some(u64::from_le_bytes(v.bytes.get(..8)?.try_into().ok()?))
    };
    for sensor in Sensor::ALL {
        let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(format!(r"{STORE}\{}", sensor.key()), KEY_READ) else {
            out.unread.push(format!(
                "Windows has no record of {} use for this account.",
                sensor.label().to_lowercase()
            ));
            continue;
        };
        let mut read = |parent: &RegKey, packaged: bool| {
            for name in parent.enum_keys().flatten().filter(|n| n != "NonPackaged") {
                let Ok(k) = parent.open_subkey_with_flags(&name, KEY_READ) else {
                    continue;
                };
                let times = (
                    ticks(&k, "LastUsedTimeStart").unwrap_or(0),
                    ticks(&k, "LastUsedTimeStop").unwrap_or(0),
                );
                let Some(mut u) = Use::from_key(sensor, &name, packaged, times.0, times.1) else {
                    continue;
                };
                // Never closed, from before Windows started: the app or the
                // PC ended without Windows noting it, and it isn't on now.
                if u.stopped.is_none() && u.started < started {
                    u.stopped = Some(u.started);
                }
                out.uses.push(u);
            }
        };
        read(&key, true);
        if let Ok(k) = key.open_subkey_with_flags("NonPackaged", KEY_READ) {
            read(&k, false);
        }
    }
}
