//! DrawText and DrawTextEx: text laid out in a rectangle, on gdi32's
//! measuring and drawing.
//!
//! The rules are Windows's, measured with OpOS's own fonts loaded there
//! privately. Lines end at CR, LF, CR LF and LF CR; an empty string has no
//! lines (and a single line with DT_SINGLELINE). DT_WORDBREAK breaks at
//! spaces and tabs: a word that does not fit starts a new line (a word
//! wider than the rectangle stays whole, unless DT_EDITCONTROL, which
//! breaks it between characters); the spaces after a line's last word stay
//! on it while they fit and the rest are dropped. Left-aligned lines keep
//! their trailing spaces (drawn and measured); centred and right-aligned
//! ones do not. Tabs expand to multiples of eight (or DT_TABSTOP's, or
//! DRAWTEXTPARAMS's) average character widths from the line's start with
//! DT_EXPANDTABS and take no room without it; CR and LF take none on a
//! single line. '&' underlines the next character (the last one marked),
//! "&&" is an '&' and a final '&' disappears. The ellipses shorten only the
//! last line: DT_END_ELLIPSIS and DT_WORD_ELLIPSIS keep as many characters
//! as fit with "..." (at least one), DT_PATH_ELLIPSIS keeps the last path
//! component and as much of the start as fits. The height returned is the
//! lines' (with DT_VCENTER or DT_BOTTOM, from the rectangle's top to the
//! text's bottom), 1 when that is 0.
//!
//! Left out: control characters other than tabs, CR and LF are measured
//! and drawn as the font's own glyphs (Windows shapes them with fallback
//! fonts); DT_EDITCONTROL's hiding of a partly visible last line;
//! DT_RTLREADING.

use crate::sys::{self, SetLastError};
use alloc::vec::Vec;

const DT_CENTER: u32 = 0x1;
const DT_RIGHT: u32 = 0x2;
const DT_VCENTER: u32 = 0x4;
const DT_BOTTOM: u32 = 0x8;
const DT_WORDBREAK: u32 = 0x10;
const DT_SINGLELINE: u32 = 0x20;
const DT_EXPANDTABS: u32 = 0x40;
const DT_TABSTOP: u32 = 0x80;
const DT_NOCLIP: u32 = 0x100;
const DT_EXTERNALLEADING: u32 = 0x200;
const DT_CALCRECT: u32 = 0x400;
const DT_NOPREFIX: u32 = 0x800;
const DT_PATH_ELLIPSIS: u32 = 0x4000;
const DT_END_ELLIPSIS: u32 = 0x8000;
const DT_MODIFYSTRING: u32 = 0x10000;
const DT_EDITCONTROL: u32 = 0x2000;
const DT_WORD_ELLIPSIS: u32 = 0x40000;
const DT_HIDEPREFIX: u32 = 0x100000;
const DT_PREFIXONLY: u32 = 0x200000;
const ETO_OPAQUE: u32 = 2;
const ETO_CLIPPED: u32 = 4;
const ERROR_INVALID_PARAMETER: u32 = 87;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Default)]
struct TextMetric {
    height: i32,
    ascent: i32,
    descent: i32,
    int_lead: i32,
    ext_lead: i32,
    ave: i32,
    rest: [u32; 9],
}

/// DRAWTEXTPARAMS.
#[repr(C)]
pub struct DrawTextParams {
    size: u32,
    tab_length: i32,
    left_margin: i32,
    right_margin: i32,
    length_drawn: u32,
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetTextMetricsW(hdc: usize, tm: *mut TextMetric) -> i32;
    fn GetTextExtentExPointW(hdc: usize, s: *const u16, n: i32, max: i32, fit: *mut i32, dx: *mut i32, size: *mut [i32; 2]) -> i32;
    fn ExtTextOutW(hdc: usize, x: i32, y: i32, opts: u32, rc: *const Rect, s: *const u16, n: u32, dx: *const i32) -> i32;
    fn SetTextAlign(hdc: usize, align: u32) -> u32;
    fn GetTextColor(hdc: usize) -> u32;
    fn SetBkColor(hdc: usize, color: u32) -> u32;
}

/// One character of the text as laid out.
#[derive(Clone, Copy)]
struct Ch {
    c: u16,
    /// Underlined (the prefix character).
    under: bool,
    /// Where it came from in the caller's text.
    src: usize,
}

