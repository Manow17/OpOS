//! Manifests: what a program's (its RT_MANIFEST resource 1) says about the
//! systems it knows, and whether one can make an activation context.
//!
//! Windows tells a program the version of the newest system that a
//! `supportedOS` element of its manifest names. Measured on Windows 11: the
//! GUID's case, the order of the elements, the kind of quotes and a namespace
//! prefix do not matter, and comments do not count. Windows does not start a
//! program whose manifest is not well-formed; here such a manifest names
//! whatever can be read of it. The namespace itself is not looked at.

use alloc::borrow::Cow;

/// The newest system a program says it knows.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Known {
    /// Windows 8 or older, or none.
    Windows8,
    Windows81,
    Windows10,
}

const SYSTEMS: [(&[u8], Known); 2] =
    [(b"{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}", Known::Windows10), (b"{1f676c76-80e1-4239-95bb-83d0f6d0da78}", Known::Windows81)];

/// The newest system `manifest` names.
pub fn newest_known(manifest: &[u8]) -> Known {
    Tags(&narrow(manifest)).map(system_of).max().unwrap_or(Known::Windows8)
}

/// Whether `manifest` describes an assembly that is here whole: Windows
/// wants its root to be `assembly`, of version 1.0 and in the namespace of
/// the first version, and to have the assemblies it depends on. Of those
/// only the common controls are taken to be here, which are the ones without
/// versions in OpOS.
pub fn is_whole(manifest: &[u8]) -> bool {
    let text = narrow(manifest);
    let mut tags = Tags(&text).filter(|t| !t.starts_with(b"?") && !t.starts_with(b"!"));
    let Some(root) = tags.next() else { return false };
    let (name, attributes) = split(root);
    let is = |key: &[u8], value: &[u8]| attribute(attributes, key) == Some(value);
    if name != b"assembly" || !is(b"xmlns", b"urn:schemas-microsoft-com:asm.v1") || !is(b"manifestVersion", b"1.0") {
        return false;
    }
    let (mut last, mut dependent) = (root, false);
    for tag in tags {
        let (name, attributes) = split(tag);
        match local(name) {
            b"dependentAssembly" => dependent = !name.starts_with(b"/"),
            b"assemblyIdentity" if dependent && attribute(attributes, b"name") != Some(b"Microsoft.Windows.Common-Controls") => return false,
            _ => {}
        }
        last = tag;
    }
    root.ends_with(b"/") || last.trim_ascii() == b"/assembly"
}

/// The tags of a text, without their angle brackets; comments are left out.
struct Tags<'a>(&'a [u8]);

impl<'a> Iterator for Tags<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        loop {
            let rest = &self.0[self.0.iter().position(|&c| c == b'<')? + 1..];
            if let Some(comment) = rest.strip_prefix(b"!--") {
                let end = comment.windows(3).position(|w| w == b"-->").unwrap_or(comment.len());
                self.0 = &comment[end..];
                continue;
            }
            let (tag, tail) = rest.split_at(rest.iter().position(|&c| c == b'>').unwrap_or(rest.len()));
            self.0 = tail;
            return Some(tag);
        }
    }
}

/// A tag's name and its attributes.
fn split(tag: &[u8]) -> (&[u8], &[u8]) {
    tag.split_at(tag.iter().position(|c| c.is_ascii_whitespace()).unwrap_or(tag.len()))
}

/// A tag's name without its namespace's prefix and the slash of an end.
fn local(name: &[u8]) -> &[u8] {
    name.rsplit(|&c| c == b':' || c == b'/').next().unwrap_or(name)
}

/// The text one byte a character: UTF-8 as it is, UTF-16 (which begins with
/// its mark) without what is not ASCII, as nothing looked for is.
fn narrow(text: &[u8]) -> Cow<'_, [u8]> {
    match text.strip_prefix(&[0xFF, 0xFE]) {
        Some(wide) => wide.as_chunks::<2>().0.iter().map(|&[low, high]| if high == 0 { low } else { b'?' }).collect(),
        None => Cow::Borrowed(text),
    }
}

/// The system that `tag` (an element's, without the angle brackets) names.
fn system_of(tag: &[u8]) -> Known {
    let (name, attributes) = split(tag);
    if name.rsplit(|&c| c == b':').next() != Some(&b"supportedOS"[..]) {
        return Known::Windows8;
    }
    let id = attribute(attributes, b"Id").unwrap_or_default();
    SYSTEMS.iter().find(|(guid, _)| guid.eq_ignore_ascii_case(id)).map_or(Known::Windows8, |&(_, known)| known)
}

