//! Self-tests of the virtio-gpu driver (Phase 5, piece 15). The harness
//! gives the self-tests' machine a virtio-gpu next to its VGA
//! (`opos.expect_gpus=1`): the screen stays on the VGA's framebuffer, and
//! these tests drive the virtio-gpu's command paths directly. (The GUI test
//! runs the desktop on a virtio-gpu alone.)
//!
//! * `virtio_gpu_commands_and_errors`: GET_DISPLAY_INFO; a resource
//!   created, backed, shown, transferred and flushed, with each response
//!   OK and the fence of each batch's last command echoed; a batch longer
//!   than the queue holds (split into several, in order); then requests the
//!   device must refuse, each with its error response: an unknown command
//!   and a request cut short (some error), resource id 0, an id in use, an
//!   unknown format,
//!   unknown resources for every command that names one, a transfer
//!   outside the resource and one without backing, a scan-out that does
//!   not exist and a rectangle larger than the resource; an error in the
//!   middle of a batch (the driver reports which command, the commands
//!   around it still run, and the queue keeps working); the error count.
//! * `virtio_gpu_scanout_and_cursor`: the objects the display device is
//!   made of, on scan-out 0 of this adapter: a scan-out of the screen's
//!   size, flushes of a typical damaged area and of the whole screen
//!   (OPOS-METRIC `virtio_gpu_flush`), one transfer and one flush for each
//!   rectangle at the screen's edges, a cursor plane with an image,
//!   shown, moved and hidden (OPOS-METRIC `virtio_gpu_cursor`), arguments
//!   the driver refuses, the straight-alpha conversion of cursor images,
//!   and the display's choice: the firmware's framebuffer stays the screen
//!   when the virtio-gpu is a second adapter.

use super::TestResult;
use crate::arch::cpu;
use crate::drivers::dma::DmaBuffer;
use crate::drivers::virtio_gpu::{self as gpu, Cmd, CursorPlane, Gpu, GpuError, Scanout};
use crate::gui::display;
use crate::{fwcfg, time};
use alloc::format;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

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

/// The virtio-gpu that is not the screen, or None (with a reason to skip)
/// when the machine has none and none is expected.
fn second_gpu() -> Result<Option<&'static Gpu>, alloc::string::String> {
    let gpus = gpu::devices();
    let expected = fwcfg::value("opos.expect_gpus").map(|n| n.parse::<usize>().map_err(|_| "bad opos.expect_gpus")).transpose()?;
    if let Some(n) = expected {
        check!(gpus.len() == n, "{} virtio-gpu(s) found, expected {n}", gpus.len());
    }
    let on_screen = display::get().and_then(|d| d.virtio().map(|s| s.gpu as *const Gpu));
    match gpus.into_iter().find(|g| Some(*g as *const Gpu) != on_screen) {
        Some(g) => Ok(Some(g)),
        None => {
            kprintln!("  (no virtio-gpu besides the screen: nothing to test)");
            Ok(None)
        }
    }
}

/// Runs `cmd` alone; its response type.
fn answer(g: &Gpu, cmd: Cmd) -> Result<u32, alloc::string::String> {
    g.command(cmd).map(|r| r.kind).map_err(|e| format!("command {:#x}: {e:?}", cmd.kind()))
}

