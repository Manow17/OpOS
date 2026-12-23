//! Interfaces between apartments: as packets in streams.
//!
//! OpOS has no proxies. An object that marshals itself (the free-threaded
//! marshaler, or an IMarshal of its own) goes anywhere; any other can be
//! marshaled, but comes out only in its own apartment, as the pointer that
//! went in. In another one unmarshaling fails with E_NOINTERFACE, and the
//! packet's references are given back, in the object's own apartment.
//!
//! The rest is Windows 11's, measured (win/tests/c/commarsh.c, comftm.c):
//!
//! * a packet is an OBJREF: 68 bytes for the standard marshaler, 48 and the
//!   object's own for its IMarshal;
//! * an interface no proxy is known for (CoRegisterPSClsid, the registry,
//!   ole32's own) cannot be marshaled at all: REGDB_E_IIDNOTREG, or
//!   E_NOINTERFACE if the object does not have it either. IUnknown needs
//!   none;
//! * an object that is marshaled has one *stub* in its apartment, which holds
//!   one reference to its IUnknown and two to each other interface. A normal
//!   packet is good for 5 references of an interface, a table packet for 1,
//!   and unmarshaling takes them from what all packets of the interface left:
//!   so one packet can be unmarshaled twice while another waits. When none
//!   are left the stub goes: always if ReleaseMarshalData or the last unlock
//!   took them, but not after unmarshaling while a weak table packet or a
//!   standard marshaler (CoGetStandardMarshal) still wants it;
//! * packets of a stub that is gone are CO_E_OBJNOTCONNECTED, those of an
//!   apartment that is gone OR_INVALID_OXID; ReleaseMarshalData of the former
//!   is S_OK.
//!
//! `table.rs` builds the global interface table and agile references on these
//! packets. More that is different from Windows: IExternalConnection is not
//! told of any of this; each CoGetStandardMarshal gives a marshaler of its
//! own, which has IMarshal only and not the object's interfaces; packets for
//! other computers and other processes' (MSHCTX_LOCAL, _NOSHAREDMEM) need as
//! much room as others, where Windows says 331 bytes.

use crate::apartment::{self, Home};
use crate::classes::{CoGetClassObject, registered_proxy};
use crate::stream::{CreateStreamOnHGlobal, StreamTable};
use crate::sys::*;
pub use crate::table::own_class;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ops::RangeInclusive;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use opos_com::{Face, FactoryTable, Guid, Head, IID_ICLASSFACTORY, IID_IUNKNOWN, Kind, UNKNOWN, Unknown, guid};

pub const IID_IMARSHAL: Guid = guid("00000003-0000-0000-C000-000000000046");
const IID_IMARSHAL2: Guid = guid("000001CF-0000-0000-C000-000000000046");
pub const IID_IAGILEOBJECT: Guid = guid("94EA2B94-E9CC-49E0-C0FF-EE64CA8F5B90");
const IID_INOMARSHAL: Guid = guid("ECC8691B-C1DB-4DC0-855E-65F6C551AF49");
const IID_IPSFACTORYBUFFER: Guid = guid("D5F569D0-593B-101A-B569-08002B2DBF7A");
const IID_NULL: Guid = Guid { a: 0, b: 0, c: 0, d: [0; 8] };

/// The unmarshaler of packets of the free-threaded marshaler.
const CLSID_FREE_THREADED: Guid = guid("0000033A-0000-0000-C000-000000000046");
const CLSID_STD_MARSHAL: Guid = guid("00000017-0000-0000-C000-000000000046");
/// The standard marshaler, as the free-threaded one names it for contexts
/// that are not this process.
const CLSID_STD_MARSHAL_FOR_OTHERS: Guid = guid("00000359-0000-0000-C000-000000000046");

const MSHCTX_INPROC: u32 = 3;
const MSHCTX_CROSSCTX: u32 = 4;
const MSHCTX_CONTAINER: u32 = 5;
const MSHLFLAGS_NORMAL: u32 = 0;
const MSHLFLAGS_TABLESTRONG: u32 = 1;
const MSHLFLAGS_TABLEWEAK: u32 = 2;

const STREAM_SEEK_CUR: u32 = 1;
const STREAM_SEEK_SET: u32 = 0;

/// IMarshal's table.
#[repr(C)]
pub struct MarshalTable {
    pub unknown: Unknown,
    pub unmarshal_class: unsafe extern "system" fn(*mut c_void, *const Guid, *mut c_void, u32, *mut c_void, u32, *mut Guid) -> i32,
    pub size_max: unsafe extern "system" fn(*mut c_void, *const Guid, *mut c_void, u32, *mut c_void, u32, *mut u32) -> i32,
    pub marshal: unsafe extern "system" fn(*mut c_void, *mut c_void, *const Guid, *mut c_void, u32, *mut c_void, u32) -> i32,
    pub unmarshal: unsafe extern "system" fn(*mut c_void, *mut c_void, *const Guid, *mut *mut c_void) -> i32,
    pub release_data: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    pub disconnect: unsafe extern "system" fn(*mut c_void, u32) -> i32,
}

// --------------------------------------------------------- streams ----

/// Writes a packet, or a part of one.
fn write<T: Copy>(stream: &Com, part: &T) -> Result<(), i32> {
    // SAFETY: an IStream, and the packets' structs have no padding.
    let status = unsafe { (stream.table::<StreamTable>().write)(stream.raw(), (&raw const *part).cast(), size_of::<T>() as u32, null_mut()) };
    if status < 0 { Err(status) } else { Ok(()) }
}

/// Reads a part of a packet; `T` is good with any bytes.
fn read<T: Copy + Default>(stream: &Com) -> Result<T, i32> {
    let mut part = T::default();
    let mut got = 0;
    // SAFETY: an IStream and as many bytes as it is told.
    let status = unsafe { (stream.table::<StreamTable>().read)(stream.raw(), (&raw mut part).cast(), size_of::<T>() as u32, &mut got) };
    if status < 0 {
        return Err(status);
    }
    if got as usize == size_of::<T>() { Ok(part) } else { Err(STG_E_READFAULT) }
}

fn seek(stream: &Com, to: i64, from: u32) {
    // SAFETY: an IStream.
    unsafe { (stream.table::<StreamTable>().seek)(stream.raw(), to, from, null_mut()) };
}

/// A new stream in memory.
fn memory_stream() -> Result<Com, i32> {
    let mut out = null_mut();
    // SAFETY: a pointer of this function's; what a success gives is a stream.
    unsafe {
        let status = CreateStreamOnHGlobal(0, 1, &mut out);
        Com::own(out).ok_or(status)
    }
}

fn rewind(stream: &Com) {
    seek(stream, 0, STREAM_SEEK_SET);
}

