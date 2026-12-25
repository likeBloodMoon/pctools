//! What a program file says it needs: the kind of Windows it is made for,
//! the .NET version, and the DLLs it can't start without. Read from the
//! file's own headers, without running it.

use std::io::{Read, Seek, SeekFrom};

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// For MS-DOS.
    Dos,
    /// For Windows 3.x, 16-bit.
    Win16,
    X86,
    X64,
    Arm64,
    /// .NET code that runs as whatever this Windows is.
    AnyCpu,
    /// Another processor.
    Other,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Dos => "an MS-DOS program",
            Kind::Win16 => "a 16-bit program for Windows 3.x",
            Kind::X86 => "a 32-bit program",
            Kind::X64 => "a 64-bit program",
            Kind::Arm64 => "a program for ARM processors",
            Kind::AnyCpu => "a .NET program",
            Kind::Other => "a program for another kind of processor",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Needs {
    pub kind: Kind,
    /// The .NET runtime it was built for, such as "v2.0.50727".
    pub dotnet: Option<String>,
    /// DLLs Windows loads before the program starts, lower case.
    pub dlls: Vec<String>,
}

const NOT_A_PROGRAM: &str = "This isn't a Windows program. Pick the .exe that doesn't start, not a shortcut or a document.";
const DAMAGED: &str = "The file starts like a program but its headers don't add up. It is probably damaged or only partly downloaded.";

struct Reader<'a, R>(&'a mut R);

impl<R: Read + Seek> Reader<'_, R> {
    fn at(&mut self, offset: u64, len: usize) -> Option<Vec<u8>> {
        self.0.seek(SeekFrom::Start(offset)).ok()?;
        let mut buf = vec![0; len];
        self.0.read_exact(&mut buf).ok()?;
        Some(buf)
    }

    /// Up to `max` bytes ending at the first zero.
    fn text(&mut self, offset: u64, max: usize) -> Option<String> {
        self.0.seek(SeekFrom::Start(offset)).ok()?;
        let mut buf = Vec::new();
        self.0.take(max as u64).read_to_end(&mut buf).ok()?;
        let end = buf.iter().position(|b| *b == 0)?;
        String::from_utf8(buf[..end].to_vec()).ok()
    }
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Where a loaded address is in the file.
fn offset(sections: &[u8], rva: u32) -> Option<u64> {
    sections.chunks_exact(40).find_map(|s| {
        let (vsize, va, raw_size, raw) = (u32_at(s, 8)?, u32_at(s, 12)?, u32_at(s, 16)?, u32_at(s, 20)?);
        let within = rva.checked_sub(va)?;
        (within < vsize.max(raw_size)).then(|| u64::from(raw) + u64::from(within))
    })
}

/// More than any real program imports; stops a damaged list.
const MOST_DLLS: usize = 2000;

pub fn needs<R: Read + Seek>(file: &mut R) -> Result<Needs, &'static str> {
    let mut r = Reader(file);
    let plain = |kind| {
        Ok(Needs {
            kind,
            dotnet: None,
            dlls: Vec::new(),
        })
    };
    let magic = r.at(0, 2).ok_or(NOT_A_PROGRAM)?;
    if magic != b"MZ" {
        return Err(NOT_A_PROGRAM);
    }
    // A DOS program has no pointer to a newer header, or one to nowhere.
    let Some(head) = r.at(0, 64) else { return plain(Kind::Dos) };
    let start = u64::from(u32_at(&head, 60).unwrap_or(0));
    let sign = if start < 64 { None } else { r.at(start, 2) };
    match sign.as_deref() {
        Some(b"PE") => {}
        Some(b"NE") => return plain(Kind::Win16),
        _ => return plain(Kind::Dos),
    }
    pe(&mut r, start).ok_or(DAMAGED)
}

fn pe<R: Read + Seek>(r: &mut Reader<R>, start: u64) -> Option<Needs> {
    let coff = r.at(start + 4, 20)?;
    let mut kind = match u16_at(&coff, 0)? {
        0x014C => Kind::X86,
        0x8664 => Kind::X64,
        0xAA64 => Kind::Arm64,
        _ => Kind::Other,
    };
    let count = usize::from(u16_at(&coff, 2)?);
    let size = usize::from(u16_at(&coff, 16)?);
    let opt = r.at(start + 24, size)?;
    let sections = r.at(start + 24 + size as u64, count * 40)?;
    // The data directories start later in the 64-bit header.
    let dirs = match u16_at(&opt, 0)? {
        0x10B => 96,
        0x20B => 112,
        _ => return None,
    };
    let dir = |n: usize| u32_at(&opt, dirs + n * 8).filter(|rva| *rva != 0);

    let mut dotnet = None;
    if let Some(at) = dir(14).and_then(|rva| offset(&sections, rva)) {
        let cor = r.at(at, 20)?;
        // "Any CPU" has 32-bit headers: only .NET code, and no 32-bit flag.
        let flags = u32_at(&cor, 16)?;
        if kind == Kind::X86 && flags & 1 != 0 && flags & 2 == 0 {
            kind = Kind::AnyCpu;
        }
        let meta = offset(&sections, u32_at(&cor, 8)?)?;
        let root = r.at(meta, 16)?;
        if root.starts_with(b"BSJB") {
            dotnet = r.text(meta + 16, 256);
        }
    }

    let mut dlls = Vec::new();
    // A .NET program imports only mscoree.dll, which finds the runtime.
    if dotnet.is_none()
        && let Some(table) = dir(1).and_then(|rva| offset(&sections, rva))
    {
        for n in 0..MOST_DLLS {
            let row = r.at(table + n as u64 * 20, 20)?;
            let name = u32_at(&row, 12)?;
            if name == 0 {
                break;
            }
            let dll = r.text(offset(&sections, name)?, 260)?.to_ascii_lowercase();
            if !dlls.contains(&dll) {
                dlls.push(dll);
            }
        }
    }
    Some(Needs { kind, dotnet, dlls })
}