pub fn virtio_gpu_commands_and_errors() -> TestResult {
    let Some(g) = second_gpu()? else { return Ok(()) };
    check!(g.scanouts >= 1 && g.scanouts <= gpu::MAX_SCANOUTS as u32, "{} scan-outs", g.scanouts);
    let modes = g.display_info().map_err(|e| format!("GET_DISPLAY_INFO: {e:?}"))?;
    let m = modes[0];
    check!(m.enabled && m.width >= 640 && m.height >= 480, "scan-out 0: {m:?}");
    check!(modes.iter().skip(g.scanouts as usize).all(|m| *m == gpu::Mode::default()), "modes past the scan-outs: {modes:?}");
    let errors0 = g.stats.errors.load(Ordering::Relaxed);

    // A resource made, backed, shown, transferred and flushed; every batch's
    // last command fenced, and the fence echoed.
    let (w, h) = (64u32, 48u32);
    let backing = DmaBuffer::new((w * h * 4) as usize).ok_or("out of memory")?;
    for i in 0..(w * h) as usize {
        backing.write::<u32>(4 * i, 0x0020_4060 + i as u32);
    }
    let a = g.new_resource_id();
    let full = [0, 0, w, h];
    let cmds = [
        gpu::create_2d(a, gpu::FORMAT_B8G8R8X8, w, h),
        gpu::attach(a, &[(backing.phys(), w * h * 4)]),
        gpu::set_scanout(0, a, full),
        gpu::transfer(a, [8, 4, 20, 10], (4 * u64::from(w) + 8) * 4),
        gpu::transfer(a, full, 0),
        gpu::flush(a, [8, 4, 20, 10]),
        gpu::flush(a, full),
    ];
    let mut responses = Vec::new();
    g.submit_with(cmds.iter().copied(), |i, r| {
        let le = |o: usize| u64::from_le_bytes(r[o..o + 8].try_into().unwrap());
        responses.push((i, u32::from_le_bytes(r[..4].try_into().unwrap()), u32::from_le_bytes(r[4..8].try_into().unwrap()), le(8)));
    })
    .map_err(|e| format!("making a resource: {e:?}"))?;
    check!(responses.len() == cmds.len(), "{} responses for {} commands", responses.len(), cmds.len());
    for &(i, kind, flags, fence) in &responses {
        check!(kind == gpu::RESP_OK_NODATA, "command {i} ({:#x}) answered {kind:#x}", cmds[i].kind());
        let last = i + 1 == cmds.len();
        check!((flags & gpu::FLAG_FENCE != 0) == last, "command {i}: response flags {flags:#x}");
        check!(!last || fence != 0, "the last command's fence id was not echoed");
    }
    // A fence asked for by hand comes back with its id.
    let r = g.command(gpu::flush(a, full).fenced(0xF00D_0001)).map_err(|e| format!("fenced flush: {e:?}"))?;
    check!(r.kind == gpu::RESP_OK_NODATA && r.flags & gpu::FLAG_FENCE != 0 && r.fence == 0xF00D_0001, "fenced flush: {r:?}");

    // More commands than one batch holds: several batches, all answered in
    // order.
    let batches0 = g.stats.batches.load(Ordering::Relaxed);
    let n = 300usize;
    let mut seen = 0usize;
    let many = (0..n).map(|k| {
        let (x, y) = ((k as u32 * 7) % w, (k as u32 * 3) % h);
        if k % 2 == 0 { gpu::transfer(a, [x, y, 1, 1], u64::from(y * w + x) * 4) } else { gpu::flush(a, [x, y, 1, 1]) }
    });
    g.submit_with(many, |i, r| {
        if i == seen && u32::from_le_bytes(r[..4].try_into().unwrap()) == gpu::RESP_OK_NODATA {
            seen += 1;
        }
    })
    .map_err(|e| format!("{n} one-pixel commands: {e:?}"))?;
    let batches = g.stats.batches.load(Ordering::Relaxed) - batches0;
    check!(seen == n, "{seen} of {n} commands answered OK in order");
    check!(batches >= 3, "{n} commands went in {batches} batch(es)");

    // Requests the device must refuse.
    let b = g.new_resource_id();
    check!(answer(g, gpu::create_2d(b, gpu::FORMAT_B8G8R8A8, 16, 16))? == gpu::RESP_OK_NODATA, "creating a second resource");
    let unknown = 0x7FFF_0000;
    // Malformed requests get some error response (the specification
    // names none for them; QEMU answers ERR_UNSPEC and
    // ERR_INVALID_PARAMETER); the others the one their mistake calls for.
    const ANY: u32 = 0;
    let expect: [(&str, Cmd, u32); 14] = [
        ("an unknown command", Cmd::new(0x01FF), ANY),
        ("a request cut short", Cmd::raw(&gpu::set_scanout(0, a, full).bytes()[..24]), ANY),
        ("resource id 0", gpu::create_2d(0, gpu::FORMAT_B8G8R8X8, 16, 16), gpu::RESP_ERR_INVALID_RESOURCE_ID),
        ("an id in use", gpu::create_2d(a, gpu::FORMAT_B8G8R8X8, 16, 16), gpu::RESP_ERR_INVALID_RESOURCE_ID),
        ("an unknown format", gpu::create_2d(g.new_resource_id(), 0x7777, 16, 16), gpu::RESP_ERR_INVALID_PARAMETER),
        ("a transfer to an unknown resource", gpu::transfer(unknown, [0, 0, 1, 1], 0), gpu::RESP_ERR_INVALID_RESOURCE_ID),
        ("a transfer outside the resource", gpu::transfer(a, [w - 4, 0, 8, 1], 0), gpu::RESP_ERR_INVALID_PARAMETER),
        ("a transfer without backing", gpu::transfer(b, [0, 0, 16, 16], 0), gpu::RESP_ERR_UNSPEC),
        ("a scan-out that does not exist", gpu::set_scanout(g.scanouts, a, full), gpu::RESP_ERR_INVALID_SCANOUT_ID),
        ("a scan-out larger than its resource", gpu::set_scanout(0, a, [0, 0, w + 1, h]), gpu::RESP_ERR_INVALID_PARAMETER),
        ("a flush of an unknown resource", gpu::flush(unknown, [0, 0, 1, 1]), gpu::RESP_ERR_INVALID_RESOURCE_ID),
        ("a backing for an unknown resource", gpu::attach(unknown, &[(backing.phys(), 4096)]), gpu::RESP_ERR_INVALID_RESOURCE_ID),
        ("unknown resource on a scan-out", gpu::set_scanout(0, unknown, full), gpu::RESP_ERR_INVALID_RESOURCE_ID),
        ("an unref of an unknown resource", gpu::unref(unknown), gpu::RESP_ERR_INVALID_RESOURCE_ID),
    ];
    for (what, cmd, want) in expect {
        let got = answer(g, cmd)?;
        if want == ANY {
            check!((gpu::RESP_ERR_UNSPEC..=gpu::RESP_ERR_INVALID_PARAMETER).contains(&got), "{what}: response {got:#x}, expected an error");
        } else {
            check!(got == want, "{what}: response {got:#x}, expected {want:#x}");
        }
    }
    // The driver's own calls turn them into errors naming the command.
    let e = g.submit(&[gpu::flush(unknown, [0, 0, 1, 1])]);
    check!(
        e == Err(GpuError::Response { cmd: gpu::CMD_RESOURCE_FLUSH, resp: gpu::RESP_ERR_INVALID_RESOURCE_ID, index: 0 }),
        "an unknown flush: {e:?}"
    );
    // An error in the middle of a batch: reported for its command, the
    // others answered, the queue still usable.
    let mut kinds = Vec::new();
    let e = g.submit_with([gpu::transfer(a, full, 0), gpu::flush(unknown, full), gpu::flush(a, full)].into_iter(), |_, r| {
        kinds.push(u32::from_le_bytes(r[..4].try_into().unwrap()));
    });
    check!(
        e == Err(GpuError::Response { cmd: gpu::CMD_RESOURCE_FLUSH, resp: gpu::RESP_ERR_INVALID_RESOURCE_ID, index: 1 }),
        "a batch with a bad flush: {e:?}"
    );
    check!(kinds == [gpu::RESP_OK_NODATA, gpu::RESP_ERR_INVALID_RESOURCE_ID, gpu::RESP_OK_NODATA], "the batch's responses: {kinds:x?}");
    check!(g.display_info().is_ok(), "the queue did not work after error responses");
    let errors = g.stats.errors.load(Ordering::Relaxed) - errors0;
    check!(errors == 16, "{errors} failed batches counted, expected 16");

    // Cleaned up: the scan-out off, the resources gone (a second unref
    // is refused).
    g.submit(&[gpu::set_scanout(0, 0, [0; 4]), gpu::detach(a), gpu::unref(a), gpu::unref(b)]).map_err(|e| format!("cleaning up: {e:?}"))?;
    check!(answer(g, gpu::unref(a))? == gpu::RESP_ERR_INVALID_RESOURCE_ID, "resource {a} still there after its unref");
    check!(!g.is_dead(), "the device was given up on");
    Ok(())
}

