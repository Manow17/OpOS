//! User-mode test suite: exercises the system-call boundary from the outside.
//! Exit status = number of failed checks (0 = all passed).
//!
//! Other arguments select helper modes the kernel tests use:
//! 1 = copy-on-write child check, 2 = thread churn, 3 = timed-wait churn.
#![no_std]
#![no_main]

use core::arch::asm;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use opos_rt::{println, status, vm, *};

opos_rt::entry!(main);

/// Changed by the parent before it starts a child copy of this program; the
/// child must still see 7 (image data pages are copy-on-write).
static mut COW_VALUE: u64 = 7;
static READ_ONLY_PAGE: [u8; 64] = [1; 64];

fn main(arg: u64) -> u32 {
    match arg {
        // SAFETY: single-threaded read.
        1 => return if unsafe { core::ptr::read_volatile(&raw const COW_VALUE) } == 7 { 0 } else { 99 },
        2 => return thread_churn(),
        3 => return timed_wait_churn(),
        _ => {}
    }
    let mut t = Tests { failed: 0 };
    t.run("teb_and_peb", teb_and_peb);
    t.run("allocate_and_free", allocate_and_free);
    t.run("reserve_then_commit", reserve_then_commit);
    t.run("protect", protect);
    t.run("demand_paging_64mib", demand_paging);
    t.run("events_and_waits", events_and_waits);
    t.run("wait_timeout", wait_timeout);
    t.run("threads_and_exit_codes", threads);
    t.run("fpu_state_is_per_thread", fpu_state);
    t.run("new_threads_start_with_clean_registers", clean_registers);
    t.run("commit_limit_enforced", commit_limit);
    t.run("reservations_are_bounded", reservation_limit);
    t.run("bad_pointers_rejected", bad_pointers);
    t.run("bad_handles_rejected", bad_handles);
    t.run("registry_services", registry);
    t.run("bad_parameters_rejected", bad_parameters);
    t.run("unknown_syscalls_rejected", unknown_syscalls);
    t.run("random_bytes_from_the_kernel", random_bytes);
    t.run("stack_grows_on_demand", stack_growth);
    t.run("image_data_is_copy_on_write", copy_on_write);
    t.run("syscall_round_trip", syscall_latency);
    // Leave a thread blocked forever: process exit must still clean it up.
    let _ = spawn_thread(|_| { sleep_ms(u64::MAX / 20_000); 0 }, 0);
    println!("utest: {} check(s) failed", t.failed);
    t.failed
}

struct Tests {
    failed: u32,
}

impl Tests {
    fn run(&mut self, name: &str, f: fn() -> Result<(), &'static str>) {
        match f() {
            Ok(()) => println!("  ok   {name}"),
            Err(e) => {
                self.failed += 1;
                println!("  FAIL {name}: {e}");
            }
        }
    }
}

macro_rules! ensure {
    ($cond:expr, $msg:expr) => {
        if !$cond {
            return Err($msg);
        }
    };
}

fn teb_and_peb() -> Result<(), &'static str> {
    let teb = teb();
    ensure!(teb != 0 && teb % 4096 == 0, "TEB not page aligned");
    ensure!(pid() != 0 && tid() != 0, "client id missing");
    let peb = peb();
    ensure!(peb != 0, "no PEB");
    // PEB.ImageBaseAddress (offset 0x10) must contain this code.
    // SAFETY: the PEB is mapped.
    let image_base = unsafe { ((peb + 0x10) as *const usize).read_volatile() };
    let here = main as *const () as usize;
    ensure!(image_base != 0 && here > image_base && here - image_base < 0x100_0000, "PEB image base wrong");
    let sp: usize;
    // SAFETY: reads rsp.
    unsafe { asm!("mov {}, rsp", out(reg) sp) };
    ensure!(sp < stack_base() && stack_base() - sp < 0x10_0000, "TEB stack base wrong");
    Ok(())
}

fn allocate_and_free() -> Result<(), &'static str> {
    let p = alloc(1 << 20, vm::PAGE_READWRITE).map_err(|_| "alloc failed")?;
    ensure!(p as usize % 0x1_0000 == 0, "not 64 KiB aligned");
    // SAFETY: freshly committed memory.
    unsafe {
        for i in (0..1 << 20).step_by(4096) {
            ensure!(p.add(i).read_volatile() == 0, "memory not zeroed");
            p.add(i).write_volatile(i as u8 ^ 0x5A);
        }
        for i in (0..1 << 20).step_by(4096) {
            ensure!(p.add(i).read_volatile() == i as u8 ^ 0x5A, "memory lost its contents");
        }
    }
    ensure!(free(p) == status::SUCCESS, "free failed");
    ensure!(free(p) == status::MEMORY_NOT_ALLOCATED, "double free not detected");
    Ok(())
}

