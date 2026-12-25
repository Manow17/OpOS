//! GetExtendedTcpTable, GetExtendedUdpTable and GetTcpStatisticsEx.
//!
//! Measured on Windows 11 (`iphlpsock.c`): a null size is
//! ERROR_INVALID_PARAMETER, as are a family other than AF_INET and
//! AF_INET6, a table class beyond the module classes and IPv6 with TCP's
//! basic classes; a buffer too small (or none) is
//! ERROR_INSUFFICIENT_BUFFER with the size needed; ports are in network
//! order in the low 16 bits of their DWORD; sorted, the rows go by local
//! address and port, then remote; a socket only bound (TCP) or not bound
//! (UDP) is not listed; a connection in TIME_WAIT has no process (0).

use crate::nt;
use crate::*;
use alloc::vec::Vec;
use opos_winabi::afd::NetSocket;

const TCP_LISTEN: u8 = 2;

/// The bytes of a table class's row for `s` (family checked by the
/// caller).
fn tcp_row(class: u32, v6: bool, s: &NetSocket) -> Vec<u8> {
    let mut b = Vec::new();
    let port = |p: u16| u32::from(p.to_be());
    let state = u32::from(s.state);
    if !v6 {
        b.extend_from_slice(&state.to_le_bytes());
        b.extend_from_slice(&s.local[..4]);
        b.extend_from_slice(&port(s.local_port).to_le_bytes());
        b.extend_from_slice(&s.remote[..4]);
        b.extend_from_slice(&port(s.remote_port).to_le_bytes());
        if class >= 3 {
            b.extend_from_slice(&s.pid.to_le_bytes());
        }
        if class >= 6 {
            b.extend_from_slice(&s.created.to_le_bytes());
            b.resize(160, 0);
        }
    } else {
        b.extend_from_slice(&s.local);
        b.extend_from_slice(&s.local_scope.to_le_bytes());
        b.extend_from_slice(&port(s.local_port).to_le_bytes());
        b.extend_from_slice(&s.remote);
        b.extend_from_slice(&s.remote_scope.to_le_bytes());
        b.extend_from_slice(&port(s.remote_port).to_le_bytes());
        b.extend_from_slice(&state.to_le_bytes());
        b.extend_from_slice(&s.pid.to_le_bytes());
        if class >= 6 {
            b.extend_from_slice(&s.created.to_le_bytes());
            b.resize(192, 0);
        }
    }
    b
}

fn udp_row(class: u32, v6: bool, s: &NetSocket) -> Vec<u8> {
    let mut b = Vec::new();
    let port = u32::from(s.local_port.to_be());
    if !v6 {
        b.extend_from_slice(&s.local[..4]);
        b.extend_from_slice(&port.to_le_bytes());
        if class >= 1 {
            b.extend_from_slice(&s.pid.to_le_bytes());
        }
        if class >= 2 {
            b.extend_from_slice(&[0; 4]);
            b.extend_from_slice(&s.created.to_le_bytes());
            b.resize(160, 0);
        }
    } else {
        b.extend_from_slice(&s.local);
        b.extend_from_slice(&s.local_scope.to_le_bytes());
        b.extend_from_slice(&port.to_le_bytes());
        if class >= 1 {
            b.extend_from_slice(&s.pid.to_le_bytes());
        }
        if class >= 2 {
            b.extend_from_slice(&[0; 4]);
            b.extend_from_slice(&s.created.to_le_bytes());
            b.resize(176, 0);
        }
    }
    b
}

/// Writes a table: the count, then (at `first`) the rows. ERROR_* as
/// GetExtended*Table returns it.
///
/// # Safety
/// The pointers are the caller's.
unsafe fn table(out: *mut u8, size: *mut u32, first: usize, rows: Vec<Vec<u8>>) -> u32 {
    let need = first + rows.iter().map(Vec::len).sum::<usize>();
    // SAFETY: the caller's size.
    let have = unsafe { size.read_unaligned() } as usize;
    if out.is_null() || have < need {
        // SAFETY: as above.
        unsafe { size.write_unaligned(need as u32) };
        return ERROR_INSUFFICIENT_BUFFER;
    }
    let mut b = alloc::vec![0u8; first];
    b[..4].copy_from_slice(&(rows.len() as u32).to_le_bytes());
    for r in rows {
        b.extend_from_slice(&r);
    }
    // SAFETY: the caller's buffer holds `need` bytes.
    unsafe {
        write_bytes(out, &b);
        size.write_unaligned(need as u32);
    }
    NO_ERROR
}

