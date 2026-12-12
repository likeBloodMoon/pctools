//! What Windows itself keeps on the system drive, what each piece is for,
//! and what is safe to do about it. Pure: the sizes come from pctools-win.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    ComponentStore,
    Hibernation,
    PageFile,
    SwapFile,
    RestorePoints,
    ReservedStorage,
    OldWindows,
    UpgradeLeftovers,
    UpdateDownloads,
    DeliveryOptimization,
    CrashDumps,
}

/// What to do about an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case", tag = "kind", content = "detail")]
pub enum Advice {
    /// A Maintenance cleanup, by action id, removes it safely.
    Clean(&'static str),
    /// Up to you; the text says how and what you give up.
    Choice(&'static str),
    /// Windows needs it; the text says why.
    LeaveAlone(&'static str),
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::ComponentStore,
        Kind::Hibernation,
        Kind::PageFile,
        Kind::SwapFile,
        Kind::RestorePoints,
        Kind::ReservedStorage,
        Kind::OldWindows,
        Kind::UpgradeLeftovers,
        Kind::UpdateDownloads,
        Kind::DeliveryOptimization,
        Kind::CrashDumps,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Kind::ComponentStore => "Component store (WinSxS)",
            Kind::Hibernation => "Hibernation file",
            Kind::PageFile => "Page file",
            Kind::SwapFile => "Swap file",
            Kind::RestorePoints => "Restore points",
            Kind::ReservedStorage => "Reserved storage",
            Kind::OldWindows => "Previous Windows (Windows.old)",
            Kind::UpgradeLeftovers => "Upgrade leftovers",
            Kind::UpdateDownloads => "Downloaded updates",
            Kind::DeliveryOptimization => "Delivery Optimization cache",
            Kind::CrashDumps => "Crash dumps",
        }
    }

    pub fn what(self) -> &'static str {
        match self {
            Kind::ComponentStore => {
                "Every Windows component, and the older versions updates replaced. Explorer counts it twice: most of what it shows for WinSxS is the same files as System32, so the real size is smaller."
            }
            Kind::Hibernation => {
                "hiberfil.sys holds memory while the PC hibernates. Fast Startup uses it too, which is why it exists even if you never hibernate."
            }
            Kind::PageFile => {
                "pagefile.sys is where Windows moves memory when RAM runs short, and where a blue screen writes its crash dump."
            }
            Kind::SwapFile => "swapfile.sys does the same for Store apps when they're suspended. It's usually small.",
            Kind::RestorePoints => {
                "Copies of system files and settings from before driver, update and app installs, so a bad change can be rolled back."
            }
            Kind::ReservedStorage => {
                "Space Windows keeps free so updates can still install when the drive is nearly full. Apps and temporary files use it in the meantime."
            }
            Kind::OldWindows => "The previous Windows, kept after a feature update so you can go back for 10 days.",
            Kind::UpgradeLeftovers => "Setup files from a feature update ($Windows.~BT, $Windows.~WS) that Windows didn't clear away.",
            Kind::UpdateDownloads => "Update packages Windows Update downloaded. Once installed they aren't needed.",
            Kind::DeliveryOptimization => "Update pieces kept to share with other PCs on your network or the internet.",
            Kind::CrashDumps => "Memory written out when Windows or an app crashed, for working out why. Diagnose reads them first.",
        }
    }

