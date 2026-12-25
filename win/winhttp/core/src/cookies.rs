//! Cookies (RFC 6265), kept while the session lives.

use crate::date::Date;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// The most that are kept, for one domain, for all, and their size in all;
/// the oldest go first, those of the same domain before others.
const MOST_OF_ONE: usize = 50;
const MOST: usize = 1000;
const MOST_BYTES: usize = 1 << 20;
/// The longest cookie and the longest path that are taken.
const LONGEST: usize = 4096;
const LONGEST_PATH: usize = 1024;
/// The longest Cookie field that is sent; what does not fit stays behind.
const LONGEST_FIELD: usize = 16384;

struct Cookie {
    name: String,
    value: String,
    host: String,
    /// Only for `host` itself, not for the names below it.
    exact: bool,
    path: String,
    secure: bool,
    /// When it ends, as a FILETIME.
    end: Option<u64>,
}

impl Cookie {
    fn size(&self) -> usize {
        size_of::<Cookie>() + self.name.len() + self.value.len() + self.host.len() + self.path.len()
    }
}

#[derive(Default)]
pub struct Jar(Vec<Cookie>);

/// Whether the names below `domain` belong to many: a top domain, or one of
/// the usual second ones of a country, such as `co.uk`. A short rule, not
/// the whole list of them.
fn is_shared(domain: &str) -> bool {
    let labels: Vec<&str> = domain.split('.').collect();
    match labels[..] {
        [_] => true,
        [kind, country] => country.len() == 2 && country.bytes().all(|b| b.is_ascii_alphabetic()) && matches!(kind, "co" | "com" | "net" | "org" | "gov" | "edu" | "ac"),
        _ => false,
    }
}

/// Whether `host` is `domain` or a name below it; an address has none.
fn below(host: &str, domain: &str) -> bool {
    let is_address = host.contains(':') || host.bytes().all(|c| c.is_ascii_digit() || c == b'.');
    host == domain || !is_address && host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.'))
}

/// Whether a cookie for `own` goes with a request for `path`.
fn covers(own: &str, path: &str) -> bool {
    path == own || path.strip_prefix(own).is_some_and(|rest| own.ends_with('/') || rest.starts_with('/'))
}

/// A target without its query.
fn path_of(target: &str) -> &str {
    target.split('?').next().unwrap_or("/")
}

impl Jar {
    pub const fn new() -> Jar {
        Jar(Vec::new())
    }

    /// Takes a Set-Cookie field of an answer from `host` to a request for
    /// `target`. `now` is a FILETIME.
    pub fn set(&mut self, host: &str, target: &str, field: &str, now: u64) {
        let host = host.to_ascii_lowercase();
        let mut parts = field.split(';');
        let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else { return };
        if field.len() > LONGEST || name.trim().is_empty() {
            return;
        }
        let path = path_of(target);
        let folder = &path[..path.rfind('/').unwrap_or(0).max(1).min(path.len())];
        if folder.len() > LONGEST_PATH {
            return;
        }
        let mut c = Cookie { name: name.trim().to_string(), value: value.trim().to_string(), host: host.clone(), exact: true, path: folder.to_string(), secure: false, end: None };
        let mut age = None;
        for part in parts {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            let value = value.trim();
            match key.trim().to_ascii_lowercase().as_str() {
                "domain" if !value.is_empty() => {
                    let domain = value.trim_start_matches('.').to_ascii_lowercase();
                    // Not for another's names. One for a domain that many
                    // share is refused, or for this very host alone.
                    let shared = is_shared(&domain);
                    if !below(&host, &domain) || domain.split('.').any(str::is_empty) || shared && domain != host {
                        return;
                    }
                    c.host = domain;
                    c.exact = shared;
                }
                "path" if value.starts_with('/') => c.path = value.to_string(),
                "secure" => c.secure = true,
                "max-age" => age = value.parse::<i64>().ok(),
                "expires" => c.end = Date::parse(value).map(|d| d.filetime()),
                _ => {}
            }
        }
        if c.path.len() > LONGEST_PATH {
            return;
        }
        if let Some(age) = age {
            c.end = Some(if age <= 0 { 0 } else { now.saturating_add((age as u64).saturating_mul(10_000_000)) });
        }
        self.0.retain(|o| !(o.name == c.name && o.host == c.host && o.path == c.path));
        if c.end.is_none_or(|end| end > now) {
            let of_one = |o: &Cookie| o.host == c.host;
            if self.0.iter().filter(|o| of_one(o)).count() >= MOST_OF_ONE
                && let Some(oldest) = self.0.iter().position(of_one)
            {
                self.0.remove(oldest);
            }
            self.0.push(c);
            while self.0.len() > MOST || self.0.iter().map(Cookie::size).sum::<usize>() > MOST_BYTES {
                self.0.remove(0);
            }
        }
    }

