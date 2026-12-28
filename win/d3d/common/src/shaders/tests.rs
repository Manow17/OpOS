//! From bytes to code: found again, made once, on any thread; and whatever
//! the bytes are, an answer.

use super::*;
use crate::Gpu;
use crate::tests::{Random, device};
use opos_gputypes::front::Where;
use opos_gputypes::shader::Stage;
use std::sync::atomic::{AtomicU32, Ordering};

const VERTEX: &[u8] = include_bytes!("../../../../../gpu/d3d/container/tests/data/vs.dxbc");
const PIXEL: &[u8] = include_bytes!("../../../../../gpu/d3d/container/tests/data/ps.dxbc");
const DXIL: &[u8] = include_bytes!("../../../../../gpu/d3d/container/tests/data/dxil.dxbc");

/// ps_2_0: `dcl_2d s0; dcl t0.xy; texld r0, t0, s0; mul r0, r0, c1; mov oC0, r0`.
fn old() -> Vec<u8> {
    let words: [u32; 19] = [
        0xFFFF_0200, 0x0200_001F, 0x9000_0000, 0xA00F_0800, 0x0200_001F, 0x8000_0000, 0xB003_0000, 0x0300_0042, 0x800F_0000, 0xB0E4_0000, 0xA0E4_0800, 0x0300_0005, 0x800F_0000,
        0x80E4_0000, 0xA0E4_0001, 0x0200_0001, 0x800F_0800, 0x80E4_0000, 0x0000_FFFF,
    ];
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn plain() -> Key {
    Key { bindings: Arc::new([]), zero: None, data: Some(8), state: Arc::new([]) }
}

#[test]
fn equal_bytes_are_one_source() {
    let gpu = Gpu::over(device()).unwrap();
    let s = &gpu.shaders;
    assert_eq!([VERTEX, PIXEL, DXIL].map(Class::of), [Some(Class::Dxbc), Some(Class::Dxbc), Some(Class::Dxil)]);
    assert_eq!((Class::of(&old()), Class::of(&[])), (None, None));
    let vertex = s.source(Class::Dxbc, VERTEX).unwrap();
    assert!(Arc::ptr_eq(&vertex, &s.source(Class::Dxbc, Vec::from(VERTEX).as_slice()).unwrap()));
    assert!(!Arc::ptr_eq(&vertex, &s.source(Class::Dxbc, PIXEL).unwrap()));
    // A container is no other kind, and the end of one is none.
    assert!(s.source(Class::Dxil, VERTEX).is_err() && s.source(Class::Sm3, VERTEX).is_err() && s.source(Class::Dxbc, DXIL).is_err());
    assert!(s.source(Class::Sm3, &old()[..75]).is_err());
}

#[test]
fn a_shader_is_made_once_for_all_who_wait() {
    let gpu = Gpu::over(device()).unwrap();
    let source = gpu.shaders.source(Class::Dxbc, VERTEX).unwrap();
    let ready: Vec<Arc<Ready>> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..8).map(|_| s.spawn(|| gpu.shaders.begin(&source, &plain()).wait().unwrap())).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(ready.iter().all(|r| Arc::ptr_eq(r, &ready[0])));
    assert_eq!(ready[0].shader.stage, Stage::Vertex);
    assert!(ready[0].patch.is_none() && ready[0].data.is_none());
    let pending = gpu.shaders.begin(&source, &plain());
    assert!(pending.over());
    // Bound in another way it is another.
    let other = gpu.shaders.begin(&source, &Key { data: None, ..plain() }).wait().unwrap();
    assert!(!Arc::ptr_eq(&other, &ready[0]));
}

