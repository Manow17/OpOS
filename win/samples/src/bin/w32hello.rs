//! A first Windows program for OpOS: it imports kernel32 the normal way
//! (an import table resolved by the loader), writes to standard output,
//! loads a DLL by name and calls a function found with GetProcAddress, and
//! exits with a known code.

#![no_std]
#![no_main]

use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    fn ExitProcess(code: u32) -> !;
    fn GetCommandLineA() -> *const u8;
    fn LoadLibraryA(name: *const u8) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
    fn GetModuleHandleA(name: *const u8) -> usize;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn HeapSize(heap: usize, flags: u32, p: *mut u8) -> usize;
    fn HeapFree(heap: usize, flags: u32, p: *mut u8) -> i32;
    fn GetLastError() -> u32;
}

fn out(s: &[u8]) {
    let mut n = 0u32;
    // SAFETY: a valid buffer; the standard output handle.
    unsafe { WriteFile(GetStdHandle(-11i32 as u32), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

fn out_num(mut v: u64) {
    let mut b = [0u8; 20];
    let mut i = b.len();
    loop {
        i -= 1;
        b[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out(&b[i..]);
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    out(b"hello from a Windows program\n");
    // SAFETY: plain kernel32 calls with valid arguments.
    unsafe {
        let cl = GetCommandLineA();
        let mut n = 0;
        while cl.add(n).read() != 0 {
            n += 1;
        }
        out(b"command line: ");
        out(core::slice::from_raw_parts(cl, n));
        out(b"\n");
        let k32 = GetModuleHandleA(b"KERNEL32.DLL\0".as_ptr());
        let again = LoadLibraryA(b"kernel32\0".as_ptr());
        out(if k32 != 0 && k32 == again { b"kernel32 found by name\n" } else { b"kernel32 lookup FAILED\n" });
        let f = GetProcAddress(k32, b"GetLastError\0".as_ptr());
        out(if f == GetLastError as *const () as usize { b"GetProcAddress matches the import\n" } else { b"GetProcAddress FAILED\n" });
        let missing = LoadLibraryA(b"nosuchdll.dll\0".as_ptr());
        out(b"missing DLL: ");
        out_num(missing as u64);
        out(b" error ");
        out_num(u64::from(GetLastError()));
        out(b"\n");
        let h = GetProcessHeap();
        let p = HeapAlloc(h, 8, 1000);
        out(b"heap block of ");
        out_num(HeapSize(h, 0, p) as u64);
        out(b" bytes, zeroed: ");
        out(if (0..1000).all(|i| p.add(i).read() == 0) { b"yes\n" } else { b"no\n" });
        HeapFree(h, 0, p);
        out(b"done\n");
        ExitProcess(42)
    }
}
