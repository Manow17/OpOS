//! NTSTATUS codes (the same values Windows uses).

#![allow(dead_code)]

pub type NtStatus = i32;

const fn s(v: u32) -> NtStatus {
    v as i32
}

pub const SUCCESS: NtStatus = 0;
pub const TIMEOUT: NtStatus = 0x102;
pub const PENDING: NtStatus = 0x103;
/// A watched directory's handle was closed.
pub const MORE_ENTRIES: NtStatus = 0x105;
pub const NOTIFY_CLEANUP: NtStatus = 0x10B;
/// More changed in a watched directory than could be told.
pub const NOTIFY_ENUM_DIR: NtStatus = 0x10C;
/// The process is not in the job, or in none; and that it is.
pub const PROCESS_NOT_IN_JOB: NtStatus = 0x123;
pub const PROCESS_IN_JOB: NtStatus = 0x124;
/// Some of the pages were locked already.
pub const WAS_LOCKED: NtStatus = 0x4000_0019;
/// One process too many for its job.
pub const QUOTA_EXCEEDED: NtStatus = s(0xC000_0044);
/// Some of the pages are not locked.
pub const NOT_LOCKED: NtStatus = s(0xC000_002A);
pub const STILL_ACTIVE: NtStatus = 0x103;
pub const PARTIAL_COPY: NtStatus = s(0x8000_000D);
pub const DATATYPE_MISALIGNMENT: NtStatus = s(0x8000_0002);
pub const BREAKPOINT: NtStatus = s(0x8000_0003);
pub const SINGLE_STEP: NtStatus = s(0x8000_0004);
pub const NOT_IMPLEMENTED: NtStatus = s(0xC000_0002);
pub const ACCESS_VIOLATION: NtStatus = s(0xC000_0005);
pub const INVALID_HANDLE: NtStatus = s(0xC000_0008);
pub const INVALID_CID: NtStatus = s(0xC000_000B);
pub const INVALID_PARAMETER: NtStatus = s(0xC000_000D);
pub const NO_SUCH_DEVICE: NtStatus = s(0xC000_000E);
pub const NO_MEMORY: NtStatus = s(0xC000_0017);
pub const CONFLICTING_ADDRESSES: NtStatus = s(0xC000_0018);
pub const UNABLE_TO_FREE_VM: NtStatus = s(0xC000_001A);
pub const UNABLE_TO_DELETE_SECTION: NtStatus = s(0xC000_001B);
pub const INVALID_SYSTEM_SERVICE: NtStatus = s(0xC000_001C);
pub const ILLEGAL_INSTRUCTION: NtStatus = s(0xC000_001D);
pub const OBJECT_TYPE_MISMATCH: NtStatus = s(0xC000_0024);
pub const NOT_COMMITTED: NtStatus = s(0xC000_002D);
pub const OBJECT_NAME_NOT_FOUND: NtStatus = s(0xC000_0034);
pub const INVALID_PAGE_PROTECTION: NtStatus = s(0xC000_0045);
pub const THREAD_IS_TERMINATING: NtStatus = s(0xC000_004B);
pub const INVALID_IMAGE_FORMAT: NtStatus = s(0xC000_007B);
pub const NOT_MAPPED_VIEW: NtStatus = s(0xC000_0019);
pub const STACK_BUFFER_OVERRUN: NtStatus = s(0xC000_0409);
pub const ARRAY_BOUNDS_EXCEEDED: NtStatus = s(0xC000_008C);
pub const FLOAT_DENORMAL_OPERAND: NtStatus = s(0xC000_008D);
pub const FLOAT_DIVIDE_BY_ZERO: NtStatus = s(0xC000_008E);
pub const FLOAT_INEXACT_RESULT: NtStatus = s(0xC000_008F);
pub const FLOAT_OVERFLOW: NtStatus = s(0xC000_0091);
pub const FLOAT_UNDERFLOW: NtStatus = s(0xC000_0093);
pub const ASSERTION_FAILURE: NtStatus = s(0xC000_0420);
pub const FLOAT_INVALID_OPERATION: NtStatus = s(0xC000_0090);
pub const FLOAT_MULTIPLE_TRAPS: NtStatus = s(0xC000_02B5);
pub const INTEGER_DIVIDE_BY_ZERO: NtStatus = s(0xC000_0094);
pub const INTEGER_OVERFLOW: NtStatus = s(0xC000_0095);
pub const PRIVILEGED_INSTRUCTION: NtStatus = s(0xC000_0096);
pub const PRIVILEGE_NOT_HELD: NtStatus = s(0xC000_0061);
pub const INSUFFICIENT_RESOURCES: NtStatus = s(0xC000_009A);
pub const FREE_VM_NOT_AT_BASE: NtStatus = s(0xC000_009F);
pub const MEMORY_NOT_ALLOCATED: NtStatus = s(0xC000_00A0);
pub const NOT_SUPPORTED: NtStatus = s(0xC000_00BB);
pub const STACK_OVERFLOW: NtStatus = s(0xC000_00FD);
pub const PROCESS_IS_TERMINATING: NtStatus = s(0xC000_010A);
pub const COMMITMENT_LIMIT: NtStatus = s(0xC000_012D);
pub const BUFFER_OVERFLOW: NtStatus = s(0x8000_0005);
pub const NO_MORE_FILES: NtStatus = s(0x8000_0006);
pub const INVALID_INFO_CLASS: NtStatus = s(0xC000_0003);
pub const INFO_LENGTH_MISMATCH: NtStatus = s(0xC000_0004);
pub const NO_SUCH_FILE: NtStatus = s(0xC000_000F);
pub const INVALID_DEVICE_REQUEST: NtStatus = s(0xC000_0010);
pub const END_OF_FILE: NtStatus = s(0xC000_0011);
pub const ACCESS_DENIED: NtStatus = s(0xC000_0022);
pub const BUFFER_TOO_SMALL: NtStatus = s(0xC000_0023);
pub const OBJECT_NAME_INVALID: NtStatus = s(0xC000_0033);
pub const OBJECT_NAME_COLLISION: NtStatus = s(0xC000_0035);
pub const OBJECT_PATH_NOT_FOUND: NtStatus = s(0xC000_003A);
pub const OBJECT_PATH_SYNTAX_BAD: NtStatus = s(0xC000_003B);
pub const DISK_FULL: NtStatus = s(0xC000_007F);
pub const FILE_IS_A_DIRECTORY: NtStatus = s(0xC000_00BA);
pub const NOT_SAME_DEVICE: NtStatus = s(0xC000_00D4);
pub const DIRECTORY_NOT_EMPTY: NtStatus = s(0xC000_0101);
pub const FILE_CORRUPT_ERROR: NtStatus = s(0xC000_0102);
pub const NOT_A_DIRECTORY: NtStatus = s(0xC000_0103);
pub const NAME_TOO_LONG: NtStatus = s(0xC000_0106);
pub const IO_DEVICE_ERROR: NtStatus = s(0xC000_0185);
pub const SHARING_VIOLATION: NtStatus = s(0xC000_0043);
pub const DELETE_PENDING: NtStatus = s(0xC000_0056);
pub const MEDIA_WRITE_PROTECTED: NtStatus = s(0xC000_00A2);
pub const DEVICE_NOT_CONNECTED: NtStatus = s(0xC000_009D);
pub const INVALID_DEVICE_STATE: NtStatus = s(0xC000_0184);
pub const DEVICE_REMOVED: NtStatus = s(0xC000_02B6);
pub const DEVICE_NOT_READY: NtStatus = s(0xC000_00A3);
pub const CANNOT_DELETE: NtStatus = s(0xC000_0121);