// --------------------------------------------------------- packets ----

/// "MEOW".
const SIGNATURE: u32 = 0x574F_454D;
const OBJREF_STANDARD: u32 = 1;
const OBJREF_CUSTOM: u32 = 4;
/// What CoMarshalInterface adds to a marshaler's own GetMarshalSizeMax.
const HEAD_ROOM: u32 = 88;

/// A weak table packet.
const WEAK: u32 = 1;
/// A packet of a process that has called CoRegisterSurrogate, as Windows
/// marks them.
const FROM_SURROGATE: u32 = 0x80;

/// What every OBJREF begins with.
#[repr(C)]
#[derive(Clone, Copy)]
struct Start {
    signature: u32,
    kind: u32,
    iid: Guid,
}

impl Default for Start {
    fn default() -> Start {
        Start { signature: 0, kind: 0, iid: IID_NULL }
    }
}

/// The rest of a standard OBJREF: a STDOBJREF and an empty string table.
#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
struct Standard {
    /// `WEAK`, `FROM_SURROGATE`.
    flags: u32,
    refs: u32,
    /// The apartment, the stub, and in the interface's ID (16 bytes) the
    /// interface's number and the process.
    home: Home,
    stub: u64,
    interface: u64,
    process: u64,
    strings: u32,
}

/// The rest of a custom OBJREF, before the marshaler's own data.
#[repr(C)]
#[derive(Clone, Copy)]
struct Custom {
    class: Guid,
    extension: u32,
    size: u32,
}

impl Default for Custom {
    fn default() -> Custom {
        Custom { class: IID_NULL, extension: 0, size: 0 }
    }
}

/// What the free-threaded marshaler writes.
#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
struct Free {
    flags: u32,
    pointer: usize,
    process: [u64; 2],
}

/// Tells packets of this process from others that a program may have kept in
/// a file or got from somewhere.
fn process() -> u64 {
    static PROCESS: AtomicU64 = AtomicU64::new(0);
    // SAFETY: plain calls.
    let new = unsafe { GetTickCount64() << 32 | u64::from(GetCurrentProcessId()) } ^ (&raw const PROCESS as u64) << 20;
    PROCESS.compare_exchange(0, new, Ordering::Relaxed, Ordering::Relaxed).map_or_else(|old| old, |_| new)
}

// ----------------------------------------------------------- stubs ----

/// References to an object that belong to its apartment: another STA's are
/// given back there, not by the thread that drops them.
pub struct Kept {
    home: Home,
    refs: [Option<Com>; 2],
}

/// Dropped references that wait for the thread of their STA.
static ORPHANS: Lock<Vec<(Home, [Option<Com>; 2])>> = Lock::new(Vec::new());

impl Kept {
    /// `home` 0: any thread may give it back.
    pub fn new(home: Home, refs: [Option<Com>; 2]) -> Kept {
        Kept { home, refs }
    }

    pub fn query(&self, iid: &Guid) -> Result<Com, i32> {
        self.refs[0].as_ref().ok_or(E_UNEXPECTED)?.query(iid)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        if self.home != 0 && apartment::home() != Some(self.home) && apartment::alive(self.home) == Some(false) {
            ORPHANS.lock().push((self.home, core::mem::take(&mut self.refs)));
        }
    }
}

/// Gives back what other apartments dropped of this one's objects.
pub fn sweep() {
    if let Some(home) = apartment::home() {
        crate::table::sweep(home); // while the objects are still there
        let mine: Vec<_> = ORPHANS.lock().extract_if(.., |(h, _)| *h == home).collect();
        drop(mine);
    }
}

/// An interface of a marshaled object.
struct Interface {
    iid: Guid,
    number: u64,
    /// Without references for IUnknown, which is the stub's own. Shared, as
    /// the stub's, with a thread that is just unmarshaling it.
    kept: Arc<Kept>,
    /// The references that packets not yet used are good for.
    strong: u32,
    weak: u32,
}

/// A marshaled object in its apartment.
struct Stub {
    number: u64,
    home: Home,
    /// The object's IUnknown, which is what it is known by.
    object: usize,
    kept: Arc<Kept>,
    /// CoLockObjectExternal calls not yet taken back; below 0, those too many
    /// took what packets were good for.
    locks: i64,
    /// Standard marshalers, and threads that are just unmarshaling it.
    held: u32,
    interfaces: Vec<Interface>,
}

impl Stub {
    /// The references that keep it whatever happens.
    fn strong(&self) -> i64 {
        self.locks + self.interfaces.iter().map(|f| i64::from(f.strong)).sum::<i64>()
    }
}

struct Stubs {
    list: Vec<Stub>,
    last: u64,
}

static STUBS: Lock<Stubs> = Lock::new(Stubs { list: Vec::new(), last: 0 });

/// How a stub's references went.
#[derive(Clone, Copy, PartialEq)]
enum Went {
    /// To a program that has the interface now, or with a lock.
    Out,
    /// Nobody wants them: weak packets do not count either.
    Back,
}

impl Stubs {
    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn find(&mut self, number: u64) -> Option<&mut Stub> {
        self.list.iter_mut().find(|s| s.number == number)
    }

    /// Takes the stub out if nothing wants it any more. The caller drops it
    /// once the lock is free.
    #[must_use]
    fn settle(&mut self, number: u64, went: Went) -> Option<Stub> {
        let i = self.list.iter().position(|s| s.number == number)?;
        let s = &self.list[i];
        let strong = s.strong() > 0;
        let wanted = strong || went == Went::Out && (s.held > 0 || s.interfaces.iter().any(|f| f.weak > 0));
        (!wanted).then(|| self.list.swap_remove(i))
    }
}

/// Holds the stub of `object`, made if need be, in the caller's apartment.
/// `unhold` ends it.
///
/// # Safety
/// `object` is an interface pointer.
unsafe fn hold(object: *mut c_void, home: Home) -> Result<u64, i32> {
    // SAFETY: the caller's contract.
    let unknown = unsafe { Com::ask(object, &IID_IUNKNOWN)? };
    let address = unknown.raw() as usize;
    let mut stubs = STUBS.lock();
    if let Some(s) = stubs.list.iter_mut().find(|s| s.object == address && s.home == home) {
        s.held += 1;
        let number = s.number;
        drop(stubs);
        return Ok(number);
    }
    let number = stubs.next();
    stubs.list.push(Stub { number, home, object: address, kept: Arc::new(Kept::new(home, [Some(unknown), None])), locks: 0, held: 1, interfaces: Vec::new() });
    Ok(number)
}

