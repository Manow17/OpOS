//! The GPU device (Phase 8, interface D): the control codes of `\Device\Gpu`
//! between the kernel (`kernel/src/gpu/`), the graphics layer (`opos-gpu`)
//! and the compositor. ARCHITECTURE.md, "Interface D", has the rules; the
//! calls are synchronous, their lengths exactly the structures', their
//! reserved fields zero and their times in units of 100 ns.

pub const GPU: &str = "\\Device\\Gpu";
pub const DEVICE_TYPE: u32 = 0x8003;
const fn code(f: u32) -> u32 { (DEVICE_TYPE << 16) | (f << 2) | 3 }

pub const MAX_ADAPTERS: usize = 4;
pub const MAX_QUEUES: usize = 64; // of one device
pub const MAX_POINTS: usize = 8; // fence points in one call
pub const MAX_BUFFERS: usize = 4; // pictures of a chain
pub const MAX_RECTS: usize = 16;

pub const ADAPTERS: u32 = code(1); // out: Adapters
pub const OPEN: u32 = code(2); // in: OpenAdapter, out: Adapter
pub const MEMORY: u32 = code(3); // in: NewMemory, out: NewHandle (a section with resident pages)
pub const BIND: u32 = code(4); // in: Bind
pub const QUEUE: u32 = code(5); // in: NewQueue, out: QueueId
pub const SUBMIT: u32 = code(6); // in: Submit
pub const FENCE: u32 = code(7); // in: NewFence, out: NewHandle (a fence)
pub const VALUE: u32 = code(8); // in: FencePoint, value 0; out: u64
pub const SIGNAL: u32 = code(9); // in: FencePoint
pub const WAIT: u32 = code(10); // in: WaitPoints, out: Waited
pub const EVENT: u32 = code(11); // in: FenceEvent
pub const STATE: u32 = code(12); // out: DeviceState
pub const FIGURES: u32 = code(13); // in: AskFigures, out: Figures
pub const CANCEL: u32 = code(14);
pub const CHAIN: u32 = code(15); // in: NewChain, out: ChainId
pub const PRESENT: u32 = code(16); // in: Present
pub const SHOWN: u32 = code(17); // the display's owner. in: AskChain, out: Shown
pub const RELEASE: u32 = code(18); // the display's owner. in: Release
pub const LOOK: u32 = code(19); // the display's owner. in: Look, out: NewHandle (a section, read-only)
pub const PRIORITY: u32 = code(20); // in: Priority
pub const SCAN: u32 = code(21); // the display's owner. in: Scan
pub const PLACES: u32 = code(22); // the display's owner. out: Places, its Place's, their rectangles
pub const GAME: u32 = code(23); // out: Game

pub const KIND_XE: u32 = 1;
pub const KIND_TEST: u32 = 2; // the kernel's made-up GPU (opos.fakes)
pub const KIND_SOFTWARE: u32 = 3; // no queues: jobs run in the program

pub const ADAPTER_SCREEN: u32 = 1; // a screen hangs on it
pub const ADAPTER_CACHED: u32 = 2; // it shares the processor's caches

pub const QUEUE_GRAPHICS: u32 = 0; // graphics, compute and copies
pub const QUEUE_COMPUTE: u32 = 1; // compute and copies
pub const QUEUE_COPY: u32 = 2;

pub const MEMORY_SCREEN: u32 = 1; // can be shown (what the screen's hardware asks)
pub const MEMORY_CARD: u32 = 2; // kept for GPUs with memory of their own: refused

pub const BIND_WRITE: u32 = 1; // the GPU may write
pub const BIND_UNCACHED: u32 = 2; // the GPU does not keep it in its caches

pub const PRESENT_NO_FLIP: u32 = 1; // never straight to the screen

pub const PRIORITY_CLASS: u32 = 0; // of the process: D3DKMT_SCHEDULINGPRIORITYCLASS, 0 to 4
pub const PRIORITY_LEVEL: u32 = 1; // of the device: DXGI's, -7 to 7