#[test]
fn every_kind_of_shader_gets_ready() {
    let gpu = Gpu::over(device()).unwrap();
    for (kind, bytes) in [(Class::Dxbc, PIXEL), (Class::Dxil, DXIL)] {
        let source = gpu.shaders.source(kind, bytes).unwrap();
        assert_eq!(gpu.shaders.begin(&source, &plain()).wait().unwrap().shader.stage, Stage::Pixel, "{kind:?}");
    }
    let source = gpu.shaders.source(Class::Sm3, &old()).unwrap();
    let state = |shadow| State::Pixel(opos_sm3::PixelKey { shadow, ..Default::default() });
    let at = |class, first, count, to| Binding { class, space: 0, first, count, to };
    let bindings: Arc<[Binding]> = Arc::new([
        // The program's, and those of the states.
        at(front::Class::Constants, 0, 1, Where::Address { word: 0, bytes: 4096 }),
        at(front::Class::Constants, 1, 1, Where::Address { word: 2, bytes: 4096 }),
        at(front::Class::View, 0, 16, Where::Table { word: 4, first: 0 }),
        at(front::Class::Sampler, 0, 16, Where::Table { word: 5, first: 0 }),
    ]);
    let key = |shadow| Key { bindings: bindings.clone(), state: Key::state(&state(shadow)), ..plain() };
    let lit = gpu.shaders.begin(&source, &key(0)).wait().unwrap();
    assert!(lit.nine.is_some());
    // The states are part of what is asked for.
    assert!(!Arc::ptr_eq(&lit, &gpu.shaders.begin(&source, &key(1)).wait().unwrap()));
    assert!(Arc::ptr_eq(&lit, &gpu.shaders.begin(&source, &key(0)).wait().unwrap()));
    // Without a state, or with a shader model that has none, it is refused.
    assert!(gpu.shaders.begin(&source, &Key { bindings: bindings.clone(), ..plain() }).wait().is_err());
}

#[test]
fn constants_lie_in_whole_registers() {
    let device = device();
    let pool = Pool::new(&device, 1 << 20);
    let from = From::Source(Arc::new(Source { digest: [0; 16], program: Program::Dxbc(opos_dxbc::parse(VERTEX).unwrap()) }));
    let job = Job { from, key: plain(), device, pool };
    let words = [1_u32, 2, 3, 4, 5];
    let buffer = job.data(&words).unwrap();
    assert_eq!((buffer.size, (buffer.memory.address + buffer.offset) % 16), (32, 0));
    // SAFETY: eight words of a buffer of our own.
    let got = unsafe { core::slice::from_raw_parts(buffer.memory.cpu.add(buffer.offset as usize).cast::<u32>(), 8) };
    assert_eq!(got, [1, 2, 3, 4, 5, 0, 0, 0]);
}

/// Bytes that were changed, cut or made up give an error or a shader.
#[test]
fn nothing_in_the_bytes_is_trusted() {
    let gpu = Gpu::over(device()).unwrap();
    let mut r = Random(5);
    let old = old();
    let rounds = if cfg!(debug_assertions) { 600 } else { 6000 };
    let mut made = 0;
    for i in 0..rounds {
        let (kind, bytes) = [(Class::Dxbc, VERTEX), (Class::Dxbc, PIXEL), (Class::Dxil, DXIL), (Class::Sm3, &old)][i % 4];
        let mut bytes = bytes.to_vec();
        for _ in 0..1 + r.below(3) {
            let at = r.below(bytes.len() as u32) as usize;
            bytes[at] = r.next() as u8;
        }
        if r.below(4) == 0 {
            bytes.truncate(r.below(bytes.len() as u32) as usize);
        }
        _ = Class::of(&bytes);
        if let Ok(source) = gpu.shaders.source(kind, &bytes) {
            made += u32::from(gpu.shaders.begin(&source, &plain()).wait().is_ok());
        }
    }
    assert!(made > 0);
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCurrentProcess() -> usize;
    fn GetCurrentThread() -> usize;
    fn GetProcessAffinityMask(process: usize, own: *mut usize, system: *mut usize) -> i32;
    fn SetThreadAffinityMask(thread: usize, mask: usize) -> usize;
    fn SetThreadPriority(thread: usize, level: i32) -> i32;
    fn GetThreadPriority(thread: usize) -> i32;
}