fn unhold(number: u64, went: Went) {
    let mut stubs = STUBS.lock();
    if let Some(s) = stubs.find(number) {
        s.held -= 1;
    }
    let gone = stubs.settle(number, went);
    drop(stubs);
    drop(gone);
}

/// Takes a stub away whoever wants it.
fn disconnect(number: u64) {
    let mut stubs = STUBS.lock();
    let gone = stubs.list.iter().position(|s| s.number == number).map(|i| stubs.list.swap_remove(i));
    drop(stubs);
    drop(gone);
}

/// An apartment has no thread left: its stubs and tables go with it.
pub fn apartment_ends(home: Home) {
    crate::table::apartment_ends(home);
    let gone: Vec<Stub> = STUBS.lock().list.extract_if(.., |s| s.home == home).collect();
    drop(gone);
    let waiting: Vec<_> = ORPHANS.lock().extract_if(.., |(h, _)| *h == home).collect();
    drop(waiting);
}

/// No thread of the process is in an apartment any more.
pub fn process_ends() {
    PROXIES.lock().clear();
}

// --------------------------------------------- the standard marshaler ----

/// Writes the packet of a held stub's interface.
///
/// # Safety
/// `object` is an interface pointer of the stub's object.
unsafe fn write_standard(stream: &Com, iid: &Guid, object: *mut c_void, number: u64, flags: u32) -> Result<(), i32> {
    // SAFETY: the caller's contract.
    let interface = unsafe { Com::ask(object, iid)? };
    if *iid != IID_IUNKNOWN {
        has_proxy(iid)?;
    }
    let again = interface.clone();
    let mut spare = Some(if *iid == IID_IUNKNOWN { [None, None] } else { [Some(interface), Some(again)] });
    let weak = flags & 3 == MSHLFLAGS_TABLEWEAK;
    let refs = if flags & 3 == MSHLFLAGS_NORMAL { 5 } else { 0 };
    let flags = if weak { WEAK } else { 0 } | if SURROGATE.load(Ordering::Relaxed) { FROM_SURROGATE } else { 0 };

    let mut stubs = STUBS.lock();
    let next = stubs.next();
    let Some(stub) = stubs.find(number) else {
        drop(stubs);
        return Err(CO_E_OBJNOTCONNECTED);
    };
    let home = stub.home;
    let at = match stub.interfaces.iter().position(|f| f.iid == *iid) {
        Some(at) => at,
        None => {
            let kept = Arc::new(Kept::new(home, spare.take().unwrap_or_default()));
            stub.interfaces.push(Interface { iid: *iid, number: next, kept, strong: 0, weak: 0 });
            stub.interfaces.len() - 1
        }
    };
    let f = &mut stub.interfaces[at];
    if weak {
        f.weak += 1;
    } else {
        f.strong += refs.max(1);
    }
    let packet = Standard { flags, refs, home, stub: number, interface: f.number, process: process(), strings: 0 };
    drop(stubs);
    drop(spare);
    let written = write(stream, &Start { signature: SIGNATURE, kind: OBJREF_STANDARD, iid: *iid }).and_then(|()| write(stream, &packet));
    if written.is_err() {
        give_back(&packet);
    }
    written
}

/// The interface of a standard packet.
fn use_standard(packet: &Standard) -> Result<Com, i32> {
    let (home, number, which) = (packet.home, packet.stub, packet.interface);
    if packet.process != process() || apartment::alive(home).is_none() {
        return Err(OR_E_INVALID_OXID);
    }
    if apartment::home() != Some(home) {
        // This needs a proxy.
        give_back(packet);
        return Err(E_NOINTERFACE);
    }
    let mut stubs = STUBS.lock();
    let kept = stubs.find(number).and_then(|s| {
        let f = s.interfaces.iter_mut().find(|f| f.number == which)?;
        f.strong = f.strong.saturating_sub(packet.refs);
        s.held += 1;
        // Another thread that gives the last packet back takes the stub away
        // although it is held: its references stay until this one has its own.
        Some(if f.iid == IID_IUNKNOWN { s.kept.clone() } else { f.kept.clone() })
    });
    drop(stubs);
    let Some(kept) = kept else { return Err(CO_E_OBJNOTCONNECTED) };
    let interface = kept.refs[0].clone().ok_or(CO_E_OBJNOTCONNECTED);
    drop(kept);
    unhold(number, Went::Out);
    interface
}

/// ReleaseMarshalData of a standard packet.
fn give_back(packet: &Standard) {
    let (number, which) = (packet.stub, packet.interface);
    let mut stubs = STUBS.lock();
    let Some(f) = stubs.find(number).and_then(|s| s.interfaces.iter_mut().find(|f| f.number == which)) else { return };
    let went = if packet.flags & WEAK != 0 {
        f.weak = f.weak.saturating_sub(1);
        Went::Out
    } else {
        f.strong = f.strong.saturating_sub(packet.refs.max(1));
        Went::Back
    };
    let gone = stubs.settle(number, went);
    drop(stubs);
    drop(gone);
}

/// The marshaler of an object: the standard one or the free-threaded one.
/// Its IUnknown is its own; its IMarshal counts on the object it is
/// aggregated in, if any.
#[repr(C)]
struct Marshaler {
    head: Head,
    inner: Face<Unknown>,
    marshal: Face<MarshalTable>,
    /// The object it is a part of, or `inner`.
    outer: *mut c_void,
    /// The stub that CoGetStandardMarshal's holds.
    stub: Option<u64>,
}

static INNER: Unknown = Unknown { query: inner_query, ..UNKNOWN };

const OUTER: Unknown = Unknown { query: outer_query, add_ref: outer_add_ref, release: outer_release };
static FREE: MarshalTable = MarshalTable { unknown: OUTER, ..MARSHAL };
static STANDARD: MarshalTable = MarshalTable {
    unknown: OUTER,
    unmarshal_class: standard_class,
    size_max: standard_size,
    marshal: standard_marshal,
    unmarshal: standard_unmarshal,
    release_data: standard_release,
    disconnect: standard_disconnect,
};

static FREE_KIND: Kind = Kind {
    faces: &[
        (IID_IUNKNOWN, offset_of!(Marshaler, inner)),
        (IID_IMARSHAL, offset_of!(Marshaler, marshal)),
        (IID_IMARSHAL2, offset_of!(Marshaler, marshal)),
        (IID_IAGILEOBJECT, offset_of!(Marshaler, marshal)),
    ],
    destroy: destroy_marshaler,
};
static STANDARD_KIND: Kind = Kind {
    faces: &[
        (IID_IUNKNOWN, offset_of!(Marshaler, inner)),
        (IID_IMARSHAL, offset_of!(Marshaler, marshal)),
        (IID_IMARSHAL2, offset_of!(Marshaler, marshal)),
    ],
    destroy: destroy_marshaler,
};

