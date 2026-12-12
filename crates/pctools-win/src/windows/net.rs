//! Adapters (IP Helper), ICMP echo, reverse DNS and the WLAN API.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Once;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::Networking::WinSock::{
    GetNameInfoW, NI_NAMEREQD, SOCKADDR, SOCKADDR_IN, SOCKET_ADDRESS, WSADATA, WSAStartup, socklen_t,
};
use windows::core::GUID;

use pctools_core::net::wifi::{WifiConnection, WifiNetwork, WifiStatus, quality_to_rssi, standard_name};
use pctools_core::net::{Adapter, AdapterKind, DnsConfig, HopReply, NetProbe};

#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsNet;

impl NetProbe for WindowsNet {
    fn adapters(&self) -> Result<Vec<Adapter>> {
        adapters()
    }
    fn ping(&self, target: Ipv4Addr, timeout: Duration) -> Option<f64> {
        match echo(target, 32, 128, false, timeout) {
            Echo::Reply { from, ms } if from == target => Some(ms),
            _ => None,
        }
    }
    fn ping_ttl(&self, target: Ipv4Addr, ttl: u8, timeout: Duration) -> HopReply {
        match echo(target, 32, ttl, false, timeout) {
            Echo::Reply { from, ms } => HopReply::Reached { from, rtt_ms: ms },
            Echo::TtlExpired { from, ms } => HopReply::Transit { from, rtt_ms: ms },
            _ => HopReply::NoReply,
        }
    }
    fn ping_df(&self, target: Ipv4Addr, payload: u16, timeout: Duration) -> Option<bool> {
        match echo(target, payload, 128, true, timeout) {
            Echo::Reply { .. } => Some(true),
            Echo::TooBig => Some(false),
            _ => None,
        }
    }
    fn reverse_name(&self, address: Ipv4Addr) -> Option<String> {
        reverse_name(address)
    }
}

/// `SOCKADDR` bytes: family at 0, IPv4 at 4..8, IPv6 at 8..24.
fn ip_of(sa: &SOCKET_ADDRESS) -> Option<IpAddr> {
    if sa.lpSockaddr.is_null() {
        return None;
    }
    let len = sa.iSockaddrLength as usize;
    let bytes = unsafe { std::slice::from_raw_parts(sa.lpSockaddr as *const u8, len) };
    match (u16::from_ne_bytes([bytes[0], bytes[1]]), len) {
        (2, 16..) => Some(IpAddr::V4(Ipv4Addr::new(bytes[4], bytes[5], bytes[6], bytes[7]))),
        (23, 28..) => Some(IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(&bytes[8..24]).ok()?))),
        _ => None,
    }
}

fn wide(p: windows::core::PWSTR) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { p.to_string().unwrap_or_default() }
    }
}