    pub fn advice(self) -> Advice {
        match self {
            Kind::ComponentStore => Advice::Clean("component-store"),
            Kind::Hibernation => Advice::Choice(
                "If you never hibernate, \"powercfg /hibernate off\" in an admin terminal frees it, but Fast Startup stops too. \"powercfg /h /type reduced\" keeps Fast Startup with a smaller file.",
            ),
            Kind::PageFile => Advice::LeaveAlone(
                "Shrinking or turning it off makes apps crash when memory runs out and stops crash dumps being written. Let Windows size it.",
            ),
            Kind::SwapFile => Advice::LeaveAlone("Windows sizes it; it can't usefully be changed on its own."),
            Kind::RestorePoints => Advice::Choice(
                "Keep them: they undo bad drivers and updates. If they take too much, lower the limit under System Protection, Configure (sysdm.cpl).",
            ),
            Kind::ReservedStorage => {
                Advice::LeaveAlone("Turning it off frees a few GB, but then updates can fail once the drive fills up.")
            }
            Kind::OldWindows => Advice::Clean("windows-old"),
            Kind::UpgradeLeftovers => Advice::Clean("upgrade-leftovers"),
            Kind::UpdateDownloads => Advice::Clean("windows-update-cache"),
            Kind::DeliveryOptimization => Advice::Clean("delivery-optimization"),
            Kind::CrashDumps => Advice::Clean("crash-dumps"),
        }
    }

    /// The help page for this item.
    pub fn help_id(self) -> String {
        let id = serde_json::to_value(self).ok().and_then(|v| v.as_str().map(str::to_owned));
        format!("windows-space/{}", id.unwrap_or_default())
    }
}

/// Where the previous Windows stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Previous {
    /// There is no Windows.old.
    None,
    /// In its first 10 days, when going back is still possible and
    /// Maintenance won't remove it.
    TooYoung {
        days: u64,
    },
    Removable,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub kind: Kind,
    /// `None` when it couldn't be measured (see `note`); 0 when absent.
    pub bytes: Option<u64>,
    /// Extra facts: a limit, a reason it couldn't be read, the breakdown.
    pub note: Option<String>,
    /// Set for Windows.old only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<Previous>,
}

impl Item {
    pub fn new(kind: Kind, bytes: Option<u64>, note: Option<String>) -> Self {
        Item {
            kind,
            bytes,
            note,
            previous: None,
        }
    }

