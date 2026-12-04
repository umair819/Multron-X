use anyhow::Result;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
pub const DEFAULT_STALL_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterKind {
    Ethernet,
    Wifi,
    UsbTethering,
    Virtual,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAdapterInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: AdapterKind,
    pub ip: String,
    pub gateway: Option<String>,
    pub luid: u64,
    pub is_ipv4: bool,
    pub is_loopback: bool,
    pub connected: bool,
    pub enabled: bool,
    pub link_speed_bps: u64,
    pub rx_bps: u64,
    pub tx_bps: u64,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct RawInterface {
    pub name: String,
    pub description: String,
    pub if_type: u32,
    pub luid: u64,
    pub ip: IpAddr,
    pub gateway: Option<IpAddr>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub link_speed_bps: u64,
}

const VIRTUAL_NAME_HINTS: &[&str] = &[
    "vethernet",
    "docker",
    "veth",
    "virbr",
    "vmnet",
    "virtualbox",
    "hyper-v",
    "wsl",
    "tailscale",
    "zerotier",
    "wireguard",
    "openvpn",
    "wintun",
    "tap-windows",
    "loopback",
];

const USB_TETHER_HINTS: &[&str] = &[
    "rndis",
    "remote ndis",
    "usb",
    "tether",
    "android",
    "apple mobile",
    "iphone",
    "cdc ncm",
    "mobile broadband",
    "wwan",
];

const WIFI_HINTS: &[&str] = &["wi-fi", "wifi", "wlan", "802.11", "wireless"];

fn is_link_local(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_link_local(),
        IpAddr::V6(v6) => (v6.segments()[0] & 0xffc0) == 0xfe80,
    }
}

pub fn classify_kind(name: &str, description: &str, if_type: u32, ip: &IpAddr) -> AdapterKind {
    let combined = format!("{} {}", name, description).to_ascii_lowercase();
    if ip.is_loopback()
        || if_type == 53
        || if_type == 131
        || VIRTUAL_NAME_HINTS.iter().any(|h| combined.contains(h))
    {
        return AdapterKind::Virtual;
    }
    if USB_TETHER_HINTS.iter().any(|h| combined.contains(h)) || if_type == 243 || if_type == 244 {
        return AdapterKind::UsbTethering;
    }
    if if_type == 71 || WIFI_HINTS.iter().any(|h| combined.contains(h)) {
        return AdapterKind::Wifi;
    }
    if if_type == 6 {
        return AdapterKind::Ethernet;
    }
    AdapterKind::Other
}

fn classify_raw(raw: &RawInterface) -> NetworkAdapterInfo {
    let is_ipv4 = raw.ip.is_ipv4();
    let is_loopback = raw.ip.is_loopback();
    let kind = classify_kind(&raw.name, &raw.description, raw.if_type, &raw.ip);
    let usable = is_ipv4
        && !is_loopback
        && !is_link_local(&raw.ip)
        && kind != AdapterKind::Virtual
        && raw.gateway.is_some();

    NetworkAdapterInfo {
        id: format!("{}:{}", raw.name, raw.ip),
        name: raw.name.clone(),
        description: raw.description.clone(),
        kind,
        ip: raw.ip.to_string(),
        gateway: raw.gateway.map(|g| g.to_string()),
        luid: raw.luid,
        is_ipv4,
        is_loopback,
        connected: usable,
        enabled: usable,
        link_speed_bps: raw.link_speed_bps,
        rx_bps: 0,
        tx_bps: 0,
        total_rx_bytes: raw.rx_bytes,
        total_tx_bytes: raw.tx_bytes,
    }
}

#[derive(Debug, Clone)]
struct CounterSample {
    rx_bytes: u64,
    tx_bytes: u64,
    at: Instant,
}

pub struct NetworkManager {
    adapters: RwLock<Vec<NetworkAdapterInfo>>,
    disabled_ids: RwLock<HashSet<String>>,
    manual_enabled_ids: RwLock<HashSet<String>>,
    prev_counters: RwLock<HashMap<u64, CounterSample>>,
    auto_select: RwLock<bool>,
}

impl NetworkManager {
    pub fn new() -> Arc<Self> {
        let mgr = Arc::new(Self {
            adapters: RwLock::new(Vec::new()),
            disabled_ids: RwLock::new(HashSet::new()),
            manual_enabled_ids: RwLock::new(HashSet::new()),
            prev_counters: RwLock::new(HashMap::new()),
            auto_select: RwLock::new(true),
        });
        let _ = mgr.refresh();
        mgr
    }

