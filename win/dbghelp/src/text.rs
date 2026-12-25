//! Names against patterns.

fn letter(c: u16, exact: bool) -> u16 {
    if exact { c } else { opos_rtl::nls::upper(c) }
}

/// Whether a name fits a pattern with `*` and `?`.
pub fn fits(name: &[u16], pattern: &[u16], exact: bool) -> bool {
    let (star, any) = (u16::from(b'*'), u16::from(b'?'));
    let (mut n, mut p) = (0, 0);
    // Where the last star stood, and what it has taken in so far.
    let mut back = None;
    while n < name.len() {
        match pattern.get(p) {
            Some(&c) if c == star => {
                back = Some((p, n));
                p += 1;
            }
            Some(&c) if c == any || letter(c, exact) == letter(name[n], exact) => {
                n += 1;
                p += 1;
            }
            _ => {
                let Some((at, taken)) = back else { return false };
                back = Some((at, taken + 1));
                (p, n) = (at + 1, taken + 1);
            }
        }
    }
    pattern[p..].iter().all(|&c| c == star)
}
