//! What Direct3D 10 to 12 and the compiler share: its interfaces.

use crate::guid;
use crate::interface::IUnknown;

interfaces! {
    ID3D10Blob: IUnknown = guid("8ba5fb08-5195-40e2-ac58-0d989c3a0102"); {
        fn GetBufferPointer() -> *mut c_void;
        fn GetBufferSize() -> usize;
    }
    ID3DDestructionNotifier: IUnknown = guid("a06eb39a-50da-425b-8c31-4eecd6c270f3"); {
        fn RegisterDestructionCallback(callback_fn: usize, data: *mut c_void, callback_id: *mut u32) -> i32;
        fn UnregisterDestructionCallback(callback_id: u32) -> i32;
    }
}