    pub fn set_auto_select(&self, auto: bool) {
        *self.auto_select.write() = auto;
    }

    pub fn is_auto_select(&self) -> bool {
        *self.auto_select.read()
    }

    pub fn set_adapter_enabled(&self, id: &str, enabled: bool) -> Vec<NetworkAdapterInfo> {
        if enabled {
            self.disabled_ids.write().remove(id);
            self.manual_enabled_ids.write().insert(id.to_string());
        } else {
            self.disabled_ids.write().insert(id.to_string());
            self.manual_enabled_ids.write().remove(id);
        }
        let mut list = self.adapters.write();
        for a in list.iter_mut() {
            if a.id == id {
                a.enabled = enabled && a.is_ipv4 && !a.is_loopback;
            }
        }
        list.clone()
    }

    pub fn refresh(&self) -> Result<Vec<NetworkAdapterInfo>> {
        let raws = sys::list_operational_interfaces()?;
        let now = Instant::now();
        let mut prev_map = self.prev_counters.write();
        let disabled = self.disabled_ids.read();
        let manual_en = self.manual_enabled_ids.read();

        let mut list = Vec::with_capacity(raws.len());
        let mut seen_ids = HashSet::new();

        for raw in raws {
            let mut info = classify_raw(&raw);
            if !seen_ids.insert(info.id.clone()) {
                continue;
            }
            if disabled.contains(&info.id) {
                info.enabled = false;
            } else if manual_en.contains(&info.id) && info.is_ipv4 && !info.is_loopback {
                info.enabled = true;
            }

            if info.luid != 0 {
                if let Some(prev) = prev_map.get(&info.luid) {
                    let dt = now.duration_since(prev.at).as_secs_f64();
                    if dt > 0.05 {
                        let drx = raw.rx_bytes.saturating_sub(prev.rx_bytes);
                        let dtx = raw.tx_bytes.saturating_sub(prev.tx_bytes);
                        info.rx_bps = ((drx as f64 * 8.0) / dt) as u64;
                        info.tx_bps = ((dtx as f64 * 8.0) / dt) as u64;
                    }
                }
                prev_map.insert(
                    info.luid,
                    CounterSample {
                        rx_bytes: raw.rx_bytes,
                        tx_bytes: raw.tx_bytes,
                        at: now,
                    },
                );
            }
            list.push(info);
        }

        list.sort_by(|a, b| {
            b.enabled
                .cmp(&a.enabled)
                .then_with(|| b.connected.cmp(&a.connected))
                .then_with(|| a.name.cmp(&b.name))
        });

        *self.adapters.write() = list.clone();
        Ok(list)
    }

    pub fn list(&self) -> Vec<NetworkAdapterInfo> {
        self.adapters.read().clone()
    }

    pub fn active_download_adapters(&self) -> Vec<NetworkAdapterInfo> {
        self.adapters
            .read()
            .iter()
            .filter(|a| a.enabled && a.is_ipv4 && !a.is_loopback)
            .cloned()
            .collect()
    }
}

pub fn build_bound_http_client(
    local_ip: Option<IpAddr>,
    stall_timeout: Duration,
) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent("MultronX/0.1")
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(stall_timeout)
        .pool_max_idle_per_host(8);

    if let Some(ip) = local_ip {
        builder = builder.local_address(ip);
    }

    Ok(builder.build()?)
}

#[cfg(windows)]
mod sys {
    use super::RawInterface;
    use anyhow::{bail, Result};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, ERROR_SUCCESS, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GetIfEntry2, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST,
        GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
        IP_ADAPTER_GATEWAY_ADDRESS_LH, IP_ADAPTER_UNICAST_ADDRESS_LH, MIB_IF_ROW2,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{
        IpDadStatePreferred, AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6,
    };

    unsafe fn wide_to_string(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0;
        while *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }

    unsafe fn sockaddr_to_ip(addr: *const SOCKADDR) -> Option<IpAddr> {
        if addr.is_null() {
            return None;
        }
        match (*addr).sa_family {
            AF_INET => {
                let sin = &*(addr as *const SOCKADDR_IN);
                Some(IpAddr::V4(Ipv4Addr::from(
                    sin.sin_addr.S_un.S_addr.to_ne_bytes(),
                )))
            }
            AF_INET6 => {
                let sin6 = &*(addr as *const SOCKADDR_IN6);
                Some(IpAddr::V6(Ipv6Addr::from(sin6.sin6_addr.u.Byte)))
            }
            _ => None,
        }
    }