pub const DEVICE_WELL: u32 = 0;
pub const DEVICE_HUNG: u32 = 1;
pub const DEVICE_FAULT: u32 = 2;
pub const DEVICE_GONE: u32 = 3; // the adapter was given up

#[repr(C)] #[derive(Clone, Copy)]
pub struct Adapter {
    pub id: u32, // lasts while the system runs
    pub kind: u32, // KIND_*
    pub vendor: u32, // PCI's numbers; 0 without
    pub device: u32,
    pub revision: u32,
    pub flags: u32, // ADAPTER_*
    pub queues: [u32; 3], // engines behind each QUEUE_*
    pub units: u32, // execution units; processors for software
    pub memory: u64, // bytes one device may have
    pub timer: u64, // timestamps a second; 0: none
    pub address_bits: u32, // of GPU addresses
    pub unproven: u32, // 1: taken for a relative of a documented chip
    pub name: [u16; 64], // ends with 0
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Adapters { pub count: u32, pub reserved: u32, pub list: [Adapter; MAX_ADAPTERS] }
#[repr(C)] #[derive(Clone, Copy)]
pub struct OpenAdapter { pub id: u32, pub reserved: u32 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct NewMemory { pub size: u64, pub flags: u32, pub reserved: u32 } // whole pages, MEMORY_*
#[repr(C)] #[derive(Clone, Copy)]
pub struct NewHandle { pub handle: u64, pub size: u64 } // a fence's size is 0
#[repr(C)] #[derive(Clone, Copy)]
pub struct Bind {
    pub address: u64, // a GPU address; address, size and offset in whole pages
    pub size: u64,
    pub memory: u64, // a section made by MEMORY; 0 takes the pages away
    pub offset: u64,
    pub flags: u32, // BIND_*
    pub reserved: u32,
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct NewQueue { pub kind: u32, pub priority: u32 } // QUEUE_*; 0 ordinary, 1 high (the display's owner)
#[repr(C)] #[derive(Clone, Copy)]
pub struct QueueId { pub queue: u32, pub reserved: u32 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct FencePoint { pub fence: u64, pub value: u64 } // fence 0: no point
#[repr(C)] #[derive(Clone, Copy)]
pub struct Submit {
    pub queue: u32,
    pub waits: u32, // used in `wait`
    pub signals: u32, // used in `signal`
    pub reserved: u32,
    pub commands: u64, // a GPU address the engine starts at
    pub length: u64, // bytes; 0: only waits and signals
    pub wait: [FencePoint; MAX_POINTS],
    pub signal: [FencePoint; MAX_POINTS],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct NewFence { pub value: u64 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct WaitPoints {
    pub count: u32,
    pub all: u32, // 1: all of them; 0: any
    pub timeout: i64, // from now; negative: for ever
    pub points: [FencePoint; MAX_POINTS],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Waited { pub index: u32, pub reserved: u32 } // the first reached; STATUS_TIMEOUT: none
#[repr(C)] #[derive(Clone, Copy)]
pub struct FenceEvent { pub fence: u64, pub value: u64, pub event: u64 } // set once, at once if reached
#[repr(C)] #[derive(Clone, Copy)]
pub struct DeviceState { pub state: u32, pub queue: u32, pub address: u64 } // DEVICE_*, of a fault: the engine may tell only its upper bits
#[repr(C)] #[derive(Clone, Copy)]
pub struct AskFigures { pub adapter: u32, pub reserved: u32, pub process: u64 } // 0: all processes
#[repr(C)] #[derive(Clone, Copy)]
pub struct Figures { pub busy: [u64; 3], pub memory: u64, pub jobs: u64, pub resets: u64 } // time by QUEUE_*

#[repr(C)] #[derive(Clone, Copy)]
pub struct NewChain {
    pub window: u64, // of the calling process
    pub width: u32,
    pub height: u32,
    pub stride: u32, // bytes, a multiple of 64
    pub format: u32, // DXGI's numbers: 87, 88 (BGRA, BGRX), 28 (RGBA), 24, 10
    pub buffers: u32, // 2 to MAX_BUFFERS
    pub reserved: u32,
    pub memory: [u64; MAX_BUFFERS], // sections made by MEMORY
    pub offset: [u64; MAX_BUFFERS],
    pub released: u64, // a fence, for the serials of presents that have left
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct ChainId { pub chain: u32, pub reserved: u32 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct Present {
    pub chain: u32,
    pub buffer: u32,
    pub interval: u32, // frames it stays at least; 0: the newest wins
    pub flags: u32, // PRESENT_*
    pub serial: u64, // grows with every present of the chain
    pub ready: FencePoint, // when it is drawn
    pub count: u32, // used in `damage`; 0: everything
    pub reserved: u32,
    pub damage: [[i32; 4]; MAX_RECTS],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct AskChain { pub window: u64 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct Shown {
    pub chain: u32, // 0: the window has none due
    pub buffer: u32,
    pub serial: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: u32,
    pub offset: u64,
    pub count: u32, // damage since the serial released last; 0: everything
    pub reserved: u32,
    pub damage: [[i32; 4]; MAX_RECTS],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Release { pub chain: u32, pub reserved: u32, pub serial: u64 } // done with all up to it
#[repr(C)] #[derive(Clone, Copy)]
pub struct Look { pub chain: u32, pub buffer: u32 }
/// The screen shows this picture as it is, all of it, until it is given
/// another. The owner has it from SHOWN and may release it at once: it is
/// the program's again when the screen has let go of it too.
#[repr(C)] #[derive(Clone, Copy)]
pub struct Scan {
    pub chain: u32,
    pub buffer: u32,
    pub serial: u64,
    pub frame: u64, // it was made for, as presents say it
    pub count: u32, // used in `damage`: what differs from what the screen shows; 0: everything
    pub reserved: u32,
    pub damage: [[i32; 4]; MAX_RECTS],
}
/// The windows inside others whose chains show. `count` times Place follow,
/// then `rects` rectangles, each window's after the one's before it.
#[repr(C)] #[derive(Clone, Copy)]
pub struct Places { pub count: u32, pub rects: u32 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct Place {
    pub window: u64,
    pub root: u64, // the top-level window it is in; from its corner on count:
    pub chain: u32,
    pub count: u32, // of its rectangles: what is seen of it, without overlap
    pub client: [i32; 4],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Priority { pub what: u32, pub value: i32 } // PRIORITY_*
#[repr(C)] #[derive(Clone, Copy)]
pub struct Game { pub process: u64, pub since: u64 } // the program in Game Mode (0: none), a FILETIME

// No hidden padding: each is as long as its fields.
const _: () = {
    assert!(size_of::<Adapter>() == 192);
    assert!(size_of::<Adapters>() == 776);
    assert!(size_of::<OpenAdapter>() == 8);
    assert!(size_of::<NewMemory>() == 16);
    assert!(size_of::<NewHandle>() == 16);
    assert!(size_of::<Bind>() == 40);
    assert!(size_of::<NewQueue>() == 8);
    assert!(size_of::<QueueId>() == 8);
    assert!(size_of::<FencePoint>() == 16);
    assert!(size_of::<Submit>() == 288);
    assert!(size_of::<NewFence>() == 8);
    assert!(size_of::<WaitPoints>() == 144);
    assert!(size_of::<Waited>() == 8);
    assert!(size_of::<FenceEvent>() == 24);
    assert!(size_of::<DeviceState>() == 16);
    assert!(size_of::<AskFigures>() == 16);
    assert!(size_of::<Figures>() == 48);
    assert!(size_of::<NewChain>() == 104);
    assert!(size_of::<ChainId>() == 8);
    assert!(size_of::<Present>() == 304);
    assert!(size_of::<AskChain>() == 8);
    assert!(size_of::<Shown>() == 304);
    assert!(size_of::<Release>() == 16);
    assert!(size_of::<Look>() == 8);
    assert!(size_of::<Scan>() == 288);
    assert!(size_of::<Places>() == 8);
    assert!(size_of::<Place>() == 40);
    assert!(size_of::<Priority>() == 8);
    assert!(size_of::<Game>() == 16);
};