/// A worker, below normal, is at a shader; threads at normal keep its processor
/// busy. Who waits gets the shader long before Windows helps a thread that
/// starves (after 4 seconds), and the worker is below normal again.
#[test]
fn a_worker_is_lifted_while_somebody_waits() {
    const BELOW_NORMAL: i32 = -1;
    let device = device();
    let pool = Pool::new(&device, 1 << 20);
    let from = From::Source(Arc::new(Source { digest: [0; 16], program: Program::Dxbc(opos_dxbc::parse(VERTEX).unwrap()) }));
    let pending = Pending { state: Lock::new(super::Stage::Waits(Box::new(Job { from, key: plain(), device, pool }))), over: Condition::default() };
    let (mut own, mut system) = (0, 0);
    // SAFETY: two locals to write to.
    unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut own, &mut system) };
    // SAFETY: a thread's own handle, and a processor the process may use.
    let stay = move || assert!(unsafe { SetThreadAffinityMask(GetCurrentThread(), own.isolate_lowest_one()) } != 0);
    let (begun, busy, stop) = (AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0));
    let on = |flag: &AtomicU32, count| flag.load(Ordering::Relaxed) >= count;
    std::thread::scope(|s| {
        let worker = s.spawn(|| {
            stay();
            // SAFETY: a thread's own handle.
            unsafe { SetThreadPriority(GetCurrentThread(), BELOW_NORMAL) };
            pending.run(|job| {
                begun.store(1, Ordering::Relaxed);
                while !on(&busy, 2) {
                    core::hint::spin_loop();
                }
                (0..20_000_000_u32).for_each(|i| _ = core::hint::black_box(i));
                job.make()
            });
            // SAFETY: as above.
            unsafe { GetThreadPriority(GetCurrentThread()) }
        });
        while !on(&begun, 1) {
            std::thread::yield_now();
        }
        for _ in 0..2 {
            s.spawn(|| {
                stay();
                busy.fetch_add(1, Ordering::Relaxed);
                while !on(&stop, 1) {
                    core::hint::spin_loop();
                }
            });
        }
        while !on(&busy, 2) {
            std::thread::yield_now();
        }
        let start = std::time::Instant::now();
        let ready = pending.wait();
        let took = start.elapsed();
        stop.store(1, Ordering::Relaxed);
        assert!(ready.is_ok());
        assert!(took.as_secs_f32() < 2.0, "{took:?}");
        assert_eq!(worker.join().unwrap(), BELOW_NORMAL);
    });
}

/// Work goes on while there is some, on threads that sleep without it, and
/// ends with the last who holds them.
#[test]
fn workers_do_all_and_end() {
    let done = Arc::new(AtomicU32::new(0));
    for round in 0..20_u32 {
        let workers = Workers::default();
        let others = workers.clone();
        for i in 0..200 {
            let (done, more) = (done.clone(), others.clone());
            workers.run(Box::new(move || {
                if i % 50 == 0 {
                    // Work may have more work.
                    let done = done.clone();
                    more.run(Box::new(move || _ = done.fetch_add(1, Ordering::Relaxed)));
                }
                done.fetch_add(1, Ordering::Relaxed);
            }));
        }
        while done.load(Ordering::Relaxed) < (round + 1) * 204 {
            std::thread::yield_now();
        }
    }
    // What waits when they end is dropped, not run.
    let held = Arc::new(());
    let workers = Workers::default();
    let gate = Arc::new(std::sync::Barrier::new(1));
    for _ in 0..1000 {
        let (held, gate) = (held.clone(), gate.clone());
        workers.run(Box::new(move || {
            gate.wait();
            drop(held);
        }));
    }
    drop(workers);
    assert_eq!(Arc::strong_count(&held), 1);
}