fn reserve_then_commit() -> Result<(), &'static str> {
    let (mut base, mut size) = (0usize, 4usize << 20);
    // SAFETY: valid pointers.
    let s = unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &mut base, 0, &mut size, vm::MEM_RESERVE, vm::PAGE_NOACCESS) };
    ensure!(s == status::SUCCESS && base != 0, "reserve failed");
    let (mut cbase, mut csize) = (base + (1 << 20), 0x1_0000usize);
    // SAFETY: as above.
    let s = unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &mut cbase, 0, &mut csize, vm::MEM_COMMIT, vm::PAGE_READWRITE) };
    ensure!(s == status::SUCCESS, "commit inside reservation failed");
    // SAFETY: committed above.
    unsafe { ((base + (1 << 20)) as *mut u64).write_volatile(0xC0FFEE) };
    let (mut dbase, mut dsize) = (base + (1 << 20), 0x1_0000usize);
    // SAFETY: as above.
    let s = unsafe { NtFreeVirtualMemory(CURRENT_PROCESS, &mut dbase, &mut dsize, vm::MEM_DECOMMIT) };
    ensure!(s == status::SUCCESS, "decommit failed");
    ensure!(free(base as *mut u8) == status::SUCCESS, "release failed");
    Ok(())
}

fn protect() -> Result<(), &'static str> {
    let p = alloc(4096, vm::PAGE_READWRITE).map_err(|_| "alloc failed")?;
    // SAFETY: committed RW.
    unsafe { p.write_volatile(42) };
    let (mut base, mut size, mut old) = (p as usize, 4096usize, 0u32);
    // SAFETY: valid pointers.
    let s = unsafe { NtProtectVirtualMemory(CURRENT_PROCESS, &mut base, &mut size, vm::PAGE_READONLY, &mut old) };
    ensure!(s == status::SUCCESS, "protect failed");
    ensure!(old == vm::PAGE_READWRITE, "wrong old protection");
    // SAFETY: still readable.
    ensure!(unsafe { p.read_volatile() } == 42, "contents changed");
    ensure!(free(p) == status::SUCCESS, "free failed");
    Ok(())
}

fn demand_paging() -> Result<(), &'static str> {
    const SIZE: usize = 64 << 20;
    let p = alloc(SIZE, vm::PAGE_READWRITE).map_err(|_| "64 MiB alloc failed")?;
    // Touch one byte per MiB: only those pages should become real memory.
    // SAFETY: committed memory.
    unsafe {
        for mib in 0..64 {
            p.add(mib << 20).write_volatile(mib as u8);
        }
        for mib in 0..64 {
            ensure!(p.add(mib << 20).read_volatile() == mib as u8, "lost data");
        }
    }
    ensure!(free(p) == status::SUCCESS, "free failed");
    Ok(())
}

fn events_and_waits() -> Result<(), &'static str> {
    let auto = create_event(false, false).map_err(|_| "create failed")?;
    ensure!(wait(auto, Some(0)) == status::TIMEOUT, "unsignaled event satisfied a wait");
    ensure!(set_event(auto) == status::SUCCESS, "set failed");
    ensure!(wait(auto, Some(0)) == status::SUCCESS, "signaled event did not satisfy a wait");
    ensure!(wait(auto, Some(0)) == status::TIMEOUT, "auto-reset event stayed signaled");
    let manual = create_event(true, true).map_err(|_| "create failed")?;
    ensure!(wait(manual, Some(0)) == status::SUCCESS && wait(manual, Some(0)) == status::SUCCESS, "manual event reset itself");
    ensure!(reset_event(manual) == status::SUCCESS && wait(manual, Some(0)) == status::TIMEOUT, "reset failed");
    ensure!(close(auto) == status::SUCCESS && close(manual) == status::SUCCESS, "close failed");
    Ok(())
}

fn wait_timeout() -> Result<(), &'static str> {
    let e = create_event(false, false).map_err(|_| "create failed")?;
    let t0 = now_us();
    ensure!(wait(e, Some(20)) == status::TIMEOUT, "wait did not time out");
    let us = now_us() - t0;
    ensure!(us >= 20_000, "timed out too early");
    ensure!(us < 200_000, "timed out far too late");
    close(e);
    Ok(())
}

static RESULTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static CPUS_SEEN: AtomicU32 = AtomicU32::new(0);

fn worker(i: usize) -> u32 {
    let mut sum = 0u64;
    for k in 0..200_000u64 {
        sum = sum.wrapping_add(k * i as u64);
        if k % 50_000 == 0 {
            CPUS_SEEN.fetch_or(1 << (processor() % 32), Ordering::Relaxed);
        }
    }
    RESULTS[i].store(sum, Ordering::Relaxed);
    100 + i as u32
}

