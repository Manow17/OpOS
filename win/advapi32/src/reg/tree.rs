//! `RegCopyTree`.

use super::*;

/// Copies the values and subkeys of `from` to `to`.
fn copy(from: usize, to: usize) -> Result<(), u32> {
    let mut index = 0;
    while let Some((name, kind, data)) = more(enum_value(from, index))? {
        let e = set_value(to, &name, kind, data.as_ptr(), data.len() as u32);
        if e != ERROR_SUCCESS {
            return Err(e);
        }
        index += 1;
    }
    // The names first: `to` may lie below `from`, which would never end.
    let mut names = Vec::new();
    while let Some((name, class, _)) = more(enum_key(from, names.len() as u32))? {
        names.push((name, class));
    }
    for (name, class) in names {
        let source = Sub::open(from, &name, KEY_READ)?;
        let (handle, _) = nt_create(to, &name, &class, 0, KEY_ALL_ACCESS, false).map_err(err)?;
        let target = Sub { handle, owned: true };
        copy(source.handle, target.handle)?;
    }
    Ok(())
}

/// An item of an enumeration, or None after the last.
fn more<T>(item: Result<T, u32>) -> Result<Option<T>, u32> {
    match item {
        Err(ERROR_NO_MORE_ITEMS) => Ok(None),
        r => r.map(Some),
    }
}

fn copy_tree(h: Hkey, sub: &[u16], to: Hkey) -> u32 {
    let run = || {
        let source = Sub::open(h, sub, KEY_READ)?;
        copy(source.handle, real(to)?)
    };
    run().err().unwrap_or(ERROR_SUCCESS)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCopyTreeW(h: Hkey, sub: *const u16, to: Hkey) -> u32 {
    // SAFETY: the caller passes a string or null.
    copy_tree(h, unsafe { wstr(sub) }, to)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCopyTreeA(h: Hkey, sub: *const u8, to: Hkey) -> u32 {
    // SAFETY: the caller passes a string or null.
    copy_tree(h, &unsafe { astr(sub) }, to)
}
