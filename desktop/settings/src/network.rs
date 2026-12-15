//! Settings' Network page: the network adapter's state (from
//! iphlpapi's GetAdaptersAddresses) and its IPv4 configuration, DHCP or a
//! static address, and its DNS servers.
//!
//! The configuration is kept where Windows keeps it, under
//! `HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{GUID}`:
//! `EnableDHCP`, `IPAddress`, `SubnetMask` and `DefaultGateway` (REG_MULTI_SZ,
//! "0.0.0.0" under DHCP, as Windows writes them) and `NameServer` (REG_SZ,
//! the servers separated by commas). Applying writes them, saves the hive
//! at once (RegFlushKey) and asks the kernel to apply the interface's
//! configuration (iphlpapi's OpOSConfigureInterface): the address takes
//! effect now, and the kernel reads the same values when OpOS starts.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use opos_winapp::reg::{HKEY_LOCAL_MACHINE, Key};

#[link(name = "iphlpapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetAdaptersAddresses(family: u32, flags: u32, reserved: usize, buf: *mut u8, size: *mut u32) -> u32;
    fn OpOSConfigureInterface(index: u32) -> u32;
}

const INTERFACES_KEY: &str = "SYSTEM\\CurrentControlSet\\Services\\Tcpip\\Parameters\\Interfaces";
const GAA_FLAG_INCLUDE_GATEWAYS: u32 = 0x80;
const IF_TYPE_LOOPBACK: u32 = 24;
const AF_INET: u16 = 2;
const AF_INET6: u16 = 23;

/// What the page shows of the network adapter.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Adapter {
    pub index: u32,
    /// "{GUID}": its key's name.
    pub guid: String,
    /// The connection's name ("Ethernet") and the adapter's description.
    pub name: String,
    pub description: String,
    pub mac: String,
    pub up: bool,
    pub dhcp: bool,
    /// IPv4 addresses and prefix lengths.
    pub v4: Vec<([u8; 4], u8)>,
    pub gateways: Vec<String>,
    pub dns: Vec<String>,
    pub v6: Vec<String>,
}

/// A record iphlpapi wrote, read at Windows's offsets.
#[derive(Clone, Copy)]
struct Rec(*const u8);

impl Rec {
    fn is_null(self) -> bool {
        self.0.is_null()
    }
    fn u32(self, at: usize) -> u32 {
        // SAFETY: inside iphlpapi's record.
        unsafe { self.0.add(at).cast::<u32>().read_unaligned() }
    }
    fn ptr(self, at: usize) -> Rec {
        // SAFETY: as above.
        Rec(unsafe { self.0.add(at).cast::<u64>().read_unaligned() } as *const u8)
    }
    fn byte(self, at: usize) -> u8 {
        // SAFETY: as above.
        unsafe { self.0.add(at).read() }
    }
    fn wide(self, at: usize) -> String {
        let p = self.ptr(at).0.cast::<u16>();
        if p.is_null() {
            return String::new();
        }
        // SAFETY: a terminated string iphlpapi wrote.
        unsafe {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
        }
    }
    fn ansi(self, at: usize) -> String {
        let p = self.ptr(at);
        let mut s = String::new();
        let mut i = 0;
        while !p.is_null() && p.byte(i) != 0 && i < 64 {
            s.push(p.byte(i) as char);
            i += 1;
        }
        s
    }
    /// The SOCKET_ADDRESS at `at`: (family, address bytes).
    fn address(self, at: usize) -> Option<(u16, [u8; 16])> {
        let p = self.ptr(at);
        if p.is_null() {
            return None;
        }
        let family = p.u32(0) as u16;
        let mut a = [0u8; 16];
        match family {
            AF_INET => (0..4).for_each(|i| a[i] = p.byte(4 + i)),
            AF_INET6 => (0..16).for_each(|i| a[i] = p.byte(8 + i)),
            _ => return None,
        }
        Some((family, a))
    }
    fn list(self) -> impl Iterator<Item = Rec> {
        let mut p = self;
        core::iter::from_fn(move || {
            if p.is_null() {
                return None;
            }
            let r = p;
            p = r.ptr(8);
            Some(r)
        })
    }
}

pub fn v4_text(a: [u8; 4]) -> String {
    format!("{}.{}.{}.{}", a[0], a[1], a[2], a[3])
}

fn v6_text(a: [u8; 16]) -> String {
    let g: [u16; 8] = core::array::from_fn(|i| u16::from_be_bytes([a[2 * i], a[2 * i + 1]]));
    let (mut best, mut len) = (8, 1);
    let mut i = 0;
    while i < 8 {
        let start = i;
        while i < 8 && g[i] == 0 {
            i += 1;
        }
        if i - start > len {
            (best, len) = (start, i - start);
        }
        i = i.max(start + 1);
    }
    let hex = |r: &[u16]| r.iter().map(|x| format!("{x:x}")).collect::<Vec<_>>().join(":");
    if best == 8 { hex(&g) } else { format!("{}::{}", hex(&g[..best]), hex(&g[best + len..])) }
}