fn threads() -> Result<(), &'static str> {
    let mut handles = [0; 4];
    for (i, h) in handles.iter_mut().enumerate() {
        *h = spawn_thread(worker, i).map_err(|_| "thread creation failed")?;
    }
    for (i, &h) in handles.iter().enumerate() {
        ensure!(wait(h, Some(10_000)) == status::SUCCESS, "thread did not finish");
        ensure!(exit_status(h) == Ok(100 + i as i32), "wrong thread exit code");
        let expected = (0..200_000u64).fold(0u64, |s, k| s.wrapping_add(k * i as u64));
        ensure!(RESULTS[i].load(Ordering::Relaxed) == expected, "wrong thread result");
        ensure!(close(h) == status::SUCCESS, "close failed");
    }
    println!("       threads ran on CPU mask {:#b}", CPUS_SEEN.load(Ordering::Relaxed));
    Ok(())
}

static FPU_ERRORS: AtomicU32 = AtomicU32::new(0);

/// Fills xmm0-xmm15 with a per-thread pattern, then yields again and again,
/// checking the pattern survives other threads using the same registers.
fn fpu_worker(seed: usize) -> u32 {
    wait(FPU_GATE.load(Ordering::Relaxed) as Handle, Some(30_000));
    let pattern: [u64; 2] = [0x0101_0101_0101_0101 * seed as u64, !(seed as u64)];
    for round in 0..300 {
        if round % 50 == 0 {
            // Also spin a while with a pattern live, so timer preemption
            // (not only yields) switches threads in the middle of it.
            fpu_spin(&pattern);
        }
        let mut out = [[0u64; 2]; 16];
        // SAFETY: only touches xmm registers and the two buffers.
        unsafe {
            asm!(
                "movdqu xmm0, [{p}]", "movdqa xmm1, xmm0", "movdqa xmm2, xmm0", "movdqa xmm3, xmm0",
                "movdqa xmm4, xmm0", "movdqa xmm5, xmm0", "movdqa xmm6, xmm0", "movdqa xmm7, xmm0",
                "movdqa xmm8, xmm0", "movdqa xmm9, xmm0", "movdqa xmm10, xmm0", "movdqa xmm11, xmm0",
                "movdqa xmm12, xmm0", "movdqa xmm13, xmm0", "movdqa xmm14, xmm0", "movdqa xmm15, xmm0",
                "mov eax, 3", "syscall",   // NtYieldExecution, with the pattern live
                "movdqu [{o}], xmm0", "movdqu [{o} + 16], xmm1", "movdqu [{o} + 32], xmm2",
                "movdqu [{o} + 48], xmm3", "movdqu [{o} + 64], xmm4", "movdqu [{o} + 80], xmm5",
                "movdqu [{o} + 96], xmm6", "movdqu [{o} + 112], xmm7", "movdqu [{o} + 128], xmm8",
                "movdqu [{o} + 144], xmm9", "movdqu [{o} + 160], xmm10", "movdqu [{o} + 176], xmm11",
                "movdqu [{o} + 192], xmm12", "movdqu [{o} + 208], xmm13", "movdqu [{o} + 224], xmm14",
                "movdqu [{o} + 240], xmm15",
                p = in(reg) pattern.as_ptr(), o = in(reg) out.as_mut_ptr(),
                out("rax") _, out("rcx") _, out("r10") _, out("r11") _,
                out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _, out("xmm4") _, out("xmm5") _,
                out("xmm6") _, out("xmm7") _, out("xmm8") _, out("xmm9") _, out("xmm10") _, out("xmm11") _,
                out("xmm12") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
            );
        }
        if out.iter().any(|r| *r != pattern) {
            FPU_ERRORS.fetch_add(1, Ordering::Relaxed);
        }
    }
    // Some ordinary floating-point work too.
    let mut x = 1.0f64;
    for k in 1..1000 {
        x = x * 1.0001 + 1.0 / k as f64;
    }
    if !(x > 1.0 && x < 100.0) {
        FPU_ERRORS.fetch_add(1, Ordering::Relaxed);
    }
    0
}

/// Released (manual-reset event) once every FPU worker exists, so they all
/// run at the same time: with more workers than CPUs, every CPU switches
/// between threads that each hold their own register pattern.
static FPU_GATE: AtomicU64 = AtomicU64::new(0);
const FPU_WORKERS: usize = 16;

fn fpu_state() -> Result<(), &'static str> {
    let gate = create_event(true, false).map_err(|_| "event creation failed")?;
    FPU_GATE.store(gate as u64, Ordering::Relaxed);
    let mut handles = [0; FPU_WORKERS];
    for (i, h) in handles.iter_mut().enumerate() {
        *h = spawn_thread(fpu_worker, i + 1).map_err(|_| "thread creation failed")?;
    }
    set_event(gate);
    for h in handles {
        ensure!(wait(h, Some(60_000)) == status::SUCCESS, "FPU thread did not finish");
        close(h);
    }
    close(gate);
    ensure!(FPU_ERRORS.load(Ordering::Relaxed) == 0, "vector registers were corrupted across a switch");
    Ok(())
}

unsafe extern "C" {
    fn utest_register_probe();
}