/// A line of characters.
struct Line {
    chars: Vec<Ch>,
}

struct Measure {
    hdc: usize,
    tab: i32,
    expand: bool,
}

impl Measure {
    /// Each character's own advance (tabs, CR and LF as the font has them).
    fn own(&self, chars: &[Ch]) -> Vec<i32> {
        let units: Vec<u16> = chars.iter().map(|c| c.c).collect();
        let mut dx = alloc::vec![0i32; units.len()];
        if !units.is_empty() {
            let mut size = [0i32; 2];
            // SAFETY: buffers of the string's length.
            unsafe { GetTextExtentExPointW(self.hdc, units.as_ptr(), units.len() as i32, -1, core::ptr::null_mut(), dx.as_mut_ptr(), &mut size) };
        }
        let mut prev = 0;
        for d in dx.iter_mut() {
            let v = *d;
            *d = v - prev;
            prev = v;
        }
        dx
    }

    /// The advances of characters that start a line (`own` theirs): tabs
    /// to the next stop, CR and LF nothing.
    fn placed(&self, chars: &[Ch], own: &[i32]) -> Vec<i32> {
        let mut x = 0;
        chars
            .iter()
            .zip(own)
            .map(|(c, &o)| {
                let a = match c.c {
                    9 if self.expand && self.tab > 0 => (x / self.tab + 1) * self.tab - x,
                    9 | 10 | 13 => 0,
                    _ => o,
                };
                x += a;
                a
            })
            .collect()
    }

    fn width_of(&self, chars: &[Ch], own: &[i32]) -> i32 {
        self.placed(chars, own).iter().sum()
    }

    fn width(&self, chars: &[Ch]) -> i32 {
        self.width_of(chars, &self.own(chars))
    }
}

fn is_space(c: u16) -> bool {
    c == 32 || c == 9
}

/// Prefix processing: '&' marks the next character, "&&" is '&'.
fn prefixes(text: &[u16], on: bool) -> Vec<Ch> {
    let mut out: Vec<Ch> = Vec::with_capacity(text.len());
    let mut i = 0;
    let mut marked: Option<usize> = None;
    while i < text.len() {
        let c = text[i];
        if on && c == u16::from(b'&') {
            if i + 1 >= text.len() {
                break;
            }
            if text[i + 1] == u16::from(b'&') {
                out.push(Ch { c, under: false, src: i });
                i += 2;
                continue;
            }
            marked = Some(out.len());
            i += 1;
            continue;
        }
        out.push(Ch { c, under: false, src: i });
        i += 1;
    }
    if let Some(m) = marked {
        if let Some(ch) = out.get_mut(m) {
            ch.under = true;
        }
    }
    out
}

/// The text cut at its line breaks.
fn paragraphs(chars: &[Ch]) -> Vec<Vec<Ch>> {
    let mut out = Vec::new();
    if chars.is_empty() {
        return out;
    }
    let mut cur = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].c;
        if c == 13 || c == 10 {
            out.push(core::mem::take(&mut cur));
            let other = if c == 13 { 10 } else { 13 };
            i += if chars.get(i + 1).is_some_and(|n| n.c == other) { 2 } else { 1 };
            continue;
        }
        cur.push(chars[i]);
        i += 1;
    }
    out.push(cur);
    out
}

