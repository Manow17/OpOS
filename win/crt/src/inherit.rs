//! The open descriptors a program passes to the programs it starts.
//!
//! `_spawn*` and `_exec*` describe them in the start-up information's
//! `lpReserved2`, and the child's runtime takes them from there. The block
//! is how many there are (32 bits), the flags of each (a byte), then the
//! handle of each (64 bits). Measured on Windows: a descriptor that is
//! closed or not inherited has flags 0 and handle -1, a child without a
//! console (`_P_DETACH`) does not get descriptors 0-2, and those three are
//! in text mode again in the child, whatever they were.

use crate::lowio::{self, FEOFLAG, FNOINHERIT, FOPEN, FPIPE, MAX_FDS};
use crate::sys::{self, INVALID_HANDLE_VALUE};
use alloc::vec::Vec;

/// The size of the count, and of a descriptor's flags and handle.
const COUNT: usize = 4;
const ENTRY: usize = 1 + size_of::<usize>();

/// The block for a new program: the descriptors up to the last open one.
pub(crate) fn block(detached: bool) -> Vec<u8> {
    let mut open: Vec<(u8, usize)> = (0..MAX_FDS as i32)
        .map(|fd| {
            let flags = lowio::flags(fd);
            match lowio::handle(fd) {
                Ok(handle) if flags & FNOINHERIT == 0 && !(detached && fd < 3) => (flags, handle),
                _ => (0, INVALID_HANDLE_VALUE),
            }
        })
        .collect();
    open.truncate(open.iter().rposition(|&(flags, _)| flags != 0).map_or(0, |last| last + 1));
    let mut block = Vec::with_capacity(COUNT + open.len() * ENTRY);
    block.extend((open.len() as u32).to_le_bytes());
    block.extend(open.iter().map(|&(flags, _)| flags));
    block.extend(open.iter().flat_map(|&(_, handle)| handle.to_le_bytes()));
    block
}

/// What this process was given: the flags and handle of each descriptor,
/// None for one that is not open. A block that is not of this form (other
/// runtimes use the field for data of their own) gives none.
pub(crate) fn received() -> Vec<Option<(u8, usize)>> {
    let mut si = sys::StartupInfo::new();
    // SAFETY: our structure; the block it names lives as long as the process.
    let block = unsafe {
        sys::GetStartupInfoW(&mut si);
        if si.reserved2.is_null() {
            return Vec::new();
        }
        core::slice::from_raw_parts(si.reserved2, usize::from(si.reserved2_size))
    };
    let Some((count, rest)) = block.split_first_chunk::<COUNT>() else { return Vec::new() };
    let count = u32::from_le_bytes(*count) as usize;
    if count > MAX_FDS || rest.len() < count * ENTRY {
        return Vec::new();
    }
    let (flags, handles) = rest.split_at(count);
    flags.iter().zip(handles.chunks_exact(size_of::<usize>())).map(|(&flags, bytes)| usable(flags, usize::from_le_bytes(bytes.try_into().ok()?))).collect()
}

/// A received descriptor, if it is open and its handle is one here.
fn usable(flags: u8, handle: usize) -> Option<(u8, usize)> {
    if flags & FOPEN == 0 || handle == 0 || handle >= INVALID_HANDLE_VALUE - 1 {
        return None;
    }
    // A pipe is not asked: that could wait for the program that reads it.
    // SAFETY: plain call.
    (flags & FPIPE != 0 || unsafe { sys::GetFileType(handle) } != 0).then_some((flags & !FEOFLAG, handle))
}
