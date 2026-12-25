//! Which proxy a program's list names for plain HTTP: `host:80`, or one for
//! each scheme, `http=a:1;https=b:2`.
//!
//! WinHTTP refuses a list with a port that is no number or with anything
//! behind it (measured with whproxy.c). It takes some that name no server
//! either, `:1` or a port over 65535, and then goes to the server directly;
//! here they are refused as well, since a program that names a proxy must
//! not be made to go around it.

use crate::errors::INVALID_PARAMETER;
use crate::talk::Server;
use crate::url::is_host;

/// A host and its port, 80 without one.
fn server(text: &str) -> Result<Server, u32> {
    let (host, port) = match text.rsplit_once(':') {
        // The last colon of an IPv6 address is in its brackets.
        Some((host, port)) if !port.ends_with(']') => (host, port),
        _ => (text, "80"),
    };
    let port = Some(port).filter(|p| p.bytes().all(|b| b.is_ascii_digit())).and_then(|p| p.parse().ok()).filter(|&p| p != 0);
    match port {
        Some(port) if is_host(host) => Ok(Server { host: host.into(), port }),
        _ => Err(INVALID_PARAMETER),
    }
}

/// The proxy for plain HTTP, if there is one in `list`;
/// ERROR_INVALID_PARAMETER if any of them is malformed.
pub fn for_http(list: &str) -> Result<Option<Server>, u32> {
    let mut found = None;
    for one in list.split([';', ' ']).filter(|p| !p.is_empty()) {
        let (scheme, one) = one.split_once('=').map_or((None, one), |(scheme, to)| (Some(scheme), to));
        let (own, one) = one.split_once("://").map_or((None, one), |(own, to)| (Some(own), to));
        let to = server(one)?;
        match scheme.or(own).unwrap_or("http") {
            "" => return Err(INVALID_PARAMETER),
            scheme if scheme.eq_ignore_ascii_case("http") => found = found.or(Some(to)),
            _ => {}
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists() {
        for (list, host, port) in [("h", "h", 80), ("h:81", "h", 81), ("http://h:81", "h", 81), ("https=a:1;HTTP=http://h:81", "h", 81), ("h:1 i:2", "h", 1), ("[::1]", "[::1]", 80), ("[::1]:5", "[::1]", 5), ("h:0081", "h", 81)] {
            let found = for_http(list).unwrap().unwrap();
            assert_eq!((found.host.as_str(), found.port), (host, port), "{list}");
        }
        for none in ["", " ; ", "https=h:1", "socks=h:1", "ftp://h:1"] {
            assert!(for_http(none).unwrap().is_none(), "{none}");
        }
        for bad in ["h:99999", "h:65536", "h:0", "h:", "h:x", "h:-1", "h:+1", "h:1x", "http://h:1/x", "http://h:1/", "h:1#x", "h:1?x", "h\\x", ":1", "http=", "http://", "=h:1", "https=h:x", "http=h:1;https=h:x", "a@h:1", "h\r\nX:1"] {
            assert_eq!(for_http(bad).err(), Some(INVALID_PARAMETER), "{bad}");
        }
    }
}