pub fn mask_of(prefix: u8) -> [u8; 4] {
    (if prefix == 0 { 0 } else { u32::MAX << (32 - u32::from(prefix.min(32))) }).to_be_bytes()
}

/// The network adapter (the first that is not the loopback interface).
pub fn adapter() -> Option<Adapter> {
    let mut size = 16 * 1024u32;
    let mut buf: Vec<u64> = Vec::new();
    for _ in 0..4 {
        buf = vec![0u64; size as usize / 8 + 1];
        let mut n = (buf.len() * 8) as u32;
        // SAFETY: a buffer of `n` bytes.
        match unsafe { GetAdaptersAddresses(0, GAA_FLAG_INCLUDE_GATEWAYS, 0, buf.as_mut_ptr().cast(), &mut n) } {
            0 => break,
            111 => size = n + 1024,
            _ => return None,
        }
    }
    let a = Rec(buf.as_ptr().cast()).list().find(|a| a.u32(100) != IF_TYPE_LOOPBACK)?;
    let n = (a.u32(88) as usize).min(8);
    let mac: Vec<String> = (0..n).map(|i| format!("{:02X}", a.byte(80 + i))).collect();
    let mut ad = Adapter {
        index: a.u32(4),
        guid: a.ansi(16),
        name: a.wide(72),
        description: a.wide(64),
        mac: mac.join("-"),
        up: a.u32(104) == 1,
        dhcp: a.u32(92) & 0x4 != 0,
        ..Adapter::default()
    };
    for u in a.ptr(24).list() {
        match u.address(16) {
            Some((AF_INET, b)) => ad.v4.push(([b[0], b[1], b[2], b[3]], u.byte(56))),
            Some((_, b)) => ad.v6.push(v6_text(b)),
            None => {}
        }
    }
    for g in a.ptr(208).list() {
        if let Some((f, b)) = g.address(16) {
            ad.gateways.push(if f == AF_INET { v4_text([b[0], b[1], b[2], b[3]]) } else { v6_text(b) });
        }
    }
    for d in a.ptr(48).list() {
        if let Some((f, b)) = d.address(16) {
            ad.dns.push(if f == AF_INET { v4_text([b[0], b[1], b[2], b[3]]) } else { v6_text(b) });
        }
    }
    Some(ad)
}

/// An IPv4 address in dotted form (four numbers, each 0 to 255).
pub fn parse_v4(s: &str) -> Option<[u8; 4]> {
    let mut a = [0u8; 4];
    let mut parts = s.trim().split('.');
    for b in &mut a {
        let p = parts.next()?;
        if p.is_empty() || p.len() > 3 || !p.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *b = p.parse().ok()?;
    }
    parts.next().is_none().then_some(a)
}

/// The prefix length of a subnet mask (None if its ones do not run
/// together from the left).
pub fn prefix_of(mask: [u8; 4]) -> Option<u8> {
    let m = u32::from_be_bytes(mask);
    let n = m.leading_ones();
    (m.checked_shl(n).unwrap_or(0) == 0 && (1..=30).contains(&n)).then_some(n as u8)
}

fn unicast(a: [u8; 4]) -> bool {
    !matches!(a[0], 0 | 127 | 224..=255)
}

/// A configuration to apply.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub dhcp: bool,
    pub address: [u8; 4],
    pub prefix: u8,
    pub gateway: Option<[u8; 4]>,
    pub dns: Vec<[u8; 4]>,
}

/// Checks what was typed; the configuration, or what is wrong.
pub fn validate(dhcp: bool, address: &str, mask: &str, gateway: &str, dns: &str) -> Result<Config, &'static str> {
    let mut c = Config { dhcp, ..Config::default() };
    for s in dns.split([',', ' ', ';']).filter(|s| !s.trim().is_empty()) {
        let a = parse_v4(s).filter(|a| unicast(*a)).ok_or("A DNS server is not an IPv4 address.")?;
        c.dns.push(a);
    }
    if c.dns.len() > 3 {
        return Err("Give at most three DNS servers.");
    }
    if dhcp {
        return Ok(c);
    }
    c.address = parse_v4(address).filter(|a| unicast(*a)).ok_or("The IP address is not a valid IPv4 address.")?;
    c.prefix = parse_v4(mask).and_then(prefix_of).ok_or("The subnet mask is not valid.")?;
    let host = u32::from_be_bytes(c.address) & !u32::from_be_bytes(mask_of(c.prefix));
    if host == 0 || host == !u32::from_be_bytes(mask_of(c.prefix)) {
        return Err("The IP address is the subnet's own address or its broadcast address.");
    }
    if !gateway.trim().is_empty() {
        let g = parse_v4(gateway).filter(|a| unicast(*a)).ok_or("The default gateway is not a valid IPv4 address.")?;
        let m = u32::from_be_bytes(mask_of(c.prefix));
        if u32::from_be_bytes(g) & m != u32::from_be_bytes(c.address) & m {
            return Err("The default gateway is not on the address's subnet.");
        }
        if g == c.address {
            return Err("The default gateway is the address itself.");
        }
        c.gateway = Some(g);
    }
    Ok(c)
}

