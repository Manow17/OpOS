//! Xbox controllers' packets: the Xbox 360's (MS-XUSBI) and the Xbox One's
//! (MS-GIPUSB), as bytes to states and back. Phase 7 piece 10 fills it; the
//! drivers are `kernel/src/drivers/usb/{xusb,gip}.rs`.

#![no_std]
#![forbid(unsafe_code)]