/// Whether a program's `.exe.config` lets it run on .NET 4, which is part of
/// Windows, instead of the version it was built for.
pub fn accepts_net4(config: &str) -> bool {
    config.split("<supportedRuntime").skip(1).any(|r| {
        r.split('>')
            .next()
            .is_some_and(|tag| tag.replace('\'', "\"").contains("version=\"v4"))
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    /// A program with one section holding `dlls`' import table, and a .NET
    /// header when `dotnet` is given as (version, flags).
    pub(crate) fn sample(machine: u16, dlls: &[&str], dotnet: Option<(&str, u32)>) -> Vec<u8> {
        const VA: u32 = 0x1000;
        const RAW: u32 = 0x400;
        let wide = machine != 0x014C;
        let (opt_size, dirs) = if wide { (240usize, 112usize) } else { (224, 96) };
        let mut body = vec![0u8; 0x800];
        let put = |b: &mut Vec<u8>, at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        let mut name_at = 0x200;
        for (i, d) in dlls.iter().enumerate() {
            put(&mut body, i * 20 + 12, VA + name_at as u32);
            body[name_at..name_at + d.len()].copy_from_slice(d.as_bytes());
            name_at += d.len() + 1;
        }
        if let Some((version, flags)) = dotnet {
            put(&mut body, 0x500 + 8, VA + 0x600);
            put(&mut body, 0x500 + 16, flags);
            body[0x600..0x604].copy_from_slice(b"BSJB");
            body[0x610..0x610 + version.len()].copy_from_slice(version.as_bytes());
        }
        let mut f = vec![0u8; RAW as usize];
        f[..2].copy_from_slice(b"MZ");
        put(&mut f, 60, 0x80);
        f[0x80..0x84].copy_from_slice(b"PE\0\0");
        f[0x84..0x86].copy_from_slice(&machine.to_le_bytes());
        f[0x86] = 1;
        f[0x94..0x96].copy_from_slice(&(opt_size as u16).to_le_bytes());
        let opt = 0x98;
        f[opt..opt + 2].copy_from_slice(&(if wide { 0x20Bu16 } else { 0x10B }).to_le_bytes());
        if !dlls.is_empty() {
            put(&mut f, opt + dirs + 8, VA);
        }
        if dotnet.is_some() {
            put(&mut f, opt + dirs + 14 * 8, VA + 0x500);
        }
        let s = opt + opt_size;
        put(&mut f, s + 8, 0x800);
        put(&mut f, s + 12, VA);
        put(&mut f, s + 16, 0x800);
        put(&mut f, s + 20, RAW);
        f.extend(body);
        f
    }

    fn read(bytes: Vec<u8>) -> Result<Needs, &'static str> {
        needs(&mut Cursor::new(bytes))
    }

    #[test]
    fn dlls_and_bitness() {
        let n = read(sample(0x014C, &["KERNEL32.dll", "DPLAYX.dll", "kernel32.dll"], None)).unwrap();
        assert_eq!(n.kind, Kind::X86);
        assert_eq!(n.dlls, ["kernel32.dll", "dplayx.dll"]);
        assert_eq!(read(sample(0x8664, &["a.dll"], None)).unwrap().kind, Kind::X64);
        assert_eq!(read(sample(0xAA64, &[], None)).unwrap().kind, Kind::Arm64);
    }

    #[test]
    fn dotnet_programs() {
        let n = read(sample(0x014C, &["mscoree.dll"], Some(("v2.0.50727", 3)))).unwrap();
        assert_eq!((n.kind, n.dotnet.as_deref()), (Kind::X86, Some("v2.0.50727")));
        assert!(n.dlls.is_empty());
        let any = read(sample(0x014C, &["mscoree.dll"], Some(("v2.0.50727", 1)))).unwrap();
        assert_eq!(any.kind, Kind::AnyCpu, "Any CPU isn't tied to 32-bit");
    }

    #[test]
    fn older_than_windows_95() {
        let mut dos = vec![0u8; 200];
        dos[..2].copy_from_slice(b"MZ");
        assert_eq!(read(dos.clone()).unwrap().kind, Kind::Dos);
        dos[60] = 0x80;
        dos[0x80..0x82].copy_from_slice(b"NE");
        assert_eq!(read(dos).unwrap().kind, Kind::Win16);
        assert_eq!(read(b"MZ".to_vec()).unwrap().kind, Kind::Dos);
    }

    #[test]
    fn anything_else_is_an_answer_not_a_crash() {
        assert_eq!(read(b"PK\x03\x04".to_vec()), Err(NOT_A_PROGRAM));
        assert_eq!(read(Vec::new()), Err(NOT_A_PROGRAM));
        let whole = sample(0x014C, &["kernel32.dll"], None);
        for cut in [0x90, 0x100, 0x1A0, 0x401, 0x5FF] {
            assert_eq!(read(whole[..cut].to_vec()), Err(DAMAGED), "cut at {cut:#x}");
        }
        // Every byte of the headers set to 0xFF in turn.
        for at in 2..0x1B0 {
            let mut bad = whole.clone();
            bad[at] = 0xFF;
            let _ = read(bad);
        }
    }

    #[test]
    fn config_files() {
        assert!(accepts_net4(
            r#"<startup><supportedRuntime version="v4.0" sku=".NETFramework"/></startup>"#
        ));
        assert!(accepts_net4("<supportedRuntime version='v4.0'/>"));
        assert!(!accepts_net4(r#"<supportedRuntime version="v2.0.50727"/>"#));
        assert!(!accepts_net4("<configuration/>"));
    }
}
