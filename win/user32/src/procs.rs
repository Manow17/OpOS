//! Window procedures: calling them, with the conversions between ANSI and
//! Unicode messages, and the handles that stand for a procedure of the
//! other kind.
//!
//! Every window procedure takes either ANSI or Unicode messages (as its
//! class or SetWindowLongPtrA/W said). A message reaches it in its own
//! kind: text in WM_SETTEXT, WM_SETTINGCHANGE, WM_GETTEXT, WM_NCCREATE/WM_CREATE's
//! CREATESTRUCT and the character of WM_CHAR and its kin is converted.
//! When GetWindowLongPtrA asks for a Unicode procedure (or W for an ANSI
//! one), Windows returns a handle in 0xFFFF0000-0xFFFFFFFF instead, which
//! CallWindowProc recognises and calls with the conversion; OpOS does the
//! same.

use crate::sys::{self, Lock};
use alloc::vec;
use alloc::vec::Vec;

pub type WndProc = unsafe extern "system" fn(usize, u32, usize, isize) -> isize;

pub const WM_CREATE: u32 = 0x0001;
pub const WM_SETTEXT: u32 = 0x000C;
pub const WM_GETTEXT: u32 = 0x000D;
pub const WM_GETTEXTLENGTH: u32 = 0x000E;
pub const WM_SETTINGCHANGE: u32 = 0x001A;
pub const WM_NCCREATE: u32 = 0x0081;
/// The bytes a copy of a WM_GETTEXT buffer of `wp` characters of `cs`
/// bytes takes (with a terminator), if no larger than what a message can
/// carry between processes (16 MiB); None for a larger one.
pub fn text_room(wp: usize, cs: usize) -> Option<usize> {
    wp.checked_add(1)?.checked_mul(cs).filter(|&n| n <= 16 << 20)
}

const WM_CHAR: u32 = 0x0102;
const WM_DEADCHAR: u32 = 0x0103;
const WM_SYSCHAR: u32 = 0x0106;
const WM_SYSDEADCHAR: u32 = 0x0107;
const WM_IME_CHAR: u32 = 0x0286;

const HANDLE_BASE: usize = 0xFFFF_0000;

/// (procedure, Unicode) of each handle given out, by number.
static HANDLES: Lock<Vec<(usize, bool)>> = Lock::new(Vec::new());

/// The handle that stands for `proc` (of kind `unicode`).
fn handle_for(proc: usize, unicode: bool) -> usize {
    HANDLES.with(|t| {
        let i = match t.iter().position(|&e| e == (proc, unicode)) {
            Some(i) => i,
            None => {
                t.push((proc, unicode));
                t.len() - 1
            }
        };
        HANDLE_BASE + i
    })
}

/// The procedure a handle stands for.
fn resolve(v: usize) -> Option<(usize, bool)> {
    if v & !0xFFFF != HANDLE_BASE {
        return None;
    }
    HANDLES.with(|t| t.get(v & 0xFFFF).copied())
}

/// What a caller of kind `want_unicode` is shown for procedure `proc`.
pub fn visible(proc: usize, unicode: bool, want_unicode: bool) -> usize {
    if proc == 0 || unicode == want_unicode || resolve(proc).is_some() { proc } else { handle_for(proc, unicode) }
}

/// The procedure and its kind that a value from a caller of kind
/// `unicode` stands for.
pub fn real(v: usize, unicode: bool) -> (usize, bool) {
    resolve(v).unwrap_or((v, unicode))
}

