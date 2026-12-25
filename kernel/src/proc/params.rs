//! Process parameters (RTL_USER_PROCESS_PARAMETERS) and the environment
//! block of a new Windows process.
//!
//! The kernel writes them into the child's address space in Windows's
//! "normalized" form: one allocation holding the fixed structure followed
//! by its strings, every UNICODE_STRING pointing at its absolute address,
//! and the environment (a double-NUL-terminated UTF-16 block) in an
//! allocation of its own, as `RtlSetEnvironmentVariable` expects.

use crate::fs::{self, Disposition};
use crate::mm::PAGE_SIZE;
use crate::mm::aspace::{AddressSpace, Kind, MEM_COMMIT, MEM_RESERVE, prot};
use crate::ntstatus::*;
use alloc::vec::Vec;
use opos_winabi::params as off;

/// What a new process starts with.
#[derive(Clone, Default)]
pub struct Params {
    /// The program's DOS path, e.g. `C:\Programs\app.exe`.
    pub image_path: Vec<u16>,
    pub command_line: Vec<u16>,
    /// The current directory, with a trailing backslash (`C:\work\`).
    pub current_directory: Vec<u16>,
    pub dll_path: Vec<u16>,
    pub window_title: Vec<u16>,
    pub desktop_info: Vec<u16>,
    pub shell_info: Vec<u16>,
    /// STARTUPINFO.lpReserved2 bytes (the C runtimes' inherited files).
    pub runtime_data: Vec<u8>,
    /// `NAME=value` strings, each NUL-terminated, then one more NUL.
    pub environment: Vec<u16>,
    /// Standard input, output and error handle values in the child.
    pub std_handles: [u64; 3],
    pub console_handle: u64,
    /// ConsoleFlags (bit 0: Ctrl+C is ignored).
    pub console_flags: u32,
    /// STARTUPINFO.dwFlags and friends.
    pub window_flags: u32,
    pub show_window: u32,
    /// The parent's standard handles to give the child (parent, handle
    /// values, whether the child inherited the parent's handles): see
    /// `proc::spawn_child`. Used up when the parameters are written.
    pub copy_std: Option<(alloc::sync::Arc<crate::proc::Process>, [u64; 3], bool)>,
    /// The console the process is attached to as it is created.
    pub console: Option<alloc::sync::Arc<crate::wincon::Console>>,
    /// Its process group (0: a group of its own).
    pub group: u64,
    /// The id of the process creating it (0 for the kernel).
    pub parent: u64,
    /// Its priority class (`sched::class`; 0: what its parent's gives).
    pub class: u8,
    /// Its default hard error mode, unless it is [`HARD_ERROR_MODE`].
    pub error_mode: Option<u32>,
}

/// ProcessDefaultHardErrorMode of a process that was given none: errors are
/// shown (SetErrorMode's SEM_FAILCRITICALERRORS the other way round).
pub const HARD_ERROR_MODE: u32 = 1;

/// Most bytes of strings and environment a process can be given.
pub const MAX_PARAMS: usize = 1 << 20;

pub fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The folder for temporary files that TEMP and TMP name, on the drive the
/// program came from.
pub const TEMP_DIR: &str = "Temp";

/// The folders that the environment names, which programs find on the drive
/// they came from. Windows's own are empty: the system's files are in memory
/// (`proc`, `ntdll`'s loader).
const SYSTEM_DIRS: [&str; 12] = [
    TEMP_DIR,
    "Windows",
    "Windows\\System32",
    "Program Files",
    "ProgramData",
    "Users",
    "Users\\Public",
    USER_DIR,
    "Users\\User\\AppData",
    "Users\\User\\AppData\\Local",
    "Users\\User\\AppData\\LocalLow",
    "Users\\User\\AppData\\Roaming",
];

/// The folder of OpOS's one user (shell32 and userenv name the same).
const USER_DIR: &str = "Users\\User";

/// Makes the folders of [`SYSTEM_DIRS`] on `drive` that are missing. The
/// installer makes some too; this is for the other volumes (a disk used from
/// the ISO, a USB disk) and for a user who deleted them. A volume that is
/// missing, full or read-only is no reason not to start the program: its
/// temporary files then fail, as on Windows.
pub fn make_system_dirs(drive: char) {
    if let Some(v) = fs::volume(drive) {
        for dir in SYSTEM_DIRS {
            let _ = fs::open(&v, dir, Disposition::OpenIf, Some(true), true);
        }
    }
}

