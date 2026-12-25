//! The object manager's directories, for programs that look into them:
//!
//! ```text
//! \
//!   BaseNamedObjects   the named objects (`names`), Local and Global
//!   Device             the devices and volumes
//!   GLOBAL??           the DOS devices, links to those; also `\??`
//!   DosDevices         a link to `\??`
//!   REGISTRY
//! ```
//!
//! They only tell what there is: files and named objects are opened by their
//! own services, which know these names themselves. Nothing can be added.
//! Names are compared without case, as Windows does whatever is asked.

use super::names;
use crate::ntstatus::*;
use alloc::borrow::ToOwned;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Directory {
    Root,
    Names,
    Devices,
    Dos,
}

/// What a name in a directory stands for.
#[derive(Clone)]
pub enum Item {
    Directory(Directory),
    /// Another name.
    Link(Arc<str>),
    /// An object of the kind named so, which is not opened here.
    Other(&'static str),
}

impl Item {
    /// The name of its kind.
    pub fn kind(&self) -> &'static str {
        match self {
            Item::Directory(_) => "Directory",
            Item::Link(_) => "SymbolicLink",
            Item::Other(kind) => kind,
        }
    }
}

const NAMES: &str = "\\BaseNamedObjects";
/// The devices without a letter that programs know, and their DOS names.
const DEVICES: [(&str, Option<&str>); 7] =
    [("Null", Some("NUL")), ("NamedPipe", Some("PIPE")), ("ConDrv", None), ("Afd", None), ("Audio", None), ("Pads", None), ("Gpu", None)];

fn link(target: &str) -> Item {
    Item::Link(target.into())
}

/// The letters of the volumes, each with its volume's name.
fn volumes() -> impl Iterator<Item = (char, String)> {
    let letters: Vec<char> = crate::fs::volumes().iter().filter_map(|v| v.letter).collect();
    letters.into_iter().map(|l| (l, alloc::format!("HarddiskVolume{}", l as u32 - 'A' as u32 + 1)))
}

impl Directory {
    /// What is in it after the first `skip`, until the names of named objects
    /// have `most` bytes (programs make as many as they like); and whether
    /// there is more.
    pub fn list(self, skip: usize, most: usize) -> (Vec<(String, Item)>, bool) {
        let mut items = self.known();
        let known = items.len();
        items.drain(..skip.min(known));
        if self != Directory::Names {
            return (items, false);
        }
        let (named, more) = names::list(skip.saturating_sub(known), most);
        items.extend(named.into_iter().map(|(name, kind)| (name, Item::Other(kind))));
        (items, more)
    }

    /// What is always in it.
    fn known(self) -> Vec<(String, Item)> {
        let named = |list: &[(&str, Item)]| -> Vec<(String, Item)> { list.iter().map(|(name, item)| ((*name).to_owned(), item.clone())).collect() };
        match self {
            Directory::Root => named(&[
                ("BaseNamedObjects", Item::Directory(Directory::Names)),
                ("Device", Item::Directory(Directory::Devices)),
                ("GLOBAL??", Item::Directory(Directory::Dos)),
                ("DosDevices", link("\\??")),
                ("REGISTRY", Item::Other("Key")),
            ]),
            Directory::Names => named(&[("Local", link(NAMES)), ("Global", link(NAMES))]),
            Directory::Devices => {
                let devices = DEVICES.iter().map(|(name, _)| (*name).to_owned());
                devices.chain(volumes().map(|(_, name)| name)).map(|name| (name, Item::Other("Device"))).collect()
            }
            Directory::Dos => {
                let to = |name: &str| link(&alloc::format!("\\Device\\{name}"));
                let mut items: Vec<_> = volumes().map(|(letter, name)| (alloc::format!("{letter}:"), to(&name))).collect();
                items.extend(DEVICES.iter().filter_map(|(name, dos)| dos.map(|dos| (dos.to_owned(), to(name)))));
                items.push(("CON".to_owned(), link("\\Device\\ConDrv\\Console")));
                items
            }
        }
    }

    fn find(self, name: &str) -> Option<Item> {
        if self == Directory::Root && name == "??" {
            return Some(Item::Directory(Directory::Dos));
        }
        let known = self.known().into_iter().find(|(n, _)| names::same_name(n, name, true)).map(|(_, item)| item);
        known.or_else(|| names::kind_name(name).filter(|_| self == Directory::Names).map(Item::Other))
    }
}

/// What `path` stands for, from `from` or, if it begins with a backslash and
/// there is no `from`, from the root. A link at its end is `follow`ed or
/// given itself.
pub fn find(from: Option<Directory>, path: &str, follow: bool) -> Result<Item, NtStatus> {
    /// Links lead at most this far.
    const LONGEST: u32 = 32;
    let mut at = from.unwrap_or(Directory::Root);
    let mut rest = match (from, path.strip_prefix('\\')) {
        (None, Some(rest)) => rest.to_owned(),
        (Some(_), None) => path.to_owned(),
        _ => return Err(OBJECT_PATH_SYNTAX_BAD),
    };
    for _ in 0..LONGEST {
        if rest.is_empty() {
            return Ok(Item::Directory(at));
        }
        let (name, tail) = match rest.split_once('\\') {
            Some((name, tail)) => (name, Some(tail)),
            None => (rest.as_str(), None),
        };
        if name.is_empty() || tail == Some("") {
            return Err(OBJECT_NAME_INVALID);
        }
        let item = at.find(name).ok_or(if tail.is_some() { OBJECT_PATH_NOT_FOUND } else { OBJECT_NAME_NOT_FOUND })?;
        rest = match (item, tail) {
            (Item::Link(target), _) if follow || tail.is_some() => {
                at = Directory::Root;
                let target = target.trim_start_matches('\\');
                tail.map_or_else(|| target.to_owned(), |tail| alloc::format!("{target}\\{tail}"))
            }
            (Item::Directory(d), Some(tail)) => {
                at = d;
                tail.to_owned()
            }
            // Names within a device are the device's.
            (Item::Other(_), Some(_)) => return Err(OBJECT_TYPE_MISMATCH),
            (item, _) => return Ok(item),
        };
    }
    Err(OBJECT_NAME_NOT_FOUND)
}