fn adapters() -> Result<Vec<Adapter>> {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    let mut size = 16 * 1024u32;
    let mut buffer: Vec<u64> = Vec::new();
    // The list can grow between the size query and the call; retry a few times.
    for _ in 0..4 {
        buffer = vec![0; size as usize / 8 + 1];
        let rc = unsafe { GetAdaptersAddresses(0, flags, None, Some(buffer.as_mut_ptr().cast()), &mut size) };
        match rc {
            0 => break,
            111 => continue, // ERROR_BUFFER_OVERFLOW: `size` now holds what is needed
            e => bail!("GetAdaptersAddresses failed with error {e}"),
        }
    }
    let mut out = Vec::new();
    let mut node = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while let Some(a) = unsafe { node.as_ref() } {
        let collect = |mut p: *const IP_ADAPTER_UNICAST_ADDRESS_LH| {
            let mut v = Vec::new();
            while let Some(u) = unsafe { p.as_ref() } {
                v.extend(ip_of(&u.Address));
                p = u.Next;
            }
            v
        };
        let unicast = collect(a.FirstUnicastAddress);
        let mut gateways = Vec::new();
        let mut g = a.FirstGatewayAddress as *const IP_ADAPTER_GATEWAY_ADDRESS_LH;
        while let Some(x) = unsafe { g.as_ref() } {
            gateways.extend(ip_of(&x.Address));
            g = x.Next;
        }
        let mut dns_servers = Vec::new();
        let mut d = a.FirstDnsServerAddress as *const IP_ADAPTER_DNS_SERVER_ADDRESS_XP;
        while let Some(x) = unsafe { d.as_ref() } {
            dns_servers.extend(ip_of(&x.Address));
            d = x.Next;
        }
        let description = wide(a.Description);
        let mac = a.PhysicalAddress[..(a.PhysicalAddressLength as usize).min(8)]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join("-");
        out.push(Adapter {
            name: wide(a.FriendlyName),
            kind: AdapterKind::from_if_type(a.IfType, &description),
            description,
            id: unsafe { a.AdapterName.to_string().unwrap_or_default() },
            index: unsafe { a.Anonymous1.Anonymous.IfIndex },
            up: a.OperStatus == IfOperStatusUp,
            mac,
            ipv4: unicast
                .iter()
                .filter_map(|i| if let IpAddr::V4(v) = i { Some(*v) } else { None })
                .collect(),
            ipv6: unicast
                .iter()
                .filter_map(|i| if let IpAddr::V6(v) = i { Some(*v) } else { None })
                .collect(),
            gateways,
            dns_servers,
            dhcp: unsafe { a.Anonymous2.Flags } & IP_ADAPTER_DHCP_ENABLED != 0,
            link_speed_bps: a.ReceiveLinkSpeed.max(a.TransmitLinkSpeed),
            mtu: a.Mtu,
        });
        node = a.Next;
    }
    Ok(out)
}

enum Echo {
    Reply { from: Ipv4Addr, ms: f64 },
    TtlExpired { from: Ipv4Addr, ms: f64 },
    TooBig,
    Lost,
}

/// One ICMP echo. IcmpSendEcho reports whole milliseconds, so the round trip
/// is timed here instead; a LAN answer then reads 0.4 ms, not 0.
fn echo(target: Ipv4Addr, payload: u16, ttl: u8, dont_fragment: bool, timeout: Duration) -> Echo {
    let Ok(handle) = (unsafe { IcmpCreateFile() }) else {
        return Echo::Lost;
    };
    let data = vec![0x61u8; payload as usize];
    let options = IP_OPTION_INFORMATION {
        Ttl: ttl,
        Flags: if dont_fragment { 2 } else { 0 },
        ..Default::default()
    };
    let mut reply = vec![0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + payload as usize + 8 + 64];
    let started = Instant::now();
    let n = unsafe {
        IcmpSendEcho(
            handle,
            u32::from_ne_bytes(target.octets()),
            data.as_ptr().cast(),
            payload,
            Some(&options),
            reply.as_mut_ptr().cast(),
            reply.len() as u32,
            timeout.as_millis().clamp(1, u32::MAX as u128) as u32,
        )
    };
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let _ = unsafe { IcmpCloseHandle(handle) };
    if n == 0 {
        // A "packet too big" answer arrives as an error, not a reply.
        return if unsafe { windows::Win32::Foundation::GetLastError() }.0 == 11009 {
            Echo::TooBig
        } else {
            Echo::Lost
        };
    }
    let r = unsafe { &*(reply.as_ptr() as *const ICMP_ECHO_REPLY) };
    let from = Ipv4Addr::from(r.Address.to_ne_bytes());
    match r.Status {
        0 => Echo::Reply { from, ms },
        11013 => Echo::TtlExpired { from, ms },
        11009 => Echo::TooBig,
        _ => Echo::Lost,
    }
}