/// A paragraph broken into lines no wider than `width` (where words
/// allow).
fn wrap(m: &Measure, para: &[Ch], width: i32, edit: bool, out: &mut Vec<Line>) {
    let n = para.len();
    if n == 0 {
        out.push(Line { chars: Vec::new() });
        return;
    }
    let own = m.own(para);
    let w = |a: usize, b: usize| m.width_of(&para[a..b], &own[a..b]);
    let mut pos = 0;
    while pos < n {
        let start = pos;
        let mut end = start;
        let mut has_word = false;
        let next;
        loop {
            if end >= n {
                next = n;
                break;
            }
            if is_space(para[end].c) {
                // Spaces stay while they fit; the rest of the run goes.
                let mut k = end;
                while k < n && is_space(para[k].c) && (!has_word || w(start, k + 1) <= width) {
                    k += 1;
                }
                end = k;
                if k < n && is_space(para[k].c) {
                    while k < n && is_space(para[k].c) {
                        k += 1;
                    }
                    next = k;
                    break;
                }
                continue;
            }
            let mut word_end = end;
            while word_end < n && !is_space(para[word_end].c) {
                word_end += 1;
            }
            if w(start, word_end) <= width {
                end = word_end;
                has_word = true;
                continue;
            }
            if has_word {
                next = end;
                break;
            }
            // The line's first word is wider than the line: whole, or cut
            // between characters (at least one) with DT_EDITCONTROL.
            has_word = true;
            if edit {
                let mut k = end + 1;
                while k < word_end && w(start, k + 1) <= width {
                    k += 1;
                }
                end = k;
                if k < word_end {
                    next = k;
                    break;
                }
            } else {
                end = word_end;
            }
        }
        out.push(Line { chars: para[start..end].to_vec() });
        pos = next.max(start + 1);
    }
}

/// Shortens a line with an ellipsis to fit `width`.
fn ellipsis(m: &Measure, line: &[Ch], width: i32, path: bool) -> Vec<Ch> {
    let dots: Vec<Ch> = [46u16; 3].iter().map(|&c| Ch { c, under: false, src: 0 }).collect();
    let fits = |v: &[Ch]| m.width(v) <= width;
    if path {
        if let Some(cut) = line.iter().rposition(|c| c.c == u16::from(b'\\') || c.c == u16::from(b'/')) {
            let tail = &line[cut..];
            for k in (0..cut).rev() {
                let mut v = line[..k].to_vec();
                v.extend_from_slice(&dots);
                v.extend_from_slice(tail);
                if fits(&v) {
                    return v;
                }
            }
            let mut v = dots.clone();
            v.extend_from_slice(tail);
            return v;
        }
    }
    for k in (1..line.len()).rev() {
        let mut v = line[..k].to_vec();
        v.extend_from_slice(&dots);
        if fits(&v) {
            return v;
        }
    }
    let mut v = line[..line.len().min(1)].to_vec();
    v.extend_from_slice(&dots);
    v
}

