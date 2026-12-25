//! "An old program won't start": from what its file says it needs and what
//! this PC has.

use serde::Serialize;

use super::{Go, Step, answer, listing, step};
use crate::crashes::Confidence;
use crate::exe::{Kind, Needs};
use crate::sleep::Severity;

/// The program and this PC, read once.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProgramReading {
    /// Its file name.
    pub name: String,
    pub needs: Needs,
    /// DLLs it can't start without that Windows wouldn't find.
    pub missing: Vec<String>,
    /// Its `.config` file lets it run on .NET 4.
    pub accepts_net4: bool,
    /// What this Windows is: X86, X64 or Arm64.
    pub windows: Kind,
    /// Whether these are installed; None when it couldn't be read.
    pub net35: Option<bool>,
    pub directplay: Option<bool>,
}

/// The package a missing DLL comes in, and where to get it.
fn package(dll: &str) -> Option<String> {
    let stem = dll.strip_suffix(".dll").unwrap_or(dll);
    let runtime = ["msvcp", "msvcr", "vcruntime", "vccorlib", "mfcm", "mfc", "atl", "vcomp", "concrt"]
        .iter()
        .find_map(|p| stem.strip_prefix(p));
    if let Some(rest) = runtime {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let year = match digits.as_str() {
            "80" => "2005",
            "90" => "2008",
            "100" => "2010",
            "110" => "2012",
            "120" => "2013",
            "140" | "143" => "2015-2022",
            _ => return None,
        };
        return Some(format!("Microsoft Visual C++ {year} Redistributable"));
    }
    let directx = [
        "d3dx9_",
        "d3dx10_",
        "d3dx11_",
        "d3dcompiler_4",
        "d3dcsx_4",
        "xinput1_1",
        "xinput1_2",
        "xinput1_3",
        "x3daudio1_",
        "xactengine",
        "xapofx1_",
        "xaudio2_0",
        "xaudio2_1",
        "xaudio2_2",
        "xaudio2_3",
        "xaudio2_4",
        "xaudio2_5",
        "xaudio2_6",
        "xaudio2_7",
    ];
    if directx.iter().any(|p| stem.starts_with(p)) {
        return Some("DirectX End-User Runtimes (June 2010)".into());
    }
    match stem {
        "msvbvm50" => Some("Visual Basic 5 runtime".into()),
        "openal32" => Some("OpenAL installer".into()),
        "physxloader" => Some("NVIDIA PhysX Legacy installer".into()),
        _ => None,
    }
}

fn uses_directplay(needs: &Needs) -> bool {
    needs
        .dlls
        .iter()
        .any(|d| matches!(d.as_str(), "dplay.dll" | "dplayx.dll" | "dpnet.dll" | "dpnaddr.dll"))
}

/// Whether Windows of this kind can run a program of that kind.
fn runs(program: Kind, windows: Kind) -> bool {
    match program {
        Kind::Dos | Kind::Win16 => windows == Kind::X86,
        Kind::X64 => windows != Kind::X86,
        Kind::Arm64 => windows == Kind::Arm64,
        Kind::X86 | Kind::AnyCpu => true,
        Kind::Other => false,
    }
}

