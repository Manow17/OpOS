//! Interfaces in the registry, where Windows keeps them.
//!
//! * The adapter's identity: a key per adapter under the network class,
//!   `HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}\NNNN`,
//!   with `NetCfgInstanceId` (its GUID, made the first time its MAC
//!   address is seen), `NetLuidIndex` and `*IfType` (the two halves of its
//!   LUID), `DriverDesc`, and OpOS's own `OpOSMacAddress` (how the adapter
//!   is found again). Its name is under
//!   `Control\Network\{4D36E972-E325-11CE-BFC1-08002BE10318}\{GUID}\Connection`.
//! * Its TCP/IP configuration:
//!   `HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{GUID}`:
//!   `EnableDHCP`, and for static configuration `IPAddress`, `SubnetMask`
//!   and `DefaultGateway` (REG_MULTI_SZ, as Windows writes them). The DHCP
//!   client writes its lease there under Windows's names (`DhcpIPAddress`,
//!   `DhcpSubnetMask`, `DhcpServer`, `DhcpDefaultGateway`,
//!   `DhcpNameServer`, `DhcpDomain`, `Lease`, `LeaseObtainedTime`, `T1`,
//!   `T2`, `LeaseTerminatesTime`), and reads `DhcpIPAddress` back at boot
//!   for INIT-REBOOT.
//! * The host name: `Services\Tcpip\Parameters\Hostname` (DHCP's option 12).
//! * IPv6: `Services\Tcpip6\Parameters`: `DisabledComponents` as Windows
//!   reads it (0x10 or 0xFF: no IPv6 on the network interfaces), and
//!   OpOS's own `OpOSStableSecret` (REG_BINARY, 32 random bytes made at the
//!   first boot), the secret key of RFC 7217's stable interface
//!   identifiers.
//!
//! Booted from the ISO the registry lives in memory, so all of this lasts
//! until the next boot; on an installed system it is saved with the hive.

use crate::registry::{self, Create, KeyObject, Pick};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_net::Ipv4;
use opos_net::dhcp::Lease;

/// The network adapters' device class (GUID_DEVCLASS_NET).
pub const CLASS_KEY: &str = "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e972-e325-11ce-bfc1-08002be10318}";
pub const NETWORK_KEY: &str = "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Control\\Network\\{4D36E972-E325-11CE-BFC1-08002BE10318}";
pub const TCPIP_KEY: &str = "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Services\\Tcpip\\Parameters";
pub const TCPIP6_KEY: &str = "\\Registry\\Machine\\SYSTEM\\CurrentControlSet\\Services\\Tcpip6\\Parameters";

const REG_SZ: u32 = 1;
const REG_BINARY: u32 = 3;
const REG_DWORD: u32 = 4;
const REG_MULTI_SZ: u32 = 7;

/// IF_TYPE_ETHERNET_CSMACD and IF_TYPE_SOFTWARE_LOOPBACK.
pub const IF_TYPE_ETHERNET: u64 = 6;
pub const IF_TYPE_LOOPBACK: u64 = 24;
/// Windows numbers Ethernet LUID indices from 32768 (`netsh interface ipv4
/// show interface` on the build PC: "ethernet_32768").
const FIRST_LUID_INDEX: u32 = 32768;

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Opens the key at `path`, creating every missing key on the way.
pub fn create_path(path: &str) -> Option<KeyObject> {
    if let Ok((k, _)) = registry::open(None, &w(path), None, registry::KEY_ALL_ACCESS) {
        return Some(k);
    }
    let (parent, name) = path.rsplit_once('\\')?;
    let p = create_path(parent)?;
    registry::open(Some(&p), &w(name), Some(Create { class: &[], volatile: false }), registry::KEY_ALL_ACCESS).ok().map(|x| x.0)
}

fn open(path: &str) -> Option<KeyObject> {
    registry::open(None, &w(path), None, registry::KEY_ALL_ACCESS).ok().map(|x| x.0)
}

fn value(k: &KeyObject, name: &str) -> Option<(u32, Vec<u8>)> {
    registry::with_value(k, Pick::Name(&w(name)), |v| (v.kind, v.data.clone())).ok()
}

fn sz_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn multi_sz_bytes(list: &[String]) -> Vec<u8> {
    let mut v: Vec<u16> = Vec::new();
    for s in list {
        v.extend(s.encode_utf16());
        v.push(0);
    }
    v.push(0);
    v.into_iter().flat_map(u16::to_le_bytes).collect()
}