// A thread entry that stores its registers before any compiled code can
// touch them: xmm0-15 at [rcx], then MXCSR (+256) and the x87 control
// word (+260). Then NtTerminateThread(-2, 0).
core::arch::global_asm!(
    ".globl utest_register_probe",
    "utest_register_probe:",
    "movdqu xmmword ptr [rcx], xmm0",
    "movdqu xmmword ptr [rcx + 16], xmm1",
    "movdqu xmmword ptr [rcx + 32], xmm2",
    "movdqu xmmword ptr [rcx + 48], xmm3",
    "movdqu xmmword ptr [rcx + 64], xmm4",
    "movdqu xmmword ptr [rcx + 80], xmm5",
    "movdqu xmmword ptr [rcx + 96], xmm6",
    "movdqu xmmword ptr [rcx + 112], xmm7",
    "movdqu xmmword ptr [rcx + 128], xmm8",
    "movdqu xmmword ptr [rcx + 144], xmm9",
    "movdqu xmmword ptr [rcx + 160], xmm10",
    "movdqu xmmword ptr [rcx + 176], xmm11",
    "movdqu xmmword ptr [rcx + 192], xmm12",
    "movdqu xmmword ptr [rcx + 208], xmm13",
    "movdqu xmmword ptr [rcx + 224], xmm14",
    "movdqu xmmword ptr [rcx + 240], xmm15",
    "stmxcsr dword ptr [rcx + 256]",
    "fnstcw word ptr [rcx + 260]",
    "mov r10, -2",
    "xor edx, edx",
    "mov eax, 1",
    "syscall",
    "ud2",
);

fn clean_registers() -> Result<(), &'static str> {
    // Dirty this thread's registers first: nothing may leak into the new one.
    // SAFETY: only xmm registers change.
    unsafe {
        asm!("pcmpeqd xmm0, xmm0", "pcmpeqd xmm7, xmm7", "pcmpeqd xmm15, xmm15", out("xmm0") _, out("xmm7") _, out("xmm15") _);
    }
    for _ in 0..4 {
        let mut regs = [0xAAu8; 264];
        let mut h: Handle = 0;
        // SAFETY: the probe writes 262 bytes at its first argument.
        let s = unsafe { OpCreateThread(&mut h, utest_register_probe as *const () as usize, regs.as_mut_ptr() as usize, 0, 0) };
        ensure!(s == status::SUCCESS, "thread creation failed");
        ensure!(wait(h, Some(5_000)) == status::SUCCESS, "probe thread did not finish");
        close(h);
        let regs = core::hint::black_box(regs);
        ensure!(regs[..256].iter().all(|&b| b == 0), "a new thread's vector registers are not zero");
        ensure!(u32::from_le_bytes(regs[256..260].try_into().unwrap()) == 0x1F80, "MXCSR is not 0x1F80");
        ensure!(u16::from_le_bytes(regs[260..262].try_into().unwrap()) == 0x037F, "x87 control word is not 0x037F");
    }
    Ok(())
}

/// Committing far more than the machine has fails with
/// STATUS_COMMITMENT_LIMIT up front, and nothing stays charged.
fn commit_limit() -> Result<(), &'static str> {
    let mut blocks = [0usize; 15];
    let mut refused = None;
    for b in blocks.iter_mut() {
        let (mut base, mut size) = (0usize, 4usize << 30);
        // SAFETY: valid pointers.
        let s = unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &mut base, 0, &mut size, vm::MEM_RESERVE | vm::MEM_COMMIT, vm::PAGE_READWRITE) };
        if s != status::SUCCESS {
            refused = Some(s);
            break;
        }
        *b = base;
    }
    for &b in blocks.iter().filter(|&&b| b != 0) {
        ensure!(free(b as *mut u8) == status::SUCCESS, "free failed");
    }
    ensure!(refused == Some(status::COMMITMENT_LIMIT), "60 GiB of commit was not refused with STATUS_COMMITMENT_LIMIT");
    // Committing inside a reservation is charged the same way.
    let (mut base, mut size) = (0usize, 4usize << 30);
    // SAFETY: valid pointers.
    let s = unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &mut base, 0, &mut size, vm::MEM_RESERVE, vm::PAGE_READWRITE) };
    ensure!(s == status::SUCCESS, "4 GiB reservation failed");
    let mut big = 4usize << 30;
    // SAFETY: valid pointers.
    let s = unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &mut base, 0, &mut big, vm::MEM_COMMIT, vm::PAGE_READWRITE) };
    let small = alloc(4096, vm::PAGE_READWRITE);
    ensure!(free(base as *mut u8) == status::SUCCESS, "free failed");
    ensure!(s == status::COMMITMENT_LIMIT, "committing 4 GiB in a reservation was not refused");
    let small = small.map_err(|_| "a small commit failed after a refused one")?;
    ensure!(free(small) == status::SUCCESS, "free failed");
    Ok(())
}