/// What the registry keeps for the adapter: DHCP or not, the static
/// address, mask and gateway, the DNS servers (as text, for the page's
/// fields).
pub fn stored(guid: &str) -> (bool, String, String, String, String) {
    let Some(k) = Key::open(HKEY_LOCAL_MACHINE, &format!("{INTERFACES_KEY}\\{guid}")) else { return (true, String::new(), String::new(), String::new(), String::new()) };
    let first = |name: &str| k.strings(name).and_then(|v| v.into_iter().next()).filter(|s| s != "0.0.0.0").unwrap_or_default();
    let dns = k.strings("NameServer").and_then(|v| v.into_iter().next()).unwrap_or_default();
    (k.dword("EnableDHCP") != Some(0), first("IPAddress"), first("SubnetMask"), first("DefaultGateway"), dns.replace(' ', ","))
}

/// Keeps the configuration and makes it take effect.
pub fn apply(index: u32, guid: &str, c: &Config) -> Result<(), String> {
    let path = format!("{INTERFACES_KEY}\\{guid}");
    let k = Key::create(HKEY_LOCAL_MACHINE, &path).ok_or_else(|| String::from("The adapter's settings cannot be opened."))?;
    let (address, mask) = if c.dhcp { (String::from("0.0.0.0"), String::from("0.0.0.0")) } else { (v4_text(c.address), v4_text(mask_of(c.prefix))) };
    let gateway = c.gateway.filter(|_| !c.dhcp).map(v4_text);
    let gateways: Vec<&str> = gateway.iter().map(String::as_str).collect();
    let dns: Vec<String> = c.dns.iter().map(|a| v4_text(*a)).collect();
    let ok = k.set_dword("EnableDHCP", u32::from(c.dhcp))
        && k.set_multi_sz("IPAddress", &[&address])
        && k.set_multi_sz("SubnetMask", &[&mask])
        && k.set_multi_sz("DefaultGateway", &gateways)
        && k.set_sz("NameServer", &dns.join(","));
    if !ok {
        return Err(String::from("The settings cannot be written."));
    }
    if !k.flush() {
        return Err(String::from("The settings cannot be saved."));
    }
    // SAFETY: a plain call.
    match unsafe { OpOSConfigureInterface(index) } {
        0 => Ok(()),
        e => Err(format!("The adapter did not take the settings (error {e}).")),
    }
}

/// `settings /network dhcp [DNS,...]` or `settings /network static
/// ADDRESS MASK [GATEWAY] [DNS,...]`: applies a configuration without the
/// window (for scripts and the tests); 0 if it took effect.
pub fn command(args: &str) -> u32 {
    let words: Vec<&str> = args.split_whitespace().collect();
    let a = match adapter() {
        Some(a) => a,
        None => {
            opos_winapp::say!("settings: there is no network adapter");
            return 2;
        }
    };
    let config = match words.as_slice() {
        ["dhcp"] => validate(true, "", "", "", ""),
        ["dhcp", dns] => validate(true, "", "", "", dns),
        ["static", ip, mask] => validate(false, ip, mask, "", ""),
        ["static", ip, mask, gw] => validate(false, ip, mask, gw, ""),
        ["static", ip, mask, gw, dns] => validate(false, ip, mask, gw, dns),
        _ => Err("usage: settings /network dhcp [DNS,...] | static ADDRESS MASK [GATEWAY] [DNS,...]"),
    };
    let c = match config {
        Ok(c) => c,
        Err(e) => {
            opos_winapp::say!("settings: {e}");
            return 1;
        }
    };
    match apply(a.index, &a.guid, &c) {
        Ok(()) => {
            opos_winapp::say!("settings: network: {} {}", a.name, if c.dhcp { String::from("DHCP") } else { format!("static {}/{}", v4_text(c.address), c.prefix) });
            0
        }
        Err(e) => {
            opos_winapp::say!("settings: {e}");
            1
        }
    }
}