fn reverse_name(address: Ipv4Addr) -> Option<String> {
    static WINSOCK: Once = Once::new();
    WINSOCK.call_once(|| {
        let mut data = WSADATA::default();
        let _ = unsafe { WSAStartup(0x0202, &mut data) };
    });
    let mut sa = SOCKADDR_IN {
        sin_family: windows::Win32::Networking::WinSock::AF_INET,
        ..Default::default()
    };
    sa.sin_addr.S_un.S_addr = u32::from_ne_bytes(address.octets());
    let mut host = [0u16; 1025];
    let rc = unsafe {
        GetNameInfoW(
            &sa as *const SOCKADDR_IN as *const SOCKADDR,
            socklen_t(std::mem::size_of::<SOCKADDR_IN>() as i32),
            Some(&mut host),
            None,
            NI_NAMEREQD as i32,
        )
    };
    let end = host.iter().position(|c| *c == 0).unwrap_or(host.len());
    (rc == 0 && end > 0).then(|| String::from_utf16_lossy(&host[..end]))
}

/// Static DNS servers from the registry; an empty `NameServer` means DHCP.
pub fn dns_config(adapter_id: &str) -> Result<DnsConfig> {
    let hklm = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE);
    let read = |service: &str| -> Option<Vec<IpAddr>> {
        let key = hklm
            .open_subkey(format!(
                r"SYSTEM\CurrentControlSet\Services\{service}\Parameters\Interfaces\{adapter_id}"
            ))
            .ok()?;
        let value: String = key.get_value("NameServer").ok()?;
        let list: Vec<IpAddr> = value.split([',', ' ']).filter_map(|s| s.trim().parse().ok()).collect();
        (!list.is_empty()).then_some(list)
    };
    Ok(DnsConfig {
        ipv4: read("Tcpip"),
        ipv6: read("Tcpip6"),
    })
}

struct Wlan(HANDLE);

impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

fn ssid(s: &DOT11_SSID) -> String {
    String::from_utf8_lossy(&s.ucSSID[..(s.uSSIDLength as usize).min(32)]).into_owned()
}

fn bssid(b: &[u8; 6]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":")
}

fn security_name(auth: i32) -> &'static str {
    match auth {
        1 => "Open",
        2 => "WEP",
        3 | 6 => "WPA2-Enterprise",
        4 => "WPA-Personal",
        7 => "WPA2-Personal",
        8 | 11 => "WPA3-Enterprise",
        9 => "WPA3-Personal",
        10 => "Enhanced Open",
        _ => "Secured",
    }
}

const ERROR_ACCESS_DENIED: u32 = 5;

/// The connected Wi-Fi interface, or the first: what it is connected to and
/// what it can hear.
/// `Ok(None)` when the PC has no Wi-Fi adapter.
pub fn wifi_status() -> Result<Option<WifiStatus>> {
    let mut version = 0;
    let mut handle = HANDLE::default();
    let rc = unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) };
    if rc != 0 {
        // The WLAN service is not running: no Wi-Fi hardware, or it is off.
        return Ok(None);
    }
    let wlan = Wlan(handle);
    let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
    if unsafe { WlanEnumInterfaces(wlan.0, None, &mut list) } != 0 || list.is_null() {
        return Ok(None);
    }
    // SAFETY: Windows wrote `dwNumberOfItems` entries from InterfaceInfo
    // on; they are copied out before the list is freed.
    let info = unsafe {
        let l = &*list;
        let all = std::slice::from_raw_parts(l.InterfaceInfo.as_ptr(), l.dwNumberOfItems as usize);
        // The connected interface, when a PC has more than one.
        all.iter()
            .find(|i| i.isState == wlan_interface_state_connected)
            .or(all.first())
            .map(|i| (i.InterfaceGuid, String::from_utf16_lossy(&i.strInterfaceDescription)))
    };
    unsafe { WlanFreeMemory(list.cast()) };
    let Some((guid, description)) = info else { return Ok(None) };
    let mut status = WifiStatus {
        interface: description.trim_end_matches('\0').to_string(),
        guid: format!("{{{guid:?}}}"),
        ..Default::default()
    };

    let (connection, denied) = current_connection(&wlan, &guid);
    status.connection = connection;
    let (networks, denied_scan) = bss_list(&wlan, &guid);
    status.networks = networks;
    status.location_blocked = denied || denied_scan;

    // The connected BSS's channel comes from the scan list when available.
    if let Some(c) = status.connection.as_mut()
        && let Some(n) = status.networks.iter().find(|n| n.bssid == c.bssid)
    {
        c.channel = n.channel;
        c.band = n.band;
        c.rssi_dbm = n.rssi_dbm;
    }
    Ok(Some(status))
}

