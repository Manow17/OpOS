//! A request, and what a redirect makes of it.

use crate::errors::*;
use crate::fields::Fields;
use crate::talk::{Message, Server, UNKNOWN};
use crate::url::{self, Style};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone)]
pub struct Ask {
    /// For HTTPS.
    pub secure: bool,
    pub to: Server,
    pub verb: String,
    /// `HTTP/1.1`.
    pub version: String,
    /// The path and the query, escaped.
    pub target: String,
    pub fields: Fields,
    /// The body, or its beginning.
    pub body: Vec<u8>,
    /// The whole body's length.
    pub length: u64,
    /// The Authorization the program chose for this server, for no other.
    pub login: Option<String>,
}

/// Bytes of a header as text: a character each, as they always have.
pub fn latin(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

impl Ask {
    /// The host, and the port unless it is the scheme's own: a Host field.
    pub fn host(&self) -> String {
        let usual = if self.secure { 443 } else { 80 };
        if self.to.port == usual { self.to.host.clone() } else { format!("{}:{}", self.to.host, self.to.port) }
    }

    pub fn address(&self) -> String {
        format!("{}://{}{}", if self.secure { "https" } else { "http" }, self.host(), self.target)
    }

    /// The server to talk to. HTTPS is refused: there is no TLS, and what
    /// was to be protected must not go out in the open.
    pub fn server(&self) -> Result<Server, u32> {
        if self.secure { Err(SECURE_CHANNEL_ERROR) } else { Ok(self.to.clone()) }
    }

    /// Whether an answer sends the client elsewhere when it has a Location.
    pub fn redirects(status: u16) -> bool {
        matches!(status, 301 | 302 | 303 | 307 | 308)
    }

    /// Follows an answer of this status to `location`, a character for each
    /// byte (RFC 9110 section 15.4): the request that is to be sent next.
    ///
    /// ERROR_WINHTTP_RESEND_REQUEST if the program gave a part of the body
    /// that would have to be sent again. The request leads to the new place
    /// then as well, without what was meant for the old one, so that sending
    /// it once more goes there (measured with whsend.c). After any other
    /// error it is as before.
    pub fn follow(&mut self, status: u16, location: &str) -> Result<(), u32> {
        let mut text = String::new();
        for c in location.split('#').next().unwrap_or_default().chars() {
            if c.is_ascii() {
                text.push(c);
            } else {
                text.push_str(&format!("%{:02X}", u32::from(c)));
            }
        }
        // A scheme comes before the first slash or question mark.
        let whole = if text.find(':').is_some_and(|colon| colon < text.find(['/', '?']).unwrap_or(text.len())) {
            Some(text.clone())
        } else {
            text.starts_with("//").then(|| format!("{}:{text}", if self.secure { "https" } else { "http" }))
        };
        let escape = |text: &str| url::escape(&text.encode_utf16().collect::<Vec<u16>>(), Style::Target);
        let (secure, to, target) = match whole {
            Some(whole) => {
                let whole: Vec<u16> = whole.encode_utf16().collect();
                let parts = url::split(&whole)?;
                if parts.kind == url::FTP {
                    return Err(UNRECOGNIZED_SCHEME);
                }
                let host = String::from_utf16(parts.host).ok().filter(|h| url::is_host(h)).ok_or(INVALID_URL)?;
                let target = url::escape(&[parts.path, parts.extra].concat(), Style::Target);
                (parts.kind == url::HTTPS, Server { host, port: parts.port }, if target.starts_with('/') { target } else { format!("/{target}") })
            }
            None => {
                let more = escape(&text);
                let path = self.target.split('?').next().unwrap_or("/");
                let target = if more.starts_with('/') {
                    more
                } else if more.is_empty() {
                    self.target.clone()
                } else if more.starts_with('?') {
                    format!("{path}{more}")
                } else {
                    format!("{}/{more}", &path[..path.rfind('/').unwrap_or(0)])
                };
                (self.secure, self.to.clone(), target)
            }
        };
        if to != self.to || secure != self.secure {
            // Meant for the server it was given for.
            self.login = None;
            for name in ["Host", "Authorization", "Cookie"] {
                self.fields.remove(name);
            }
        }
        (self.secure, self.to, self.target) = (secure, to, target);
        let keeps = matches!(status, 307 | 308) || matches!(self.verb.as_str(), "GET" | "HEAD");
        if !keeps {
            self.verb = "GET".to_string();
            self.body = Vec::new();
            self.length = 0;
            for name in ["Content-Type", "Content-Length", "Transfer-Encoding"] {
                self.fields.remove(name);
            }
        } else if self.length > self.body.len() as u64 || self.fields.get("Transfer-Encoding").is_some() {
            // The program gave the rest in parts, which are gone.
            return Err(RESEND_REQUEST);
        }
        Ok(())
    }

    /// How much of the body is still to come, by what the request's own head
    /// says; [`UNKNOWN`] if that is not what the program announced, or if the
    /// program frames the body itself.
    pub fn owed(&self) -> u64 {
        let length = format!("{}", self.length);
        let other = |(name, value): (&str, &str)| name.eq_ignore_ascii_case("Transfer-Encoding") || name.eq_ignore_ascii_case("Content-Length") && value != length;
        if self.fields.iter().any(other) { UNKNOWN } else { self.length.saturating_sub(self.body.len() as u64) }
    }

    /// The request as it is sent: `bytes`, its head and the beginning of its
    /// body.
    pub fn message(&self, bytes: Vec<u8>) -> Message {
        Message { bytes, owed: self.owed(), again: self.repeats(), to_head: self.verb == "HEAD" }
    }

    /// Whether asking twice does no more than asking once.
    pub fn repeats(&self) -> bool {
        matches!(self.verb.as_str(), "GET" | "HEAD" | "OPTIONS" | "PUT" | "DELETE") && self.length == self.body.len() as u64 && self.fields.get("Transfer-Encoding").is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(verb: &str) -> Ask {
        let mut fields = Fields::new();
        for name in ["Authorization", "Content-Type", "X"] {
            fields.push(name, "1");
        }
        Ask { secure: false, to: Server { host: "h".into(), port: 80 }, verb: verb.into(), version: "HTTP/1.1".into(), target: "/a/b?c".into(), fields, body: b"body".to_vec(), length: 4, login: Some("me".into()) }
    }

    #[test]
    fn where_redirects_lead() {
        for (to, at) in [("/x y#z", "http://h/x%20y"), ("x", "http://h/a/x"), ("?q", "http://h/a/b?q"), ("", "http://h/a/b?c"), ("//i:81", "http://i:81/"), ("HTTP://i?r", "http://i/?r"), ("https://h/s", "https://h/s"), ("x?a=b:c/d", "http://h/a/x?a=b:c/d")] {
            let mut a = ask("GET");
            a.follow(302, to).unwrap();
            assert_eq!(a.address(), at, "{to}");
        }
        assert_eq!(ask("GET").follow(302, "ftp://h/"), Err(UNRECOGNIZED_SCHEME));
        assert_eq!(ask("GET").follow(302, "mailto:x"), Err(UNRECOGNIZED_SCHEME));
        assert_eq!(ask("GET").follow(302, "http:///"), Err(INVALID_URL));
        for bad in ["http://a b/", "http://a\tb/", "//a\\b/", "http://i:99999/"] {
            let mut a = ask("GET");
            assert_eq!(a.follow(302, bad), Err(INVALID_URL), "{bad}");
            assert_eq!((a.address().as_str(), a.login.is_some()), ("http://h/a/b?c", true));
        }
    }

    #[test]
    fn letters_beyond_ascii_are_escaped() {
        // The two bytes of an accented letter in UTF-8.
        for (to, at) in [("/\u{c3}\u{a9}?\u{c3}\u{a9}", "http://h/%C3%A9?%C3%A9"), ("http://i/\u{c3}\u{a9}", "http://i/%C3%A9")] {
            let mut a = ask("GET");
            a.follow(302, to).unwrap();
            assert_eq!(a.address(), at);
        }
    }

    #[test]
    fn a_login_stays_with_its_server() {
        for (to, stays) in [("/x", true), ("http://h/", true), ("http://h:81/", false), ("http://evil/", false), ("https://h/", false)] {
            for length in [4, 9] {
                let mut a = ask("POST");
                a.length = length;
                assert_eq!(a.follow(307, to).err(), (length == 9).then_some(RESEND_REQUEST));
                assert_eq!((a.login.is_some(), a.fields.get("Authorization").is_some()), (stays, stays), "{to}");
            }
        }
    }

    #[test]
    fn what_is_owed() {
        let mut a = ask("POST");
        assert_eq!(a.owed(), 0);
        a.length = 9;
        assert_eq!(a.owed(), 5);
        a.fields.push("content-length", "9");
        assert_eq!(a.owed(), 5);
        a.fields.push("Content-Length", "4");
        assert_eq!(a.owed(), UNKNOWN);
        let mut a = ask("POST");
        a.fields.push("Transfer-Encoding", "chunked");
        assert_eq!(a.owed(), UNKNOWN);
    }

    #[test]
    fn what_goes_along() {
        let mut a = ask("POST");
        a.follow(302, "/x").unwrap();
        assert_eq!((a.verb.as_str(), a.body.len(), a.fields.lines("", "|").as_str()), ("GET", 0, "|Authorization: 1|X: 1||"));
        let mut a = ask("POST");
        a.follow(307, "http://other/").unwrap();
        assert_eq!((a.verb.as_str(), a.body.len(), a.fields.lines("", "|").as_str()), ("POST", 4, "|Content-Type: 1|X: 1||"));
        let mut a = ask("POST");
        a.length = 9;
        assert!(!a.repeats());
        assert_eq!(a.follow(308, "/"), Err(RESEND_REQUEST));
        let mut a = ask("GET");
        assert!(a.repeats() && !ask("POST").repeats());
        a.follow(301, "https://h/").unwrap();
        assert_eq!(a.server().err(), Some(SECURE_CHANNEL_ERROR));
    }
}