/// A readable name for log messages.
pub fn name(status: NtStatus) -> &'static str {
    match status {
        SUCCESS => "STATUS_SUCCESS",
        TIMEOUT => "STATUS_TIMEOUT",
        BREAKPOINT => "STATUS_BREAKPOINT",
        SINGLE_STEP => "STATUS_SINGLE_STEP",
        DATATYPE_MISALIGNMENT => "STATUS_DATATYPE_MISALIGNMENT",
        ACCESS_VIOLATION => "STATUS_ACCESS_VIOLATION",
        INVALID_HANDLE => "STATUS_INVALID_HANDLE",
        INVALID_PARAMETER => "STATUS_INVALID_PARAMETER",
        NO_MEMORY => "STATUS_NO_MEMORY",
        ILLEGAL_INSTRUCTION => "STATUS_ILLEGAL_INSTRUCTION",
        INTEGER_DIVIDE_BY_ZERO => "STATUS_INTEGER_DIVIDE_BY_ZERO",
        INTEGER_OVERFLOW => "STATUS_INTEGER_OVERFLOW",
        PRIVILEGED_INSTRUCTION => "STATUS_PRIVILEGED_INSTRUCTION",
        STACK_OVERFLOW => "STATUS_STACK_OVERFLOW",
        FLOAT_INVALID_OPERATION => "STATUS_FLOAT_INVALID_OPERATION",
        FLOAT_MULTIPLE_TRAPS => "STATUS_FLOAT_MULTIPLE_TRAPS",
        INVALID_IMAGE_FORMAT => "STATUS_INVALID_IMAGE_FORMAT",
        INSUFFICIENT_RESOURCES => "STATUS_INSUFFICIENT_RESOURCES",
        COMMITMENT_LIMIT => "STATUS_COMMITMENT_LIMIT",
        OBJECT_NAME_NOT_FOUND => "STATUS_OBJECT_NAME_NOT_FOUND",
        OBJECT_PATH_NOT_FOUND => "STATUS_OBJECT_PATH_NOT_FOUND",
        OBJECT_NAME_COLLISION => "STATUS_OBJECT_NAME_COLLISION",
        OBJECT_NAME_INVALID => "STATUS_OBJECT_NAME_INVALID",
        ACCESS_DENIED => "STATUS_ACCESS_DENIED",
        DISK_FULL => "STATUS_DISK_FULL",
        END_OF_FILE => "STATUS_END_OF_FILE",
        PROCESS_IS_TERMINATING => "STATUS_PROCESS_IS_TERMINATING",
        DEVICE_REMOVED => "STATUS_DEVICE_REMOVED",
        _ => "NTSTATUS",
    }
}