unsafe fn destroy_marshaler(object: *mut Head) {
    // SAFETY: a Marshaler's box, and its last reference is gone.
    let m = unsafe { Box::from_raw(object.cast::<Marshaler>()) };
    if let Some(number) = m.stub {
        unhold(number, Went::Out);
    }
}

fn new_marshaler(table: &'static MarshalTable, kind: &'static Kind, outer: *mut c_void, stub: Option<u64>) -> Com {
    let m = Box::into_raw(Box::new(Marshaler {
        head: Head { refs: AtomicU32::new(1), kind },
        inner: Face { table: &INNER, object: null_mut() },
        marshal: Face { table, object: null_mut() },
        outer,
        stub,
    }));
    // SAFETY: just made, with one reference.
    unsafe {
        (*m).inner.object = m.cast();
        (*m).marshal.object = m.cast();
        let inner = (&raw mut (*m).inner).cast();
        if outer.is_null() {
            (*m).outer = inner;
        }
        Com::own(inner).unwrap_unchecked()
    }
}

/// The Marshaler behind one of its faces.
///
/// # Safety
/// `this` is a face of a Marshaler that lives while the caller uses it.
unsafe fn marshaler<'a>(this: *mut c_void) -> &'a Marshaler {
    // SAFETY: the caller's contract.
    unsafe { &*(*this.cast::<Face<Unknown>>()).object.cast::<Marshaler>() }
}

/// The marshaler's own QueryInterface: a reference to its IMarshal is one to
/// the object it is a part of.
unsafe extern "system" fn inner_query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's contract; the count moves from `this` to `outer`.
    unsafe {
        let status = opos_com::query(this, iid, out);
        if status == S_OK && *out != this {
            outer_add_ref(*out);
            opos_com::release(this);
        }
        status
    }
}

unsafe extern "system" fn outer_query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the outer object lives as long as its marshaler.
    unsafe {
        let outer = marshaler(this).outer;
        ((*outer.cast::<Face<Unknown>>()).table.query)(outer, iid, out)
    }
}

unsafe extern "system" fn outer_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: as in `outer_query`.
    unsafe {
        let outer = marshaler(this).outer;
        ((*outer.cast::<Face<Unknown>>()).table.add_ref)(outer)
    }
}

unsafe extern "system" fn outer_release(this: *mut c_void) -> u32 {
    // SAFETY: as in `outer_query`.
    unsafe {
        let outer = marshaler(this).outer;
        ((*outer.cast::<Face<Unknown>>()).table.release)(outer)
    }
}

/// E_INVALIDARG for a null pointer or a context there is none of.
macro_rules! check {
    ($context:expr, $($pointer:expr),+) => {
        if $($pointer.is_null())||+ || $context > MSHCTX_CONTAINER {
            return E_INVALIDARG;
        }
    };
}

unsafe extern "system" fn standard_class(_this: *mut c_void, _iid: *const Guid, _object: *mut c_void, context: u32, _data: *mut c_void, _flags: u32, class: *mut Guid) -> i32 {
    check!(context, class);
    // SAFETY: the caller's pointer.
    unsafe { class.write(CLSID_STD_MARSHAL) };
    S_OK
}

unsafe extern "system" fn standard_size(_this: *mut c_void, _iid: *const Guid, _object: *mut c_void, context: u32, _data: *mut c_void, _flags: u32, size: *mut u32) -> i32 {
    check!(context, size);
    // SAFETY: the caller's pointer.
    unsafe { size.write(standard_size_max(context)) };
    S_OK
}

/// What Windows says a standard packet may need.
fn standard_size_max(context: u32) -> u32 {
    if context == MSHCTX_CROSSCTX { 184 } else { 256 }
}

unsafe extern "system" fn standard_marshal(this: *mut c_void, stream: *mut c_void, iid: *const Guid, object: *mut c_void, context: u32, _data: *mut c_void, flags: u32) -> i32 {
    check!(context, stream, iid, object);
    // SAFETY: the caller's pointers.
    let done = unsafe {
        let Some(stream) = Com::share(stream) else { return E_INVALIDARG };
        match marshaler(this).stub {
            Some(number) if STUBS.lock().find(number).is_none() => Err(CO_E_OBJNOTCONNECTED),
            Some(number) => write_standard(&stream, &*iid, object, number, flags),
            None => marshal_standard(&stream, &*iid, object, flags),
        }
    };
    done.err().unwrap_or(S_OK)
}

/// Marshals `object` with its stub.
///
/// # Safety
/// `object` is an interface pointer.
unsafe fn marshal_standard(stream: &Com, iid: &Guid, object: *mut c_void, flags: u32) -> Result<(), i32> {
    let home = apartment::home().ok_or(CO_E_NOTINITIALIZED)?;
    // SAFETY: the caller's contract.
    unsafe {
        let number = hold(object, home)?;
        let done = write_standard(stream, iid, object, number, flags);
        unhold(number, Went::Out);
        done
    }
}

unsafe extern "system" fn standard_unmarshal(_this: *mut c_void, stream: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe { CoUnmarshalInterface(stream, iid, out) }
}

unsafe extern "system" fn standard_release(_this: *mut c_void, stream: *mut c_void) -> i32 {
    // SAFETY: the caller's pointer.
    unsafe { CoReleaseMarshalData(stream) }
}

unsafe extern "system" fn standard_disconnect(this: *mut c_void, _reserved: u32) -> i32 {
    // SAFETY: the caller's pointer.
    let m = unsafe { marshaler(this) };
    if let Some(number) = m.stub {
        disconnect(number);
        return S_OK;
    }
    // SAFETY: the object the marshaler is a part of.
    unsafe { disconnect_object(m.outer) }
}

/// CoGetStandardMarshal: the standard marshaler of `object`, or one for
/// unmarshaling only.
///
/// # Safety
/// `iid` points to a GUID; `object` is null or an interface pointer; `out`
/// is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetStandardMarshal(_iid: *const Guid, object: *mut c_void, context: u32, _data: *mut c_void, _flags: u32, out: *mut *mut c_void) -> i32 {
    check!(context, out);
    // SAFETY: the caller's contract.
    unsafe { out.write(null_mut()) };
    let Some(home) = apartment::home() else { return CO_E_NOTINITIALIZED };
    sweep();
    let number = if object.is_null() {
        // No stub has this number.
        0
    } else {
        // SAFETY: the caller's contract.
        match unsafe { hold(object, home) } {
            Ok(number) => number,
            Err(status) => return status,
        }
    };
    let marshal = new_marshaler(&STANDARD, &STANDARD_KIND, null_mut(), Some(number)).query(&IID_IMARSHAL);
    // SAFETY: the caller's contract.
    unsafe { out.write(marshal.map_or(null_mut(), Com::give)) };
    S_OK
}

