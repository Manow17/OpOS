//! What CreateProcess's attribute list says about a new process (its
//! layout is with `sys::CREATE_FAMILY`).

use super::job::job_with;
use super::process::{get64, is_trusted, user_bytes};
use super::process_with;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::INHERIT;
use crate::proc::job::JobHandle;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::sys::CREATE_INHERIT_HANDLES;

/// What CreateProcess's attribute list asks for (sys::CREATE_FAMILY).
pub(super) struct Wishes {
    pub(super) parent: Arc<Process>,
    /// The only handles to inherit, in order.
    pub(super) handles: Option<Vec<u64>>,
    pub(super) jobs: Vec<Arc<JobHandle>>,
}

impl Wishes {
    pub(super) fn none(p: &Arc<Process>) -> Wishes {
        Wishes { parent: p.clone(), handles: None, jobs: Vec::new() }
    }

    /// Reads the five values at `at` and checks them as Windows does: a
    /// parent must let the caller make children for it, and listed handles
    /// must be inheritable, each listed once (one that is 0 makes the child
    /// inherit nothing).
    pub(super) fn read(p: &Arc<Process>, at: u64, flags: u32) -> Result<Wishes, NtStatus> {
        const PROCESS_CREATE_PROCESS: u32 = 0x80;
        const JOB_OBJECT_ASSIGN_PROCESS: u32 = 1;
        let block = user_bytes(at, 40)?;
        let [parent, list, count, jobs, job_count] = [0, 8, 16, 24, 32].map(|i| get64(&block, i));
        let mut wishes = Wishes::none(p);
        if parent != 0 {
            wishes.parent = process_with(p, parent, PROCESS_CREATE_PROCESS)?;
            if is_trusted(&wishes.parent) && !Arc::ptr_eq(&wishes.parent, p) {
                return Err(ACCESS_DENIED);
            }
        }
        if list != 0 {
            let mut handles = user_handles(list, count)?;
            if flags & CREATE_INHERIT_HANDLES == 0 {
                return Err(INVALID_PARAMETER);
            }
            if handles.contains(&0) {
                handles.clear();
            }
            handles.sort_unstable();
            let twice = handles.windows(2).any(|pair| pair[0] == pair[1]);
            let table = wishes.parent.handles.lock();
            let inheritable = handles.iter().all(|&h| table.flags(h).is_some_and(|f| f & INHERIT != 0));
            drop(table);
            if twice || !inheritable {
                return Err(INVALID_PARAMETER);
            }
            wishes.handles = Some(handles);
        }
        for h in user_handles(jobs, job_count)? {
            wishes.jobs.push(job_with(p, h, JOB_OBJECT_ASSIGN_PROCESS)?);
        }
        Ok(wishes)
    }
}

/// `count` handles at `at`, without the bits that do not count in one.
fn user_handles(at: u64, count: u64) -> Result<Vec<u64>, NtStatus> {
    let bytes = count.checked_mul(8).ok_or(INVALID_PARAMETER)?;
    Ok(user_bytes(at, bytes as usize)?.chunks_exact(8).map(|h| get64(h, 0) & !3).collect())
}
