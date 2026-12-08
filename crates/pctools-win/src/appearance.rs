//! The user's Windows look: light or dark apps, and the accent colour.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Appearance {
    /// `Some(true)` when "Choose your default app mode" is Light.
    pub light: Option<bool>,
    /// The accent colour as RGB.
    pub accent: Option<[u8; 3]>,
}

/// DWM stores the accent as a DWORD laid out 0xAABBGGRR.
pub fn accent_from_dword(value: u32) -> [u8; 3] {
    [(value & 0xFF) as u8, ((value >> 8) & 0xFF) as u8, ((value >> 16) & 0xFF) as u8]
}

#[cfg(windows)]
pub fn system_appearance() -> Appearance {
    use winreg::enums::HKEY_CURRENT_USER;
    let hkcu = winreg::RegKey::predef(HKEY_CURRENT_USER);
    let light = hkcu
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .ok()
        .map(|v| v != 0);
    let accent = hkcu
        .open_subkey("Software\\Microsoft\\Windows\\DWM")
        .and_then(|k| k.get_value::<u32, _>("AccentColor"))
        .ok()
        .map(accent_from_dword);
    Appearance { light, accent }
}

#[cfg(not(windows))]
pub fn system_appearance() -> Appearance {
    Appearance::default()
}

/// Folders where Windows keeps its fonts, for loading Segoe UI at runtime.
pub fn fonts_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("SystemRoot").map(|r| std::path::PathBuf::from(r).join("Fonts"))
}

/// Windows' "Animation effects" switch (Settings, Accessibility, Visual
/// effects). Off means the app shouldn't animate either.
#[cfg(windows)]
pub fn animations_enabled() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    use windows::core::BOOL;
    let mut on = BOOL(1);
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to the pointer.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut on as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_err() || on.as_bool()
}

#[cfg(not(windows))]
pub fn animations_enabled() -> bool {
    true
}

/// Lines to scroll per notch of the mouse wheel (Settings, Bluetooth &
/// devices, Mouse). A setting of "one screen at a time" counts as 10.
#[cfg(windows)]
pub fn wheel_scroll_lines() -> u32 {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut lines = 3u32;
    // SAFETY: SPI_GETWHEELSCROLLLINES writes one UINT to the pointer.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&mut lines as *mut u32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if lines == u32::MAX { 10 } else { lines.clamp(1, 20) }
}

#[cfg(not(windows))]
pub fn wheel_scroll_lines() -> u32 {
    3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dwm_accent_is_abgr() {
        // Windows' default blue #0078D4 is stored as 0xFFD47800.
        assert_eq!(accent_from_dword(0xFFD4_7800), [0x00, 0x78, 0xD4]);
        assert_eq!(accent_from_dword(0x0000_00FF), [0xFF, 0, 0]);
    }
}
