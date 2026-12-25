//! What kernel32 uses from ntdll, and the TEB/PEB.

use core::arch::asm;
use opos_winabi::{peb as P, teb as T};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn NtClose(handle: usize) -> i32;
    pub fn NtOpenKey(out: *mut usize, access: u32, attributes: *const ObjectAttributes) -> i32;
    pub fn NtQueryValueKey(key: usize, name: *const UnicodeString, class: u32, buffer: *mut u8, length: u32, out_length: *mut u32) -> i32;
    pub fn NtWriteFile(file: usize, event: usize, apc: usize, apc_context: usize, iosb: *mut IoStatus, buffer: *const u8, length: u32, offset: *const i64, key: usize) -> i32;
    pub fn NtReadFile(file: usize, event: usize, apc: usize, apc_context: usize, iosb: *mut IoStatus, buffer: *mut u8, length: u32, offset: *const i64, key: usize) -> i32;
    pub fn NtTerminateProcess(process: usize, status: i32) -> i32;
    pub fn NtOpenProcess(out: *mut usize, access: u32, attributes: *const ObjectAttributes, client_id: *const crate::procinfo::ClientIdArg) -> i32;
    pub fn NtQuerySystemInformation(class: u32, buffer: *mut u8, length: u32, out_length: *mut u32) -> i32;
    pub fn NtFlushInstructionCache(process: usize, base: usize, size: usize) -> i32;
    pub fn NtFlushProcessWriteBuffers() -> i32;
    pub fn NtSetInformationThread(thread: usize, class: u32, buffer: *mut u8, length: u32) -> i32;
    pub fn RtlAllocateHeap(heap: usize, flags: u32, size: usize) -> *mut u8;
    pub fn RtlFreeHeap(heap: usize, flags: u32, p: *mut u8) -> u8;
    pub fn RtlReAllocateHeap(heap: usize, flags: u32, p: *mut u8, size: usize) -> *mut u8;
    pub fn RtlSizeHeap(heap: usize, flags: u32, p: *mut u8) -> usize;
    pub fn RtlCreateHeap(flags: u32, base: usize, reserve: usize, commit: usize, lock: usize, params: usize) -> usize;
    pub fn RtlDestroyHeap(heap: usize) -> usize;
    pub fn RtlValidateHeap(heap: usize, flags: u32, p: *mut u8) -> u8;
    pub fn RtlCompactHeap(heap: usize, flags: u32) -> usize;
    pub fn RtlLockHeap(heap: usize) -> u8;
    pub fn RtlUnlockHeap(heap: usize) -> u8;
    pub fn RtlGetProcessHeaps(count: u32, heaps: *mut usize) -> u32;
    pub fn RtlSetHeapInformation(heap: usize, class: u32, information: *const u8, length: usize) -> i32;
    pub fn RtlQueryHeapInformation(heap: usize, class: u32, information: *mut u8, length: usize, needed: *mut usize) -> i32;
    pub fn OpHeapWalk(heap: usize, after: usize, piece: *mut HeapPiece) -> u8;
    pub fn NtLockVirtualMemory(process: usize, base: *mut usize, size: *mut usize, kind: u32) -> i32;
    pub fn NtUnlockVirtualMemory(process: usize, base: *mut usize, size: *mut usize, kind: u32) -> i32;
    pub fn LdrShutdownProcess();
    pub fn RtlExitUserProcess(status: u32) -> !;
    pub fn LdrLoadDll(path: *const u16, flags: *const u32, name: *const UnicodeString, handle: *mut usize) -> i32;
    pub fn OpLdrFindDllFile(path: *const u16, name: *const UnicodeString, out: *mut u16, out_len: u32) -> i32;
    pub fn LdrFindResource_U(module: usize, path: *const usize, level: u32, entry: *mut usize) -> i32;
    pub fn LdrFindResourceDirectory_U(module: usize, path: *const usize, level: u32, dir: *mut usize) -> i32;
    pub fn LdrAccessResource(module: usize, entry: usize, address: *mut usize, size: *mut u32) -> i32;
    pub fn OpLdrResourceTree(module: usize, address: *mut usize, size: *mut usize, past: *mut i32) -> i32;
    pub fn NtCreateSection(out: *mut usize, access: u32, attributes: *const ObjectAttributes, maximum_size: *const i64, protect: u32, allocation: u32, file: usize) -> i32;
    pub fn NtMapViewOfSection(section: usize, process: usize, base: *mut usize, zero_bits: usize, commit: usize, offset: *const i64, view_size: *mut usize, inherit: u32, allocation: u32, protect: u32) -> i32;
    pub fn NtUnmapViewOfSection(process: usize, base: usize) -> i32;
    pub fn NtOpenSection(out: *mut usize, access: u32, attributes: *const ObjectAttributes) -> i32;
    pub fn NtFlushVirtualMemory(process: usize, base: *mut usize, size: *mut usize, iosb: *mut [usize; 2]) -> i32;
    pub fn LdrGetDllHandle(path: *const u16, characteristics: *const u32, name: *const UnicodeString, handle: *mut usize) -> i32;
    pub fn LdrGetProcedureAddress(module: usize, name: *const AnsiString, ordinal: u32, address: *mut usize) -> i32;
    pub fn LdrUnloadDll(module: usize) -> i32;
    pub fn LdrFindEntryForAddress(addr: usize, entry: *mut usize) -> i32;
    pub fn LdrGetDllHandleEx(flags: u32, path: *const u16, characteristics: *const u32, name: *const UnicodeString, handle: *mut usize) -> i32;
    pub fn LdrAddRefDll(flags: u32, module: usize) -> i32;
    pub fn LdrDisableThreadCalloutsForDll(module: usize) -> i32;
    pub fn NtDelayExecution(alertable: u8, interval: *const i64) -> i32;
    pub fn NtYieldExecution() -> i32;
    pub fn NtQuerySystemTime(time: *mut u64) -> i32;
    pub fn NtQueryPerformanceCounter(counter: *mut i64, frequency: *mut i64) -> i32;
    pub fn NtAllocateVirtualMemory(process: usize, base: *mut usize, zero_bits: usize, size: *mut usize, kind: u32, protect: u32) -> i32;
    pub fn NtFreeVirtualMemory(process: usize, base: *mut usize, size: *mut usize, kind: u32) -> i32;
    pub fn NtProtectVirtualMemory(process: usize, base: *mut usize, size: *mut usize, protect: u32, old: *mut u32) -> i32;
    pub fn NtLockFile(file: usize, event: usize, apc: usize, apc_context: usize, iosb: *mut IoStatus, offset: *const u64, length: *const u64, key: u32, fail_immediately: u8, exclusive: u8) -> i32;
    pub fn NtUnlockFile(file: usize, iosb: *mut IoStatus, offset: *const u64, length: *const u64, key: u32) -> i32;
    pub fn NtNotifyChangeDirectoryFile(file: usize, event: usize, apc: usize, apc_context: usize, iosb: *mut IoStatus, buffer: *mut u8, length: u32, filter: u32, tree: u8) -> i32;
    pub fn NtCancelSynchronousIoFile(thread: usize, request: usize, iosb: *mut IoStatus) -> i32;
    pub fn NtReadVirtualMemory(process: usize, base: usize, buffer: *mut u8, size: usize, copied: *mut usize) -> i32;
    pub fn NtWriteVirtualMemory(process: usize, base: usize, buffer: *const u8, size: usize, copied: *mut usize) -> i32;
    pub fn NtGetCurrentProcessorNumber() -> u32;
    pub fn NtOpenThread(out: *mut usize, access: u32, attributes: *const ObjectAttributes, client_id: *const crate::procinfo::ClientIdArg) -> i32;
    pub fn NtQueryVirtualMemory(process: usize, base: usize, class: u32, out: *mut u8, length: usize, out_length: *mut usize) -> i32;
    pub fn RtlSetCurrentDirectory_U(path: *const UnicodeString) -> i32;
    pub fn RtlInitializeCriticalSection(cs: usize) -> i32;
    pub fn RtlInitializeCriticalSectionAndSpinCount(cs: usize, spin: u32) -> i32;
    pub fn RtlEnterCriticalSection(cs: usize) -> i32;
    pub fn RtlLeaveCriticalSection(cs: usize) -> i32;
    pub fn RtlTryEnterCriticalSection(cs: usize) -> u8;
    pub fn RtlDeleteCriticalSection(cs: usize) -> i32;
    pub fn RtlSetCriticalSectionSpinCount(cs: usize, spin: u32) -> u32;
    pub fn RtlInitializeSRWLock(l: usize);
    pub fn RtlAcquireSRWLockExclusive(l: usize);
    pub fn RtlAcquireSRWLockShared(l: usize);
    pub fn RtlReleaseSRWLockExclusive(l: usize);
    pub fn RtlReleaseSRWLockShared(l: usize);
    pub fn RtlTryAcquireSRWLockExclusive(l: usize) -> u8;
    pub fn RtlTryAcquireSRWLockShared(l: usize) -> u8;
    pub fn RtlInitializeConditionVariable(cv: usize);
    pub fn RtlSleepConditionVariableCS(cv: usize, cs: usize, timeout: *const i64) -> i32;
    pub fn RtlSleepConditionVariableSRW(cv: usize, l: usize, timeout: *const i64, flags: u32) -> i32;
    pub fn RtlWakeConditionVariable(cv: usize);
    pub fn RtlWakeAllConditionVariable(cv: usize);
    pub fn RtlRunOnceInitialize(r: usize);
    pub fn RtlRunOnceBeginInitialize(r: usize, flags: u32, context: *mut usize) -> i32;
    pub fn RtlRunOnceComplete(r: usize, flags: u32, context: usize) -> i32;
    pub fn RtlWaitOnAddress(addr: usize, compare: usize, size: usize, timeout: *const i64) -> i32;
    pub fn RtlWakeAddressSingle(addr: usize);
    pub fn RtlWakeAddressAll(addr: usize);
    pub fn NtCreateFile(out: *mut usize, access: u32, attributes: *const ObjectAttributes, iosb: *mut IoStatus, allocation: *const i64, file_attributes: u32, share: u32, disposition: u32, options: u32, ea: usize, ea_length: u32) -> i32;
    pub fn NtQueryInformationFile(file: usize, iosb: *mut IoStatus, buffer: *mut u8, length: u32, class: u32) -> i32;
    pub fn NtQueryFullAttributesFile(attributes: *const ObjectAttributes, info: *mut u8) -> i32;
    pub fn NtSetInformationFile(file: usize, iosb: *mut IoStatus, buffer: *const u8, length: u32, class: u32) -> i32;
    pub fn NtQueryDirectoryFile(file: usize, event: usize, apc: usize, apc_context: usize, iosb: *mut IoStatus, buffer: *mut u8, length: u32, class: u32, single: u8, pattern: *const UnicodeString, restart: u8) -> i32;
    pub fn NtFlushBuffersFile(file: usize, iosb: *mut IoStatus) -> i32;
    pub fn NtQueryVolumeInformationFile(file: usize, iosb: *mut IoStatus, buffer: *mut u8, length: u32, class: u32) -> i32;
    pub fn NtWaitForSingleObject(handle: usize, alertable: u8, timeout: *const i64) -> i32;
    pub fn NtQueryInformationProcess(process: usize, class: u32, buffer: *mut u8, length: u32, out_length: *mut u32) -> i32;
    pub fn NtSetInformationProcess(process: usize, class: u32, buffer: *const u8, length: u32) -> i32;
    pub fn OpCreateUserProcess(process: *mut usize, thread: *mut usize, image: *const UnicodeString, parameters: *const u8, flags: u32, client_id: *mut u64, family: *const crate::attrlist::Family) -> i32;
    pub fn NtDeviceIoControlFile(file: usize, event: usize, apc: usize, apc_context: usize, iosb: *mut IoStatus, code: u32, input: *const u8, input_length: u32, output: *mut u8, output_length: u32) -> i32;
}