/// The value of attribute `name` in `rest`, an element's attributes.
fn attribute<'a>(mut rest: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    loop {
        let equals = rest.iter().position(|&c| c == b'=')?;
        let key = rest[..equals].trim_ascii();
        let (quote, value) = rest[equals + 1..].trim_ascii_start().split_first()?;
        let end = value.iter().position(|c| c == quote)?;
        if key == name {
            return Some(&value[..end]);
        }
        rest = &value[end + 1..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;

    const W10: &str = "{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}";
    const W81: &str = "{1f676c76-80e1-4239-95bb-83d0f6d0da78}";
    const W7: &str = "{35138b9a-5d96-4fbd-8e2d-a2440225f93a}";

    fn os(id: &str) -> String {
        format!("<supportedOS Id=\"{id}\"/>")
    }

    fn manifest(systems: &str) -> String {
        format!("<?xml version=\"1.0\"?>\n<assembly manifestVersion=\"1.0\"><compatibility><application>\n{systems}\n</application></compatibility></assembly>")
    }

    fn known(systems: &str) -> Known {
        newest_known(manifest(systems).as_bytes())
    }

    /// As measured on Windows 11.
    #[test]
    fn as_windows() {
        assert_eq!(known(""), Known::Windows8);
        assert_eq!(known(&os(W7)), Known::Windows8);
        assert_eq!(known(&os(W81)), Known::Windows81);
        assert_eq!(known(&os(W10)), Known::Windows10);
        assert_eq!(known(&(os(W10) + &os(W81))), Known::Windows10);
        assert_eq!(known(&(os(W81) + &os(W10))), Known::Windows10);
        assert_eq!(known(&os(&W10.to_uppercase())), Known::Windows10);
        assert_eq!(known(&format!("<supportedOS Id='{W10}'/>")), Known::Windows10);
        assert_eq!(known(&format!("<supportedOS\r\n  Id = \"{W10}\"  ></supportedOS>")), Known::Windows10);
        assert_eq!(known(&format!("<c:supportedOS Id=\"{W10}\"/>")), Known::Windows10);
        assert_eq!(known(&format!("<!-- {} -->", os(W10))), Known::Windows8);
        assert_eq!(known(&format!("<!-- > --><!-- {} -->{}", os(W10), os(W81))), Known::Windows81);
    }

    #[test]
    fn elsewhere() {
        assert_eq!(known(W10), Known::Windows8);
        assert_eq!(known(&format!("<supported Id=\"{W10}\"/><supportedOSes Id=\"{W10}\"/>")), Known::Windows8);
        assert_eq!(known(&format!("<supportedOS Name=\"Id\" Other=\"{W10}\"/>")), Known::Windows8);
        assert_eq!(known(&format!("<supportedOS Name=\"a=b\" Id=\"{W10}\"/>")), Known::Windows10);
    }

    #[test]
    fn wide() {
        let text = manifest(&(String::from("<!-- \u{20AC} -->") + &os(W10)));
        let bytes: Vec<u8> = "\u{FEFF}".encode_utf16().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        assert_eq!(newest_known(&bytes), Known::Windows10);
        assert_eq!(newest_known(&bytes[..bytes.len() - 1]), Known::Windows10);
    }

    /// As CreateActCtx took and refused them.
    #[test]
    fn whole() {
        const ROOT: &str = "<assembly xmlns='urn:schemas-microsoft-com:asm.v1' manifestVersion='1.0'>";
        let on = |name: &str| format!("<?xml version='1.0'?>{ROOT}<dependency><dependentAssembly><assemblyIdentity type='win32' name='{name}' version='6.0.0.0'/></dependentAssembly></dependency></assembly>");
        assert!(is_whole(on("Microsoft.Windows.Common-Controls").as_bytes()));
        assert!(!is_whole(on("No.Such").as_bytes()));
        assert!(is_whole(format!("{ROOT}<assemblyIdentity type='win32' name='q' version='1.2.3.4'/></assembly>").as_bytes()));
        assert!(!is_whole(ROOT.as_bytes()));
        for bad in ["", "junk", "<a/>", "<assembly/>", "<assembly xmlns='urn:schemas-microsoft-com:asm.v1'/>"] {
            assert!(!is_whole(bad.as_bytes()), "{bad}");
        }
    }

    /// Nothing that is cut short does harm.
    #[test]
    fn cut() {
        let text = manifest(&format!("<!-- x -->{}", os(W10)));
        for n in 0..text.len() {
            newest_known(&text.as_bytes()[..n]);
        }
        assert_eq!(newest_known(b"<!--"), Known::Windows8);
        assert_eq!(newest_known(b"<supportedOS Id="), Known::Windows8);
        assert_eq!(newest_known(b"<supportedOS Id=\"{8e0f"), Known::Windows8);
    }
}