/// A process cannot reserve unbounded address space (the per-page state is
/// kernel memory): the limit shows up as STATUS_NO_MEMORY, not a crash.
fn reservation_limit() -> Result<(), &'static str> {
    let mut blocks = [0usize; 20];
    let mut refused = None;
    for b in blocks.iter_mut() {
        let (mut base, mut size) = (0usize, 4usize << 30);
        // SAFETY: valid pointers.
        let s = unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &mut base, 0, &mut size, vm::MEM_RESERVE, vm::PAGE_NOACCESS) };
        if s != status::SUCCESS {
            refused = Some(s);
            break;
        }
        *b = base;
    }
    let reserved = blocks.iter().filter(|&&b| b != 0).count();
    for &b in blocks.iter().filter(|&&b| b != 0) {
        ensure!(free(b as *mut u8) == status::SUCCESS, "free failed");
    }
    ensure!(refused == Some(status::NO_MEMORY), "80 GiB of reservations were not refused");
    ensure!(reserved >= 15, "fewer than 15 x 4 GiB reservations allowed");
    Ok(())
}

/// Mode 2: threads that exit on their own, one killed by another thread and
/// one left blocked; then the process exits through NtTerminateProcess.
fn thread_churn() -> u32 {
    for i in 0..16 {
        let Ok(h) = spawn_thread(|x| x as u32, i) else { return 10 };
        if wait(h, Some(10_000)) != status::SUCCESS || exit_status(h) != Ok(i as i32) {
            return 11;
        }
        close(h);
    }
    let Ok(h) = spawn_thread(|_| { sleep_ms(1_000_000); 0 }, 0) else { return 12 };
    // SAFETY: a valid thread handle.
    unsafe { NtTerminateThread(h, 9) };
    if wait(h, Some(10_000)) != status::SUCCESS || exit_status(h) != Ok(9) {
        return 13;
    }
    close(h);
    let _ = spawn_thread(|_| { sleep_ms(1_000_000); 0 }, 0);
    0
}

static CHURN_GO: AtomicU64 = AtomicU64::new(0);
static CHURN_ACK: AtomicU64 = AtomicU64::new(0);

/// Waits on `h` with an absolute timeout far in the future.
fn wait_far(h: Handle) -> NtStatus {
    let far = i64::MAX;
    // SAFETY: valid pointer.
    unsafe { NtWaitForSingleObject(h, 0, &far) }
}

/// Mode 3: two threads hand a token back and forth 200 times, every wait
/// with a timeout that never expires. Each satisfied wait leaves a timer
/// entry behind unless the kernel removes it.
fn timed_wait_churn() -> u32 {
    let (Ok(go), Ok(ack)) = (create_event(false, false), create_event(false, false)) else { return 20 };
    CHURN_GO.store(go as u64, Ordering::Relaxed);
    CHURN_ACK.store(ack as u64, Ordering::Relaxed);
    let Ok(h) = spawn_thread(
        |_| {
            let (go, ack) = (CHURN_GO.load(Ordering::Relaxed) as Handle, CHURN_ACK.load(Ordering::Relaxed) as Handle);
            for _ in 0..200 {
                if wait_far(go) != status::SUCCESS {
                    return 1;
                }
                set_event(ack);
            }
            0
        },
        0,
    ) else {
        return 21;
    };
    for _ in 0..200 {
        set_event(go);
        if wait_far(ack) != status::SUCCESS {
            return 22;
        }
    }
    if wait_far(h) != status::SUCCESS || exit_status(h) != Ok(0) {
        return 23;
    }
    0
}

/// Keeps `pattern` in xmm8 through a few million loop iterations (longer
/// than a time slice under the test harness), then checks it.
fn fpu_spin(pattern: &[u64; 2]) {
    let mut out = [0u64; 2];
    // SAFETY: only xmm8, a counter and the two buffers.
    unsafe {
        asm!(
            "movdqu xmm8, [{p}]",
            "2:",
            "dec {n}",
            "jnz 2b",
            "movdqu [{o}], xmm8",
            p = in(reg) pattern.as_ptr(),
            o = in(reg) out.as_mut_ptr(),
            n = inout(reg) 3_000_000u64 => _,
            out("xmm8") _,
        );
    }
    if out != *pattern {
        FPU_ERRORS.fetch_add(1, Ordering::Relaxed);
    }
}

fn bad_pointers() -> Result<(), &'static str> {
    let av = status::ACCESS_VIOLATION;
    // SAFETY: deliberately invalid pointers; the kernel must reject them.
    unsafe {
        ensure!(OpDebugPrint(core::ptr::null(), 8) == av, "null buffer accepted");
        ensure!(OpDebugPrint(0xFFFF_8000_0000_1000usize as *const u8, 8) == av, "kernel buffer accepted");
        ensure!(OpDebugPrint(0x0000_7FFF_FFFF_FFF0usize as *const u8, 64) == av, "buffer crossing the user limit accepted");
        ensure!(OpDebugPrint(0x8000_0000_0000_0000usize as *const u8, 8) == av, "non-canonical buffer accepted");
        ensure!(OpDebugPrint(main as *const u8, usize::MAX) == av, "wrapping length accepted");
        let mut size = 4096usize;
        let s = NtAllocateVirtualMemory(CURRENT_PROCESS, 0xFFFF_8000_0000_0000usize as *mut usize, 0, &mut size, vm::MEM_COMMIT | vm::MEM_RESERVE, vm::PAGE_READWRITE);
        ensure!(s == av, "kernel out-pointer accepted");
        let s = NtCreateEvent(READ_ONLY_PAGE.as_ptr() as *mut Handle, 0, core::ptr::null(), 0, 0);
        ensure!(s == av, "read-only out-pointer accepted");
        let e = create_event(true, false).map_err(|_| "create failed")?;
        let s = NtWaitForSingleObject(e, 0, 0xFFFF_FFFF_8000_0000usize as *const i64);
        ensure!(s == av, "kernel timeout pointer accepted");
        close(e);
    }
    Ok(())
}