// Registry.
pub const NO_MORE_ENTRIES: NtStatus = s(0x8000_001A);
pub const REGISTRY_CORRUPT: NtStatus = s(0xC000_014C);
pub const REGISTRY_IO_FAILED: NtStatus = s(0xC000_014D);
pub const KEY_DELETED: NtStatus = s(0xC000_017C);
pub const CHILD_MUST_BE_VOLATILE: NtStatus = s(0xC000_0181);

// Synchronisation objects, pipes and the console.
pub const ABANDONED_WAIT_0: NtStatus = 0x80;
pub const OBJECT_NAME_EXISTS: NtStatus = 0x4000_0035;
pub const INVALID_PARAMETER_1: NtStatus = s(0xC000_00EF);
pub const INVALID_PARAMETER_3: NtStatus = s(0xC000_00F1);
pub const INVALID_PARAMETER_MIX: NtStatus = s(0xC000_0030);
pub const MUTANT_NOT_OWNED: NtStatus = s(0xC000_0046);
pub const SEMAPHORE_LIMIT_EXCEEDED: NtStatus = s(0xC000_0047);
pub const PIPE_CLOSING: NtStatus = s(0xC000_00B1);
pub const PIPE_BROKEN: NtStatus = s(0xC000_014B);
/// Nothing of the kind asked for at an address.
pub const INVALID_ADDRESS: NtStatus = s(0xC000_0141);
pub const FILE_INVALID: NtStatus = s(0xC000_0098);
pub const HANDLE_NOT_CLOSABLE: NtStatus = s(0xC000_0235);
pub const CONTROL_C_EXIT: NtStatus = s(0xC000_013A);
pub const CANCELLED: NtStatus = s(0xC000_0120);
pub const NOT_FOUND: NtStatus = s(0xC000_0225);

// Byte-range locks.
pub const FILE_LOCK_CONFLICT: NtStatus = s(0xC000_0054);
pub const LOCK_NOT_GRANTED: NtStatus = s(0xC000_0055);
pub const RANGE_NOT_LOCKED: NtStatus = s(0xC000_007E);
pub const INVALID_LOCK_RANGE: NtStatus = s(0xC000_01A1);

pub const NOT_A_REPARSE_POINT: NtStatus = s(0xC000_0275);

// APCs and thread suspension.
/// An alertable wait ended to run user APCs.
pub const USER_APC: NtStatus = 0xC0;
pub const UNSUCCESSFUL: NtStatus = s(0xC000_0001);
pub const SUSPEND_COUNT_EXCEEDED: NtStatus = s(0xC000_004A);

// Sections and views.
pub const INVALID_VIEW_SIZE: NtStatus = s(0xC000_001F);
pub const MAPPED_ALIGNMENT: NtStatus = s(0xC000_0220);
pub const SECTION_PROTECTION: NtStatus = s(0xC000_004E);
pub const INVALID_FILE_FOR_SECTION: NtStatus = s(0xC000_0020);
pub const MAPPED_FILE_SIZE_ZERO: NtStatus = s(0xC000_011E);
pub const SECTION_TOO_BIG: NtStatus = s(0xC000_0040);
pub const IN_PAGE_ERROR: NtStatus = s(0xC000_0006);
pub const USER_MAPPED_FILE: NtStatus = s(0xC000_0243);
pub const INVALID_PARAMETER_4: NtStatus = s(0xC000_00F2);
