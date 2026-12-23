//! Loads an app's icon as pixels, using the same shell code Explorer uses.

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_RESIZETOFIT};
use windows::core::HSTRING;

use pctools_core::uninstall::Program;

use crate::uninstall::Icon;

/// Call once on the thread that will load icons.
pub fn init_thread() {
    // Already-initialised is fine; any other failure shows up as missing icons.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

/// The file whose icon represents the app: its registered icon, or else its uninstaller.
pub fn source(app: &Program) -> Option<String> {
    let registered = app.icon.as_deref().map(|icon| {
        // "C:\App\app.exe,0" and "\"C:\App\app.ico\"" are both common.
        let path = icon.rsplit_once(',').filter(|(_, index)| index.trim().parse::<i32>().is_ok());
        path.map_or(icon, |(path, _)| path).trim().trim_matches('"').to_string()
    });
    registered.or_else(|| app.uninstaller()).filter(|path| path.contains(":\\"))
}

/// Renders the file's icon at `size` pixels. `None` when the shell has nothing for it.
pub fn load(path: &str, size: i32) -> Option<Icon> {
    let path = existing(path)?;
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_RESIZETOFIT).ok()?;

        let mut shape = BITMAP::default();
        GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut shape).cast()));
        let (width, height) = (shape.bmWidth, shape.bmHeight);
        let mut rgba = vec![0u8; (width.max(0) * height.max(0) * 4) as usize];
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // negative: top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen = GetDC(None);
        let rows = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(rgba.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        let _ = DeleteObject(bitmap.into());
        if rows == 0 || rgba.is_empty() {
            return None;
        }

        // Windows hands back BGRA. A bitmap without an alpha channel reads as
        // fully transparent, so treat that case as opaque.
        let opaque = rgba.chunks_exact(4).all(|px| px[3] == 0);
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
            if opaque {
                px[3] = 255;
            }
        }
        Some(Icon {
            width: width as usize,
            height: height as usize,
            rgba,
        })
    }
}

/// Returns the file to read, resolving Store logos to a real file.
///
/// A package names its logo "Assets\Logo.png", but what is on disk is
/// "Logo.scale-200.png" or "Logo.targetsize-48.png". The largest one wins.
fn existing(path: &str) -> Option<String> {
    let file = std::path::Path::new(path);
    if file.exists() {
        return Some(path.to_string());
    }
    let (stem, extension) = (file.file_stem()?.to_str()?, file.extension()?.to_str()?);
    let variants = std::fs::read_dir(file.parent()?).ok()?.flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let qualifier = name.strip_prefix(stem)?.strip_suffix(extension)?;
        if !qualifier.starts_with('.') || qualifier.contains("contrast") {
            return None;
        }
        let pixels: u32 = qualifier.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok()?;
        Some((pixels, entry.path()))
    });
    let (_, best) = variants.max_by_key(|(pixels, _)| *pixels)?;
    Some(best.to_str()?.to_string())
}