/// DrawTextExW's work, on UTF-16 text; `modified` receives the shortened
/// text for DT_MODIFYSTRING.
fn draw_text(hdc: usize, text: &[u16], rc: &mut Rect, mut flags: u32, params: Option<&mut DrawTextParams>, modified: &mut Option<Vec<u16>>) -> i32 {
    let mut tab_chars = 8;
    if flags & DT_TABSTOP != 0 {
        tab_chars = ((flags >> 8) & 0xFF) as i32;
        flags &= !0xFF00;
    }
    let (mut lm, mut rm) = (0, 0);
    if let Some(p) = params.as_ref() {
        if p.tab_length > 0 {
            tab_chars = p.tab_length;
        }
        lm = p.left_margin;
        rm = p.right_margin;
    }
    let mut tm = TextMetric::default();
    // SAFETY: a TEXTMETRICW-sized buffer (the fields after `ave` are not
    // read).
    if unsafe { GetTextMetricsW(hdc, &mut tm) } == 0 {
        return 0;
    }
    let m = Measure { hdc, tab: tab_chars * tm.ave, expand: flags & DT_EXPANDTABS != 0 };
    let line_h = tm.height + if flags & DT_EXTERNALLEADING != 0 { tm.ext_lead } else { 0 };
    let chars = prefixes(text, flags & DT_NOPREFIX == 0);
    let width = rc.right - rc.left - lm - rm;
    let single = flags & DT_SINGLELINE != 0;
    let mut lines: Vec<Line> = Vec::new();
    if single {
        lines.push(Line { chars: chars.clone() });
    } else if !(flags & DT_WORDBREAK != 0 && width <= 0) {
        for p in paragraphs(&chars) {
            if flags & DT_WORDBREAK != 0 {
                wrap(&m, &p, width, flags & DT_EDITCONTROL != 0, &mut lines);
            } else {
                lines.push(Line { chars: p });
            }
        }
    }
    // Ellipses, on the last line.
    let ell = flags & (DT_END_ELLIPSIS | DT_WORD_ELLIPSIS | DT_PATH_ELLIPSIS) != 0;
    if ell {
        if let Some(last) = lines.last_mut() {
            if m.width(&last.chars) > width {
                let from = last.chars.first().map_or(text.len(), |c| c.src);
                last.chars = ellipsis(&m, &last.chars, width, flags & DT_PATH_ELLIPSIS != 0);
                if flags & DT_MODIFYSTRING != 0 {
                    let mut v: Vec<u16> = text[..from].to_vec();
                    v.extend(last.chars.iter().map(|c| c.c));
                    *modified = Some(v);
                }
            }
        }
    }
    let aligned = flags & (DT_CENTER | DT_RIGHT) != 0;
    let shown = |l: &Line| -> usize {
        let mut k = l.chars.len();
        if aligned {
            while k > 0 && is_space(l.chars[k - 1].c) {
                k -= 1;
            }
        }
        k
    };
    let total = line_h * lines.len() as i32;
    let mut y = rc.top;
    if single && flags & DT_VCENTER != 0 {
        y = rc.top + (rc.bottom - rc.top - line_h) / 2;
    } else if single && flags & DT_BOTTOM != 0 {
        y = rc.bottom - line_h;
    }
    let raw = if single && flags & (DT_VCENTER | DT_BOTTOM) != 0 { y + total - rc.top } else { total };
    if let Some(p) = params {
        p.length_drawn = text.len() as u32;
    }
    if flags & DT_CALCRECT != 0 {
        let w = lines.iter().map(|l| m.width(&l.chars[..shown(l)])).max().unwrap_or(0);
        rc.right = rc.left + lm + w + rm;
        rc.bottom = rc.top + raw;
        return if raw == 0 { 1 } else { raw };
    }
    let clip = flags & DT_NOCLIP == 0;
    // Clipped, the lines end with the first that reaches past the bottom
    // (only the lines drawn count in the height).
    let visible = !clip || (rc.left < rc.right && rc.top < rc.bottom);
    let mut drawn = lines.len();
    {
        // SAFETY: plain calls on the caller's DC.
        let old = unsafe { SetTextAlign(hdc, 0) };
        let area = Rect { left: rc.left + lm, top: rc.top, right: rc.right - rm, bottom: rc.bottom };
        for (n, l) in lines.iter().enumerate() {
            let k = shown(l);
            let chars = &l.chars[..k];
            let adv = m.placed(chars, &m.own(chars));
            let w: i32 = adv.iter().sum();
            let x = if flags & DT_CENTER != 0 {
                area.left + (area.right - area.left - w) / 2
            } else if flags & DT_RIGHT != 0 {
                area.right - w
            } else {
                area.left
            };
            let units: Vec<u16> = chars.iter().map(|c| if matches!(c.c, 9 | 10 | 13) { 32 } else { c.c }).collect();
            if visible && flags & DT_PREFIXONLY == 0 && !units.is_empty() {
                // SAFETY: the line and its advances.
                unsafe { ExtTextOutW(hdc, x, y, if clip { ETO_CLIPPED } else { 0 }, rc, units.as_ptr(), units.len() as u32, adv.as_ptr()) };
            }
            if visible && flags & DT_HIDEPREFIX == 0 {
                if let Some(i) = chars.iter().position(|c| c.under) {
                    let ux: i32 = x + adv[..i].iter().sum::<i32>();
                    let mut r = Rect { left: ux, top: y + tm.ascent + 1, right: ux + adv[i], bottom: y + tm.ascent + 2 };
                    if clip {
                        r.left = r.left.max(rc.left);
                        r.right = r.right.min(rc.right);
                        r.top = r.top.max(rc.top);
                        r.bottom = r.bottom.min(rc.bottom);
                    }
                    if r.left < r.right && r.top < r.bottom {
                        // SAFETY: plain calls; the underline is a rectangle
                        // filled with the text colour.
                        unsafe {
                            let bk = SetBkColor(hdc, GetTextColor(hdc));
                            ExtTextOutW(hdc, 0, 0, ETO_OPAQUE, &r, core::ptr::null(), 0, core::ptr::null());
                            SetBkColor(hdc, bk);
                        }
                    }
                }
            }
            y += line_h;
            if clip && y > rc.bottom {
                drawn = n + 1;
                break;
            }
        }
        // SAFETY: as above.
        unsafe { SetTextAlign(hdc, old) };
    }
    let raw = if single && flags & (DT_VCENTER | DT_BOTTOM) != 0 { raw } else { line_h * drawn as i32 };
    if raw == 0 { 1 } else { raw }
}

