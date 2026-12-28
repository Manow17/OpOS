//! What programs register and never hear of: nothing here ever changes while
//! a program runs. The answers and numbers are Windows's.

use alloc::vec::Vec;
use opos_com::S_OK;
use opos_d3d_abi::dxgi::DXGI_ERROR_INVALID_CALL;
use opos_d3d_common::Lock;

/// Which cookies are given out: the first free one from 1.
#[derive(Default)]
pub struct Events(Lock<Vec<bool>>);

impl Events {
    /// `right`: what is to be told is an event or a window.
    ///
    /// # Safety
    /// `cookie` is null or can be written.
    pub unsafe fn add(&self, right: bool, cookie: *mut u32) -> i32 {
        // SAFETY: the caller's word.
        let Some(cookie) = (unsafe { cookie.as_mut() }).filter(|_| right) else { return DXGI_ERROR_INVALID_CALL };
        let mut given = self.0.lock();
        let at = given.iter().position(|g| !g).unwrap_or_else(|| {
            given.push(false);
            given.len() - 1
        });
        given[at] = true;
        *cookie = at as u32 + 1;
        S_OK
    }

    /// Whether it was given out.
    pub fn remove(&self, cookie: u32) -> bool {
        let mut given = self.0.lock();
        given.get_mut((cookie as usize).wrapping_sub(1)).is_some_and(|g| core::mem::replace(g, false))
    }
}