/// A UNICODE_STRING for `s`, its text kept in `buf`.
fn ustr(s: &str, buf: &mut [u16; 64]) -> UnicodeString {
    let mut n = 0;
    for c in s.encode_utf16().take(64) {
        buf[n] = c;
        n += 1;
    }
    UnicodeString { length: (2 * n) as u16, maximum: (2 * n) as u16, buffer: buf.as_ptr() }
}

/// The registry services: results, sizes and bad pointers.
fn registry() -> Result<(), &'static str> {
    const KEY_ALL_ACCESS: u32 = 0xF003F;
    const KEY_READ: u32 = 0x20019;
    const NO_MORE_ENTRIES: i32 = 0x8000_001Au32 as i32;
    const BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
    const KEY_DELETED: i32 = 0xC000_017Cu32 as i32;
    let av = status::ACCESS_VIOLATION;
    let kernel = 0xFFFF_8000_0000_1000usize;
    let (mut b1, mut b2, mut b3) = ([0u16; 64], [0u16; 64], [0u16; 64]);
    let software = ustr("\\Registry\\Machine\\SOFTWARE", &mut b1);
    let oa = ObjectAttributes { length: 48, root: 0, name: &software, attributes: 0x40, security: 0, qos: 0 };
    let (mut sw, mut k, mut disp) = (0 as Handle, 0 as Handle, 0u32);
    // SAFETY: valid pointers to locals, or deliberately invalid ones.
    unsafe {
        ensure!(NtOpenKey(&mut sw, KEY_READ, &oa) == status::SUCCESS, "SOFTWARE does not open");
        let name = ustr("OpOS-utest", &mut b2);
        let sub = ObjectAttributes { length: 48, root: sw, name: &name, attributes: 0x40, security: 0, qos: 0 };
        // REG_OPTION_VOLATILE: nothing of it is ever saved.
        ensure!(NtCreateKey(&mut k, KEY_ALL_ACCESS, &sub, 0, core::ptr::null(), 1, &mut disp) == status::SUCCESS && disp == 1, "create failed");
        ensure!(NtCreateKey(kernel as *mut Handle, KEY_ALL_ACCESS, &sub, 0, core::ptr::null(), 1, &mut disp) == av, "kernel handle pointer accepted");
        let mut h = 0 as Handle;
        ensure!(NtOpenKey(&mut h, KEY_READ, kernel as *const ObjectAttributes) == av, "kernel attributes accepted");
        let bad = UnicodeString { length: 16, maximum: 16, buffer: kernel as *const u16 };
        let bad_oa = ObjectAttributes { length: 48, root: sw, name: &bad, attributes: 0x40, security: 0, qos: 0 };
        ensure!(NtOpenKey(&mut h, KEY_READ, &bad_oa) == av, "kernel name buffer accepted");
        let v = ustr("v", &mut b3);
        ensure!(NtSetValueKey(k, &v, 0, 3, kernel as *const u8, 16) == av, "kernel data accepted");
        ensure!(NtSetValueKey(k, &v, 0, 3, &READ_ONLY_PAGE as *const u8, u32::MAX) != status::SUCCESS, "4 GiB value accepted");
        ensure!(NtSetValueKey(k, &v, 0, 4, [7u8, 0, 0, 0].as_ptr(), 4) == status::SUCCESS, "set failed");
        // KeyValuePartialInformation: 12-byte header, then the data.
        let mut out = [0u8; 64];
        let mut rl = 0u32;
        ensure!(NtQueryValueKey(k, &v, 2, out.as_mut_ptr(), 8, &mut rl) == BUFFER_TOO_SMALL && rl == 16, "header-sized buffer");
        ensure!(NtQueryValueKey(k, &v, 2, out.as_mut_ptr(), 14, &mut rl) == status::BUFFER_OVERFLOW && rl == 16, "partial buffer");
        ensure!(NtQueryValueKey(k, &v, 2, out.as_mut_ptr(), 64, &mut rl) == status::SUCCESS && out[4] == 4 && out[8] == 4 && out[12] == 7, "query");
        ensure!(NtQueryValueKey(k, &v, 2, out.as_mut_ptr(), 64, kernel as *mut u32) == av, "kernel result length accepted");
        ensure!(NtQueryValueKey(k, &v, 2, kernel as *mut u8, 64, &mut rl) == av, "kernel output accepted");
        ensure!(NtQueryValueKey(k, &v, 99, out.as_mut_ptr(), 64, &mut rl) == status::INVALID_PARAMETER, "unknown class accepted");
        ensure!(NtEnumerateKey(k, 0, 0, out.as_mut_ptr(), 64, &mut rl) == NO_MORE_ENTRIES, "a new key has subkeys");
        ensure!(NtEnumerateValueKey(k, 1, 0, out.as_mut_ptr(), 64, &mut rl) == NO_MORE_ENTRIES, "a second value");
        // KeyNameInformation: the full name.
        let mut name_out = [0u8; 256];
        ensure!(NtQueryKey(k, 3, name_out.as_mut_ptr(), 256, &mut rl) == status::SUCCESS, "query name");
        let len = u32::from_le_bytes([name_out[0], name_out[1], name_out[2], name_out[3]]) as usize;
        let tail: [u8; 20] = core::array::from_fn(|i| if i % 2 == 0 { b"OpOS-utest"[i / 2] } else { 0 });
        ensure!(len >= 20 && name_out[4 + len - 20..4 + len] == tail, "name does not end in OpOS-utest");
        let e = create_event(false, false).map_err(|_| "event")?;
        ensure!(NtQueryKey(e, 0, out.as_mut_ptr(), 64, &mut rl) == status::OBJECT_TYPE_MISMATCH, "an event is a key");
        close(e);
        ensure!(NtDeleteKey(sw) == status::ACCESS_DENIED, "deleted through a KEY_READ handle");
        ensure!(NtDeleteKey(k) == status::SUCCESS, "delete");
        ensure!(NtSetValueKey(k, &v, 0, 4, [7u8, 0, 0, 0].as_ptr(), 4) == KEY_DELETED, "set on a deleted key");
        ensure!(NtFlushKey(sw) == status::SUCCESS, "flush");
        close(k);
        close(sw);
    }
    Ok(())
}