/// The text argument: `n` units, or up to the terminator for -1.
///
/// # Safety
/// `s` holds `n` units, or is terminated for -1.
unsafe fn text_arg<'a>(s: *const u16, n: i32) -> Option<&'a [u16]> {
    if s.is_null() {
        return None;
    }
    match n {
        // SAFETY: as documented.
        -1 => Some(unsafe { sys::wide_z(s) }),
        // SAFETY: as documented.
        n if n >= 0 => Some(unsafe { core::slice::from_raw_parts(s, n as usize) }),
        _ => None,
    }
}

/// # Safety
/// `s` holds `n` units (writable, with room for 4 more, for
/// DT_MODIFYSTRING), or is terminated for -1; `rc` is a RECT; `p` is null
/// or a DRAWTEXTPARAMS.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawTextExW(hdc: usize, s: *mut u16, n: i32, rc: *mut Rect, flags: u32, p: *mut DrawTextParams) -> i32 {
    // SAFETY: as documented.
    let params = unsafe { p.as_mut() };
    if params.as_ref().is_some_and(|p| p.size != size_of::<DrawTextParams>() as u32) {
        // SAFETY: a plain call.
        unsafe { SetLastError(ERROR_INVALID_PARAMETER) };
        return 0;
    }
    if hdc == 0 || rc.is_null() {
        return 0;
    }
    // SAFETY: as documented.
    let Some(text) = (unsafe { text_arg(s, n) }) else { return 0 };
    if n == 0 {
        return 1;
    }
    // SAFETY: as documented.
    let mut r = unsafe { rc.read_unaligned() };
    let mut modified = None;
    let h = draw_text(hdc, text, &mut r, flags, params, &mut modified);
    // SAFETY: as documented.
    unsafe { rc.write_unaligned(r) };
    if let Some(v) = modified {
        // SAFETY: the caller's buffer, which has room for the ellipsis.
        unsafe {
            core::ptr::copy_nonoverlapping(v.as_ptr(), s, v.len());
            s.add(v.len()).write(0);
        }
    }
    h
}

/// # Safety
/// As DrawTextExW, with `n` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawTextExA(hdc: usize, s: *mut u8, n: i32, rc: *mut Rect, flags: u32, p: *mut DrawTextParams) -> i32 {
    if s.is_null() || n < -1 {
        return 0;
    }
    let bytes = match n {
        // SAFETY: as documented.
        -1 => unsafe { sys::bytes_z(s) },
        // SAFETY: as documented.
        n => unsafe { core::slice::from_raw_parts(s, n as usize) },
    };
    let mut w = sys::to_wide(bytes);
    let len = w.len() as i32;
    w.extend_from_slice(&[0; 5]);
    // SAFETY: a buffer of our own with room for the ellipsis; the rest as
    // documented.
    let h = unsafe { DrawTextExW(hdc, w.as_mut_ptr(), if n == 0 { 0 } else { len }, rc, flags, p) };
    if flags & DT_MODIFYSTRING != 0 {
        let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
        let a = sys::to_ansi(&w[..end]);
        if a != bytes {
            // SAFETY: the caller's buffer, which has room for the ellipsis.
            unsafe {
                core::ptr::copy_nonoverlapping(a.as_ptr(), s, a.len());
                s.add(a.len()).write(0);
            }
        }
    }
    h
}

/// # Safety
/// As DrawTextExW (the string is only written with DT_MODIFYSTRING).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawTextW(hdc: usize, s: *const u16, n: i32, rc: *mut Rect, flags: u32) -> i32 {
    // SAFETY: as documented.
    unsafe { DrawTextExW(hdc, s as *mut u16, n, rc, flags, core::ptr::null_mut()) }
}

/// # Safety
/// As DrawTextExA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawTextA(hdc: usize, s: *const u8, n: i32, rc: *mut Rect, flags: u32) -> i32 {
    // SAFETY: as documented.
    unsafe { DrawTextExA(hdc, s as *mut u8, n, rc, flags, core::ptr::null_mut()) }
}