    pub(super) fn list_operational_interfaces() -> Result<Vec<RawInterface>> {
        let flags = GAA_FLAG_SKIP_ANYCAST
            | GAA_FLAG_SKIP_MULTICAST
            | GAA_FLAG_SKIP_DNS_SERVER
            | GAA_FLAG_INCLUDE_GATEWAYS;
        let mut size: u32 = 16_384;
        let mut buf: Vec<u64>;
        let mut attempts = 0;

        loop {
            attempts += 1;
            buf = vec![0u64; (size as usize).div_ceil(8)];
            let ret = unsafe {
                GetAdaptersAddresses(
                    u32::from(AF_UNSPEC),
                    flags,
                    std::ptr::null(),
                    buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                    &mut size,
                )
            };
            match ret {
                ERROR_SUCCESS => break,
                ERROR_NO_DATA => return Ok(Vec::new()),
                ERROR_BUFFER_OVERFLOW if attempts < 4 => continue,
                err => bail!("GetAdaptersAddresses failed with error {}", err),
            }
        }

        let mut out = Vec::new();
        let mut adapter = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !adapter.is_null() {
            let a = unsafe { &*adapter };
            adapter = a.Next;

            if a.OperStatus != IfOperStatusUp {
                continue;
            }

            let name = unsafe { wide_to_string(a.FriendlyName) };
            let description = unsafe { wide_to_string(a.Description) };

            let mut gateway: Option<IpAddr> = None;
            let mut gw_ptr = a.FirstGatewayAddress as *const IP_ADAPTER_GATEWAY_ADDRESS_LH;
            while !gw_ptr.is_null() {
                let gw = unsafe { &*gw_ptr };
                gw_ptr = gw.Next;
                if let Some(ip) = unsafe { sockaddr_to_ip(gw.Address.lpSockaddr) } {
                    if ip.is_ipv4() || gateway.is_none() {
                        gateway = Some(ip);
                        if ip.is_ipv4() {
                            break;
                        }
                    }
                }
            }

            let mut rx_bytes = 0u64;
            let mut tx_bytes = 0u64;
            let mut link_speed_bps = a.ReceiveLinkSpeed;
            unsafe {
                let mut row: MIB_IF_ROW2 = std::mem::zeroed();
                row.InterfaceLuid = a.Luid;
                if GetIfEntry2(&mut row) == NO_ERROR {
                    rx_bytes = row.InOctets;
                    tx_bytes = row.OutOctets;
                    if row.ReceiveLinkSpeed > 0 {
                        link_speed_bps = row.ReceiveLinkSpeed;
                    }
                }
            }
            let luid_val = unsafe { a.Luid.Value };

            let mut unicast = a.FirstUnicastAddress as *const IP_ADAPTER_UNICAST_ADDRESS_LH;
            while !unicast.is_null() {
                let u = unsafe { &*unicast };
                unicast = u.Next;
                if u.DadState != IpDadStatePreferred {
                    continue;
                }
                if let Some(ip) = unsafe { sockaddr_to_ip(u.Address.lpSockaddr) } {
                    out.push(RawInterface {
                        name: name.clone(),
                        description: description.clone(),
                        if_type: a.IfType,
                        luid: luid_val,
                        ip,
                        gateway,
                        rx_bytes,
                        tx_bytes,
                        link_speed_bps,
                    });
                }
            }
        }
        Ok(out)
    }
}

#[cfg(not(windows))]
mod sys {
    use super::RawInterface;
    use anyhow::{bail, Result};
    pub(super) fn list_operational_interfaces() -> Result<Vec<RawInterface>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn test_classify_kinds() {
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));
        assert_eq!(
            classify_kind("Ethernet", "Intel(R) Ethernet Controller", 6, &ip),
            AdapterKind::Ethernet
        );
        assert_eq!(
            classify_kind("Wi-Fi", "Intel(R) Wi-Fi 6 AX201", 71, &ip),
            AdapterKind::Wifi
        );
        assert_eq!(
            classify_kind("Ethernet 4", "Remote NDIS based Internet Sharing Device", 6, &ip),
            AdapterKind::UsbTethering
        );
        assert_eq!(
            classify_kind("vEthernet (WSL)", "Hyper-V Virtual Ethernet Adapter", 6, &ip),
            AdapterKind::Virtual
        );
    }

    #[test]
    fn test_discover_real_adapters() {
        let mgr = NetworkManager::new();
        let list = mgr.refresh().expect("adapter discovery must succeed");
        for a in &list {
            assert!(!a.id.is_empty());
            if a.enabled {
                assert!(a.is_ipv4 && !a.is_loopback);
            }
        }
    }
}
