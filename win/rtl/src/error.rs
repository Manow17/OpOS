//! NTSTATUS to Win32 error codes (what RtlNtStatusToDosError returns), and
//! the errors' texts ([`text`]).

pub mod text;

/// The Win32 error for an NTSTATUS (RtlNtStatusToDosError).
pub fn from_status(s: i32) -> u32 {
    let s = s as u32;
    match s >> 16 {
        // A Win32 or RPC error made a status, or the first made an HRESULT.
        0xC007 | 0xC001 | 0x8007 => s & 0xFFFF,
        // A status made an HRESULT (HRESULT_FROM_NT).
        0xD000..=0xDFFF => from_table(s & !0x1000_0000),
        // A program's own code (the customer bit), such as that of a C++
        // exception.
        high if high & 0x2000 != 0 => s,
        _ => from_table(s),
    }
}

/// The Win32 error for a status of the system's.
fn from_table(s: u32) -> u32 {
    match s {
        0 => 0,
        0x0000_0102 => 1460,                 // STATUS_TIMEOUT -> ERROR_TIMEOUT
        0x0000_0103 => 997,                  // STATUS_PENDING -> ERROR_IO_PENDING
        0x0000_010B => 745,                  // STATUS_NOTIFY_CLEANUP
        0x0000_010C => 1022,                 // STATUS_NOTIFY_ENUM_DIR
        0x8000_0005 => 234,                  // STATUS_BUFFER_OVERFLOW -> ERROR_MORE_DATA
        0x8000_0006 => 18,                   // STATUS_NO_MORE_FILES
        0x8000_000D => 299,                  // STATUS_PARTIAL_COPY
        0x8000_001A => 259,                  // STATUS_NO_MORE_ENTRIES -> ERROR_NO_MORE_ITEMS
        0xC000_0001 => 31,                   // STATUS_UNSUCCESSFUL -> ERROR_GEN_FAILURE
        0xC000_0002 => 1,                    // STATUS_NOT_IMPLEMENTED -> ERROR_INVALID_FUNCTION
        0xC000_0003 => 87,                   // STATUS_INVALID_INFO_CLASS
        0xC000_0004 => 24,                   // STATUS_INFO_LENGTH_MISMATCH -> ERROR_BAD_LENGTH
        0xC000_0005 => 998,                  // STATUS_ACCESS_VIOLATION -> ERROR_NOACCESS
        0xC000_0008 => 6,
        0xC000_000D | 0xC000_00EF..=0xC000_00F8 => 87,
        0xC000_000F => 2,                    // STATUS_NO_SUCH_FILE
        0xC000_0010 => 1,                    // STATUS_INVALID_DEVICE_REQUEST
        0xC000_0011 => 38,                   // STATUS_END_OF_FILE -> ERROR_HANDLE_EOF
        0xC000_0017 => 8,                    // STATUS_NO_MEMORY -> ERROR_NOT_ENOUGH_MEMORY
        0xC000_009A => 1450,                 // STATUS_INSUFFICIENT_RESOURCES -> ERROR_NO_SYSTEM_RESOURCES
        0xC000_0089 => 1812,                 // STATUS_RESOURCE_DATA_NOT_FOUND
        0xC000_008A => 1813,                 // STATUS_RESOURCE_TYPE_NOT_FOUND
        0xC000_008B => 1814,                 // STATUS_RESOURCE_NAME_NOT_FOUND
        0xC000_0204 => 1815,                 // STATUS_RESOURCE_LANG_NOT_FOUND
        0xC000_0018 => 487,                  // STATUS_CONFLICTING_ADDRESSES -> ERROR_INVALID_ADDRESS
        0xC000_002A => 158,                  // STATUS_NOT_LOCKED
        0xC000_002D | 0xC000_009F => 487,    // STATUS_NOT_COMMITTED, FREE_VM_NOT_AT_BASE -> ERROR_INVALID_ADDRESS
        0xC000_001A => 87,                   // STATUS_UNABLE_TO_FREE_VM
        0xC000_0022 => 5,                    // STATUS_ACCESS_DENIED
        0xC000_0023 => 122,                  // STATUS_BUFFER_TOO_SMALL -> ERROR_INSUFFICIENT_BUFFER
        0xC000_0024 => 6, // STATUS_OBJECT_TYPE_MISMATCH
        0xC000_0033 => 123,                  // STATUS_OBJECT_NAME_INVALID -> ERROR_INVALID_NAME
        0xC000_0034 => 2,                    // STATUS_OBJECT_NAME_NOT_FOUND -> ERROR_FILE_NOT_FOUND
        0xC000_0035 => 183,                  // STATUS_OBJECT_NAME_COLLISION -> ERROR_ALREADY_EXISTS
        0xC000_00D4 => 17,                   // STATUS_NOT_SAME_DEVICE -> ERROR_NOT_SAME_DEVICE
        0xC000_003A => 3,                    // STATUS_OBJECT_PATH_NOT_FOUND -> ERROR_PATH_NOT_FOUND
        0xC000_003B => 161,                  // STATUS_OBJECT_PATH_SYNTAX_BAD -> ERROR_BAD_PATHNAME
        0xC000_0043 => 32,                   // STATUS_SHARING_VIOLATION
        0xC000_0045 => 87,                   // STATUS_INVALID_PAGE_PROTECTION
        0xC000_0054 | 0xC000_0055 => 33,     // STATUS_FILE_LOCK_CONFLICT, LOCK_NOT_GRANTED -> ERROR_LOCK_VIOLATION
        0xC000_0056 => 5,                    // STATUS_DELETE_PENDING -> ERROR_ACCESS_DENIED
        0xC000_0058 => 1305,                 // STATUS_UNKNOWN_REVISION
        0xC000_0059 => 1306,                 // STATUS_REVISION_MISMATCH
        0xC000_0061 => 1314,                 // STATUS_PRIVILEGE_NOT_HELD
        0xC000_0077 => 1336,                 // STATUS_INVALID_ACL
        0xC000_0078 => 1337,                 // STATUS_INVALID_SID
        0xC000_0079 => 1338,                 // STATUS_INVALID_SECURITY_DESCR
        0xC000_0099 => 1344,                 // STATUS_ALLOTTED_SPACE_EXCEEDED
        0xC000_00E7 => 1361,                 // STATUS_BAD_DESCRIPTOR_FORMAT
        0xC000_007B => 193,                  // STATUS_INVALID_IMAGE_FORMAT -> ERROR_BAD_EXE_FORMAT
        0xC000_007E => 158,                  // STATUS_RANGE_NOT_LOCKED -> ERROR_NOT_LOCKED
        0xC000_007F => 112,                  // STATUS_DISK_FULL
        0xC000_00A0 => 487,                  // STATUS_MEMORY_NOT_ALLOCATED -> ERROR_INVALID_ADDRESS
        0xC000_00A2 => 19,                   // STATUS_MEDIA_WRITE_PROTECTED -> ERROR_WRITE_PROTECT
        0xC000_0275 => 4390,                 // STATUS_NOT_A_REPARSE_POINT
        0xC000_01A1 => 307,                  // STATUS_INVALID_LOCK_RANGE
        0xC000_00BA => 5,                    // STATUS_FILE_IS_A_DIRECTORY -> ERROR_ACCESS_DENIED
        0xC000_00BB => 50,                   // STATUS_NOT_SUPPORTED
        0xC000_0101 => 145,                  // STATUS_DIRECTORY_NOT_EMPTY -> ERROR_DIR_NOT_EMPTY
        0xC000_0103 => 267,                  // STATUS_NOT_A_DIRECTORY -> ERROR_DIRECTORY
        0xC000_0106 => 206,                  // STATUS_NAME_TOO_LONG -> ERROR_FILENAME_EXCED_RANGE
        0xC000_0121 => 5,                    // STATUS_CANNOT_DELETE -> ERROR_ACCESS_DENIED
        0xC000_012D => 1455,                 // STATUS_COMMITMENT_LIMIT -> ERROR_COMMITMENT_LIMIT
        0xC000_0135 => 126,  // STATUS_DLL_NOT_FOUND
        0xC000_0138 => 182,                  // STATUS_ORDINAL_NOT_FOUND -> ERROR_INVALID_ORDINAL
        0xC000_0139 => 127,                  // STATUS_ENTRYPOINT_NOT_FOUND -> ERROR_PROC_NOT_FOUND
        0xC000_014B => 109,                  // STATUS_PIPE_BROKEN -> ERROR_BROKEN_PIPE
        0xC000_00B1 => 232,                  // STATUS_PIPE_CLOSING -> ERROR_NO_DATA
        0xC000_0142 => 1114,                 // STATUS_DLL_INIT_FAILED
        0xC000_000B => 87,                   // STATUS_INVALID_CID
        0xC000_014C => 1009,                 // STATUS_REGISTRY_CORRUPT -> ERROR_BADDB
        0xC000_014D => 1016,                 // STATUS_REGISTRY_IO_FAILED
        0xC000_017C => 1018,                 // STATUS_KEY_DELETED
        0xC000_0180 => 1020,                 // STATUS_KEY_HAS_CHILDREN
        0xC000_0181 => 1021,                 // STATUS_CHILD_MUST_BE_VOLATILE
        0x4000_0035 => 0,                    // STATUS_OBJECT_NAME_EXISTS: a success (kernel32 reports 183 itself)
        0xC000_0030 => 87,                   // STATUS_INVALID_PARAMETER_MIX
        0xC000_0046 => 288,                  // STATUS_MUTANT_NOT_OWNED -> ERROR_NOT_OWNER
        0xC000_0047 => 298,                  // STATUS_SEMAPHORE_LIMIT_EXCEEDED -> ERROR_TOO_MANY_POSTS
        0xC000_0120 => 995,                  // STATUS_CANCELLED -> ERROR_OPERATION_ABORTED
        0xC000_013A => 572,                  // STATUS_CONTROL_C_EXIT
        0xC000_0235 => 6,                    // STATUS_HANDLE_NOT_CLOSABLE -> ERROR_INVALID_HANDLE
        0xC000_004A => 156,                  // STATUS_SUSPEND_COUNT_EXCEEDED -> ERROR_SIGNAL_REFUSED
        0xC000_004B => 5,                    // STATUS_THREAD_IS_TERMINATING -> ERROR_ACCESS_DENIED
        0xC000_0129 => 565,                  // STATUS_TOO_MANY_THREADS -> ERROR_TOO_MANY_THREADS
        0xC000_00AB | 0xC000_00AC | 0xC000_00AE => 231, // pipe instance / pipe not available, pipe busy -> ERROR_PIPE_BUSY
        0xC000_00AD => 230,                  // STATUS_INVALID_PIPE_STATE -> ERROR_BAD_PIPE
        0xC000_00AF => 1,                    // STATUS_ILLEGAL_FUNCTION -> ERROR_INVALID_FUNCTION
        0xC000_00B0 => 233,                  // STATUS_PIPE_DISCONNECTED -> ERROR_PIPE_NOT_CONNECTED
        0xC000_00B2 => 535,                  // STATUS_PIPE_CONNECTED -> ERROR_PIPE_CONNECTED
        0xC000_00B3 => 536,                  // STATUS_PIPE_LISTENING -> ERROR_PIPE_LISTENING
        0xC000_00B4 => 230,                  // STATUS_INVALID_READ_MODE -> ERROR_BAD_PIPE
        0xC000_00B5 => 121,                  // STATUS_IO_TIMEOUT -> ERROR_SEM_TIMEOUT
        0xC000_00D9 => 232,                  // STATUS_PIPE_EMPTY -> ERROR_NO_DATA
        0xC000_0225 => 1168,                 // STATUS_NOT_FOUND -> ERROR_NOT_FOUND
        0xC000_001B => 87,                   // STATUS_UNABLE_TO_DELETE_SECTION
        0xC000_001F => 5,                    // STATUS_INVALID_VIEW_SIZE -> ERROR_ACCESS_DENIED
        0xC000_0220 => 1132,                 // STATUS_MAPPED_ALIGNMENT -> ERROR_MAPPED_ALIGNMENT
        0xC000_004E => 87,                   // STATUS_SECTION_PROTECTION
        0xC000_0020 => 193,                  // STATUS_INVALID_FILE_FOR_SECTION -> ERROR_BAD_EXE_FORMAT
        0xC000_011E => 1006,                 // STATUS_MAPPED_FILE_SIZE_ZERO -> ERROR_FILE_INVALID
        0xC000_0040 => 8,                    // STATUS_SECTION_TOO_BIG -> ERROR_NOT_ENOUGH_MEMORY
        0xC000_0019 => 487,                  // STATUS_NOT_MAPPED_VIEW -> ERROR_INVALID_ADDRESS
        0xC000_0006 => 999,                  // STATUS_IN_PAGE_ERROR -> ERROR_SWAPERROR
        0xC000_0243 => 1224,                 // STATUS_USER_MAPPED_FILE
        0xC000_010A => 5,                    // STATUS_PROCESS_IS_TERMINATING -> ERROR_ACCESS_DENIED
        0x8000_0002 => 998,                  // STATUS_DATATYPE_MISALIGNMENT -> ERROR_NOACCESS
        0xC000_007A => 127,                  // STATUS_PROCEDURE_NOT_FOUND -> ERROR_PROC_NOT_FOUND
        0xC000_0095 => 534,                  // STATUS_INTEGER_OVERFLOW -> ERROR_ARITHMETIC_OVERFLOW
        0xC000_00FD => 1001,                 // STATUS_STACK_OVERFLOW
        0xC000_0098 => 1006,                 // STATUS_FILE_INVALID
        0xC000_0044 => 1816,                 // STATUS_QUOTA_EXCEEDED -> ERROR_NOT_ENOUGH_QUOTA
        0xC000_006D => 1326,                 // STATUS_LOGON_FAILURE
        0xC000_00BE => 53,                   // STATUS_BAD_NETWORK_PATH -> ERROR_BAD_NETPATH
        0xC000_00CC => 67,                   // STATUS_BAD_NETWORK_NAME -> ERROR_BAD_NET_NAME
        0xC000_011F => 4,                    // STATUS_TOO_MANY_OPENED_FILES
        0xC000_0123 => 5,                    // STATUS_FILE_DELETED -> ERROR_ACCESS_DENIED
        0xC000_0128 => 6,                    // STATUS_FILE_CLOSED -> ERROR_INVALID_HANDLE
        // Exceptions that are no errors of the system's stay what they are:
        // guard page, breakpoint, single step, illegal instruction, those of
        // the handlers, array bounds, arithmetic, privileged instruction.
        0x8000_0001 | 0x8000_0003 | 0x8000_0004 | 0xC000_001D | 0xC000_0025 | 0xC000_0026 | 0xC000_008C..=0xC000_0094 | 0xC000_0096 => s,
        // The network's (AFD's requests, Phase 6 piece 6).
        0xC000_020D | 0xC000_013B | 0xC000_013C => 64, // STATUS_CONNECTION_RESET, LOCAL/REMOTE_DISCONNECT -> ERROR_NETNAME_DELETED
        0xC000_0241 => 1236,                 // STATUS_CONNECTION_ABORTED
        0xC000_0236 => 1225,                 // STATUS_CONNECTION_REFUSED
        0xC000_00A3 => 21,                   // STATUS_DEVICE_NOT_READY -> ERROR_NOT_READY
        0xC000_0140 | 0xC000_0141 => 59,     // STATUS_INVALID_CONNECTION, INVALID_ADDRESS -> ERROR_UNEXP_NET_ERR
        0xC000_0206 => 1784,                 // STATUS_INVALID_BUFFER_SIZE -> ERROR_INVALID_USER_BUFFER
        0xC000_0207 => 1214,                 // STATUS_INVALID_ADDRESS_COMPONENT -> ERROR_INVALID_NETNAME
        0xC000_020A => 52,                   // STATUS_ADDRESS_ALREADY_EXISTS -> ERROR_DUP_NAME
        0xC000_023B => 1230,                 // STATUS_CONNECTION_ACTIVE
        0xC000_023C => 1231,                 // STATUS_NETWORK_UNREACHABLE
        0xC000_023D => 1232,                 // STATUS_HOST_UNREACHABLE
        0xC000_023E => 1233,                 // STATUS_PROTOCOL_UNREACHABLE
        0xC000_023F => 1234,                 // STATUS_PORT_UNREACHABLE
        // The audio devices' and the controllers' (Phase 7).
        0xC000_009D => 1167,                 // STATUS_DEVICE_NOT_CONNECTED
        0xC000_0184 => 22,                   // STATUS_INVALID_DEVICE_STATE -> ERROR_BAD_COMMAND
        // The GPU's (Phase 8).
        0xC000_000E => 433,                  // STATUS_NO_SUCH_DEVICE -> ERROR_NO_SUCH_DEVICE
        0xC000_02B6 => 1617,                 // STATUS_DEVICE_REMOVED -> ERROR_DEVICE_REMOVED
        0xC000_0108 => 2404,                 // STATUS_CONNECTION_IN_USE -> ERROR_DEVICE_IN_USE
        _ => 317,                            // ERROR_MR_MID_NOT_FOUND: no mapping
    }
}