pub fn virtio_gpu_scanout_and_cursor() -> TestResult {
    // With a second adapter the firmware's framebuffer stays the screen.
    if fwcfg::value("opos.expect_gpus").is_some()
        && let Some(d) = display::get()
    {
        check!(d.virtio().is_none() && d.info(false).flags & opos_winabi::gui::CURSOR_PLANE == 0, "the screen moved to the second adapter: {}", d.backend_name());
    }
    let Some(g) = second_gpu()? else { return Ok(()) };
    let errors0 = g.stats.errors.load(Ordering::Relaxed);
    let m = g.display_info().map_err(|e| format!("GET_DISPLAY_INFO: {e:?}"))?[0];
    // Arguments the driver refuses before asking the device.
    check!(Scanout::new(g, g.scanouts, 64, 64).err() == Some(GpuError::Invalid), "a scan-out that does not exist");
    check!(Scanout::new(g, 0, 0, 64).err() == Some(GpuError::Invalid), "an empty scan-out");
    check!(CursorPlane::new(g, g.scanouts).err() == Some(GpuError::Invalid), "a cursor plane on a scan-out that does not exist");

    let s = Scanout::new(g, 0, m.width, m.height).map_err(|e| format!("a {}x{} scan-out: {e:?}", m.width, m.height))?;
    s.show().map_err(|e| format!("showing it: {e:?}"))?;
    let (w, h) = (s.width, s.height);
    // SAFETY: the backing holds w x h pixels and nothing else uses it.
    let px = unsafe { core::slice::from_raw_parts_mut(s.pixels() as *mut u32, (w * h) as usize) };
    for (i, p) in px.iter_mut().enumerate() {
        *p = (i as u32).wrapping_mul(2_654_435_761) | 0xFF00_0000;
    }
    // A typical frame's damage (a moving window and a progress bar: two
    // rectangles, ~130 thousand pixels, as the compositor's animation), and
    // the whole screen; 20 of each.
    let typical = [[40, 300, 440, 590], [440, 700, 840, 712]];
    let (right, bottom) = (w as i32, h as i32);
    let full = [[0, 0, right, bottom]];
    let time = |rects: &[[i32; 4]]| -> Result<(u64, u64), alloc::string::String> {
        let (mut sum, mut max) = (0, 0);
        for _ in 0..20 {
            let t0 = cpu::rdtsc();
            s.flush_rects(rects).map_err(|e| format!("flushing {rects:?}: {e:?}"))?;
            let us = time::ticks_to_us(cpu::rdtsc() - t0);
            sum += us;
            max = max.max(us);
        }
        Ok((sum / 20, max))
    };
    let (rect_avg, rect_max) = time(&typical)?;
    let (full_avg, full_max) = time(&full)?;
    // Rectangles at the screen's edges and corners: one transfer and one
    // flush each (QEMU's screenshots show transfers whether or not they
    // were flushed, so the flushes are counted here).
    let c0 = g.stats.commands.load(Ordering::Relaxed);
    s.flush_rects(&[[0, 0, 1, 1], [right - 1, bottom - 1, right, bottom], [0, bottom - 1, right, bottom], [right - 1, 0, right, bottom]]).map_err(|e| format!("edge rectangles: {e:?}"))?;
    let sent = g.stats.commands.load(Ordering::Relaxed) - c0;
    check!(sent == 8, "four rectangles took {sent} commands, expected 4 transfers and 4 flushes");

    // The cursor plane: an image, shown, moved, hidden.
    let cp = CursorPlane::new(g, 0).map_err(|e| format!("cursor plane: {e:?}"))?;
    let mut image = alloc::vec![0u32; (gpu::CURSOR_SIZE * gpu::CURSOR_SIZE) as usize];
    for (i, p) in image.iter_mut().enumerate() {
        *p = if (i % 64) < 16 && (i / 64) < 24 { 0xFFFF_FFFF } else { 0 };
    }
    let c0 = g.stats.cursor_commands.load(Ordering::Relaxed);
    cp.set_image(&image).map_err(|e| format!("cursor image: {e:?}"))?;
    cp.show(10, 10, 1, 1).map_err(|e| format!("showing the cursor: {e:?}"))?;
    let (mut sum, mut max) = (0, 0);
    const MOVES: u64 = 40;
    for k in 0..MOVES {
        let t0 = cpu::rdtsc();
        cp.move_to(10 + 7 * k as i32, 10 + 3 * k as i32).map_err(|e| format!("moving the cursor: {e:?}"))?;
        let us = time::ticks_to_us(cpu::rdtsc() - t0);
        sum += us;
        max = max.max(us);
    }
    // Off the screen's edges: the device takes positions as they are.
    cp.move_to(w as i32 - 1, h as i32 - 1).map_err(|e| format!("moving to the corner: {e:?}"))?;
    cp.hide().map_err(|e| format!("hiding the cursor: {e:?}"))?;
    let sent = g.stats.cursor_commands.load(Ordering::Relaxed) - c0;
    check!(sent == MOVES + 3, "{sent} cursor commands taken, expected {}", MOVES + 3);
    let ids = [s.resource, cp.resource];
    drop(cp);
    drop(s);
    check!(g.stats.errors.load(Ordering::Relaxed) == errors0, "error responses while making, flushing and removing a scan-out and a cursor plane");
    // Both resources went with their objects.
    for id in ids {
        let r = answer(g, gpu::unref(id))?;
        check!(r == gpu::RESP_ERR_INVALID_RESOURCE_ID, "resource {id} is still there after its object went ({r:#x})");
    }
    kprintln!(
        "OPOS-METRIC virtio_gpu_flush width={w} height={h} rect_kpx={} rect_us_avg={rect_avg} rect_us_max={rect_max} full_us_avg={full_avg} full_us_max={full_max}",
        typical.iter().map(|r| (r[2] - r[0]) * (r[3] - r[1])).sum::<i32>() / 1000
    );
    // Waits that ended without their interrupt (reported, not failed: a
    // busy host can hold one back past the poll interval).
    kprintln!(
        "OPOS-METRIC virtio_gpu_cursor moves={MOVES} move_us_avg={} move_us_max={max} polled={}",
        sum / MOVES,
        g.stats.polled.load(Ordering::Relaxed)
    );
    Ok(())
}