fn bad_handles() -> Result<(), &'static str> {
    ensure!(close(0) == status::INVALID_HANDLE, "closed handle 0");
    ensure!(close(0x1234) == status::INVALID_HANDLE, "closed a random handle");
    ensure!(wait(0x7FFF_FFF0, Some(0)) == status::INVALID_HANDLE, "waited on a random handle");
    let e = create_event(false, false).map_err(|_| "create failed")?;
    ensure!(close(e) == status::SUCCESS, "close failed");
    ensure!(close(e) == status::INVALID_HANDLE, "closed a handle twice");
    ensure!(set_event(e) == status::INVALID_HANDLE, "used a closed handle");
    let t = spawn_thread(|_| 0, 0).map_err(|_| "thread creation failed")?;
    ensure!(set_event(t) == status::OBJECT_TYPE_MISMATCH, "set a thread like an event");
    ensure!(wait(t, Some(5_000)) == status::SUCCESS, "thread did not finish");
    close(t);
    ensure!(set_event(CURRENT_PROCESS) == status::OBJECT_TYPE_MISMATCH, "set the process like an event");
    Ok(())
}

fn bad_parameters() -> Result<(), &'static str> {
    let try_alloc = |base: usize, size: usize, ty: u32, prot: u32| {
        let (mut b, mut s) = (base, size);
        // SAFETY: valid pointers.
        unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &mut b, 0, &mut s, ty, prot) }
    };
    let rc = vm::MEM_RESERVE | vm::MEM_COMMIT;
    ensure!(try_alloc(0, 0, rc, vm::PAGE_READWRITE) == status::INVALID_PARAMETER, "size 0 accepted");
    ensure!(try_alloc(0, 1 << 60, rc, vm::PAGE_READWRITE) != status::SUCCESS, "1 EiB allocation succeeded");
    ensure!(try_alloc(0, 4096, rc, 0x7777) == status::INVALID_PAGE_PROTECTION, "bad protection accepted");
    ensure!(try_alloc(0, 4096, 0, vm::PAGE_READWRITE) == status::INVALID_PARAMETER, "no allocation type accepted");
    ensure!(try_alloc(0xFFFF_0000_0000_0000, 4096, rc, vm::PAGE_READWRITE) != status::SUCCESS, "kernel-half base accepted");
    let p = alloc(0x1_0000, vm::PAGE_READWRITE).map_err(|_| "alloc failed")?;
    ensure!(try_alloc(p as usize, 0x1_0000, rc, vm::PAGE_READWRITE) == status::CONFLICTING_ADDRESSES, "overlapping reservation accepted");
    let (mut b, mut s) = (p as usize, 4096usize);
    // SAFETY: valid pointers.
    let r = unsafe { NtFreeVirtualMemory(CURRENT_PROCESS, &mut b, &mut s, vm::MEM_RELEASE) };
    ensure!(r == status::INVALID_PARAMETER, "release with a size accepted");
    ensure!(free(p) == status::SUCCESS, "free failed");
    // SAFETY: a valid pointer, but no such event type.
    let mut h: Handle = 0;
    ensure!(unsafe { NtCreateEvent(&mut h, 0, core::ptr::null(), 9, 0) } == status::INVALID_PARAMETER, "bad event type accepted");
    let r = spawn_process("no-such-program.exe", 0);
    ensure!(r == Err(status::OBJECT_NAME_NOT_FOUND), "missing program not reported");
    Ok(())
}