#[cfg(test)]
mod tests {
    /// Every status in the table maps as the host's ntdll maps it.
    #[test]
    fn table_matches_windows() {
        // SAFETY: ULONG RtlNtStatusToDosError(NTSTATUS).
        let f: unsafe extern "system" fn(i32) -> u32 = unsafe { crate::host::func("ntdll.dll", "RtlNtStatusToDosError") };
        let statuses: &[u32] = &[
            0, 0x102, 0x103, 0x10B, 0x10C, 0xC000_002A, 0x8000_0005, 0x8000_0006, 0x8000_001A, 0xC000_0001, 0xC000_0002, 0xC000_0003, 0xC000_0004,
            0xC000_0005, 0xC000_0008, 0xC000_000D, 0xC000_00EF, 0xC000_00F1, 0xC000_00F8, 0xC000_000F, 0xC000_0010,
            0xC000_0011, 0xC000_0017, 0xC000_009A, 0xC000_0018, 0xC000_0022, 0xC000_0023, 0xC000_0024, 0xC000_0033,
            0xC000_0034, 0xC000_0035, 0xC000_00D4, 0xC000_003A, 0xC000_003B, 0xC000_0043, 0xC000_0045, 0xC000_0056,
            0xC000_007B, 0xC000_007F, 0xC000_00A0, 0xC000_00A2, 0xC000_00BA, 0xC000_00BB, 0xC000_0101, 0xC000_0103,
            0xC000_0106, 0xC000_0121, 0xC000_012D, 0xC000_0135, 0xC000_0138, 0xC000_0139, 0xC000_014B, 0xC000_00B1,
            0xC000_0142, 0xC000_000B, 0xC000_014C, 0xC000_014D, 0xC000_017C, 0xC000_0180, 0xC000_0181, 0x4000_0035,
            0xC000_0030, 0xC000_0046, 0xC000_0047, 0xC000_0120, 0xC000_013A, 0xC000_0235, 0xC000_004A, 0xC000_004B,
            0xC000_0129, 0xC000_00AB, 0xC000_00AC, 0xC000_00AD, 0xC000_00AE, 0xC000_00AF, 0xC000_00B0, 0xC000_00B2, 0xC000_00B3,
            0xC000_00B4, 0xC000_00B5, 0xC000_00D9, 0xC000_0225, 0xC000_0089, 0xC000_008A, 0xC000_008B, 0xC000_0204,
            0xC000_001B, 0xC000_001F, 0xC000_0220, 0xC000_004E, 0xC000_0020, 0xC000_011E, 0xC000_0040, 0xC000_0019,
            0xC000_0006, 0xC000_0243, 0xC000_010A, 0x8000_0002, 0xC000_020D, 0xC000_013B, 0xC000_013C, 0xC000_0241,
            0xC000_0236, 0xC000_00A3, 0xC000_0140, 0xC000_0141, 0xC000_0206, 0xC000_0207, 0xC000_020A, 0xC000_023B,
            0xC000_023C, 0xC000_023D, 0xC000_023E, 0xC000_023F, 0xC000_0108, 0xC000_0061, 0xC000_0058, 0xC000_0059, 0xC000_0077, 0xC000_0078, 0xC000_0079,
            0xC000_0099, 0xC000_00E7, 0xC000_009D, 0xC000_0184, 0xC000_000E, 0xC000_02B6,
            0xC000_002D, 0xC000_001A, 0xC000_009F, 0x8000_000D, 0xC000_0054, 0xC000_0055, 0xC000_007E, 0xC000_01A1, 0xC000_0275,
            0xC000_007A, 0xC000_0095, 0xC000_00FD, 0xC000_0098, 0xC000_0044, 0xC000_006D, 0xC000_00BE, 0xC000_00CC,
            0xC000_011F, 0xC000_0123, 0xC000_0128, 0x8000_0001, 0x8000_0003, 0x8000_0004, 0xC000_001D, 0xC000_0025,
            0xC000_0026, 0xC000_008C, 0xC000_0090, 0xC000_0094, 0xC000_0096,
            0xC007_0005, 0x8007_0002, 0xC001_0123, 0xD000_0022, 0xD007_0005, 0xE06D_7363, 0xF000_0022, 0x2000_0005,
            0x9000_0005, 0x8001_0005, 0x4007_0005, 0xDFFF_FFFF,
        ];
        let mut wrong = Vec::new();
        for &s in statuses {
            // SAFETY: a plain call.
            let windows = unsafe { f(s as i32) };
            if super::from_status(s as i32) != windows {
                wrong.push(format!("{s:#010x}: ours {}, Windows {windows}", super::from_status(s as i32)));
            }
        }
        assert!(wrong.is_empty(), "mappings differ from Windows:\n  {}", wrong.join("\n  "));
    }
}