/// Rows sorted as Windows sorts them: local address and port, remote
/// address and port.
fn sort(list: &mut [&NetSocket]) {
    list.sort_by(|a, b| (a.local, a.local_port, a.remote, a.remote_port).cmp(&(b.local, b.local_port, b.remote, b.remote_port)));
}

/// GetExtendedTcpTable.
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExtendedTcpTable(out: *mut u8, size: *mut u32, order: i32, family: u32, class: u32, _reserved: u32) -> u32 {
    let v6 = family == AF_INET6;
    if size.is_null() || !matches!(family, AF_INET | AF_INET6) || class > 8 || (v6 && class < 3) {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(all) = nt::sockets() else { return ERROR_NOT_ENOUGH_MEMORY };
    let fam = if v6 { AF_INET6 } else { AF_INET } as u8;
    let mut list: Vec<&NetSocket> = all
        .iter()
        .filter(|s| s.protocol == 6 && s.family == fam)
        .filter(|s| match class % 3 {
            0 => s.state == TCP_LISTEN,
            1 => s.state != TCP_LISTEN,
            _ => true,
        })
        .collect();
    if order != 0 {
        sort(&mut list);
    }
    let first = if class >= 6 { 8 } else { 4 };
    let rows = list.iter().map(|s| tcp_row(class, v6, s)).collect();
    // SAFETY: passed on.
    unsafe { table(out, size, first, rows) }
}

/// GetExtendedUdpTable.
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExtendedUdpTable(out: *mut u8, size: *mut u32, order: i32, family: u32, class: u32, _reserved: u32) -> u32 {
    let v6 = family == AF_INET6;
    if size.is_null() || !matches!(family, AF_INET | AF_INET6) || class > 2 {
        return ERROR_INVALID_PARAMETER;
    }
    let Some(all) = nt::sockets() else { return ERROR_NOT_ENOUGH_MEMORY };
    let fam = if v6 { AF_INET6 } else { AF_INET } as u8;
    let mut list: Vec<&NetSocket> = all.iter().filter(|s| s.protocol == 17 && s.family == fam).collect();
    if order != 0 {
        sort(&mut list);
    }
    let first = if class >= 2 { 8 } else { 4 };
    let rows = list.iter().map(|s| udp_row(class, v6, s)).collect();
    // SAFETY: passed on.
    unsafe { table(out, size, first, rows) }
}

/// GetTcpStatisticsEx: a MIB_TCPSTATS. The kernel counts no segments, opens
/// or failures: those are 0.
///
/// # Safety
/// `out` is null or the caller's MIB_TCPSTATS.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTcpStatisticsEx(out: *mut [u32; 15], family: u32) -> u32 {
    const ESTABLISHED: u8 = 5;
    const CLOSE_WAIT: u8 = 8;
    /// MIB_TCP_RTO_VANJ, and what TCP asks for it in RFC 6298.
    const RTO: [u32; 3] = [4, 1000, 60_000];
    if out.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    if !matches!(family, AF_INET | AF_INET6) {
        return ERROR_NOT_SUPPORTED;
    }
    let Some(all) = nt::sockets() else { return ERROR_NOT_ENOUGH_MEMORY };
    let tcp = || all.iter().filter(|s| s.protocol == 6 && u32::from(s.family) == family);
    let mut b = [0u32; 15];
    b[..3].copy_from_slice(&RTO);
    b[3] = u32::MAX; // as many as there is memory for
    b[8] = tcp().filter(|s| matches!(s.state, ESTABLISHED | CLOSE_WAIT)).count() as u32;
    b[14] = tcp().filter(|s| s.state != TCP_LISTEN).count() as u32;
    // SAFETY: the caller's structure.
    unsafe { out.write_unaligned(b) };
    NO_ERROR
}