/// OpGenRandom (opos_winabi::sys::OP_GEN_RANDOM, 90).
const OP_GEN_RANDOM: u32 = 90;

fn random_bytes() -> Result<(), &'static str> {
    let mut a = [0u8; 64];
    let mut b = [0u8; 64];
    // SAFETY: the kernel checks every buffer.
    unsafe {
        ensure!(opos_raw_syscall(OP_GEN_RANDOM, a.as_mut_ptr() as usize, a.len(), 0) == status::SUCCESS, "64 bytes refused");
        ensure!(opos_raw_syscall(OP_GEN_RANDOM, b.as_mut_ptr() as usize, b.len(), 0) == status::SUCCESS, "64 more bytes refused");
        ensure!(a != b && a.iter().any(|&x| x != 0), "the same bytes twice, or none");
        // Nothing asked for: no buffer needed.
        ensure!(opos_raw_syscall(OP_GEN_RANDOM, 0, 0, 0) == status::SUCCESS, "0 bytes refused");
        // Buffers the caller may not write.
        let av = status::ACCESS_VIOLATION;
        ensure!(opos_raw_syscall(OP_GEN_RANDOM, 0, 16, 0) == av, "a null buffer accepted");
        ensure!(opos_raw_syscall(OP_GEN_RANDOM, 0xFFFF_8000_0000_1000, 16, 0) == av, "a kernel buffer accepted");
        ensure!(opos_raw_syscall(OP_GEN_RANDOM, usize::MAX - 7, 16, 0) == av, "a buffer that wraps accepted");
        let code = random_bytes as fn() -> Result<(), &'static str> as usize & !0xFFF;
        ensure!(opos_raw_syscall(OP_GEN_RANDOM, code, 16, 0) == av, "read-only code pages written");
        // A length over 32 bits is cut to its low 32 (a ULONG): 16 here.
        let mut c = [0u8; 32];
        ensure!(opos_raw_syscall(OP_GEN_RANDOM, c.as_mut_ptr() as usize, (1usize << 32) + 16, 0) == status::SUCCESS, "a long length refused");
        ensure!(c[16..] == [0u8; 16] && c[..16] != [0u8; 16], "more or fewer than 16 bytes written");
    }
    Ok(())
}

fn unknown_syscalls() -> Result<(), &'static str> {
    // 91 is the first number after the last service (opos_winabi::sys::COUNT).
    for n in [91u32, 0x100, 0xFFFF, 0x7FFF_FFFF, u32::MAX] {
        // SAFETY: the kernel must reject unknown service numbers.
        ensure!(unsafe { opos_raw_syscall(n, 0, 0, 0) } == status::INVALID_SYSTEM_SERVICE, "unknown service accepted");
    }
    Ok(())
}

#[inline(never)]
fn deep(n: u32) -> u64 {
    let buf = [n as u8; 1024];
    let below = if n == 0 { 0 } else { deep(n - 1) };
    core::hint::black_box(&buf);
    below + u64::from(buf[1023])
}

fn stack_growth() -> Result<(), &'static str> {
    // ~600 KiB of stack, inside the 1 MiB reservation; pages appear on demand.
    let expect: u64 = (0..=600u64).map(|n| n % 256).sum();
    ensure!(deep(600) == expect, "wrong result from deep recursion");
    Ok(())
}

fn copy_on_write() -> Result<(), &'static str> {
    // SAFETY: single-threaded access to our own copy.
    unsafe { core::ptr::write_volatile(&raw mut COW_VALUE, 42) };
    let child = spawn_process("utest.exe", 1).map_err(|_| "could not start a child")?;
    ensure!(wait(child, Some(10_000)) == status::SUCCESS, "child did not finish");
    ensure!(exit_status(child) == Ok(0), "the child saw the parent's write (pages not copy-on-write)");
    // SAFETY: as above.
    ensure!(unsafe { core::ptr::read_volatile(&raw const COW_VALUE) } == 42, "lost our own write");
    close(child);
    Ok(())
}

fn syscall_latency() -> Result<(), &'static str> {
    const N: u64 = 20_000;
    let t0 = now_us();
    for _ in 0..N {
        processor();
    }
    let ns = (now_us() - t0) * 1000 / N;
    println!("OPOS-METRIC user_syscall_round_trip_ns={ns}");
    ensure!(ns < 100_000, "system calls are absurdly slow");
    Ok(())
}
