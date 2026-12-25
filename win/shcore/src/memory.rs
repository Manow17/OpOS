//! SHCreateMemStream: a stream over memory of its own.
//!
//! Measured on Windows 11 (win/tests/c/shstream.c): reading at the end is
//! S_FALSE, reading less than was asked for S_OK; a place before the start
//! is STG_E_INVALIDFUNCTION, one far behind the end is fine, and a write
//! there fills what is between with zeros. A clone shares the bytes and
//! starts at the same place. Reading, writing and seeking are atomic.

use crate::stream::{Origin, Source, Stat, new};
use crate::sys::Lock;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null_mut;
use opos_com::{E_OUTOFMEMORY, S_FALSE, S_OK};

const STG_E_INVALIDFUNCTION: i32 = 0x8003_0001_u32 as i32;
const STG_E_INVALIDPARAMETER: i32 = 0x8003_0057_u32 as i32;
const STGM_READWRITE: u32 = 2;

struct Memory {
    bytes: Arc<Lock<Vec<u8>>>,
    /// The place; it changes only while `bytes` are locked.
    at: Cell<u64>,
}

/// Makes `bytes` `size` long, new ones 0.
fn resize(bytes: &mut Vec<u8>, size: u64) -> Result<(), i32> {
    let size = u32::try_from(size).map_err(|_| E_OUTOFMEMORY)? as usize;
    bytes.try_reserve(size.saturating_sub(bytes.len())).map_err(|_| E_OUTOFMEMORY)?;
    bytes.resize(size, 0);
    Ok(())
}

impl Source for Memory {
    fn read(&self, to: &mut [u8]) -> Result<(usize, i32), i32> {
        let bytes = self.bytes.lock();
        let rest = usize::try_from(self.at.get()).ok().and_then(|at| bytes.get(at..)).unwrap_or(&[]);
        let n = rest.len().min(to.len());
        to[..n].copy_from_slice(&rest[..n]);
        self.at.set(self.at.get() + n as u64);
        Ok((n, if n == 0 { S_FALSE } else { S_OK }))
    }

    fn write(&self, from: &[u8]) -> Result<usize, i32> {
        let mut bytes = self.bytes.lock();
        let at = self.at.get();
        let end = at.checked_add(from.len() as u64).ok_or(E_OUTOFMEMORY)?;
        if end > bytes.len() as u64 && !from.is_empty() {
            resize(&mut bytes, end)?;
        }
        if !from.is_empty() {
            bytes[at as usize..end as usize].copy_from_slice(from);
        }
        self.at.set(end);
        Ok(from.len())
    }

    fn seek(&self, offset: i64, from: Origin) -> Result<u64, i32> {
        let bytes = self.bytes.lock();
        let start = match from {
            Origin::Start => 0,
            Origin::Here => self.at.get(),
            Origin::End => bytes.len() as u64,
        };
        let at = start.checked_add_signed(offset).ok_or(STG_E_INVALIDFUNCTION)?;
        self.at.set(at);
        Ok(at)
    }

    fn bad_origin(&self) -> i32 {
        STG_E_INVALIDPARAMETER
    }

    fn set_size(&self, size: u64) -> Result<(), i32> {
        resize(&mut self.bytes.lock(), size)
    }

    fn commit(&self) -> Result<(), i32> {
        Ok(())
    }

    fn stat(&self) -> Result<Stat, i32> {
        Ok(Stat { size: self.bytes.lock().len() as u64, mode: STGM_READWRITE, ..Stat::default() })
    }

    fn name(&self) -> usize {
        0
    }

    fn duplicate(&self) -> Option<Box<dyn Source>> {
        let _held = self.bytes.lock();
        Some(Box::new(Memory { bytes: self.bytes.clone(), at: self.at.clone() }))
    }
}

/// SHCreateMemStream: a stream over a copy of the bytes; an empty one for
/// none.
///
/// # Safety
/// `init` is null or has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateMemStream(init: *const u8, size: u32) -> *mut c_void {
    let mut bytes = Vec::new();
    if !init.is_null() && size != 0 {
        if bytes.try_reserve_exact(size as usize).is_err() {
            return null_mut();
        }
        // SAFETY: the caller's word.
        bytes.extend_from_slice(unsafe { core::slice::from_raw_parts(init, size as usize) });
    }
    new(Box::new(Memory { bytes: Arc::new(Lock::new(bytes)), at: Cell::new(0) }))
}