fn set_sz(k: &KeyObject, name: &str, s: &str) {
    let _ = registry::set_value(k, &w(name), REG_SZ, &sz_bytes(s));
}

fn set_multi(k: &KeyObject, name: &str, list: &[String]) {
    let _ = registry::set_value(k, &w(name), REG_MULTI_SZ, &multi_sz_bytes(list));
}

fn set_dword(k: &KeyObject, name: &str, v: u32) {
    let _ = registry::set_value(k, &w(name), REG_DWORD, &v.to_le_bytes());
}

fn dword(k: &KeyObject, name: &str) -> Option<u32> {
    match value(k, name)? {
        (REG_DWORD, d) if d.len() >= 4 => Some(u32::from_le_bytes([d[0], d[1], d[2], d[3]])),
        _ => None,
    }
}

/// The strings of a REG_SZ or REG_MULTI_SZ value.
fn strings(k: &KeyObject, name: &str) -> Vec<String> {
    let Some((REG_SZ | REG_MULTI_SZ, d)) = value(k, name) else { return Vec::new() };
    let units: Vec<u16> = d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    units.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

/// A GUID as Windows writes it in the registry: `{XXXXXXXX-XXXX-...}`.
pub fn guid_string(g: &[u8; 16]) -> String {
    let d1 = u32::from_le_bytes([g[0], g[1], g[2], g[3]]);
    let d2 = u16::from_le_bytes([g[4], g[5]]);
    let d3 = u16::from_le_bytes([g[6], g[7]]);
    format!("{{{d1:08X}-{d2:04X}-{d3:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}}}", g[8], g[9], g[10], g[11], g[12], g[13], g[14], g[15])
}

/// A random (version 4) GUID.
fn new_guid() -> [u8; 16] {
    let mut g = [0u8; 16];
    crate::random::fill(&mut g);
    g[7] = (g[7] & 0x0F) | 0x40;
    g[8] = (g[8] & 0x3F) | 0x80;
    g
}

/// What identifies an interface.
#[derive(Clone, Debug)]
pub struct Identity {
    pub index: u32,
    pub name: String,
    pub guid: String,
    pub luid: u64,
}

pub fn luid(if_type: u64, luid_index: u32) -> u64 {
    (if_type << 48) | (u64::from(luid_index & 0xFF_FFFF) << 24)
}

/// The loopback interface's identity (its GUID is fixed, as Windows's
/// loopback pseudo-interface's is per system; OpOS makes its own).
pub fn loopback() -> Identity {
    Identity { index: opos_net::stack::LOOPBACK, name: String::from("Loopback Pseudo-Interface 1"), guid: String::from("{6F504F53-4C4F-4F50-4241-434B00000001}"), luid: luid(IF_TYPE_LOOPBACK, 0) }
}

/// The name for a new key among keys named by number (`0000`, `0001`, ...):
/// the first number none of `taken` has. Not how many there are: with a gap
/// in the numbering (an adapter's key deleted) that is another adapter's.
fn free_key_name(taken: &[Vec<u16>]) -> String {
    (0..=taken.len()).map(|n| format!("{n:04}")).find(|n| !taken.contains(&w(n))).unwrap_or_default()
}

/// Finds the adapter with `mac` under the network class, or makes its key
/// (a new GUID and LUID index).
pub fn adapter(index: u32, name: &str, mac: [u8; 6], describe: &str) -> Identity {
    let fallback = || Identity { index, name: String::from(name), guid: guid_string(&new_guid()), luid: luid(IF_TYPE_ETHERNET, FIRST_LUID_INDEX + index) };
    let Some(class) = create_path(CLASS_KEY) else { return fallback() };
    let mut names = Vec::new();
    let mut used = Vec::new();
    while let Ok(info) = registry::enumerate_key(&class, names.len()) {
        let key = registry::open(Some(&class), &info.name, None, registry::KEY_ALL_ACCESS);
        names.push(info.name);
        let Ok((k, _)) = key else { continue };
        let idx = dword(&k, "NetLuidIndex");
        used.extend(idx);
        if value(&k, "OpOSMacAddress").is_some_and(|(_, d)| d == mac) {
            if let (Some(g), Some(i)) = (strings(&k, "NetCfgInstanceId").into_iter().next(), idx) {
                set_sz(&k, "DriverDesc", describe);
                return Identity { index, name: String::from(name), guid: g, luid: luid(IF_TYPE_ETHERNET, i) };
            }
        }
    }
    let luid_index = (FIRST_LUID_INDEX..).find(|i| !used.contains(i)).unwrap_or(FIRST_LUID_INDEX);
    let guid = guid_string(&new_guid());
    let Some(k) = create_path(&format!("{CLASS_KEY}\\{}", free_key_name(&names))) else { return fallback() };
    set_sz(&k, "NetCfgInstanceId", &guid);
    set_dword(&k, "NetLuidIndex", luid_index);
    set_dword(&k, "*IfType", IF_TYPE_ETHERNET as u32);
    set_sz(&k, "DriverDesc", describe);
    let _ = registry::set_value(&k, &w("OpOSMacAddress"), REG_BINARY, &mac);
    if let Some(c) = create_path(&format!("{NETWORK_KEY}\\{guid}\\Connection")) {
        set_sz(&c, "Name", name);
    }
    Identity { index, name: String::from(name), guid, luid: luid(IF_TYPE_ETHERNET, luid_index) }
}

/// An interface's TCP/IP configuration.
#[derive(Debug, Default)]
pub struct Settings {
    pub dhcp: bool,
    /// Static addresses with their prefixes, and the gateway.
    pub addresses: Vec<(Ipv4, u8)>,
    pub gateway: Option<Ipv4>,
    /// The last DHCP address (for INIT-REBOOT).
    pub last_lease: Option<Ipv4>,
}

pub fn interface_key(guid: &str) -> String {
    format!("{TCPIP_KEY}\\Interfaces\\{guid}")
}

/// Reads the interface's configuration, making its key (DHCP on) if it
/// has none.
pub fn settings(guid: &str) -> Settings {
    let path = interface_key(guid);
    let k = match open(&path) {
        Some(k) => k,
        None => {
            let Some(k) = create_path(&path) else { return Settings { dhcp: true, ..Settings::default() } };
            set_dword(&k, "EnableDHCP", 1);
            k
        }
    };
    let dhcp = dword(&k, "EnableDHCP").is_none_or(|v| v != 0);
    let parse = |n: &str| strings(&k, n).iter().filter_map(|s| Ipv4::parse(s.trim())).collect::<Vec<_>>();
    let masks = parse("SubnetMask");
    let addresses = parse("IPAddress")
        .into_iter()
        .zip(masks.into_iter().map(Some).chain(core::iter::repeat(None)))
        .filter(|(a, _)| a.is_unicast())
        .map(|(a, m)| (a, m.and_then(opos_net::addr::prefix_of_mask).unwrap_or_else(|| opos_net::addr::classful_prefix(a))))
        .collect();
    let gateway = parse("DefaultGateway").into_iter().find(|g| g.is_unicast());
    let last_lease = strings(&k, "DhcpIPAddress").first().and_then(|s| Ipv4::parse(s)).filter(|a| a.is_unicast());
    Settings { dhcp, addresses, gateway, last_lease }
}

/// The host name DHCP sends (`Tcpip\Parameters\Hostname`, written as
/// "OPOS" if there is none).
pub fn hostname() -> String {
    let Some(k) = create_path(TCPIP_KEY) else { return String::from("OPOS") };
    match strings(&k, "Hostname").into_iter().next() {
        Some(h) => h,
        None => {
            set_sz(&k, "Hostname", "OPOS");
            set_sz(&k, "NV Hostname", "OPOS");
            String::from("OPOS")
        }
    }
}

/// The interface's static DNS servers (`NameServer`: addresses separated
/// by commas or spaces, as Windows writes them) and DNS suffix (`Domain`).
pub fn name_servers(guid: &str) -> (Vec<Ipv4>, Vec<u8>) {
    let Some(k) = open(&interface_key(guid)) else { return (Vec::new(), Vec::new()) };
    let servers = strings(&k, "NameServer")
        .iter()
        .flat_map(|s| s.split([',', ' ']).filter_map(|a| Ipv4::parse(a.trim())).collect::<Vec<_>>())
        .filter(|a| !a.is_unspecified())
        .take(opos_net::dhcp::MAX_DNS)
        .collect();
    let domain = strings(&k, "Domain").into_iter().next().map(String::into_bytes).unwrap_or_default();
    (servers, domain)
}

/// Whether IPv6 runs on the network interfaces: not when
/// `Tcpip6\Parameters\DisabledComponents` has bit 0x10 (as Windows reads
/// it; 0xFF is what Microsoft documents for "off").
pub fn ipv6_enabled() -> bool {
    open(TCPIP6_KEY).and_then(|k| dword(&k, "DisabledComponents")).is_none_or(|d| d & 0x10 == 0)
}

/// The secret key of the stable interface identifiers (RFC 7217), made
/// the first time it is asked for. `opos.ipv6secret=TEXT` on the command
/// line gives it instead (the desktop's test, whose screenshots show the
/// addresses).
pub fn ipv6_secret() -> [u8; 32] {
    let mut s = [0u8; 32];
    if let Some(v) = crate::fwcfg::value("opos.ipv6secret").filter(|v| !v.is_empty()) {
        for (i, b) in s.iter_mut().enumerate() {
            *b = v.as_bytes()[i % v.len()];
        }
        return s;
    }
    let Some(k) = create_path(TCPIP6_KEY) else {
        crate::random::fill(&mut s);
        return s;
    };
    match value(&k, "OpOSStableSecret") {
        Some((REG_BINARY, v)) if v.len() == 32 => s.copy_from_slice(&v),
        _ => {
            crate::random::fill(&mut s);
            let _ = registry::set_value(&k, &w("OpOSStableSecret"), REG_BINARY, &s);
        }
    }
    s
}

/// Seconds since 1970 now (DHCP's times in the registry are these).
fn unix_now() -> u32 {
    (crate::time::now_filetime() / 10_000_000).saturating_sub(11_644_473_600) as u32
}

/// Writes a lease where Windows keeps it.
pub fn store_lease(guid: &str, l: &Lease, now_us: u64) {
    let Some(k) = create_path(&interface_key(guid)) else { return };
    let s = |a: Ipv4| format!("{a}");
    // `obtained` is on the stack's clock: count back from now.
    let ago = now_us.saturating_sub(l.obtained) / 1_000_000;
    let obtained = unix_now().saturating_sub(ago as u32);
    set_sz(&k, "DhcpIPAddress", &s(l.addr));
    set_sz(&k, "DhcpSubnetMask", &s(l.mask()));
    set_multi(&k, "DhcpSubnetMaskOpt", &[s(l.mask())]);
    set_sz(&k, "DhcpServer", &s(l.server));
    set_multi(&k, "DhcpDefaultGateway", &l.gateway().map(|g| alloc::vec![s(g)]).unwrap_or_default());
    let dns: Vec<String> = l.dns.iter().map(|&d| s(d)).collect();
    set_sz(&k, "DhcpNameServer", &dns.join(" "));
    set_sz(&k, "DhcpDomain", &String::from_utf8_lossy(&l.domain));
    set_dword(&k, "Lease", l.lease_s);
    set_dword(&k, "LeaseObtainedTime", obtained);
    let at = |s: u32| if l.lease_s == u32::MAX { u32::MAX } else { obtained.saturating_add(s) };
    set_dword(&k, "T1", at(l.t1_s));
    set_dword(&k, "T2", at(l.t2_s));
    set_dword(&k, "LeaseTerminatesTime", at(l.lease_s));
}

/// The lease ended (expiry, NAK, DECLINE): Windows writes 0.0.0.0.
pub fn clear_lease(guid: &str) {
    if let Some(k) = open(&interface_key(guid)) {
        set_sz(&k, "DhcpIPAddress", "0.0.0.0");
        set_sz(&k, "DhcpSubnetMask", "255.0.0.0");
    }
}

/// A value of the interface's key as text (for tests and the shell).
pub fn read(guid: &str, name: &str) -> Option<String> {
    let k = open(&interface_key(guid))?;
    match value(&k, name)? {
        (REG_DWORD, d) if d.len() >= 4 => Some(format!("{}", u32::from_le_bytes([d[0], d[1], d[2], d[3]]))),
        (REG_SZ | REG_MULTI_SZ, _) => Some(strings(&k, name).join(",")),
        _ => None,
    }
}

/// The class key's values of the adapter with this GUID (for tests).
pub fn class_entry(guid: &str) -> Option<(u32, u32)> {
    let class = open(CLASS_KEY)?;
    let mut i = 0;
    while let Ok(info) = registry::enumerate_key(&class, i) {
        i += 1;
        let Ok((k, _)) = registry::open(Some(&class), &info.name, None, registry::KEY_ALL_ACCESS) else { continue };
        if strings(&k, "NetCfgInstanceId").first().map(String::as_str) == Some(guid) {
            return Some((dword(&k, "NetLuidIndex")?, dword(&k, "*IfType")?));
        }
    }
    None
}

/// The connection name stored for the GUID.
pub fn connection_name(guid: &str) -> Option<String> {
    let k = open(&format!("{NETWORK_KEY}\\{guid}\\Connection"))?;
    strings(&k, "Name").into_iter().next()
}
