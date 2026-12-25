//! Structures that cross between the kernel and programs as bytes.

use crate::{audio, gpu, gui, pads};

/// A structure of numbers without hidden padding, for which every pattern
/// of bytes is a value: what a device call takes and gives.
///
/// # Safety
/// The type is `#[repr(C)]` (or a number) and has no padding, no pointers
/// and no fields with forbidden values.
pub unsafe trait Plain: Copy {
    /// The value in `bytes`, which are exactly as long as it (else None).
    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        // SAFETY: the length is checked; any bytes are a value (the trait's
        // contract), and the read allows any alignment.
        (bytes.len() == size_of::<Self>()).then(|| unsafe { bytes.as_ptr().cast::<Self>().read_unaligned() })
    }

    fn as_bytes(&self) -> &[u8] {
        // SAFETY: no byte of the value is padding (the trait's contract).
        unsafe { core::slice::from_raw_parts((self as *const Self).cast::<u8>(), size_of::<Self>()) }
    }

    /// The value for a call to fill in.
    fn as_bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and any bytes written are a value.
        unsafe { core::slice::from_raw_parts_mut((self as *mut Self).cast::<u8>(), size_of::<Self>()) }
    }

    fn zeroed() -> Self {
        // SAFETY: zeros are a value (the trait's contract).
        unsafe { core::mem::zeroed() }
    }
}

macro_rules! plain {
    ($($t:ty),* $(,)?) => {
        // SAFETY: numbers, and the interfaces' structures: `#[repr(C)]`,
        // of numbers only, their sizes asserted beside them.
        $(unsafe impl Plain for $t {})*
    };
}

plain!(u8, u32, i32, u64, [i32; 4]);
plain!(
    audio::Output,
    audio::Outputs,
    audio::OpenOutput,
    audio::OpenedOutput,
    audio::WaitOutput,
    audio::OutputNow,
    audio::StreamFormat,
    audio::StreamOpened,
    audio::StreamInfo,
    [f32; audio::MAX_CHANNELS],
    audio::Level,
    audio::Levels,
    audio::Session,
    audio::SessionLevel,
    audio::SessionName,
    audio::WaitChange,
    audio::Streams,
    audio::MixStream,
    audio::Mixed,
    audio::StreamDone,
);
plain!(pads::Pads, pads::Pad, pads::PadState, pads::ReportRequest, pads::Rumble, pads::WaitPads, pads::PadsNow, pads::Inject);
plain!(
    gpu::Adapter,
    gpu::Adapters,
    gpu::OpenAdapter,
    gpu::NewMemory,
    gpu::NewHandle,
    gpu::Bind,
    gpu::NewQueue,
    gpu::QueueId,
    gpu::FencePoint,
    gpu::Submit,
    gpu::NewFence,
    gpu::WaitPoints,
    gpu::Waited,
    gpu::FenceEvent,
    gpu::DeviceState,
    gpu::AskFigures,
    gpu::Figures,
    gpu::NewChain,
    gpu::ChainId,
    gpu::Present,
    gpu::AskChain,
    gpu::Shown,
    gpu::Release,
    gpu::Look,
    gpu::Scan,
    gpu::Places,
    gpu::Place,
    gpu::Priority,
    gpu::Game,
    gui::PresentMemory,
    gui::Mode,
);
