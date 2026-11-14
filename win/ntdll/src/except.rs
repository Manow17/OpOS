//! Exceptions. Until structured exception handling is in place, raising an
//! exception ends the process with the exception code, which is what
//! Windows does when no handler takes it.

/// Raises a non-continuable exception with `status`.
pub fn raise_status(status: i32) -> ! {
    opos_dllrt::log(format_args!("exception {:#010x} raised; no exception dispatch yet: ending the process", status as u32));
    loop {
        // SAFETY: terminating ourselves.
        unsafe { crate::nt::NtTerminateProcess(usize::MAX, status as u32 as usize) };
    }
}
