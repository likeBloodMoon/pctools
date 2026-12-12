//! Wi-Fi: signal grading, channels and congestion.
//!
//! Windows reports what the adapter hears through the WLAN API; this module
//! turns that into advice. On Windows 11 24H2 and later the API only answers
//! when the app may use location (Microsoft treats nearby networks as
//! location data), so a status can come back with `location_blocked` set.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub enum Band {
    Ghz2_4,
    Ghz5,
    Ghz6,
}

impl Band {
    pub fn label(self) -> &'static str {
        match self {
            Band::Ghz2_4 => "2.4 GHz",
            Band::Ghz5 => "5 GHz",
            Band::Ghz6 => "6 GHz",
        }
    }
}

/// Channel number from the centre frequency the driver reports.
pub fn channel_from_mhz(mhz: u32) -> Option<(Band, u16)> {
    match mhz {
        2484 => Some((Band::Ghz2_4, 14)),
        2412..=2472 if (mhz - 2407).is_multiple_of(5) => Some((Band::Ghz2_4, ((mhz - 2407) / 5) as u16)),
        // 6 GHz channel 2 is the odd one out at 5935 MHz.
        5935 => Some((Band::Ghz6, 2)),
        5955..=7115 if (mhz - 5950).is_multiple_of(5) => Some((Band::Ghz6, ((mhz - 5950) / 5) as u16)),
        5160..=5885 if (mhz - 5000).is_multiple_of(5) => Some((Band::Ghz5, ((mhz - 5000) / 5) as u16)),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum SignalGrade {
    Excellent,
    Good,
    Fair,
    Weak,
    Poor,
}

impl SignalGrade {
    /// Thresholds used by most vendors' site-survey guides: -67 dBm is the
    /// usual floor for calls and video, -75 dBm is where browsing suffers.
    pub fn from_rssi(dbm: i32) -> Self {
        match dbm {
            d if d >= -50 => SignalGrade::Excellent,
            d if d >= -60 => SignalGrade::Good,
            d if d >= -67 => SignalGrade::Fair,
            d if d >= -75 => SignalGrade::Weak,
            _ => SignalGrade::Poor,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SignalGrade::Excellent => "Excellent",
            SignalGrade::Good => "Good",
            SignalGrade::Fair => "Fair",
            SignalGrade::Weak => "Weak",
            SignalGrade::Poor => "Poor",
        }
    }

    pub fn advice(self) -> &'static str {
        match self {
            SignalGrade::Excellent | SignalGrade::Good => "Strong enough for anything, including calls and gaming.",
            SignalGrade::Fair => "Fine for browsing and video; calls may stutter now and then.",
            SignalGrade::Weak => "Expect slow pages and dropped calls. Move closer to the router or remove obstacles.",
            SignalGrade::Poor => "Barely connected. Move closer, raise the router, or add a mesh point or repeater.",
        }
    }
}

/// Windows' 0-100 "link quality" maps linearly onto -100..-50 dBm.
pub fn quality_to_rssi(quality: u32) -> i32 {
    (quality.min(100) as i32) / 2 - 100
}

/// One access point (BSS) the adapter can hear.
#[derive(Debug, Clone, Serialize)]
pub struct WifiNetwork {
    pub ssid: String,
    pub bssid: String,
    pub rssi_dbm: i32,
    pub frequency_mhz: u32,
    pub band: Option<Band>,
    pub channel: Option<u16>,
    pub secured: bool,
}

impl WifiNetwork {
    pub fn new(ssid: String, bssid: String, rssi_dbm: i32, frequency_mhz: u32, secured: bool) -> Self {
        let bc = channel_from_mhz(frequency_mhz);
        Self {
            ssid,
            bssid,
            rssi_dbm,
            frequency_mhz,
            band: bc.map(|b| b.0),
            channel: bc.map(|b| b.1),
            secured,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WifiConnection {
    pub ssid: String,
    pub bssid: String,
    pub rssi_dbm: i32,
    pub channel: Option<u16>,
    pub band: Option<Band>,
    pub rx_mbps: u32,
    pub tx_mbps: u32,
    /// "Wi-Fi 6 (802.11ax)" and so on.
    pub standard: String,
    pub security: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct WifiStatus {
    pub interface: String,
    /// The interface's GUID, "{...}", as the adapter list names it too.
    pub guid: String,
    pub connection: Option<WifiConnection>,
    pub networks: Vec<WifiNetwork>,
    /// Windows refused the scan because location access is off for apps.
    pub location_blocked: bool,
}

/// How crowded one channel is, from this PC's point of view.
#[derive(Debug, Clone, Serialize)]
pub struct ChannelLoad {
    pub band: Band,
    pub channel: u16,
    /// Networks on exactly this channel.
    pub networks: usize,
    /// Interference score: neighbours weighted by strength and, on 2.4 GHz,
    /// by how much their channel overlaps. Lower is better.
    pub score: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WifiAdvice {
    pub signal: Option<SignalGrade>,
    pub loads: Vec<ChannelLoad>,
    /// Plain-language suggestions, most useful first.
    pub tips: Vec<String>,
}

/// A neighbour heard at -40 dBm hurts much more than one at -85 dBm.
fn strength_weight(rssi: i32) -> f64 {
    ((rssi as f64 + 95.0) / 45.0).clamp(0.05, 1.0)
}

/// 2.4 GHz channels are 5 MHz apart but 20 MHz wide, so anything closer
/// than five channels overlaps. 1, 6 and 11 are the only clean set.
fn overlap_24(a: u16, b: u16) -> f64 {
    let d = a.abs_diff(b) as f64;
    if d >= 5.0 { 0.0 } else { 1.0 - d / 5.0 }
}

const CLEAN_24: [u16; 3] = [1, 6, 11];
/// Non-DFS 5 GHz channels every router supports; DFS channels can be cleaner
/// but a radar event moves the network, so they are not suggested.
const COMMON_5: [u16; 8] = [36, 40, 44, 48, 149, 153, 157, 161];

pub fn channel_loads(networks: &[WifiNetwork], own_bssid: Option<&str>) -> Vec<ChannelLoad> {
    let others: Vec<&WifiNetwork> = networks.iter().filter(|n| Some(n.bssid.as_str()) != own_bssid).collect();
    let mut loads = Vec::new();
    for ch in CLEAN_24 {
        let mut score = 0.0;
        let mut on = 0;
        for n in others.iter().filter(|n| n.band == Some(Band::Ghz2_4)) {
            let c = n.channel.unwrap_or(0);
            score += overlap_24(ch, c) * strength_weight(n.rssi_dbm);
            on += usize::from(c == ch);
        }
        loads.push(ChannelLoad {
            band: Band::Ghz2_4,
            channel: ch,
            networks: on,
            score,
        });
    }
    for ch in COMMON_5 {
        let same: Vec<_> = others
            .iter()
            .filter(|n| n.band == Some(Band::Ghz5) && n.channel == Some(ch))
            .collect();
        let score = same.iter().map(|n| strength_weight(n.rssi_dbm)).sum();
        loads.push(ChannelLoad {
            band: Band::Ghz5,
            channel: ch,
            networks: same.len(),
            score,
        });
    }
    loads
}

fn best(loads: &[ChannelLoad], band: Band) -> Option<&ChannelLoad> {
    loads
        .iter()
        .filter(|l| l.band == band)
        .min_by(|a, b| a.score.total_cmp(&b.score).then(a.channel.cmp(&b.channel)))
}

fn load_at(loads: &[ChannelLoad], band: Band, channel: u16) -> Option<f64> {
    loads.iter().find(|l| l.band == band && l.channel == channel).map(|l| l.score)
}

/// The connection's channel and a clearly quieter one in the same band,
/// when there is one.
pub fn quieter_channel<'a>(c: &WifiConnection, loads: &'a [ChannelLoad]) -> Option<(u16, &'a ChannelLoad)> {
    let (band, ch) = (c.band?, c.channel?);
    let current = match band {
        Band::Ghz2_4 => CLEAN_24
            .iter()
            .map(|&k| overlap_24(k, ch) * load_at(loads, band, k).unwrap_or(0.0))
            .fold(0.0, f64::max),
        Band::Ghz5 => load_at(loads, band, ch)?,
        Band::Ghz6 => return None,
    };
    best(loads, band)
        .filter(|b| b.channel != ch && current - b.score >= 0.75)
        .map(|b| (ch, b))
}

pub fn advise(status: &WifiStatus) -> WifiAdvice {
    let conn = status.connection.as_ref();
    let own = conn.map(|c| c.bssid.as_str());
    let loads = channel_loads(&status.networks, own);
    let signal = conn.map(|c| SignalGrade::from_rssi(c.rssi_dbm));
    let mut tips = Vec::new();

    if status.location_blocked {
        tips.push(
            "Windows hides nearby networks until location access is allowed for apps. Turn it on to see channels and congestion.".into(),
        );
    }
    if let (Some(c), Some(grade)) = (conn, signal)
        && grade >= SignalGrade::Weak
    {
        tips.push(format!(
            "Signal is {} ({} dBm). {}",
            grade.label().to_lowercase(),
            c.rssi_dbm,
            grade.advice()
        ));
    }

    if let Some(c) = conn {
        // Same network name on 5 GHz with a usable signal: the faster band is right there.
        if c.band == Some(Band::Ghz2_4)
            && let Some(alt) = status
                .networks
                .iter()
                .filter(|n| n.ssid == c.ssid && matches!(n.band, Some(Band::Ghz5 | Band::Ghz6)) && n.rssi_dbm >= -70)
                .max_by_key(|n| n.rssi_dbm)
        {
            tips.push(format!(
                "You are on 2.4 GHz, but \"{}\" is also available on {} at {} dBm. 5 GHz is usually several times faster and less crowded; \
                 forget the network and reconnect, or give the bands different names on the router.",
                c.ssid,
                alt.band.map(Band::label).unwrap_or("5 GHz"),
                alt.rssi_dbm
            ));
        }

        if let (Some(Band::Ghz2_4), Some(ch)) = (c.band, c.channel)
            && !CLEAN_24.contains(&ch)
        {
            tips.push(format!(
                "Your router is on channel {ch}, which overlaps two of the clean channels (1, 6, 11). Set it to one of those."
            ));
        }
        if let Some((ch, b)) = quieter_channel(c, &loads) {
            tips.push(format!(
                "Channel {ch} is busy around you. Channel {} looks quieter ({} other network{} on it); change it in the router's wireless settings.",
                b.channel,
                b.networks,
                if b.networks == 1 { "" } else { "s" }
            ));
        }
    }

    let crowded_24 = status.networks.iter().filter(|n| n.band == Some(Band::Ghz2_4)).count();
    if crowded_24 >= 15 && conn.is_some_and(|c| c.band == Some(Band::Ghz2_4)) {
        tips.push(format!(
            "{crowded_24} networks share 2.4 GHz here. If your devices support 5 GHz, use it."
        ));
    }

    WifiAdvice { signal, loads, tips }
}

/// "802.11ax" style names from the WLAN API's PHY type number.
pub fn standard_name(phy: u32) -> &'static str {
    match phy {
        4 => "802.11a",
        5 => "802.11b",
        6 => "802.11g",
        7 => "Wi-Fi 4 (802.11n)",
        8 => "Wi-Fi 5 (802.11ac)",
        9 => "802.11ad",
        10 => "Wi-Fi 6 (802.11ax)",
        11 => "Wi-Fi 7 (802.11be)",
        _ => "Wi-Fi",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(ssid: &str, bssid: &str, rssi: i32, mhz: u32) -> WifiNetwork {
        WifiNetwork::new(ssid.into(), bssid.into(), rssi, mhz, true)
    }

    #[test]
    fn channels_from_frequency() {
        assert_eq!(channel_from_mhz(2412), Some((Band::Ghz2_4, 1)));
        assert_eq!(channel_from_mhz(2437), Some((Band::Ghz2_4, 6)));
        assert_eq!(channel_from_mhz(2462), Some((Band::Ghz2_4, 11)));
        assert_eq!(channel_from_mhz(2484), Some((Band::Ghz2_4, 14)));
        assert_eq!(channel_from_mhz(5180), Some((Band::Ghz5, 36)));
        assert_eq!(channel_from_mhz(5745), Some((Band::Ghz5, 149)));
        assert_eq!(channel_from_mhz(5955), Some((Band::Ghz6, 1)));
        assert_eq!(channel_from_mhz(5935), Some((Band::Ghz6, 2)));
        assert_eq!(channel_from_mhz(6115), Some((Band::Ghz6, 33)));
        assert_eq!(channel_from_mhz(1000), None);
        assert_eq!(channel_from_mhz(2413), None);
    }

    #[test]
    fn signal_grades() {
        assert_eq!(SignalGrade::from_rssi(-45), SignalGrade::Excellent);
        assert_eq!(SignalGrade::from_rssi(-60), SignalGrade::Good);
        assert_eq!(SignalGrade::from_rssi(-67), SignalGrade::Fair);
        assert_eq!(SignalGrade::from_rssi(-72), SignalGrade::Weak);
        assert_eq!(SignalGrade::from_rssi(-90), SignalGrade::Poor);
        assert_eq!(quality_to_rssi(100), -50);
        assert_eq!(quality_to_rssi(0), -100);
        assert_eq!(quality_to_rssi(250), -50);
    }

    #[test]
    fn overlap_rules() {
        assert_eq!(overlap_24(1, 6), 0.0);
        assert_eq!(overlap_24(6, 6), 1.0);
        assert!(overlap_24(6, 4) > 0.5);
        assert_eq!(overlap_24(1, 11), 0.0);
    }

    fn connected(ch_mhz: u32, rssi: i32, networks: Vec<WifiNetwork>) -> WifiStatus {
        let (band, channel) = channel_from_mhz(ch_mhz).unwrap();
        WifiStatus {
            interface: "Wi-Fi".into(),
            guid: String::new(),
            connection: Some(WifiConnection {
                ssid: "Home".into(),
                bssid: "aa:aa".into(),
                rssi_dbm: rssi,
                channel: Some(channel),
                band: Some(band),
                rx_mbps: 144,
                tx_mbps: 144,
                standard: "Wi-Fi 4 (802.11n)".into(),
                security: "WPA2-Personal".into(),
            }),
            networks,
            location_blocked: false,
        }
    }

    #[test]
    fn suggests_quieter_channel_and_5ghz() {
        let mut nets = vec![net("Home", "aa:aa", -55, 2437), net("Home", "aa:ab", -62, 5180)];
        for i in 0..5 {
            nets.push(net(&format!("N{i}"), &format!("bb:{i}"), -50, 2437));
        }
        nets.push(net("Far", "cc:1", -88, 2412));
        let advice = advise(&connected(2437, -55, nets));
        let text = advice.tips.join("\n");
        assert!(text.contains("Channel 6 is busy"), "{text}");
        assert!(text.contains("Channel 1") || text.contains("Channel 11"), "{text}");
        assert!(text.contains("also available on 5 GHz at -62 dBm"), "{text}");
        assert_eq!(advice.signal, Some(SignalGrade::Good));
        // Own BSS is not counted as a neighbour.
        let ch6 = advice.loads.iter().find(|l| l.band == Band::Ghz2_4 && l.channel == 6).unwrap();
        assert_eq!(ch6.networks, 5);
    }

    #[test]
    fn quiet_air_gives_no_channel_tip() {
        let nets = vec![net("Home", "aa:aa", -55, 2412), net("Other", "bb:1", -85, 2462)];
        let advice = advise(&connected(2412, -55, nets));
        assert!(advice.tips.is_empty(), "{:?}", advice.tips);
    }

    #[test]
    fn overlapping_channel_and_weak_signal() {
        let advice = advise(&connected(2427, -78, vec![]));
        let text = advice.tips.join("\n");
        assert!(text.contains("channel 4"), "{text}");
        assert!(text.contains("Signal is poor") || text.contains("Signal is weak"), "{text}");
    }

    #[test]
    fn weak_5ghz_alternative_is_ignored() {
        let nets = vec![net("Home", "aa:ab", -80, 5180)];
        let advice = advise(&connected(2412, -50, nets));
        assert!(advice.tips.iter().all(|t| !t.contains("also available")));
    }

    #[test]
    fn location_blocked_is_explained() {
        let s = WifiStatus {
            location_blocked: true,
            ..Default::default()
        };
        assert!(advise(&s).tips[0].contains("location"));
    }
}