/// CoGetStdMarshalEx: a standard marshaler to be a part of `outer`, which
/// must not have been marshaled yet. SMEXF_HANDLER would make it a proxy's.
///
/// # Safety
/// `outer` is null or an interface pointer; `inner` is null or takes one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetStdMarshalEx(outer: *mut c_void, flags: u32, inner: *mut *mut c_void) -> i32 {
    const SMEXF_SERVER: u32 = 1;
    if inner.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe { inner.write(null_mut()) };
    if outer.is_null() || flags != SMEXF_SERVER {
        return E_INVALIDARG;
    }
    if apartment::home().is_none() {
        return CO_E_NOTINITIALIZED;
    }
    // SAFETY: the caller's contract.
    if unsafe { stub_of(outer) }.is_some() {
        return RPC_E_TOO_LATE;
    }
    // SAFETY: as above.
    unsafe { inner.write(new_marshaler(&STANDARD, &STANDARD_KIND, outer, None).give()) };
    S_OK
}

// ----------------------------------------- the free-threaded marshaler ----

/// The free-threaded marshaler's functions, for an object of ole32's that
/// has them as a face of its own.
pub const MARSHAL: MarshalTable = MarshalTable {
    unknown: UNKNOWN,
    unmarshal_class: free_class,
    size_max: free_size,
    marshal: free_marshal,
    unmarshal: free_unmarshal,
    release_data: free_release,
    disconnect: free_disconnect,
};

/// Whether a packet for `context` stays in this process.
fn stays(context: u32) -> bool {
    matches!(context, MSHCTX_INPROC | MSHCTX_CROSSCTX)
}

unsafe extern "system" fn free_class(_this: *mut c_void, _iid: *const Guid, _object: *mut c_void, context: u32, _data: *mut c_void, _flags: u32, class: *mut Guid) -> i32 {
    if class.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointer.
    unsafe { class.write(if stays(context) { CLSID_FREE_THREADED } else { CLSID_STD_MARSHAL_FOR_OTHERS }) };
    S_OK
}

unsafe extern "system" fn free_size(_this: *mut c_void, _iid: *const Guid, _object: *mut c_void, context: u32, _data: *mut c_void, _flags: u32, size: *mut u32) -> i32 {
    if size.is_null() {
        return E_INVALIDARG;
    }
    if !stays(context) && apartment::home().is_none() {
        return E_UNEXPECTED;
    }
    // SAFETY: the caller's pointer.
    unsafe { size.write(if stays(context) { size_of::<Free>() as u32 } else { standard_size_max(context) }) };
    S_OK
}

unsafe extern "system" fn free_marshal(_this: *mut c_void, stream: *mut c_void, iid: *const Guid, object: *mut c_void, context: u32, _data: *mut c_void, flags: u32) -> i32 {
    check!(context, stream, iid, object);
    // SAFETY: the caller's pointers.
    let done = unsafe {
        let Some(stream) = Com::share(stream) else { return E_INVALIDARG };
        if stays(context) {
            Com::ask(object, &*iid).and_then(|interface| {
                write(&stream, &Free { flags: flags & 3, pointer: interface.raw() as usize, process: [process(); 2] })?;
                if flags & 3 != MSHLFLAGS_TABLEWEAK {
                    // The packet's reference.
                    interface.give();
                }
                Ok(())
            })
        } else {
            marshal_standard(&stream, &*iid, object, flags)
        }
    };
    done.err().unwrap_or(S_OK)
}

/// A packet of the free-threaded marshaler of this process.
fn read_free(stream: &Com) -> Result<Free, i32> {
    read::<Free>(stream).ok().filter(|p| { p.process } == [process(); 2]).ok_or(E_UNEXPECTED)
}

/// The interface of a free-threaded packet; a normal one gives its own
/// reference.
fn use_free(stream: &Com) -> Result<Com, i32> {
    let packet = read_free(stream)?;
    let pointer = packet.pointer as *mut c_void;
    // SAFETY: this process wrote the packet, and as with Windows the program
    // answers for not using a packet it has released.
    let interface = unsafe { if packet.flags == MSHLFLAGS_NORMAL { Com::own(pointer) } else { Com::share(pointer) } };
    interface.ok_or(E_UNEXPECTED)
}

fn release_free(stream: &Com) -> Result<(), i32> {
    let packet = read_free(stream)?;
    if packet.flags != MSHLFLAGS_TABLEWEAK {
        // SAFETY: as in `use_free`: the packet's reference.
        drop(unsafe { Com::own(packet.pointer as *mut c_void) });
    }
    Ok(())
}

unsafe extern "system" fn free_unmarshal(_this: *mut c_void, stream: *mut c_void, _iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe {
        let Some(stream) = Com::share(stream).filter(|_| !out.is_null()) else { return E_INVALIDARG };
        give(out, use_free(&stream))
    }
}

unsafe extern "system" fn free_release(_this: *mut c_void, stream: *mut c_void) -> i32 {
    // SAFETY: the caller's pointer.
    let Some(stream) = (unsafe { Com::share(stream) }) else { return E_INVALIDARG };
    release_free(&stream).err().unwrap_or(S_OK)
}

unsafe extern "system" fn free_disconnect(this: *mut c_void, _reserved: u32) -> i32 {
    // SAFETY: the caller's pointer: any face of the object.
    unsafe { disconnect_object(this) }
}

/// CoCreateFreeThreadedMarshaler: a part of `outer`, or by itself.
///
/// # Safety
/// `outer` is null or an interface pointer; `out` is null or takes one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateFreeThreadedMarshaler(outer: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe { out.write(new_marshaler(&FREE, &FREE_KIND, outer, None).give()) };
    S_OK
}

/// Gives a result to a caller.
///
/// # Safety
/// `out` takes a pointer.
pub unsafe fn give(out: *mut *mut c_void, result: Result<Com, i32>) -> i32 {
    let (pointer, status) = match result {
        Ok(interface) => (interface.give(), S_OK),
        Err(status) => (null_mut(), status),
    };
    // SAFETY: the caller's contract.
    unsafe { out.write(pointer) };
    status
}

// ----------------------------------------------- interfaces in streams ----

/// How an object goes to another apartment.
pub enum Way {
    /// As it is: the free-threaded marshaler, or IAgileObject.
    Agile,
    /// By its own IMarshal.
    Custom,
    /// By the standard one, so not at all.
    Standard,
}