/// The default environment of programs the kernel starts.
pub fn default_environment(system_drive: char) -> Vec<u16> {
    let mut env = Vec::new();
    // The NetBIOS name, as kernel32's GetComputerName gives it.
    let computer: alloc::string::String = crate::net::config::hostname().chars().take(15).collect::<alloc::string::String>().to_uppercase();
    for var in [
        alloc::format!("ALLUSERSPROFILE={system_drive}:\\ProgramData"),
        alloc::format!("APPDATA={system_drive}:\\{USER_DIR}\\AppData\\Roaming"),
        alloc::format!("COMPUTERNAME={computer}"),
        alloc::format!("ComSpec={system_drive}:\\Windows\\System32\\cmd.exe"),
        alloc::format!("HOMEDRIVE={system_drive}:"),
        alloc::format!("HOMEPATH=\\{USER_DIR}"),
        alloc::format!("LOCALAPPDATA={system_drive}:\\{USER_DIR}\\AppData\\Local"),
        alloc::string::String::from("NUMBER_OF_PROCESSORS=") + &alloc::format!("{}", crate::percpu::online().count()),
        alloc::string::String::from("OS=Windows_NT"),
        alloc::format!("PATH={system_drive}:\\Windows\\System32"),
        alloc::string::String::from("PATHEXT=.COM;.EXE;.BAT;.CMD"),
        alloc::string::String::from("PROCESSOR_ARCHITECTURE=AMD64"),
        alloc::format!("ProgramData={system_drive}:\\ProgramData"),
        alloc::format!("ProgramFiles={system_drive}:\\Program Files"),
        alloc::format!("PUBLIC={system_drive}:\\Users\\Public"),
        alloc::format!("SystemDrive={system_drive}:"),
        alloc::format!("SystemRoot={system_drive}:\\Windows"),
        alloc::format!("TEMP={system_drive}:\\{TEMP_DIR}"),
        alloc::format!("TMP={system_drive}:\\{TEMP_DIR}"),
        alloc::string::String::from("USERNAME=User"),
        alloc::format!("USERPROFILE={system_drive}:\\{USER_DIR}"),
        alloc::format!("windir={system_drive}:\\Windows"),
    ] {
        env.extend(var.encode_utf16());
        env.push(0);
    }
    env.push(0);
    env
}

fn put_u16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

/// Writes `p` into `aspace`; returns the address of the parameter block.
pub fn write(aspace: &AddressSpace, p: &Params) -> Result<u64, NtStatus> {
    let strings: [(&[u16], usize); 7] = [
        (&p.current_directory, off::CURRENT_DIRECTORY),
        (&p.dll_path, off::DLL_PATH),
        (&p.image_path, off::IMAGE_PATH_NAME),
        (&p.command_line, off::COMMAND_LINE),
        (&p.window_title, off::WINDOW_TITLE),
        (&p.desktop_info, off::DESKTOP_INFO),
        (&p.shell_info, off::SHELL_INFO),
    ];
    // UNICODE_STRING lengths are 16-bit byte counts.
    if strings.iter().any(|(s, _)| s.len() * 2 + 2 > 0xFFFF) || p.runtime_data.len() > 0xFFFF {
        return Err(NAME_TOO_LONG);
    }
    let text: usize = strings.iter().map(|(s, _)| (s.len() * 2 + 2).next_multiple_of(8)).sum::<usize>() + p.runtime_data.len().next_multiple_of(8);
    let total = off::SIZE + text;
    if total + p.environment.len() * 2 > MAX_PARAMS {
        return Err(INVALID_PARAMETER);
    }
    let mut b = Vec::new();
    b.try_reserve_exact(total).map_err(|_| NO_MEMORY)?;
    b.resize(total, 0);
    let (base, _) = aspace.allocate(0, total as u64, MEM_RESERVE | MEM_COMMIT, prot::READWRITE, Kind::Private)?;
    let env_bytes = (p.environment.len() * 2).max(4) as u64;
    let env = match aspace.allocate(0, env_bytes.next_multiple_of(PAGE_SIZE), MEM_RESERVE | MEM_COMMIT, prot::READWRITE, Kind::Private) {
        Ok((e, _)) => e,
        Err(e) => {
            let _ = aspace.free(base, 0, crate::mm::aspace::MEM_RELEASE);
            return Err(e);
        }
    };
    put_u32(&mut b, off::MAXIMUM_LENGTH, total as u32);
    put_u32(&mut b, off::LENGTH, total as u32);
    put_u32(&mut b, off::FLAGS, off::FLAG_NORMALIZED);
    put_u64(&mut b, off::CONSOLE_HANDLE, p.console_handle);
    b[off::CONSOLE_FLAGS..off::CONSOLE_FLAGS + 4].copy_from_slice(&p.console_flags.to_le_bytes());
    put_u64(&mut b, off::STANDARD_INPUT, p.std_handles[0]);
    put_u64(&mut b, off::STANDARD_OUTPUT, p.std_handles[1]);
    put_u64(&mut b, off::STANDARD_ERROR, p.std_handles[2]);
    put_u64(&mut b, off::ENVIRONMENT, env);
    put_u32(&mut b, off::WINDOW_FLAGS, p.window_flags);
    put_u32(&mut b, off::SHOW_WINDOW_FLAGS, p.show_window);
    put_u64(&mut b, off::ENVIRONMENT_SIZE, (p.environment.len() * 2) as u64);
    let mut at = off::SIZE;
    for (s, field) in strings {
        let bytes = s.len() * 2;
        put_u16(&mut b, field, bytes as u16);
        put_u16(&mut b, field + 2, (bytes + 2) as u16);
        put_u64(&mut b, field + 8, base + at as u64);
        for (k, &c) in s.iter().enumerate() {
            put_u16(&mut b, at + 2 * k, c);
        }
        at += (bytes + 2).next_multiple_of(8);
    }
    if !p.runtime_data.is_empty() {
        let n = p.runtime_data.len();
        put_u16(&mut b, off::RUNTIME_DATA, n as u16);
        put_u16(&mut b, off::RUNTIME_DATA + 2, n as u16);
        put_u64(&mut b, off::RUNTIME_DATA + 8, base + at as u64);
        b[at..at + n].copy_from_slice(&p.runtime_data);
    }
    aspace.write_bytes(base, &b)?;
    let mut e = Vec::new();
    e.try_reserve_exact(p.environment.len() * 2).map_err(|_| NO_MEMORY)?;
    for &c in &p.environment {
        e.extend_from_slice(&c.to_le_bytes());
    }
    aspace.write_bytes(env, &e)?;
    Ok(base)
}