/// OBJECT_ATTRIBUTES.
#[repr(C)]
pub struct ObjectAttributes {
    pub length: u32,
    pub root: usize,
    pub name: *const UnicodeString,
    pub attributes: u32,
    pub security: usize,
    pub qos: usize,
}

impl ObjectAttributes {
    /// Attributes for something without a name.
    pub fn unnamed(inherit: bool) -> Self {
        ObjectAttributes { length: 48, root: 0, name: core::ptr::null(), attributes: if inherit { 2 } else { 0 }, security: 0, qos: 0 }
    }

    /// Case-insensitive attributes for `name` (OBJ_CASE_INSENSITIVE, plus
    /// OBJ_INHERIT if asked).
    pub fn new(name: &UnicodeString, inherit: bool) -> Self {
        ObjectAttributes { length: 48, root: 0, name, attributes: 0x40 | if inherit { 2 } else { 0 }, security: 0, qos: 0 }
    }
}

/// An NT timeout (relative, 100 ns units) for `ms` milliseconds; None for
/// INFINITE.
pub fn timeout_ms(ms: u32) -> Option<i64> {
    (ms != u32::MAX).then(|| -(i64::from(ms) * 10_000))
}

/// A pointer to an optional timeout, as NT functions take it.
pub fn timeout_ptr(t: &Option<i64>) -> *const i64 {
    t.as_ref().map_or(core::ptr::null(), |v| v as *const i64)
}