/// Calls `proc` (Unicode if `proc_unicode`) with a message in the kind
/// `msg_unicode` says, converting what needs it.
///
/// # Safety
/// `proc` is a window procedure (or 0); the message's pointers are valid.
pub unsafe fn call(proc: usize, proc_unicode: bool, hwnd: usize, msg: u32, wp: usize, lp: isize, msg_unicode: bool) -> isize {
    if proc == 0 {
        return 0;
    }
    if let Some((p, u)) = resolve(proc) {
        // SAFETY: as for the caller.
        return unsafe { call(p, u, hwnd, msg, wp, lp, msg_unicode) };
    }
    // The controls' procedures take either kind themselves.
    if let Some(w) = crate::controls::dual(proc) {
        // SAFETY: as for the caller.
        return unsafe { w(hwnd, msg, wp, lp, !msg_unicode) };
    }
    // SAFETY: the caller's procedure.
    let f: WndProc = unsafe { core::mem::transmute::<usize, WndProc>(proc) };
    if proc_unicode == msg_unicode {
        // SAFETY: a plain call of the procedure.
        return unsafe { f(hwnd, msg, wp, lp) };
    }
    // SAFETY: the pointers are the caller's; converted copies live until
    // the call returns.
    unsafe {
        match msg {
            WM_SETTEXT | WM_SETTINGCHANGE if lp != 0 => {
                if msg_unicode {
                    let a = sys::to_ansi_z(sys::wide_z(lp as *const u16));
                    f(hwnd, msg, wp, a.as_ptr() as isize)
                } else {
                    let w = sys::to_wide_z(sys::bytes_z(lp as *const u8));
                    f(hwnd, msg, wp, w.as_ptr() as isize)
                }
            }
            WM_GETTEXT => {
                if wp == 0 || lp == 0 {
                    return f(hwnd, msg, wp, lp);
                }
                // A buffer too large to make a copy of is refused (as on
                // Windows: 0).
                if text_room(wp, 2).is_none() {
                    return 0;
                }
                if msg_unicode {
                    // A Unicode caller, an ANSI procedure: it is given room
                    // for two bytes a character.
                    let cap = wp * 2;
                    let mut a = vec![0u8; cap + 1];
                    let r = f(hwnd, msg, cap, a.as_mut_ptr() as isize);
                    let n = (r.max(0) as usize).min(cap);
                    let w = sys::to_wide(&a[..n]);
                    sys::copy_out(lp as *mut u16, wp, &w) as isize
                } else {
                    let mut w = vec![0u16; wp + 1];
                    let r = f(hwnd, msg, wp, w.as_mut_ptr() as isize);
                    let n = (r.max(0) as usize).min(wp);
                    let a = sys::to_ansi(&w[..n]);
                    sys::copy_out(lp as *mut u8, wp, &a) as isize
                }
            }
            WM_GETTEXTLENGTH if !msg_unicode => {
                // An ANSI caller, a Unicode procedure: the length of the
                // text in ANSI, which takes the text itself.
                let n = f(hwnd, msg, wp, lp);
                if n <= 0 {
                    return n;
                }
                let mut w = vec![0u16; n as usize + 1];
                let r = f(hwnd, WM_GETTEXT, n as usize + 1, w.as_mut_ptr() as isize);
                let got = (r.max(0) as usize).min(n as usize);
                sys::to_ansi(&w[..got]).len() as isize
            }
            WM_NCCREATE | WM_CREATE if lp != 0 => {
                let mut cs = [0u8; 80];
                core::ptr::copy_nonoverlapping(lp as *const u8, cs.as_mut_ptr(), 80);
                let name = usize::from_le_bytes(cs[56..64].try_into().unwrap());
                let class = usize::from_le_bytes(cs[64..72].try_into().unwrap());
                let conv = |p: usize| -> Option<Vec<u8>> {
                    if p < 0x10000 {
                        return None;
                    }
                    Some(if msg_unicode {
                        sys::to_ansi_z(sys::wide_z(p as *const u16))
                    } else {
                        let w = sys::to_wide_z(sys::bytes_z(p as *const u8));
                        w.iter().flat_map(|c| c.to_le_bytes()).collect()
                    })
                };
                let n = conv(name);
                let c = conv(class);
                if let Some(n) = &n {
                    cs[56..64].copy_from_slice(&(n.as_ptr() as usize).to_le_bytes());
                }
                if let Some(c) = &c {
                    cs[64..72].copy_from_slice(&(c.as_ptr() as usize).to_le_bytes());
                }
                f(hwnd, msg, wp, cs.as_ptr() as isize)
            }
            WM_CHAR | WM_DEADCHAR | WM_SYSCHAR | WM_SYSDEADCHAR | WM_IME_CHAR => {
                let c = if msg_unicode {
                    usize::from(opos_rtl::nls::wide_to_sb(sys::CP, wp as u16).unwrap_or(b'?'))
                } else {
                    usize::from(opos_rtl::nls::sb_to_wide(sys::CP, wp as u8))
                };
                f(hwnd, msg, c, lp)
            }
            _ => f(hwnd, msg, wp, lp),
        }
    }
}
