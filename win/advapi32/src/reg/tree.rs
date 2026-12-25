//! `RegCopyTree`.

use super::*;

/// A key's values and subkeys.
struct Tree {
    /// Name, type and data.
    values: Vec<(Vec<u16>, u32, Vec<u8>)>,
    /// Name, class and what is in it.
    keys: Vec<(Vec<u16>, Vec<u16>, Tree)>,
}

impl Tree {
    /// All of it is read before anything is written: the target may lie in
    /// the source, whose copy would else have no end.
    fn read(from: usize) -> Result<Tree, u32> {
        let mut tree = Tree { values: Vec::new(), keys: Vec::new() };
        while let Some(value) = more(enum_value(from, tree.values.len() as u32))? {
            tree.values.push(value);
        }
        while let Some((name, class, _)) = more(enum_key(from, tree.keys.len() as u32))? {
            let sub = Tree::read(Sub::open(from, &name, KEY_READ)?.handle)?;
            tree.keys.push((name, class, sub));
        }
        Ok(tree)
    }

    fn write(&self, to: usize) -> Result<(), u32> {
        for (name, kind, data) in &self.values {
            let e = set_value(to, name, *kind, data.as_ptr(), data.len() as u32);
            if e != ERROR_SUCCESS {
                return Err(e);
            }
        }
        for (name, class, sub) in &self.keys {
            let (handle, _) = nt_create(to, name, class, 0, KEY_ALL_ACCESS, false).map_err(err)?;
            sub.write(Sub { handle, owned: true }.handle)?;
        }
        Ok(())
    }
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
        Tree::read(source.handle)?.write(real(to)?)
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