/// What OpHeapWalk tells of a piece of a heap (ntdll's `heap.rs`).
#[repr(C)]
#[derive(Default)]
pub struct HeapPiece {
    pub data: usize,
    pub size: usize,
    /// Of a segment.
    pub committed: usize,
    pub uncommitted: usize,
    pub first: usize,
    pub last: usize,
    pub overhead: u8,
    pub segment: u8,
    pub kind: u8,
}

impl HeapPiece {
    pub const BUSY: u8 = 1;
    pub const UNCOMMITTED: u8 = 2;
    pub const SEGMENT: u8 = 3;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct IoStatus {
    pub status: usize,
    pub information: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *const u16,
}

impl UnicodeString {
    pub fn new(s: &[u16]) -> Self {
        UnicodeString { length: (s.len() * 2) as u16, maximum: (s.len() * 2) as u16, buffer: s.as_ptr() }
    }

    /// # Safety
    /// The buffer must hold `length` bytes.
    pub unsafe fn units(&self) -> &[u16] {
        if self.buffer.is_null() {
            return &[];
        }
        // SAFETY: the caller's contract.
        unsafe { core::slice::from_raw_parts(self.buffer, usize::from(self.length / 2)) }
    }
}

#[repr(C)]
pub struct AnsiString {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *const u8,
}

pub fn teb() -> *mut u8 {
    let t: *mut u8;
    // SAFETY: GS points at the TEB in user mode.
    unsafe { asm!("mov {}, gs:[0x30]", out(reg) t, options(nostack, readonly, preserves_flags)) };
    t
}

pub fn peb() -> *mut u8 {
    // SAFETY: a TEB field.
    unsafe { (teb().add(T::PEB) as *const *mut u8).read() }
}

pub fn process_heap() -> usize {
    // SAFETY: a PEB field.
    unsafe { (peb().add(P::PROCESS_HEAP) as *const usize).read() }
}

pub fn params() -> *mut u8 {
    // SAFETY: a PEB field.
    unsafe { (peb().add(P::PROCESS_PARAMETERS) as *const *mut u8).read() }
}

// Synchronisation objects, threads, handles and pipes.
#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn NtCreateEvent(out: *mut usize, access: u32, attributes: *const ObjectAttributes, kind: u32, initial: u8) -> i32;
    pub fn NtOpenEvent(out: *mut usize, access: u32, attributes: *const ObjectAttributes) -> i32;
    pub fn NtSetEvent(event: usize, previous: *mut i32) -> i32;
    pub fn NtResetEvent(event: usize, previous: *mut i32) -> i32;
    pub fn NtPulseEvent(event: usize, previous: *mut i32) -> i32;
    pub fn NtCreateMutant(out: *mut usize, access: u32, attributes: *const ObjectAttributes, owner: u8) -> i32;
    pub fn NtOpenMutant(out: *mut usize, access: u32, attributes: *const ObjectAttributes) -> i32;
    pub fn NtReleaseMutant(mutant: usize, previous: *mut i32) -> i32;
    pub fn NtCreateSemaphore(out: *mut usize, access: u32, attributes: *const ObjectAttributes, initial: i32, maximum: i32) -> i32;
    pub fn NtOpenSemaphore(out: *mut usize, access: u32, attributes: *const ObjectAttributes) -> i32;
    pub fn NtReleaseSemaphore(semaphore: usize, count: i32, previous: *mut i32) -> i32;
    pub fn NtCreateTimer(out: *mut usize, access: u32, attributes: *const ObjectAttributes, kind: u32) -> i32;
    pub fn NtCreateJobObject(out: *mut usize, access: u32, attributes: *const ObjectAttributes) -> i32;
    pub fn NtOpenJobObject(out: *mut usize, access: u32, attributes: *const ObjectAttributes) -> i32;
    pub fn NtAssignProcessToJobObject(job: usize, process: usize) -> i32;
    pub fn NtTerminateJobObject(job: usize, status: i32) -> i32;
    pub fn NtIsProcessInJob(process: usize, job: usize) -> i32;
    pub fn NtQueryInformationJobObject(job: usize, class: u32, buffer: *mut u8, length: u32, out_length: *mut u32) -> i32;
    pub fn NtSetInformationJobObject(job: usize, class: u32, buffer: *const u8, length: u32) -> i32;
    pub fn NtOpenTimer(out: *mut usize, access: u32, attributes: *const ObjectAttributes) -> i32;
    pub fn NtSetTimer(timer: usize, due: *const i64, apc: usize, apc_context: usize, resume: u8, period: i32, previous: *mut u8) -> i32;
    pub fn NtCancelTimer(timer: usize, state: *mut u8) -> i32;
    pub fn NtWaitForMultipleObjects(count: u32, handles: *const usize, kind: u32, alertable: u8, timeout: *const i64) -> i32;
    pub fn NtSignalAndWaitForSingleObject(signal: usize, wait: usize, alertable: u8, timeout: *const i64) -> i32;
    #[allow(clippy::too_many_arguments)]
    pub fn NtCreateThreadEx(out: *mut usize, access: u32, attributes: *const ObjectAttributes, process: usize, start: usize, argument: usize, flags: u32, zero_bits: usize, stack_commit: usize, stack_reserve: usize, attribute_list: usize) -> i32;
    pub fn NtResumeThread(thread: usize, previous: *mut u32) -> i32;
    pub fn NtSuspendThread(thread: usize, previous: *mut u32) -> i32;
    pub fn NtGetContextThread(thread: usize, context: *mut u8) -> i32;
    pub fn NtSetContextThread(thread: usize, context: *const u8) -> i32;
    pub fn NtQueueApcThread(thread: usize, routine: usize, argument1: usize, argument2: usize, argument3: usize) -> i32;
    pub fn NtTerminateThread(thread: usize, status: i32) -> i32;
    pub fn NtQueryInformationThread(thread: usize, class: u32, buffer: *mut u8, length: u32, out_length: *mut u32) -> i32;
    pub fn RtlExitUserThread(status: u32) -> !;
    pub fn NtDuplicateObject(source_process: usize, source: usize, target_process: usize, target: *mut usize, access: u32, attributes: u32, options: u32) -> i32;
    pub fn NtQueryObject(handle: usize, class: u32, buffer: *mut u8, length: u32, out_length: *mut u32) -> i32;
    pub fn NtSetInformationObject(handle: usize, class: u32, buffer: *const u8, length: u32) -> i32;
    pub fn OpCreatePipe(read: *mut usize, write: *mut usize, size: u32, attributes: u32) -> i32;
    pub fn NtFsControlFile(file: usize, event: usize, apc: usize, apc_context: usize, iosb: *mut IoStatus, code: u32, input: *const u8, input_length: u32, output: *mut u8, output_length: u32) -> i32;
    #[allow(clippy::too_many_arguments)]
    pub fn NtCreateNamedPipeFile(
        out: *mut usize,
        access: u32,
        attributes: *const ObjectAttributes,
        iosb: *mut IoStatus,
        share: u32,
        disposition: u32,
        options: u32,
        kind: u32,
        read_mode: u32,
        completion: u32,
        max_instances: u32,
        inbound_quota: u32,
        outbound_quota: u32,
        default_timeout: *const i64,
    ) -> i32;
    pub fn NtCreateIoCompletion(out: *mut usize, access: u32, attributes: *const ObjectAttributes, concurrency: u32) -> i32;
    pub fn NtSetIoCompletion(port: usize, key: usize, context: usize, status: i32, information: usize) -> i32;
    pub fn NtRemoveIoCompletion(port: usize, key: *mut usize, context: *mut usize, iosb: *mut IoStatus, timeout: *const i64) -> i32;
    pub fn NtRemoveIoCompletionEx(port: usize, entries: *mut u8, count: u32, removed: *mut u32, timeout: *const i64, alertable: u8) -> i32;
    pub fn NtCancelIoFile(file: usize, iosb: *mut IoStatus) -> i32;
    pub fn NtCancelIoFileEx(file: usize, request: usize, iosb: *mut IoStatus) -> i32;
}
