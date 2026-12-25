//! OpOS's advapi32.dll.
//!
//! | Module | What |
//! |---|---|
//! | [`reg`] | the registry, on ntdll's `Nt*Key` services |
//! | [`user`] | the user's name |
//! | [`security`] | SIDs, access control lists, security descriptors |
//! | [`token`] | who a program runs as, privileges |
//! | [`capi`] | CryptoAPI: hashes, HMAC, AES, RC4, RSA signatures checked |
//! | [`services`] | the service control manager |
//! | [`eventlog`] | the event log |
//! | [`etw`], [`sessions`] | Event Tracing for Windows: writing, listening |
//! | [`credentials`] | the credential manager |
//! | [`textguess`] | `IsTextUnicode` |
//! | [`system`] | random bytes, identifiers, error codes |

#![no_std]

extern crate alloc;

mod capi;
mod credentials;
mod etw;
mod eventlog;
mod nt;
pub mod reg;
mod security;
mod services;
mod sessions;
mod system;
mod text;
mod textguess;
mod token;
mod user;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, _reserved: usize) -> i32 {
    const PROCESS_ATTACH: u32 = 1;
    const THREAD_DETACH: u32 = 3;
    let ready = match reason {
        PROCESS_ATTACH => token::start(),
        THREAD_DETACH => token::end_thread(),
        _ => true,
    };
    ready.into()
}

/// Leaves an error for `GetLastError`; the result is FALSE.
fn fail(error: u32) -> i32 {
    // SAFETY: plain call.
    unsafe { nt::SetLastError(error) };
    0
}

/// Whether a server's name (`\\name`, or none) is this computer's. No other
/// can be reached.
fn server_is_here(name: &[u16]) -> bool {
    let mut here = [0u16; 16];
    let mut size = here.len() as u32;
    // SAFETY: the buffer is as long as stated.
    let known = unsafe { nt::GetComputerNameW(here.as_mut_ptr(), &mut size) } != 0;
    let bare = name.strip_prefix(&[u16::from(b'\\'); 2]).unwrap_or(name);
    let upper = |c: &u16| u8::try_from(*c).map_or(*c, |c| c.to_ascii_uppercase().into());
    let same = |other: &[u16]| bare.iter().map(upper).eq(other.iter().map(upper));
    bare.is_empty() || bare == [u16::from(b'.')] || (known && same(&here[..size as usize]))
}