fn current_connection(wlan: &Wlan, guid: &GUID) -> (Option<WifiConnection>, bool) {
    let mut size = 0u32;
    let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
    let rc = unsafe { WlanQueryInterface(wlan.0, guid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None) };
    if rc != 0 || data.is_null() {
        return (None, rc == ERROR_ACCESS_DENIED);
    }
    let attrs = unsafe { &*(data as *const WLAN_CONNECTION_ATTRIBUTES) };
    let assoc = &attrs.wlanAssociationAttributes;
    let connected = attrs.isState == wlan_interface_state_connected;
    let mut conn = WifiConnection {
        ssid: ssid(&assoc.dot11Ssid),
        bssid: bssid(&assoc.dot11Bssid),
        rssi_dbm: quality_to_rssi(assoc.wlanSignalQuality),
        channel: None,
        band: None,
        rx_mbps: assoc.ulRxRate / 1000,
        tx_mbps: assoc.ulTxRate / 1000,
        standard: standard_name(assoc.dot11PhyType.0 as u32).to_string(),
        security: security_name(attrs.wlanSecurityAttributes.dot11AuthAlgorithm.0).to_string(),
    };
    unsafe { WlanFreeMemory(data) };

    // Exact RSSI and channel number, when the driver answers.
    let mut rssi: *mut core::ffi::c_void = std::ptr::null_mut();
    if unsafe { WlanQueryInterface(wlan.0, guid, wlan_intf_opcode_rssi, None, &mut size, &mut rssi, None) } == 0 && !rssi.is_null() {
        let v = unsafe { *(rssi as *const i32) };
        if (-100..0).contains(&v) {
            conn.rssi_dbm = v;
        }
        unsafe { WlanFreeMemory(rssi) };
    }
    let mut ch: *mut core::ffi::c_void = std::ptr::null_mut();
    if unsafe { WlanQueryInterface(wlan.0, guid, wlan_intf_opcode_channel_number, None, &mut size, &mut ch, None) } == 0 && !ch.is_null() {
        // The band comes from the scan list: 6 GHz reuses 2.4 GHz numbers.
        conn.channel = Some(unsafe { *(ch as *const u32) } as u16);
        unsafe { WlanFreeMemory(ch) };
    }
    (connected.then_some(conn), false)
}

fn bss_list(wlan: &Wlan, guid: &GUID) -> (Vec<WifiNetwork>, bool) {
    let mut list: *mut WLAN_BSS_LIST = std::ptr::null_mut();
    let rc = unsafe { WlanGetNetworkBssList(wlan.0, guid, None, dot11_BSS_type_any, false, None, &mut list) };
    if rc != 0 || list.is_null() {
        return (Vec::new(), rc == ERROR_ACCESS_DENIED);
    }
    let networks = unsafe {
        let l = &*list;
        let entries = std::slice::from_raw_parts(l.wlanBssEntries.as_ptr(), l.dwNumberOfItems as usize);
        entries
            .iter()
            .map(|e| {
                WifiNetwork::new(
                    ssid(&e.dot11Ssid),
                    bssid(&e.dot11Bssid),
                    e.lRssi,
                    e.ulChCenterFrequency / 1000,
                    e.usCapabilityInformation & 0x10 != 0,
                )
            })
            .collect()
    };
    unsafe { WlanFreeMemory(list.cast()) };
    (networks, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(security_name(7), "WPA2-Personal");
        assert_eq!(bssid(&[0xaa, 0xbb, 0, 1, 2, 0xff]), "aa:bb:00:01:02:ff");
    }
}
