use crate::tests::device;

/// A cell comes back when the GPU is past its last use, not before.
#[test]
fn memory_waits_for_the_gpu() {
    let device = device();
    let memory = &device.memory;
    let place = memory.buffer(100, true).unwrap();
    let at = (place.buffer.memory.address, place.buffer.offset);
    assert_eq!(place.buffer.size, 100);
    place.hold.uses(5);
    place.hold.uses(3);
    assert_eq!(place.hold.used(), 5);
    drop(place);

    let again = || {
        let place = memory.buffer(128, false).unwrap();
        (place.buffer.memory.address, place.buffer.offset)
    };
    assert_ne!(again(), at);
    memory.reached(4);
    assert_ne!(again(), at);
    memory.reached(5);
    assert_eq!(again(), at);
}

/// What was written before is gone where zeros are asked for.
#[test]
fn clean_memory_is_zero() {
    let device = device();
    for size in [64, 4096, 40 << 10] {
        for _ in 0..2 {
            let place = device.memory.buffer(size, true).unwrap();
            // SAFETY: memory that the test alone has.
            let bytes = unsafe { core::slice::from_raw_parts_mut(place.buffer.memory.cpu.add(place.buffer.offset as usize), size as usize) };
            assert!(bytes.iter().all(|b| *b == 0), "{size}");
            bytes.fill(0xAB);
        }
    }
}

/// Small buffers share pages and never bytes.
#[test]
fn cells_do_not_overlap() {
    let device = device();
    let all: std::vec::Vec<_> = (0..500).map(|i| device.memory.buffer(1 + i * 37 % 5000, false).unwrap()).collect();
    let mut areas: std::vec::Vec<_> = all.iter().map(|p| (p.buffer.memory.address + p.buffer.offset, p.buffer.size)).collect();
    areas.sort_unstable();
    assert!(areas.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0));
    assert!(areas.iter().all(|(at, _)| at % 64 == 0));
}

/// Many small buffers do not keep their memory for good.
#[test]
fn slabs_go_back() {
    let device = device();
    let slabs = || device.memory.home.cells.lock().sizes[super::index(256)].all.len();
    for used in [0, 9] {
        let all: std::vec::Vec<_> = (0..5000).map(|_| device.memory.buffer(256, false).unwrap()).collect();
        assert_eq!(slabs(), 5000_usize.div_ceil(256));
        all.iter().for_each(|p| p.hold.uses(used));
        // Every second one first, so that no slab is empty until late.
        let (even, odd): (std::vec::Vec<_>, std::vec::Vec<_>) = all.into_iter().enumerate().partition(|(i, _)| i % 2 == 0);
        drop(even);
        assert_eq!(slabs(), 20);
        drop(odd);
        device.memory.reached(used);
        assert_eq!(slabs(), 1);
    }
}