/// Asks an object how it travels.
pub fn way(object: &Com, iid: &Guid) -> Result<Way, i32> {
    if object.query(&IID_INOMARSHAL).is_ok() {
        return Err(CO_E_NOT_SUPPORTED);
    }
    if object.query(&IID_IAGILEOBJECT).is_ok() {
        return Ok(Way::Agile);
    }
    let Ok(marshal) = object.query(&IID_IMARSHAL) else { return Ok(Way::Standard) };
    let mut class = IID_NULL;
    // SAFETY: an IMarshal's own function.
    let status = unsafe { (marshal.table::<MarshalTable>().unmarshal_class)(marshal.raw(), iid, object.raw(), MSHCTX_INPROC, null_mut(), MSHLFLAGS_TABLESTRONG, &mut class) };
    Ok(match class {
        _ if status < 0 => return Err(status),
        CLSID_FREE_THREADED => Way::Agile,
        CLSID_STD_MARSHAL => Way::Standard,
        _ => Way::Custom,
    })
}

/// CoMarshalInterface.
///
/// # Safety
/// `stream` is null or an IStream, `object` null or an interface pointer;
/// `iid` points to a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoMarshalInterface(stream: *mut c_void, iid: *const Guid, object: *mut c_void, context: u32, data: *mut c_void, flags: u32) -> i32 {
    check!(context, stream, iid, object);
    if !data.is_null() {
        return E_INVALIDARG;
    }
    if apartment::home().is_none() {
        return CO_E_NOTINITIALIZED;
    }
    if context == MSHCTX_CONTAINER {
        return E_UNEXPECTED;
    }
    sweep();
    // SAFETY: the caller's contract.
    let done = unsafe {
        let Some(stream) = Com::share(stream) else { return E_INVALIDARG };
        marshal(&stream, &*iid, object, context, flags)
    };
    done.err().unwrap_or(S_OK)
}

/// # Safety
/// `object` is an interface pointer.
unsafe fn marshal(stream: &Com, iid: &Guid, object: *mut c_void, context: u32, flags: u32) -> Result<(), i32> {
    let ok = |status: i32| if status < 0 { Err(status) } else { Ok(()) };
    // SAFETY: the caller's contract, and an IMarshal's own functions.
    unsafe {
        if Com::ask(object, &IID_INOMARSHAL).is_ok() {
            return Err(CO_E_NOT_SUPPORTED);
        }
        // Whoever has a marshaler is asked nothing more.
        drop(Com::ask(object, &IID_IAGILEOBJECT));
        let Ok(own) = Com::ask(object, &IID_IMARSHAL) else { return marshal_standard(stream, iid, object, flags) };
        let table: &MarshalTable = own.table();
        let mut class = IID_NULL;
        ok((table.unmarshal_class)(own.raw(), iid, object, context, null_mut(), flags, &mut class))?;
        if class != CLSID_STD_MARSHAL && class != CLSID_STD_MARSHAL_FOR_OTHERS {
            let mut size = 0;
            ok((table.size_max)(own.raw(), iid, object, context, null_mut(), flags, &mut size))?;
            write(stream, &Start { signature: SIGNATURE, kind: OBJREF_CUSTOM, iid: *iid })?;
            write(stream, &Custom { class, extension: 0, size })?;
        }
        ok((table.marshal)(own.raw(), stream.raw(), iid, object, context, null_mut(), flags))
    }
}

/// A table packet of an object, for this process.
pub fn pack(iid: &Guid, object: &Com) -> Result<Vec<u8>, i32> {
    let stream = memory_stream()?;
    // SAFETY: an object this holds a reference of.
    unsafe { marshal(&stream, iid, object.raw(), MSHCTX_INPROC, MSHLFLAGS_TABLESTRONG)? };
    rewind(&stream);
    let mut bytes = Vec::new();
    while let Ok(byte) = read::<u8>(&stream) {
        bytes.push(byte);
    }
    Ok(bytes)
}

/// A stream with that packet.
pub fn unpack(packet: &[u8]) -> Result<Com, i32> {
    let stream = memory_stream()?;
    // SAFETY: an IStream and the bytes it is told of.
    let status = unsafe { (stream.table::<StreamTable>().write)(stream.raw(), packet.as_ptr().cast(), packet.len() as u32, null_mut()) };
    rewind(&stream);
    if status < 0 { Err(status) } else { Ok(stream) }
}

/// CoGetMarshalSizeMax.
///
/// # Safety
/// As CoMarshalInterface; `size` is null or takes a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetMarshalSizeMax(size: *mut u32, iid: *const Guid, object: *mut c_void, context: u32, data: *mut c_void, flags: u32) -> i32 {
    check!(context, size, iid, object);
    if apartment::home().is_none() {
        return CO_E_NOTINITIALIZED;
    }
    // SAFETY: the caller's contract, and an IMarshal's own functions.
    unsafe {
        if context == MSHCTX_CONTAINER {
            size.write(0);
            return E_UNEXPECTED;
        }
        drop(Com::ask(object, &IID_IAGILEOBJECT));
        let Ok(own) = Com::ask(object, &IID_IMARSHAL) else {
            size.write(standard_size_max(context));
            return S_OK;
        };
        let mut most = 0;
        let status = (own.table::<MarshalTable>().size_max)(own.raw(), iid, object, context, data, flags, &mut most);
        if status >= 0 {
            size.write(most.saturating_add(HEAD_ROOM));
        }
        status
    }
}

/// The unmarshaler that a custom packet names.
fn unmarshaler(class: &Guid) -> Result<Com, i32> {
    const CLSCTX_INPROC_SERVER: u32 = 1;
    let (mut factory, mut own) = (null_mut(), null_mut());
    // SAFETY: GUIDs and pointers of this function's; a class object's
    // IClassFactory, and what it makes.
    unsafe {
        let status = CoGetClassObject(class, CLSCTX_INPROC_SERVER, null_mut(), &IID_ICLASSFACTORY, &mut factory);
        if status < 0 {
            return Err(status);
        }
        let factory = Com::own(factory).ok_or(E_UNEXPECTED)?;
        let status = (factory.table::<FactoryTable>().create_instance)(factory.raw(), null_mut(), &IID_IMARSHAL, &mut own);
        if status < 0 { Err(status) } else { Com::own(own).ok_or(E_UNEXPECTED) }
    }
}

/// The two kinds of packets.
enum Packet {
    Standard(Standard),
    Custom(Custom),
}

fn read_packet(stream: &Com) -> Result<(Guid, Packet), i32> {
    let start: Start = read(stream)?;
    if start.signature != SIGNATURE {
        return Err(RPC_E_INVALID_OBJREF);
    }
    let packet = match start.kind {
        OBJREF_STANDARD => Packet::Standard(read(stream)?),
        OBJREF_CUSTOM => Packet::Custom(read(stream)?),
        _ => return Err(RPC_E_INVALID_OBJREF),
    };
    Ok((start.iid, packet))
}