    /// A Maintenance cleanup can remove it now: Windows.old in its first
    /// 10 days can't be.
    pub fn cleanable_now(&self) -> bool {
        matches!(self.kind.advice(), Advice::Clean(_)) && !matches!(self.previous, Some(Previous::TooYoung { .. }))
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct WindowsSpace {
    pub items: Vec<Item>,
}

impl WindowsSpace {
    /// Everything measured.
    pub fn total(&self) -> u64 {
        self.items.iter().filter_map(|i| i.bytes).sum()
    }

    /// What the safe cleanups would free now. A cleanup that needs admin
    /// isn't measured.
    pub fn cleanable(&self) -> u64 {
        self.items.iter().filter(|i| i.cleanable_now()).filter_map(|i| i.bytes).sum()
    }

    /// Largest first, unmeasured last.
    pub fn sort(&mut self) {
        self.items
            .sort_by_key(|i| (i.bytes.is_none(), std::cmp::Reverse(i.bytes.unwrap_or(0))));
    }
}

/// A size as DISM prints it ("9.21 GB", "512,40 MB", "0 bytes").
pub fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim();
    let split = text.find(|c: char| c.is_alphabetic())?;
    let (number, unit) = text.split_at(split);
    let number: f64 = number.trim().replace(',', ".").parse().ok()?;
    let scale = match unit.trim().to_ascii_lowercase().as_str() {
        "bytes" | "byte" | "b" => 1u64,
        "kb" => 1 << 10,
        "mb" => 1 << 20,
        "gb" => 1 << 30,
        "tb" => 1 << 40,
        _ => return None,
    };
    Some((number * scale as f64).round() as u64)
}

/// Space held by `fsutil storagereserve query C:`: for each reserve, the
/// larger of what it guarantees and what it uses.
pub fn parse_storage_reserve(output: &str) -> Option<u64> {
    let hex = |line: &str| {
        let at = line.find("0x")?;
        let digits: String = line[at + 2..].chars().take_while(char::is_ascii_hexdigit).collect();
        u64::from_str_radix(&digits, 16).ok()
    };
    let mut reserves: Vec<(u64, u64)> = Vec::new();
    for line in output.lines() {
        let label = line.split(':').next().unwrap_or("").trim().to_ascii_lowercase();
        if label == "reserve id" {
            reserves.push((0, 0));
        } else if let Some(last) = reserves.last_mut() {
            match label.as_str() {
                "space guarantee" => last.0 = hex(line).unwrap_or(0),
                "space used" => last.1 = hex(line).unwrap_or(0),
                _ => {}
            }
        }
    }
    (!reserves.is_empty()).then(|| reserves.iter().map(|&(g, u)| g.max(u)).sum())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_as_dism_prints_them() {
        assert_eq!(parse_size("9.21 GB"), Some(9889162199));
        assert_eq!(parse_size("512,5 MB"), Some(537_395_200));
        assert_eq!(parse_size("0 bytes"), Some(0));
        assert_eq!(parse_size("lots"), None);
    }

    #[test]
    fn storage_reserve_output() {
        let out = "Reserve ID:                 1\r\nFlags:                      0x00000000\r\nSpace Guarantee:            0x1a0000000       (6656 MB)\r\nSpace Used:                 0x22b1000         (34 MB)\r\n\r\nReserve ID:                 2\r\nFlags:                      0x00000000\r\nSpace Guarantee:            0x0               (0 MB)\r\nSpace Used:                 0x40000000        (1024 MB)\r\n";
        assert_eq!(parse_storage_reserve(out), Some(0x1_a000_0000 + 0x4000_0000));
        assert_eq!(
            parse_storage_reserve("Reserve ID: 1\nSpace Guarantee: 0x0 (0 MB)\nSpace Used: 0x0\n"),
            Some(0)
        );
        assert_eq!(parse_storage_reserve("Error: Access is denied."), None);
    }

    #[test]
    fn every_kind_has_words_and_a_help_page() {
        for k in Kind::ALL {
            assert!(!k.title().is_empty() && k.what().len() > 40, "{k:?}");
            assert!(k.help_id().starts_with("windows-space/") && k.help_id().len() > 14, "{k:?}");
        }
        assert_eq!(Kind::OldWindows.help_id(), "windows-space/old-windows");
    }

    #[test]
    fn totals_and_order() {
        let mut s = WindowsSpace {
            items: vec![
                Item::new(Kind::PageFile, Some(8 << 30), None),
                Item::new(Kind::ComponentStore, None, None),
                Item::new(Kind::UpdateDownloads, Some(2 << 30), None),
            ],
        };
        s.sort();
        assert_eq!(s.items[0].kind, Kind::PageFile);
        assert_eq!(s.items[2].kind, Kind::ComponentStore);
        assert_eq!((s.total(), s.cleanable()), (10 << 30, 2 << 30));
        // Crash dumps with a note about locations that need admin can
        // still be cleaned.
        s.items.push(Item::new(
            Kind::CrashDumps,
            Some(1 << 30),
            Some("4 locations need administrator rights.".into()),
        ));
        assert_eq!(s.cleanable(), 3 << 30);
    }

    /// Windows.old as the reader returns it in each state.
    #[test]
    fn windows_old_is_cleanable_only_once_old_enough() {
        let old = |bytes, note: &str, previous| Item {
            previous: Some(previous),
            ..Item::new(Kind::OldWindows, bytes, Some(note.into()).filter(|n: &String| !n.is_empty()))
        };
        let none = old(Some(0), "There is no previous Windows installation on this PC.", Previous::None);
        let young = old(Some(20 << 30), "Windows.old is 4 days old.", Previous::TooYoung { days: 4 });
        let unread = old(None, "Needs administrator rights to measure.", Previous::TooYoung { days: 4 });
        let ready = old(Some(20 << 30), "", Previous::Removable);
        assert!(none.cleanable_now());
        assert!(!young.cleanable_now() && !unread.cleanable_now());
        assert!(ready.cleanable_now());
        let s = WindowsSpace { items: vec![none, young] };
        assert_eq!(s.cleanable(), 0, "nothing there, and too young");
        let s = WindowsSpace { items: vec![ready] };
        assert_eq!(s.cleanable(), 20 << 30);
    }
}