pub fn old_program(r: &ProgramReading) -> Vec<Step> {
    let mut found = Vec::new();
    let bits = |k| match k {
        Kind::X86 => "32-bit Windows",
        Kind::Arm64 => "Windows on ARM",
        _ => "64-bit Windows",
    };
    let runnable = runs(r.needs.kind, r.windows);
    if !runnable {
        let todo = match r.needs.kind {
            Kind::Dos => "DOSBox, a free program, runs most of these.",
            Kind::Win16 => "It needs a virtual machine with an older Windows, or a newer version of the program.",
            Kind::Arm64 | Kind::X64 => "Look for a version made for this kind of Windows.",
            _ => "Look for a version made for Windows on PCs.",
        };
        found.push(
            step(
                Severity::Bad,
                format!("{} can't run on this Windows", r.name),
                format!("It is {}, and this is {}. {todo}", r.needs.kind.label(), bits(r.windows)),
                None,
            )
            .about("program/wrong-kind")
            .sure(Confidence::High),
        );
    }
    // Once it can't run at all, what else it lacks doesn't matter.
    if runnable {
        let old_net = r
            .needs
            .dotnet
            .as_deref()
            .filter(|v| (v.starts_with("v1.") || v.starts_with("v2.")) && !r.accepts_net4);
        if let Some(v) = old_net
            && r.net35 == Some(false)
        {
            found.push(
                step(
                    Severity::Bad,
                    ".NET Framework 3.5 is missing",
                    format!("{} was built for .NET {}, which comes with .NET Framework 3.5.", r.name, short(v)),
                    Some(Go::Classic),
                )
                .sure(Confidence::High),
            );
        }
        if uses_directplay(&r.needs) && r.directplay == Some(false) {
            found.push(
                step(
                    Severity::Bad,
                    "DirectPlay is switched off",
                    format!("{} uses it for playing over a network, and doesn't start without it.", r.name),
                    Some(Go::Classic),
                )
                .sure(Confidence::High),
            );
        }
        found.extend(missing(r));
    }
    let mut notes = vec![
        step(
            Severity::Info,
            "What this can't see",
            "Files the program looks for only once it runs, copy protection that no longer works, and settings of its own. If nothing stood out, try the Compatibility tab in its Properties.",
            None,
        )
        .about("program/needs"),
    ];
    if (r.net35.is_none() && r.needs.dotnet.is_some()) || (r.directplay.is_none() && uses_directplay(&r.needs)) {
        notes.push(
            step(
                Severity::Info,
                "Windows' optional parts couldn't be read",
                "So .NET Framework 3.5 and DirectPlay weren't checked.",
                Some(Go::Classic),
            )
            .about("program/needs"),
        );
    }
    let dlls = r.needs.dlls.len() as u64;
    let checked = if r.needs.dotnet.is_some() || dlls == 0 {
        format!("{} is {}.", r.name, r.needs.kind.label())
    } else {
        format!(
            "{} is {}. Windows has to find {} before it starts.",
            r.name,
            r.needs.kind.label(),
            crate::format::count(dlls, "file")
        )
    };
    answer(found, notes, checked, None, "program/needs")
}

/// "v2.0.50727" as "2.0".
fn short(version: &str) -> String {
    version.trim_start_matches('v').split('.').take(2).collect::<Vec<_>>().join(".")
}