/// CoUnmarshalInterface.
///
/// # Safety
/// `stream` is null or an IStream; `iid` points to a GUID (IID_NULL asks for
/// the interface that was marshaled); `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoUnmarshalInterface(stream: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if stream.is_null() || iid.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        out.write(null_mut());
        if apartment::home().is_none() {
            return CO_E_NOTINITIALIZED;
        }
        sweep();
        let Some(stream) = Com::share(stream) else { return E_INVALIDARG };
        give(out, unmarshal(&stream, &*iid))
    }
}

pub fn unmarshal(stream: &Com, wanted: &Guid) -> Result<Com, i32> {
    let (iid, packet) = read_packet(stream)?;
    let interface = match packet {
        Packet::Standard(packet) => use_standard(&packet)?,
        Packet::Custom(Custom { class: CLSID_FREE_THREADED, .. }) => use_free(stream)?,
        Packet::Custom(custom) => use_custom(stream, &custom, &iid)?,
    };
    if *wanted == iid || *wanted == IID_NULL { Ok(interface) } else { interface.query(wanted) }
}

fn use_custom(stream: &Com, custom: &Custom, iid: &Guid) -> Result<Com, i32> {
    let interface = unmarshaler(&custom.class).and_then(|own| {
        let mut out = null_mut();
        // SAFETY: an IMarshal's own function, and what it gives.
        unsafe {
            let status = (own.table::<MarshalTable>().unmarshal)(own.raw(), stream.raw(), iid, &mut out);
            if status < 0 { Err(status) } else { Com::own(out).ok_or(E_UNEXPECTED) }
        }
    });
    if interface.is_err() {
        // Past the marshaler's data, counted from where it stopped.
        seek(stream, i64::from(custom.size), STREAM_SEEK_CUR);
    }
    interface
}

/// CoReleaseMarshalData.
///
/// # Safety
/// `stream` is null or an IStream.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoReleaseMarshalData(stream: *mut c_void) -> i32 {
    // SAFETY: the caller's contract.
    let Some(stream) = (unsafe { Com::share(stream) }) else { return E_INVALIDARG };
    if apartment::home().is_none() {
        return CO_E_NOTINITIALIZED;
    }
    sweep();
    release_data(&stream).err().unwrap_or(S_OK)
}

pub fn release_data(stream: &Com) -> Result<(), i32> {
    match read_packet(stream)?.1 {
        Packet::Standard(packet) => {
            if packet.process != process() || apartment::alive(packet.home).is_none() {
                return Err(OR_E_INVALID_OXID);
            }
            give_back(&packet);
            Ok(())
        }
        Packet::Custom(Custom { class: CLSID_FREE_THREADED, .. }) => release_free(stream),
        Packet::Custom(custom) => {
            let own = unmarshaler(&custom.class)?;
            // SAFETY: an IMarshal's own function.
            let status = unsafe { (own.table::<MarshalTable>().release_data)(own.raw(), stream.raw()) };
            if status < 0 { Err(status) } else { Ok(()) }
        }
    }
}

/// CoMarshalInterThreadInterfaceInStream.
///
/// # Safety
/// `iid` points to a GUID; `object` is null or an interface pointer; `out`
/// is null or takes a stream.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoMarshalInterThreadInterfaceInStream(iid: *const Guid, object: *mut c_void, out: *mut *mut c_void) -> i32 {
    if iid.is_null() || object.is_null() || out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        out.write(null_mut());
        if apartment::home().is_none() {
            return CO_E_NOTINITIALIZED;
        }
        sweep();
        let packed = memory_stream().and_then(|stream| {
            marshal(&stream, &*iid, object, MSHCTX_INPROC, MSHLFLAGS_NORMAL)?;
            rewind(&stream);
            Ok(stream)
        });
        give(out, packed)
    }
}

/// CoGetInterfaceAndReleaseStream.
///
/// # Safety
/// As CoUnmarshalInterface; the caller gives up its reference to `stream`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetInterfaceAndReleaseStream(stream: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let status = CoUnmarshalInterface(stream, iid, out);
        drop(Com::own(stream));
        status
    }
}

/// CoMarshalHresult.
///
/// # Safety
/// `stream` is null or an IStream.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoMarshalHresult(stream: *mut c_void, status: i32) -> i32 {
    // SAFETY: the caller's contract.
    let Some(stream) = (unsafe { Com::share(stream) }) else { return E_INVALIDARG };
    write(&stream, &status).err().unwrap_or(S_OK)
}

/// CoUnmarshalHresult: E_UNEXPECTED where the stream has none.
///
/// # Safety
/// `stream` is null or an IStream; `out` is null or takes a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoUnmarshalHresult(stream: *mut c_void, out: *mut i32) -> i32 {
    // SAFETY: the caller's contract.
    let Some(stream) = (unsafe { Com::share(stream) }).filter(|_| !out.is_null()) else { return E_INVALIDARG };
    // SAFETY: as above.
    unsafe { out.write(read(&stream).unwrap_or(E_UNEXPECTED)) };
    S_OK
}

// -------------------------------------------------- locks and the end ----

/// CoLockObjectExternal: a stub's reference that no packet has.
///
/// # Safety
/// `object` is null or an interface pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoLockObjectExternal(object: *mut c_void, lock: i32, last_unlock_releases: i32) -> i32 {
    if object.is_null() {
        return E_INVALIDARG;
    }
    let Some(home) = apartment::home() else { return CO_E_NOTINITIALIZED };
    sweep();
    // SAFETY: the caller's contract.
    let number = match unsafe { hold(object, home) } {
        Ok(number) => number,
        Err(status) => return status,
    };
    let mut went = Went::Out;
    if let Some(s) = STUBS.lock().find(number) {
        if lock != 0 {
            s.locks += 1;
        } else if s.strong() > 0 {
            s.locks -= 1;
            if last_unlock_releases != 0 {
                went = Went::Back;
            }
        }
    }
    unhold(number, went);
    S_OK
}

/// CoDisconnectObject.
///
/// # Safety
/// `object` is null or an interface pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoDisconnectObject(object: *mut c_void, reserved: u32) -> i32 {
    if object.is_null() || reserved != 0 {
        return E_INVALIDARG;
    }
    if apartment::home().is_none() {
        return CO_E_NOTINITIALIZED;
    }
    sweep();
    // SAFETY: the caller's contract, and an IMarshal's own function.
    unsafe {
        match Com::ask(object, &IID_IMARSHAL) {
            Ok(own) => (own.table::<MarshalTable>().disconnect)(own.raw(), reserved),
            Err(_) => disconnect_object(object),
        }
    }
}

