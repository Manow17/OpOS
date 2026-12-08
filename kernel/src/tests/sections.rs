//! Self-tests for shared images and sections: disk image templates shared
//! between processes, sections backed by memory and by files.

use super::TestResult;
use crate::arch::cpu;
use crate::fs::{self as vfs, Disposition, FsKind};
use crate::ntstatus as nt;
use crate::proc::{self, image};
use crate::{sched, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

fn opfs_volume() -> Result<Arc<vfs::Volume>, String> {
    vfs::volumes().into_iter().find(|v| v.letter.is_some() && matches!(&*v.fs.lock(), FsKind::Opfs(_))).ok_or_else(|| String::from("no OpFS volume with a letter"))
}

/// Polls `cond` for up to `ms` milliseconds.
fn eventually(ms: u64, cond: impl Fn() -> bool) -> bool {
    let end = cpu::rdtsc() + time::us_to_ticks(ms * 1000);
    loop {
        if cond() {
            return true;
        }
        if cpu::rdtsc() >= end {
            return false;
        }
        sched::sleep_ms(1);
    }
}

fn elapsed_us(t0: u64) -> u64 {
    time::ticks_to_ns(cpu::rdtsc() - t0) / 1000
}

/// spin.exe's argument that makes it sleep forever.
const SLEEP_FOREVER: u64 = u64::MAX - 1;

pub fn disk_images_shared_between_processes() -> TestResult {
    let v = opfs_volume()?;
    let l = v.letter.unwrap();
    let spin = crate::initrd::find("spin.exe").ok_or("spin.exe missing")?.data;
    let hello = crate::initrd::find("hello.exe").ok_or("hello.exe missing")?.data;
    let rel = r"\Programs\Shared Spin.exe";
    let path = format!(r"{l}:{rel}");
    let put = |data: &[u8]| -> TestResult {
        let (d, _) = vfs::open(&v, r"\Programs", Disposition::OpenIf, None, true).map_err(|e| format!("mkdir: {e:?}"))?;
        drop(d);
        let (f, _) = vfs::open(&v, rel, Disposition::OverwriteIf, Some(false), false).map_err(|e| format!("create {rel}: {e:?}"))?;
        f.write(0, data).map_err(|e| format!("write {rel}: {e:?}"))?;
        Ok(())
    };
    put(spin)?;
    let before = image::disk_templates();

    // Two launches of one program from the disk: the second finds the
    // template the first built.
    let t0 = cpu::rdtsc();
    let a = proc::spawn(&path, SLEEP_FOREVER).map_err(|e| format!("spawn A: {}", nt::name(e)))?;
    let first = elapsed_us(t0);
    let t1 = cpu::rdtsc();
    let b = proc::spawn(&path, SLEEP_FOREVER);
    let second = elapsed_us(t1);
    let result = (|| {
        let b = b.as_ref().map_err(|&e| format!("spawn B: {}", nt::name(e)))?;
        check!(Arc::ptr_eq(&a.image, &b.image), "the two processes got templates of their own");
        check!(image::disk_templates() == before + 1, "{} disk templates, expected {}", image::disk_templates(), before + 1);
        // Both run the same frames.
        let entry = a.image.entry & !0xFFF;
        check!(eventually(2_000, || a.aspace.translate(entry).is_some() && b.aspace.translate(entry).is_some()), "the entry pages were never mapped");
        check!(a.aspace.translate(entry) == b.aspace.translate(entry), "the two processes have private copies of the program's code");
        // While the template lives its file cannot be written.
        let write = vfs::Access { rights: vfs::WRITE_DATA, share: vfs::SHARE_ALL, nt: true, max_allowed: false };
        let w = vfs::open_as(&v, rel, Disposition::Open, Some(false), false, write);
        check!(matches!(w, Err(opos_storage::Error::SharingViolation)), "the running program's file opened for writing: {:?}", w.as_ref().err());
        // Another handle to the file (as ntdll opens a DLL) gets the same
        // template for its image section.
        let read = vfs::Access { rights: vfs::READ_DATA | vfs::EXECUTE, share: vfs::SHARE_READ | vfs::SHARE_DELETE, nt: true, max_allowed: false };
        let (f, _) = vfs::open_as(&v, rel, Disposition::Open, Some(false), false, read).map_err(|e| format!("open: {e:?}"))?;
        let section = image::from_file(&f, rel, None).map_err(|e| format!("image section: {}", nt::name(e)))?;
        check!(Arc::ptr_eq(&section, &a.image), "an image section of the file got a template of its own");
        Ok(())
    })();
    proc::terminate(&a, 0);
    if let Ok(b) = &b {
        proc::terminate(b, 0);
        proc::wait_exit(b, 2_000);
    }
    proc::wait_exit(&a, 2_000);
    drop((a, b));
    result?;
    // Once nothing uses it the template goes, and with it the file's
    // handle: the file can be replaced, and the next launch reads the new
    // program.
    check!(eventually(2_000, || image::disk_templates() == before), "the template outlived its processes ({} left)", image::disk_templates());
    put(hello)?;
    let status = super::run_user(&path, SLEEP_FOREVER, 10_000)?;
    check!(status == nt::SUCCESS, "the replaced program exited with {:#x}", status as u32);

    // What a second process loading a large DLL from the disk saves: the
    // largest system DLL, copied to the disk, gets an image section twice.
    let dll = crate::initrd::files().iter().filter(|f| f.name.ends_with(".dll")).max_by_key(|f| f.data.len()).ok_or("no DLL in the initrd")?;
    let rel = r"\Programs\Shared Copy.dll";
    let (f, _) = vfs::open(&v, rel, Disposition::OverwriteIf, Some(false), false).map_err(|e| format!("create {rel}: {e:?}"))?;
    f.write(0, dll.data).map_err(|e| format!("write {rel}: {e:?}"))?;
    drop(f);
    let read = vfs::Access { rights: vfs::READ_DATA | vfs::EXECUTE, share: vfs::SHARE_READ | vfs::SHARE_DELETE, nt: true, max_allowed: false };
    let (f1, _) = vfs::open_as(&v, rel, Disposition::Open, Some(false), false, read).map_err(|e| format!("open: {e:?}"))?;
    let (f2, _) = vfs::open_as(&v, rel, Disposition::Open, Some(false), false, read).map_err(|e| format!("open: {e:?}"))?;
    let t0 = cpu::rdtsc();
    let s1 = image::from_file(&f1, rel, None).map_err(|e| format!("image section: {}", nt::name(e)))?;
    let dll_first = elapsed_us(t0);
    let t1 = cpu::rdtsc();
    let s2 = image::from_file(&f2, rel, None).map_err(|e| format!("image section: {}", nt::name(e)))?;
    let dll_second = elapsed_us(t1);
    check!(Arc::ptr_eq(&s1, &s2), "two image sections of one DLL got templates of their own");
    drop((s1, s2, f1, f2));
    check!(eventually(2_000, || image::disk_templates() == before), "the DLL's template outlived its sections");
    kprintln!("OPOS-METRIC disk_image_us program_first={first} program_second={second} dll_kib={} dll_first={dll_first} dll_second={dll_second}", dll.data.len() / 1024);
    Ok(())
}