/// One step per package the missing DLLs come in, and one for the rest.
fn missing(r: &ProgramReading) -> Vec<Step> {
    let mut packages: Vec<(Option<String>, Vec<&str>)> = Vec::new();
    for dll in &r.missing {
        let p = package(dll);
        match packages.iter_mut().find(|(known, _)| *known == p) {
            Some((_, list)) => list.push(dll),
            None => packages.push((p, vec![dll])),
        }
    }
    let bits = if matches!(r.needs.kind, Kind::X64) { "x64" } else { "x86" };
    packages
        .into_iter()
        .map(|(package, dlls)| {
            let (title, detail) = match package {
                Some(p) => {
                    // Both kinds have an installer of their own.
                    let which = if p.contains("Visual C++") {
                        format!(" Take the {bits} one, also on 64-bit Windows.")
                    } else {
                        String::new()
                    };
                    let which = if bits == "x64" { which.replace(", also on 64-bit Windows", "") } else { which };
                    (
                        format!("{p} is missing"),
                        format!("{} needs {} from it. Install it from its maker's own site.{which}", r.name, listing(&dlls)),
                    )
                }
                None => (
                    format!("{} missing", if dlls.len() == 1 { "A file of the program is" } else { "Files of the program are" }),
                    format!(
                        "Windows can't find {}. They usually come with the program, so install it again. Don't take single DLLs from download sites.",
                        listing(&dlls)
                    ),
                ),
            };
            step(Severity::Bad, title, detail, None)
                .about("program/missing-dll")
                .sure(Confidence::High)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(kind: Kind) -> ProgramReading {
        ProgramReading {
            name: "Game.exe".into(),
            needs: Needs {
                kind,
                dotnet: None,
                dlls: vec!["kernel32.dll".into()],
            },
            missing: vec![],
            accepts_net4: false,
            windows: Kind::X64,
            net35: Some(false),
            directplay: Some(false),
        }
    }

    fn titles(r: &ProgramReading) -> Vec<String> {
        old_program(r).into_iter().map(|s| s.title).collect()
    }

    #[test]
    fn nothing_missing_says_so() {
        let t = titles(&reading(Kind::X86));
        assert_eq!(
            t,
            ["Nothing stood out", "What this can't see"],
            "parts it doesn't use aren't findings"
        );
    }

    #[test]
    fn a_16_bit_program_gets_one_answer() {
        let mut r = reading(Kind::Win16);
        r.missing = vec!["x.dll".into()];
        let s = old_program(&r);
        assert_eq!(s[0].title, "Found 1 likely cause");
        assert_eq!(s[1].title, "Game.exe can't run on this Windows");
        r.windows = Kind::X86;
        r.missing.clear();
        assert_eq!(titles(&r)[0], "Nothing stood out");
    }

    #[test]
    fn old_dotnet_points_at_the_fix() {
        let mut r = reading(Kind::AnyCpu);
        r.needs.dotnet = Some("v2.0.50727".into());
        let s = old_program(&r);
        assert_eq!((s[1].title.as_str(), s[1].go), (".NET Framework 3.5 is missing", Some(Go::Classic)));
        assert!(s[1].detail.contains(".NET 2.0"));
        r.accepts_net4 = true;
        assert_eq!(titles(&r)[0], "Nothing stood out");
        r.accepts_net4 = false;
        r.net35 = Some(true);
        assert_eq!(titles(&r)[0], "Nothing stood out");
        r.net35 = None;
        assert!(titles(&r).contains(&"Windows' optional parts couldn't be read".to_string()));
        r.needs.dotnet = Some("v4.0.30319".into());
        r.net35 = Some(false);
        assert_eq!(titles(&r)[0], "Nothing stood out");
    }

    #[test]
    fn directplay_and_dlls() {
        let mut r = reading(Kind::X86);
        r.needs.dlls.push("dplayx.dll".into());
        r.missing = vec![
            "msvcp100.dll".into(),
            "msvcr100.dll".into(),
            "d3dx9_43.dll".into(),
            "smack.dll".into(),
        ];
        let s = old_program(&r);
        assert_eq!(s[0].title, "Found 4 likely causes");
        let all: Vec<_> = s.iter().map(|s| s.title.as_str()).collect();
        assert!(all.contains(&"DirectPlay is switched off"));
        assert!(all.contains(&"Microsoft Visual C++ 2010 Redistributable is missing"));
        assert!(all.contains(&"DirectX End-User Runtimes (June 2010) is missing"));
        let vc = s.iter().find(|s| s.title.contains("C++")).unwrap();
        assert!(
            vc.detail.contains("msvcp100.dll and msvcr100.dll") && vc.detail.contains("x86"),
            "{}",
            vc.detail
        );
        assert!(s.iter().any(|s| s.detail.contains("smack.dll")));
    }

    #[test]
    fn packages() {
        assert_eq!(
            package("vcruntime140_1.dll").as_deref(),
            Some("Microsoft Visual C++ 2015-2022 Redistributable")
        );
        assert_eq!(package("mfc90u.dll").as_deref(), Some("Microsoft Visual C++ 2008 Redistributable"));
        assert_eq!(package("xinput1_4.dll"), None, "part of Windows");
        assert_eq!(package("mfc42.dll"), None, "part of Windows");
    }
}
