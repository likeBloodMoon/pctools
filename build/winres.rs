// Windows resources for PC Tools' two programs: the icon Explorer and the
// taskbar show, and the version details on the file's Properties page.
// Included by each crate's build.rs. It writes a .res file itself (the
// format is small) and hands it to the MSVC linker, so no resource
// compiler or extra crate is needed. Other targets get nothing.

use std::path::{Path, PathBuf};

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn pad4(buf: &mut Vec<u8>) {
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

enum Value<'a> {
    None,
    Binary(&'a [u8]),
    Text(&'a str),
}

/// One node of a VERSIONINFO tree: its length doesn't count padding after it.
fn node(key: &str, value: Value, children: &[Vec<u8>]) -> Vec<u8> {
    let (value_len, value_type, bytes) = match value {
        Value::None => (0u16, 1u16, Vec::new()),
        Value::Binary(b) => (b.len() as u16, 0, b.to_vec()),
        Value::Text(t) => ((t.encode_utf16().count() + 1) as u16, 1, utf16z(t)),
    };
    let mut buf = vec![0, 0];
    buf.extend(value_len.to_le_bytes());
    buf.extend(value_type.to_le_bytes());
    buf.extend(utf16z(key));
    pad4(&mut buf);
    buf.extend(bytes);
    for child in children {
        pad4(&mut buf);
        buf.extend(child);
    }
    let len = buf.len() as u16;
    buf[..2].copy_from_slice(&len.to_le_bytes());
    buf
}

fn version_info(description: &str, file_name: &str) -> Vec<u8> {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut parts = version.split(['.', '-']).map(|p| p.parse::<u16>().unwrap_or(0));
    let (major, minor, patch) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    let ms = (major as u32) << 16 | minor as u32;
    let ls = (patch as u32) << 16;
    let mut fixed = Vec::new();
    for v in [0xFEEF_04BDu32, 0x0001_0000, ms, ls, ms, ls, 0x3F, 0, 0x0004_0004, 1, 0, 0, 0] {
        fixed.extend(v.to_le_bytes());
    }
    let strings = [
        ("CompanyName", "Kristóf Kólity"),
        ("FileDescription", description),
        ("FileVersion", version.as_str()),
        ("InternalName", file_name.trim_end_matches(".exe")),
        ("LegalCopyright", "© Kristóf Kólity. MIT License."),
        ("OriginalFilename", file_name),
        ("ProductName", "PC Tools"),
        ("ProductVersion", version.as_str()),
    ];
    let table: Vec<Vec<u8>> = strings.iter().map(|(k, v)| node(k, Value::Text(v), &[])).collect();
    let string_info = node("StringFileInfo", Value::None, &[node("040904b0", Value::None, &table)]);
    let translation = [0x09u8, 0x04, 0xB0, 0x04];
    let var_info = node("VarFileInfo", Value::None, &[node("Translation", Value::Binary(&translation), &[])]);
    node("VS_VERSION_INFO", Value::Binary(&fixed), &[string_info, var_info])
}

/// One entry of a .res file.
fn resource(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    out.extend([0xFF, 0xFF]);
    out.extend(kind.to_le_bytes());
    out.extend([0xFF, 0xFF]);
    out.extend(id.to_le_bytes());
    out.extend(0u32.to_le_bytes()); // data version
    out.extend(flags.to_le_bytes());
    out.extend(0x0409u16.to_le_bytes()); // English (US)
    out.extend(0u32.to_le_bytes()); // version
    out.extend(0u32.to_le_bytes()); // characteristics
    out.extend(data);
    pad4(out);
}

/// The .res bytes: every image of the .ico as its own icon, the group that
/// ties them together (id 1, so Explorer picks it), and the version info.
fn res_file(ico: &[u8], description: &str, file_name: &str) -> Vec<u8> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    const RT_VERSION: u16 = 16;
    let mut out = Vec::new();
    // The empty first entry that marks a 32-bit .res file.
    out.extend([0, 0, 0, 0, 32, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
    out.extend([0u8; 16]);

    let u16_at = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes([ico[at], ico[at + 1], ico[at + 2], ico[at + 3]]);
    let count = u16_at(4);
    let mut group = Vec::new();
    group.extend(0u16.to_le_bytes());
    group.extend(1u16.to_le_bytes());
    group.extend(count.to_le_bytes());
    for i in 0..count as usize {
        let entry = 6 + i * 16;
        let (size, offset) = (u32_at(entry + 8) as usize, u32_at(entry + 12) as usize);
        let id = i as u16 + 1;
        resource(&mut out, RT_ICON, id, 0x1010, &ico[offset..offset + size]);
        group.extend(&ico[entry..entry + 12]);
        group.extend(id.to_le_bytes());
    }
    resource(&mut out, RT_GROUP_ICON, 1, 0x1030, &group);
    resource(&mut out, RT_VERSION, 1, 0x0030, &version_info(description, file_name));
    out
}

/// Writes the resources and links them into this crate's programs.
pub fn embed(icon: &Path, description: &str, file_name: &str) {
    println!("cargo:rerun-if-changed={}", icon.display());
    println!("cargo:rerun-if-changed=../../build/winres.rs");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !(windows && msvc) {
        return;
    }
    let ico = std::fs::read(icon).expect("the icon file");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("pctools.res");
    std::fs::write(&out, res_file(&ico, description, file_name)).expect("writing the .res file");
    println!("cargo:rustc-link-arg-bins={}", out.display());
}