/// Takes away the stub of an object, if it has one here.
///
/// # Safety
/// `object` is an interface pointer.
unsafe fn disconnect_object(object: *mut c_void) -> i32 {
    // SAFETY: the caller's contract.
    if let Some(number) = unsafe { stub_of(object) } {
        disconnect(number);
    }
    S_OK
}

/// The stub that an object has in this apartment.
///
/// # Safety
/// `object` is an interface pointer.
unsafe fn stub_of(object: *mut c_void) -> Option<u64> {
    let home = apartment::home()?;
    // SAFETY: the caller's contract.
    let unknown = unsafe { Com::ask(object, &IID_IUNKNOWN).ok()? };
    let address = unknown.raw() as usize;
    let number = STUBS.lock().list.iter().find(|s| s.object == address && s.home == home).map(|s| s.number);
    number
}

/// CoDisconnectContext: only for a context that a proxy can be in.
#[unsafe(no_mangle)]
pub extern "system" fn CoDisconnectContext(_ms: u32) -> i32 {
    if apartment::home().is_none() { RPC_E_NO_CONTEXT } else { CO_E_NOT_SUPPORTED }
}

/// CoIsHandlerConnected: an object that is no proxy always is.
#[unsafe(no_mangle)]
pub extern "system" fn CoIsHandlerConnected(object: *mut c_void) -> i32 {
    i32::from(!object.is_null())
}

// --------------------------------------------------------- proxies ----

/// CoRegisterPSClsid's: interface, and the class of its proxies.
static PROXIES: Lock<Vec<(Guid, Guid)>> = Lock::new(Vec::new());

/// The interfaces of COM and OLE that Windows itself has proxies for, by the
/// first number of their GUIDs (the rest is always the same), and that of
/// the proxies' class.
const KNOWN_PROXIES: &[(RangeInclusive<u32>, u32)] = &[
    (0x1..=0x1, 0x320),
    (0xA..=0x10, 0x320),
    (0x12..=0x12, 0x320),
    (0x22..=0x22, 0x320),
    (0x26..=0x26, 0x320),
    (0x30..=0x30, 0x320),
    (0x35..=0x38, 0x320),
    (0x100..=0x105, 0x320),
    (0x109..=0x10F, 0x320),
    (0x112..=0x11E, 0x320),
    (0x122..=0x122, 0x320),
    (0x125..=0x12A, 0x320),
    (0x131..=0x132, 0x320),
    (0x134..=0x136, 0x320),
    (0x138..=0x13C, 0x320),
    (0x140..=0x143, 0x320),
    (0x160..=0x160, 0x320),
    (0x1A0..=0x1A0, 0x320),
    (0x2_0400..=0x2_0400, 0x2_0420),
    (0x2_0401..=0x2_0401, 0x2_0422),
    (0x2_0402..=0x2_0402, 0x2_0423),
    (0x2_0403..=0x2_0403, 0x2_0425),
    (0x2_0404..=0x2_0404, 0x2_0421),
    (0x2_0411..=0x2_0412, 0x2_0420),
];

fn known_proxy(iid: &Guid) -> Option<Guid> {
    if (Guid { a: 0, ..*iid }) != IID_IUNKNOWN {
        return None;
    }
    KNOWN_PROXIES.iter().find(|(ids, _)| ids.contains(&iid.a)).map(|(_, a)| Guid { a: *a, ..*iid })
}

/// The class of an interface's proxies.
fn proxy_class(iid: &Guid) -> Option<Guid> {
    let registered = PROXIES.lock().iter().find(|(i, _)| i == iid).map(|(_, class)| *class);
    registered.or_else(|| known_proxy(iid)).or_else(|| registered_proxy(iid))
}

/// Whether Windows could marshal the interface: it has a proxy class, which
/// must be there if it is not Windows's own.
pub fn has_proxy(iid: &Guid) -> Result<(), i32> {
    let class = proxy_class(iid).ok_or(REGDB_E_IIDNOTREG)?;
    if known_proxy(iid) == Some(class) {
        return Ok(());
    }
    const CLSCTX_INPROC_SERVER: u32 = 1;
    let mut out = null_mut();
    // SAFETY: GUIDs and a pointer of this function's, and what it gives.
    unsafe {
        let status = CoGetClassObject(&class, CLSCTX_INPROC_SERVER, null_mut(), &IID_IPSFACTORYBUFFER, &mut out);
        drop(Com::own(out));
        if status < 0 { Err(status) } else { Ok(()) }
    }
}

/// CoGetPSClsid.
///
/// # Safety
/// `iid` points to a GUID; `class` is null or takes one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetPSClsid(iid: *const Guid, class: *mut Guid) -> i32 {
    if apartment::home().is_none() {
        return CO_E_NOTINITIALIZED;
    }
    if iid.is_null() || class.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        let found = proxy_class(&*iid);
        class.write(found.unwrap_or(IID_NULL));
        if found.is_some() { S_OK } else { REGDB_E_IIDNOTREG }
    }
}

/// CoRegisterPSClsid: until the last CoUninitialize of the process.
///
/// # Safety
/// `iid` and `class` point to GUIDs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoRegisterPSClsid(iid: *const Guid, class: *const Guid) -> i32 {
    if apartment::home().is_none() {
        return CO_E_NOTINITIALIZED;
    }
    if iid.is_null() || class.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    let (iid, class) = unsafe { (*iid, *class) };
    let mut proxies = PROXIES.lock();
    proxies.retain(|(i, _)| *i != iid);
    proxies.push((iid, class));
    S_OK
}

/// CoAllowUnmarshalerCLSID: no unmarshaler is forbidden.
#[unsafe(no_mangle)]
pub extern "system" fn CoAllowUnmarshalerCLSID(_class: *const Guid) -> i32 {
    if apartment::home().is_none() { CO_E_NOTINITIALIZED } else { S_OK }
}

/// CoRegisterSurrogate has been called, however it went.
static SURROGATE: AtomicBool = AtomicBool::new(false);

/// CoRegisterSurrogate: kept, and never asked: nobody starts OpOS's
/// processes to serve classes.
///
/// # Safety
/// `surrogate` is null or an ISurrogate.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoRegisterSurrogate(surrogate: *mut c_void) -> i32 {
    static KEPT: Lock<Option<Com>> = Lock::new(None);
    SURROGATE.store(true, Ordering::Relaxed);
    if apartment::home().is_none() {
        return CO_E_NOTINITIALIZED;
    }
    // SAFETY: the caller's contract.
    let Some(new) = (unsafe { Com::share(surrogate) }) else { return E_INVALIDARG };
    let old = KEPT.lock().replace(new);
    drop(old);
    S_OK
}