    /// The Cookie field of a request: the longest paths first.
    pub fn get(&self, host: &str, target: &str, secure: bool, now: u64) -> Option<String> {
        let (host, path) = (host.to_ascii_lowercase(), path_of(target));
        let mut fit: Vec<&Cookie> = self.0.iter().filter(|c| (if c.exact { c.host == host } else { below(&host, &c.host) }) && covers(&c.path, path) && (secure || !c.secure) && c.end.is_none_or(|end| end > now)).collect();
        fit.sort_by_key(|c| core::cmp::Reverse(c.path.len()));
        let mut out = String::new();
        for c in &fit {
            if out.len() + c.name.len() + c.value.len() + 3 > LONGEST_FIELD {
                break;
            }
            for part in [if out.is_empty() { "" } else { "; " }, &c.name, "=", &c.value] {
                out.push_str(part);
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whose_they_are() {
        let mut j = Jar::new();
        j.set("a.b.example", "/dir/page?x", "one=1", 5);
        j.set("a.b.example", "/", "two=2; Domain=.b.example; Path=/", 5);
        j.set("a.b.example", "/", "bad=1; Domain=example", 5);
        j.set("a.b.example", "/", "bad=1; Domain=c.example", 5);
        j.set("a.b.example", "/", "safe=1; Secure", 5);
        assert_eq!(j.get("A.b.example", "/dir/x", false, 5).as_deref(), Some("one=1; two=2"));
        assert_eq!(j.get("a.b.example", "/dirt", false, 5).as_deref(), Some("two=2"));
        assert_eq!(j.get("a.b.example", "/", true, 5).as_deref(), Some("two=2; safe=1"));
        assert_eq!(j.get("c.b.example", "/dir/", false, 5).as_deref(), Some("two=2"));
        assert_eq!(j.get("xb.example", "/", false, 5), None);
        j.set("127.0.0.1", "/", "n=1; Domain=0.0.1", 5);
        assert_eq!(j.get("127.0.0.1", "/", false, 5), None);
    }

    #[test]
    fn how_long_they_live() {
        let mut j = Jar::new();
        j.set("h", "/", "a=1; Max-Age=10", 0);
        assert!(j.get("h", "/", false, 99_999_999).is_some());
        assert!(j.get("h", "/", false, 100_000_000).is_none());
        j.set("h", "/", "a=2; Expires=Sun, 06 Nov 1994 08:49:37 GMT", u64::MAX / 2);
        assert!(j.get("h", "/", false, 0).is_none(), "an old date deletes it");
        j.set("h", "/", "novalue", 0);
        j.set("h", "/", "=x", 0);
        assert!(j.0.is_empty());
    }

    #[test]
    fn nobody_sets_them_for_many() {
        for (host, domain, below) in [
            ("shop.co.uk", "co.uk", false),
            ("shop.co.uk", ".com.uk", false),
            ("a.shop.co.uk", "shop.co.uk", true),
            ("shop.co.uk.", "co.uk.", false),
            ("a.example.com", "com", false),
            ("a.example.com", "example.com", true),
            ("a.co.com", "co.com", true),
            ("a.go.de", "go.de", true),
        ] {
            let mut j = Jar::new();
            j.set(host, "/", &alloc::format!("a=1; Domain={domain}"), 0);
            assert_eq!(!j.0.is_empty(), below, "{host} {domain}");
        }
        // For the very host, and for no name below it.
        for host in ["localhost", "co.uk"] {
            let mut j = Jar::new();
            j.set(host, "/", &alloc::format!("a=1; Domain={host}"), 0);
            assert!(j.get(host, "/", false, 0).is_some());
            assert!(j.get(&alloc::format!("x.{host}"), "/", false, 0).is_none());
        }
    }

    #[test]
    fn how_many_are_kept() {
        let mut j = Jar::new();
        j.set("other", "/", "mine=1", 0);
        for i in 0..MOST_OF_ONE + 5 {
            j.set("h", "/", &alloc::format!("c{i}=1"), 0);
        }
        assert_eq!(j.0.len(), MOST_OF_ONE + 1);
        assert!(j.get("other", "/", false, 0).is_some(), "one host does not push out another's");
        assert!(j.get("h", "/", false, 0).unwrap().starts_with("c5=1; c6=1"));
        for i in 0..MOST + 5 {
            j.set(&alloc::format!("h{i}"), "/", "a=1", 0);
        }
        assert_eq!(j.0.len(), MOST);
    }

    #[test]
    fn how_large_they_get() {
        let mut j = Jar::new();
        let long = "p".repeat(LONGEST_PATH);
        j.set("h", &alloc::format!("/{long}/x"), "a=1", 0);
        j.set("h", "/", &alloc::format!("a=1; Path=/{long}"), 0);
        assert!(j.0.is_empty());
        let value = "v".repeat(4000);
        for i in 0..MOST {
            j.set(&alloc::format!("h{}", i / 10), "/", &alloc::format!("c{i}={value}"), 0);
        }
        assert!(j.0.iter().map(Cookie::size).sum::<usize>() <= MOST_BYTES && j.0.len() > 200);
        let field = j.get(&alloc::format!("h{}", MOST / 10 - 1), "/", false, 0).unwrap();
        assert!(field.len() <= LONGEST_FIELD && field.matches("; ").count() == 3);
    }
}
