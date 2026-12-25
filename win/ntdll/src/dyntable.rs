//! Unwind information of code that no image holds, which a program made
//! itself (just-in-time compilers): `RtlAddFunctionTable`, the growable
//! tables and `RtlInstallFunctionTableCallback`.
//!
//! Measured on Windows (k32dynfn.c): the images' own tables come first; a
//! table need not be sorted; one that was added twice has to be deleted
//! twice; and the image base is told only when an entry was found.
//!
//! The lock is never held while a program's table is read or its callback is
//! called: either may fault, and handling that looks here again.

use crate::sync::SrwLock;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_rtl::unwind::{self, Function, Image, Memory};

const STATUS_SUCCESS: i32 = 0;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
/// The bits that mark a callback's identifier.
const CALLBACK_MARK: u64 = 3;
/// The `id` of a growable table, which is deleted by its number.
const NO_ID: u64 = u64::MAX;

/// PGET_RUNTIME_FUNCTION_CALLBACK: the entry of an address, or null.
type Callback = unsafe extern "system" fn(u64, usize) -> usize;

#[derive(Clone, Copy)]
enum Source {
    /// Entries at `table`, in the order of their addresses or not.
    Entries { table: u64, count: u32, sorted: bool },
    Callback { call: Callback, context: usize },
}

#[derive(Clone, Copy)]
struct Table {
    /// Later tables have higher numbers.
    number: u64,
    /// What it is deleted by: the table's address or the identifier.
    id: u64,
    base: u64,
    /// The addresses it covers.
    from: u64,
    to: u64,
    source: Source,
}

struct Tables {
    lock: SrwLock,
    list: UnsafeCell<Vec<Table>>,
}

// SAFETY: `list` is only touched with `lock` held.
unsafe impl Sync for Tables {}

static TABLES: Tables = Tables { lock: SrwLock::new(), list: UnsafeCell::new(Vec::new()) };
/// How many tables there are, so that most lookups need no lock.
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Calls `f` with the list, locked.
fn with<R>(f: impl FnOnce(&mut Vec<Table>) -> R) -> R {
    TABLES.lock.exclusive();
    // SAFETY: the lock is held.
    let list = unsafe { &mut *TABLES.list.get() };
    let r = f(list);
    COUNT.store(list.len(), Ordering::Release);
    TABLES.lock.release_exclusive();
    r
}

/// Adds a table; its number.
fn add(id: u64, base: u64, from: u64, to: u64, source: Source) -> u64 {
    with(|list| {
        let number = list.last().map_or(0, |t| t.number) + 1;
        list.push(Table { number, id, base, from, to, source });
        number
    })
}

/// The entry of `pc` in the program's tables: its address and the base its
/// numbers count from.
pub fn lookup(m: &dyn Memory, pc: u64) -> Option<(u64, u64)> {
    if COUNT.load(Ordering::Acquire) == 0 {
        return None;
    }
    let mut after = 0;
    loop {
        let t = with(|list| list.iter().find(|t| t.number > after && (t.from..t.to).contains(&pc)).copied())?;
        if let Some(entry) = entry_of(m, &t, pc) {
            return Some((entry, t.base));
        }
        after = t.number;
    }
}

fn entry_of(m: &dyn Memory, t: &Table, pc: u64) -> Option<u64> {
    match t.source {
        // SAFETY: the program's callback, with the context it gave.
        Source::Callback { call, context } => Some(unsafe { call(pc, context) } as u64).filter(|&e| e != 0),
        Source::Entries { table, count, sorted: true } => unwind::lookup_entry(m, &Image { base: t.base, size: u32::MAX, table, count }, pc),
        Source::Entries { table, count, sorted: false } => {
            let rva = u32::try_from(pc.checked_sub(t.base)?).ok()?;
            let i = entries(table, count).position(|f| (f.begin..f.end).contains(&rva))?;
            Some(table + (i * size_of::<Function>()) as u64)
        }
    }
}

/// The entries of a table that the program says has `count`.
fn entries(table: u64, count: u32) -> impl Iterator<Item = Function> {
    // SAFETY: the caller's table.
    (0..count as usize).map(move |i| unsafe { (table as *const Function).add(i).read_unaligned() })
}

/// # Safety
/// `table` has `count` entries, and stays until it is deleted.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddFunctionTable(table: *const Function, count: u32, base: u64) -> u8 {
    let table = table as u64;
    let from = entries(table, count).map(|f| f.begin).min().unwrap_or(0);
    let to = entries(table, count).map(|f| f.end).max().unwrap_or(0);
    let sorted = entries(table, count).is_sorted_by_key(|f| f.begin);
    add(table, base, base + u64::from(from), base + u64::from(to), Source::Entries { table, count, sorted });
    1
}

/// The callback is asked for each address in the `length` bytes at `base`.
/// The name of a library for debuggers is not kept.
#[unsafe(no_mangle)]
pub extern "system" fn RtlInstallFunctionTableCallback(id: u64, base: u64, length: u32, call: Option<Callback>, context: usize, _debugger_library: *const u16) -> u8 {
    let Some(call) = call.filter(|_| id & CALLBACK_MARK == CALLBACK_MARK) else { return 0 };
    add(id, base, base, base + u64::from(length), Source::Callback { call, context });
    1
}

/// Deletes the table at this address, or the callback with this identifier.
#[unsafe(no_mangle)]
pub extern "system" fn RtlDeleteFunctionTable(id: u64) -> u8 {
    u8::from(delete(|t| t.id == id))
}

fn delete(which: impl Fn(&Table) -> bool) -> bool {
    with(|list| list.iter().position(which).map(|i| list.remove(i))).is_some()
}

/// A table that may get more entries, up to `most`; `*out` names it.
///
/// # Safety
/// `out` is writable; `table` has room for `most` entries, of which `count`
/// are there, sorted, and stays until it is deleted.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddGrowableFunctionTable(out: *mut u64, table: *const Function, count: u32, most: u32, from: u64, to: u64) -> i32 {
    if count > most || from >= to {
        return STATUS_INVALID_PARAMETER;
    }
    let table = table as u64;
    let number = add(NO_ID, from, from, to, Source::Entries { table, count, sorted: true });
    // SAFETY: the caller's contract.
    unsafe { out.write(number) };
    STATUS_SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGrowFunctionTable(number: u64, new_count: u32) {
    with(|list| {
        if let Some(Table { source: Source::Entries { count, .. }, .. }) = list.iter_mut().find(|t| t.number == number) {
            *count = new_count.max(*count);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDeleteGrowableFunctionTable(number: u64) {
    delete(|t| t.number == number);
}
