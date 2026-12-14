//! What Windows 11's console did in the probes (a 200x12 screen buffer
//! with a 40x8 window, as the C tests make), case by case.

use crate::*;
use alloc::string::String;
use alloc::vec::Vec;

const W: i16 = 200;
const H: i16 = 12;

fn screen() -> Screen {
    let mut s = Screen::new(W, H, (40, 8), 7).unwrap();
    s.largest = (1000, 100);
    s
}

fn put(s: &mut Screen, t: &str) -> Effects {
    let w: Vec<u16> = t.encode_utf16().collect();
    s.write(&w)
}

fn text(s: &Screen, y: i16) -> String {
    let mut t: String = s.row(y).iter().map(|c| char::from_u32(u32::from(c.ch)).unwrap_or('?')).collect();
    while t.ends_with(' ') {
        t.pop();
    }
    t
}

fn rep(s: &mut Screen, c: char, n: usize) {
    let t: String = core::iter::repeat_n(c, n).collect();
    put(s, &t);
}

fn win(s: &Screen) -> (i16, i16, i16, i16) {
    (s.window.left, s.window.top, s.window.right, s.window.bottom)
}

#[test]
fn wrapping_and_controls() {
    let mut s = screen();
    put(&mut s, "Hello, world");
    assert_eq!(s.cursor(), (12, 0));
    rep(&mut s, '.', (W - 14) as usize);
    put(&mut s, " and more text that wraps");
    assert_eq!(s.cursor(), (23, 1));
    assert_eq!(text(&s, 1), "nd more text that wraps");

    let mut s = screen();
    put(&mut s, "ab\rc\n");
    put(&mut s, "x\ty\tz\n");
    put(&mut s, "12345\x08\x089\n");
    let fx = put(&mut s, "bell\x07!\n");
    assert!(fx.bell);
    assert_eq!(s.cursor(), (0, 4));
    assert_eq!(text(&s, 0), "cb");
    assert_eq!(text(&s, 1), "x       y       z");
    assert_eq!(text(&s, 2), "12395");
    assert_eq!(text(&s, 3), "bell!");
}

#[test]
fn tabs_and_backspaces_at_the_edges() {
    let mut s = screen();
    rep(&mut s, '-', (W - 3) as usize);
    put(&mut s, "\tX");
    assert_eq!(s.cursor(), (1, 1));
    s.set_cursor(0, 3).unwrap();
    put(&mut s, "\x08Q");
    assert_eq!(s.cursor(), (1, 3));
    s.set_cursor(W - 1, 4).unwrap();
    put(&mut s, "\t");
    assert_eq!(s.cursor(), (0, 5));
    assert_eq!(win(&s), (160, 0, 199, 7));
}

#[test]
fn tabs_in_the_widest_buffer() {
    // Windows takes a width of 32766 but not 32767 (error 87), and a TAB
    // at column 32760 of the widest buffer goes to the next line.
    let mut s = Screen::new(80, 25, (80, 25), 7).unwrap();
    s.set_size(i16::MAX - 1, 100).unwrap();
    s.set_cursor(32760, 0).unwrap();
    put(&mut s, "\tA");
    assert_eq!(s.cursor(), (1, 1));
    s.mode |= mode::VT;
    s.set_cursor(32760, 3).unwrap();
    put(&mut s, "\t");
    assert_eq!(s.cursor(), (32765, 3));
    assert_eq!(s.set_size(i16::MAX, 100), Err(Error::InvalidParameter));
}

#[test]
fn full_lines() {
    let mut s = screen();
    rep(&mut s, '=', W as usize);
    assert_eq!(s.cursor(), (0, 1));
    s.set_cursor(0, 3).unwrap();
    rep(&mut s, '+', W as usize);
    put(&mut s, "\n");
    assert_eq!(s.cursor(), (0, 5));
    s.set_cursor(0, 7).unwrap();
    rep(&mut s, '^', W as usize);
    put(&mut s, "\x08");
    assert_eq!(s.cursor(), (0, 8));
    assert_eq!(win(&s), (0, 1, 39, 8));
}

#[test]
fn scrolling_at_the_bottom() {
    let mut s = screen();
    for k in 0..H + 3 {
        put(&mut s, &alloc::format!("line {k}\n"));
    }
    assert_eq!(s.cursor(), (0, 11));
    assert_eq!(win(&s), (0, 4, 39, 11));
    assert_eq!(text(&s, 0), "line 4");
    assert_eq!(text(&s, 10), "line 14");
    // The row that comes in takes the current attribute.
    s.attr = 0x5A;
    put(&mut s, "bottom\n");
    assert_eq!(s.cell(0, 11).attr, 0x5A);
    assert_eq!(s.cell(0, 10).attr, 0x5A);
    assert_eq!(s.cell(6, 10).attr, 7);
}

#[test]
fn without_wrapping() {
    let mut s = screen();
    s.mode = mode::PROCESSED;
    s.set_cursor(W - 4, 0).unwrap();
    put(&mut s, "ABCDEFG");
    assert_eq!(s.cursor(), (199, 0));
    assert_eq!(&text(&s, 0)[196..], "EFGD");
    s.set_cursor(W - 4, 1).unwrap();
    put(&mut s, "ABC");
    put(&mut s, "DE");
    assert_eq!(s.cursor(), (199, 1));
    assert_eq!(&text(&s, 1)[196..], "ABCE");
    s.set_cursor(W - 2, 3).unwrap();
    put(&mut s, "12\x083");
    assert_eq!(s.cursor(), (198, 3));
    assert_eq!(&text(&s, 3)[197..], "312");
    s.set_cursor(W - 1, 2).unwrap();
    put(&mut s, "XY\tT");
    assert_eq!(s.cursor(), (199, 2));
    // Unprocessed: control characters are characters.
    s.mode = 0;
    s.set_cursor(W - 2, 6).unwrap();
    put(&mut s, "\r\n12");
    assert_eq!(s.cursor(), (198, 6));
    s.mode = mode::WRAP;
    s.set_cursor(0, 8).unwrap();
    put(&mut s, "a\rb\nc\td\x08e\x07");
    assert_eq!(s.cursor(), (10, 8));
    assert_eq!(s.read_cells((0, 8), 11, false), [0x61, 0x0D, 0x62, 0x0A, 0x63, 0x09, 0x64, 0x08, 0x65, 0x07, 0x20]);
}

#[test]
fn fills_and_cells() {
    let mut s = screen();
    assert_eq!(s.fill((W - 5, 1), 10, u16::from(b'*'), false), 10);
    assert_eq!(s.fill((2, 2), (W + 5) as u32, 0x2F, true), 205);
    assert_eq!(s.fill((W - 2, H - 1), 100, u16::from(b'#'), false), 2);
    assert_eq!(s.fill((W, 0), 3, 0x21, false), 0);
    assert_eq!(s.fill((0, H), 3, 0x21, false), 0);
    assert_eq!(s.fill((-1, 0), 3, 0x11, true), 0);
    assert_eq!(s.fill((0, 6), 2, 0xFFFF, true), 2);
    assert_eq!(s.cell(0, 6).attr, 0xDCFF);
    assert_eq!(s.write_cells((W - 4, 3), &[1, 2, 3, 4, 5, 6, 7, 8], false), Ok(8));
    assert_eq!(s.write_cells((W - 2, H - 1), &[0x10, 0x20, 0x30], true), Ok(2));
    assert_eq!(s.write_cells((W, 0), &[1], false), Err(Error::InvalidParameter));
    assert_eq!(s.read_cells((W - 1, H - 1), 6, false).len(), 1);
    assert!(s.read_cells((0, H), 6, false).is_empty());
}

#[test]
fn the_cursor_and_the_window() {
    let mut s = screen();
    s.set_cursor(W - 1, H - 1).unwrap();
    assert_eq!(win(&s), (160, 4, 199, 11));
    assert_eq!(s.set_cursor(W, 0), Err(Error::InvalidParameter));
    assert_eq!(s.set_cursor(0, H), Err(Error::InvalidParameter));
    assert_eq!(s.set_cursor(-1, 0), Err(Error::InvalidParameter));
    s.set_cursor(5, 10).unwrap();
    assert_eq!(win(&s), (5, 4, 44, 11));
    s.set_cursor(5, 1).unwrap();
    assert_eq!(win(&s), (5, 1, 44, 8));
    s.set_cursor(60, 1).unwrap();
    assert_eq!(win(&s), (21, 1, 60, 8));
    s.set_cursor(2, 1).unwrap();
    assert_eq!(win(&s), (2, 1, 41, 8));
    s.set_cursor(5, 9).unwrap();
    assert_eq!(win(&s), (2, 2, 41, 9));
    assert_eq!(s.set_cursor_info(0, true), Err(Error::InvalidParameter));
    assert_eq!(s.set_cursor_info(101, true), Err(Error::InvalidParameter));
    assert!(s.set_cursor_info(100, true).is_ok());
    // A write at the bottom right corner.
    let mut s = screen();
    s.set_cursor(W - 1, H - 1).unwrap();
    put(&mut s, "Z");
    assert_eq!(s.cursor(), (0, 11));
    assert_eq!(s.cell(W - 1, 10).ch, u16::from(b'Z'));
    assert_eq!(win(&s), (160, 4, 199, 11));
}

fn pattern(s: &mut Screen) {
    for y in 0..H {
        let chars: Vec<u16> = (0..W).map(|x| u16::from(b'A') + ((y + x) % 26) as u16).collect();
        let attrs: Vec<u16> = (0..W).map(|x| (0x10 * (y % 8) + x % 16) as u16).collect();
        s.write_cells((0, y), &chars, false).unwrap();
        s.write_cells((0, y), &attrs, true).unwrap();
    }
}

#[test]
fn scrolling_rectangles() {
    let fill = |c: u8, a: u16| Cell { ch: u16::from(c), attr: a };
    let mut s = screen();
    pattern(&mut s);
    s.scroll(Rect::new(0, 2, 9, 6), None, (0, 0), fill(b'.', 7));
    assert_eq!(&text(&s, 0)[..13], "CDEFGHIJKLKLM");
    assert_eq!(&text(&s, 5)[..13], "..........PQR");
    let mut s = screen();
    pattern(&mut s);
    s.scroll(Rect::new(1, 1, 5, 4), None, (3, 2), fill(b'-', 0x4E));
    assert_eq!(&text(&s, 1)[..13], "B-----HIJKLMN");
    assert_eq!(&text(&s, 2)[..13], "C--CDEFGKLMNO");
    assert_eq!(&text(&s, 5)[..13], "FGHFGHIJNOPQR");
    let mut s = screen();
    pattern(&mut s);
    s.scroll(Rect::new(0, 0, 9, 6), Some(Rect::new(2, 1, 6, 5)), (1, 2), fill(b'+', 0x2A));
    assert_eq!(&text(&s, 1)[..13], "BC+++++IJKLMN");
    assert_eq!(&text(&s, 2)[..13], "CDBCDEFJKLMNO");
    assert_eq!(&text(&s, 6)[..13], "GHIJKLMNOPQRS");
    let mut s = screen();
    pattern(&mut s);
    s.scroll(Rect::new(-3, 1, 3, 3), None, (5, 5), fill(b'!', 0x17));
    assert_eq!(&text(&s, 1)[..13], "!!!!FGHIJKLMN");
    assert_eq!(&text(&s, 5)[..13], "FGHIJKLMBCDER");
    let mut s = screen();
    pattern(&mut s);
    s.scroll(Rect::new(2, 2, 6, 4), None, (4, -2), fill(b'*', 0x71));
    assert_eq!(&text(&s, 0)[..13], "ABCDGHIJKJKLM");
    assert_eq!(&text(&s, 2)[..13], "CD*****JKLMNO");
}

#[test]
fn rectangles_of_cells() {
    let s = screen();
    let r = |l, t, rr, b| Rect::new(l, t, rr, b);
    assert_eq!(s.plan_read(r(2, 1, 5, 2), (6, 4), (0, 0)), Ok(Transfer { rect: r(2, 1, 5, 2), at: (0, 0) }));
    assert_eq!(s.plan_read(r(W - 2, H - 2, W + 5, H + 5), (6, 4), (1, 1)), Ok(Transfer { rect: r(198, 10, 199, 11), at: (1, 1) }));
    assert_eq!(s.plan_read(r(0, 0, 9, 9), (6, 4), (4, 2)), Ok(Transfer { rect: r(0, 0, 1, 1), at: (4, 2) }));
    assert_eq!(s.plan_read(r(0, 0, 3, 3), (6, 4), (6, 0)), Err((Error::InvalidFunction, r(0, 0, -1, -1))));
    assert_eq!(s.plan_read(r(5, 5, 3, 3), (6, 4), (0, 0)), Err((Error::Overflow, r(5, 5, 4, 4))));
    assert_eq!(s.plan_read(r(W, 0, W + 3, 3), (6, 4), (0, 0)), Err((Error::InvalidParameter, r(200, 0, 199, -1))));
    assert_eq!(s.plan_read(r(-2, -1, 1, 1), (6, 4), (0, 0)), Ok(Transfer { rect: r(0, 0, 1, 1), at: (2, 1) }));
    assert_eq!(s.plan_write(r(1, 1, 3, 2), (6, 4), (2, 1)), Ok(Transfer { rect: r(1, 1, 3, 2), at: (2, 1) }));
    assert_eq!(s.plan_write(r(W - 2, H - 1, W + 2, H + 2), (6, 4), (0, 0)), Ok(Transfer { rect: r(198, 11, 199, 11), at: (0, 0) }));
    assert_eq!(s.plan_write(r(6, 3, 20, 20), (6, 4), (3, 2)), Ok(Transfer { rect: r(6, 3, 8, 4), at: (3, 2) }));
    assert_eq!(s.plan_write(r(-3, 5, 1, 5), (6, 4), (0, 0)), Ok(Transfer { rect: r(0, 5, 1, 5), at: (3, 0) }));
    assert_eq!(s.plan_write(r(0, 6, 3, 6), (6, 4), (7, 0)), Err((Error::InvalidParameter, r(0, 6, 3, 6))));
}

/// The rectangles Read/WriteConsoleOutput refuse, as Windows 11 refused
/// them (the region, the array's size and the place in it; the error and
/// the rectangle handed back). Each line is a case of the probe.
#[test]
fn rectangles_windows_refuses() {
    let s = screen();
    let r = |l, t, rr, b| Rect::new(l, t, rr, b);
    use Error::*;
    let read = |reg, a, c| s.plan_read(reg, a, c).map(|t| t.rect);
    let write = |reg, a, c| s.plan_write(reg, a, c).map(|t| t.rect);
    // An array with no room: 1 for none, 534 for less than none.
    assert_eq!(read(r(0, 0, 3, 3), (0, 4), (0, 0)), Err((InvalidFunction, r(0, 0, -1, -1))));
    assert_eq!(read(r(0, 0, 3, 3), (-1, 4), (0, 0)), Err((Overflow, r(0, 0, -1, -1))));
    assert_eq!(write(r(0, 0, 3, 3), (-1, 4), (0, 0)), Err((InvalidParameter, r(0, 0, 3, 3))));
    // A negative place: cut first, then refused.
    assert_eq!(read(r(0, 0, 3, 3), (-1, 4), (-2, 0)), Err((InvalidParameter, r(0, 0, 0, 3))));
    assert_eq!(write(r(0, 0, 3, 3), (-1, 4), (-2, 0)), Err((InvalidParameter, r(0, 0, 0, 3))));
    assert_eq!(read(r(0, 0, 3, 3), (6, 4), (0, -1)), Err((InvalidParameter, r(0, 0, 3, 3))));
    // Empty regions: a width of -1 over two rows keeps the region.
    assert_eq!(read(r(5, 1, 3, 2), (6, 4), (0, 0)), Err((Overflow, r(5, 1, 3, 2))));
    assert_eq!(read(r(5, 0, 3, 3), (6, 4), (0, 0)), Err((Overflow, r(5, 0, 4, -1))));
    assert_eq!(read(r(5, 1, 4, 2), (6, 4), (0, 0)), Err((InvalidFunction, r(5, 1, 4, 0))));
    assert_eq!(write(r(5, 0, 3, 3), (6, 4), (0, 0)), Err((InvalidParameter, r(5, 0, 3, 3))));
    // Outside the buffer: left and above refused; right and below, a
    // write succeeds and writes nothing.
    assert_eq!(read(r(-5, -5, -1, -1), (6, 4), (0, 0)), Err((InvalidParameter, r(-5, -5, -6, -6))));
    assert_eq!(write(r(-5, -5, -1, -1), (6, 4), (0, 0)), Err((InvalidParameter, r(-5, -5, -6, -6))));
    assert_eq!(read(r(W, 0, W + 3, 3), (6, 4), (0, 0)), Err((InvalidParameter, r(W, 0, W - 1, -1))));
    assert_eq!(write(r(W, 0, W + 3, 3), (6, 4), (0, 0)), Ok(r(W, 0, W + 3, 3)));
    assert_eq!(write(r(0, H, 3, H + 3), (6, 4), (0, 0)), Ok(r(0, H, 3, H + 3)));
    // Widths past 16 bits.
    assert_eq!(read(r(-32768, 0, 32767, 2), (6, 4), (0, 0)), Err((Exception, r(-32768, 0, 32767, 2))));
    assert_eq!(write(r(-32768, 0, 32767, 2), (6, 4), (0, 0)), Err((InvalidParameter, r(-32768, 0, 32767, 2))));
    assert_eq!(read(r(-5, 1, 32767, 2), (6, 4), (0, 0)), Err((InvalidParameter, r(-5, 1, -6, 0))));
    assert_eq!(read(r(-32767, 1, 32767, 2), (6, 4), (0, 0)), Err((Overflow, r(-32767, 1, 32767, 2))));
    assert_eq!(read(r(5, 1, -32768, 2), (6, 4), (0, 0)), Ok(r(5, 1, 10, 2)));
    assert_eq!(write(r(32766, 1, -32768, 2), (6, 4), (0, 0)), Err((Overflow, r(32766, 1, 32765, 0))));
    // The array's room wrapping: the cut right edge kept in 16 bits.
    assert_eq!(read(r(2, 1, 5, 2), (-32768, 4), (5, 0)), Err((InvalidParameter, r(2, 1, 199, 2))));
    assert_eq!(write(r(2, 1, 5, 2), (-32768, 4), (5, 0)), Err((InvalidParameter, r(2, 1, 32764, 2))));
    assert_eq!(write(r(2, 1, 5, 2), (-32768, 4), (1, 0)), Err((Overflow, r(2, 1, 1, 0))));
}

#[test]
fn sizes_and_windows() {
    let mut s = screen();
    s.set_cursor(5, 11).unwrap();
    assert_eq!(win(&s), (0, 4, 39, 11));
    assert_eq!(s.set_size(W, 7), Err(Error::InvalidParameter));
    s.set_size(W, 10).unwrap();
    assert_eq!(s.cursor(), (5, 9));
    assert_eq!(win(&s), (0, 2, 39, 9));
    s.set_size(W, H).unwrap();
    s.set_window(true, Rect::new(0, 0, 39, 7)).unwrap();
    s.set_window(false, Rect::new(2, 1, 2, 1)).unwrap();
    assert_eq!(win(&s), (2, 1, 41, 8));
    assert_eq!(s.set_window(true, Rect::new(0, 0, W, 5)), Err(Error::InvalidParameter));
    assert_eq!(s.set_window(true, Rect::new(5, 0, 4, 5)), Err(Error::InvalidParameter));
    s.set_window(true, Rect::new(3, 3, 3, 3)).unwrap();
    assert_eq!(win(&s), (3, 3, 3, 3));
    s.set_window(true, Rect::new(160, 4, 199, 11)).unwrap();
    s.set_window(false, Rect::new(-200, -20, -200, -20)).unwrap();
    assert_eq!(win(&s), (0, 0, 39, 7));
}

#[test]
fn fewer_rows_keep_the_text_at_the_bottom() {
    // Text in every row: the top three go, the cursor moves up with it.
    let mut s = screen();
    pattern(&mut s);
    s.set_cursor(10, 5).unwrap();
    s.set_size(W, 9).unwrap();
    assert_eq!(s.cursor(), (10, 2));
    assert_eq!(&text(&s, 0)[..9], "DEFGHIJKL");
    assert_eq!(&text(&s, 8)[..9], "LMNOPQRST");
    assert_eq!(win(&s), (0, 0, 39, 7));
    // Text only above the new bottom: nothing goes.
    let mut s = screen();
    pattern(&mut s);
    s.fill((0, 5), (W * (H - 5)) as u32, SPACE, false);
    s.set_cursor(10, 2).unwrap();
    s.set_size(W, 9).unwrap();
    assert_eq!(s.cursor(), (10, 2));
    assert_eq!(&text(&s, 0)[..9], "ABCDEFGHI");
}

#[test]
fn processed_output_shows_other_controls_as_pictures() {
    let mut s = screen();
    put(&mut s, "\x1b[31mA\x01");
    assert_eq!(s.cell(0, 0).ch, 0x2190);
    assert_eq!(s.cell(6, 0).ch, 0x263A);
    // Without processing they are kept as they are.
    let mut s = screen();
    s.mode = mode::WRAP;
    put(&mut s, "\x1b");
    assert_eq!(s.cell(0, 0).ch, 0x1B);
}

fn sgr(seq: &str) -> u16 {
    let mut s = screen();
    s.mode = 7;
    put(&mut s, "\x1b[0m");
    put(&mut s, &alloc::format!("\x1b[{seq}mx"));
    s.cell(0, 0).attr
}

#[test]
fn sgr_as_legacy_attributes() {
    let want: &[(&str, u16)] = &[
        ("31", 0x04),
        ("32", 0x02),
        ("33", 0x06),
        ("34", 0x01),
        ("35", 0x05),
        ("36", 0x03),
        ("37", 0x07),
        ("30", 0x00),
        ("90", 0x08),
        ("91", 0x0C),
        ("97", 0x0F),
        ("41", 0x47),
        ("40", 0x07),
        ("100", 0x87),
        ("101", 0xC7),
        ("1", 0x0F),
        ("1;31", 0x0C),
        ("31;1", 0x0C),
        ("2", 0x07),
        ("4", 0x07),
        ("7", 0x4007),
        ("7;31;42", 0x4024),
        ("1;4;7", 0x400F),
        ("1;22", 0x07),
        ("7;27", 0x07),
        ("38;5;1", 0x04),
        ("38;5;9", 0x0C),
        ("48;5;2", 0x27),
        ("38;5;16", 0x00),
        ("38;5;231", 0x0F),
        // Direct and 256 colours as Windows maps them (convt.c).
        ("38;5;196", 0x0C),
        ("38;5;21", 0x09),
        ("38;5;46", 0x0A),
        ("38;5;250", 0x07),
        ("48;5;226", 0xE7),
        ("38;2;255;0;0", 0x0C),
        ("38;2;0;0;128", 0x01),
        ("38;2;10;200;10", 0x0A),
        ("38;2;250;250;250", 0x0F),
        ("48;2;0;0;255", 0x97),
        ("48;2;128;128;128", 0x87),
        ("53", 0x0407),
        ("", 0x07),
        ("31;", 0x07),
        (";31", 0x04),
        ("999", 0x07),
        ("38;5", 0x00),
        ("38;2;1;2", 0x00),
    ];
    for &(seq, attr) in want {
        assert_eq!(sgr(seq), attr, "SGR {seq:?}");
    }
    // From a legacy attribute.
    let mut s = screen();
    s.mode = 7;
    s.set_attr(0x1E);
    put(&mut s, "\x1b[31mz\x1b[1mz\x1b[44mz\x1b[39mz\x1b[49mz\x1b[0mz\x1b[7mz");
    let got: Vec<u16> = (0..7).map(|x| s.cell(x, 0).attr).collect();
    assert_eq!(got, [0x14, 0x1C, 0x1C, 0x1F, 0x0F, 0x07, 0x4007]);
    s.set_attr(0xC07);
    put(&mut s, "\x1b[4mq");
    assert_eq!(s.cell(7, 0).attr, 0xC07);
}

#[test]
fn vt_cursor_movement() {
    let mut s = screen();
    s.mode = 7;
    let mut go = |seq: &str| {
        put(&mut s, seq);
        s.cursor()
    };
    assert_eq!(go("\x1b[3;5H"), (4, 2));
    assert_eq!(go("\x1b[H"), (0, 0));
    assert_eq!(go("\x1b[;7H"), (6, 0));
    assert_eq!(go("\x1b[99;999H"), (199, 7));
    assert_eq!(go("\x1b[0;0H"), (0, 0));
    assert_eq!(go("\x1b[4;3f"), (2, 3));
    assert_eq!(go("\x1b[2A"), (2, 1));
    assert_eq!(go("\x1b[9A"), (2, 0));
    assert_eq!(go("\x1b[0B"), (2, 1));
    assert_eq!(go("\x1b[20B"), (2, 7));
    assert_eq!(go("\x1b[999C"), (199, 7));
    assert_eq!(go("\x1b[3D"), (196, 7));
    assert_eq!(go("\x1b[4;4H\x1b[2E"), (0, 5));
    assert_eq!(go("\x1b[4;4H\x1b[F"), (0, 2));
    assert_eq!(go("\x1b[10G"), (9, 2));
    assert_eq!(go("\x1b[3d"), (9, 2));
    assert_eq!(go("\x1b[5;5H\x1b[3`"), (2, 4));
    assert_eq!(go("\x1b[5;5H\x1b[2a"), (6, 4));
    assert_eq!(go("\x1b[5;5H\x1b[2e"), (4, 6));
    s.set_window(true, Rect::new(0, 3, 39, 10)).unwrap();
    put(&mut s, "\x1b[2;2H");
    assert_eq!(s.cursor(), (1, 4));
    put(&mut s, "\x1b[99;1H");
    assert_eq!(s.cursor(), (0, 10));
    put(&mut s, "\x1b[H\x1b[5A");
    assert_eq!(s.cursor(), (0, 3));
}

#[test]
fn deferred_wrap() {
    let mut s = screen();
    s.mode = 7;
    s.set_cursor(W - 3, 0).unwrap();
    put(&mut s, "abc");
    assert_eq!(s.cursor(), (199, 0));
    put(&mut s, "d");
    assert_eq!(s.cursor(), (1, 1));
    s.set_cursor(W - 3, 2).unwrap();
    put(&mut s, "xyz\r");
    assert_eq!(s.cursor(), (0, 2));
    s.set_cursor(W - 3, 3).unwrap();
    put(&mut s, "xyz\n");
    assert_eq!(s.cursor(), (0, 4));
    s.set_cursor(W - 3, 4).unwrap();
    put(&mut s, "xyz\x08");
    assert_eq!(s.cursor(), (198, 4));
    s.set_cursor(W - 3, 5).unwrap();
    put(&mut s, "xyz\x1b[2DQ");
    assert_eq!(s.cursor(), (198, 5));
    s.mode = 5;
    s.set_cursor(W - 3, 6).unwrap();
    put(&mut s, "abcdef");
    assert_eq!(&text(&s, 6)[197..], "abf");
}

#[test]
fn vt_erasing() {
    let letters = |s: &mut Screen, rows: i16| {
        for y in 0..rows {
            let t: Vec<u16> = (0..12).map(|x| u16::from(b'a') + ((x + y) % 26) as u16).collect();
            s.write_cells((0, y), &t, false).unwrap();
        }
    };
    let run = |seq: &str, rows: i16, window: Option<Rect>| -> Screen {
        let mut s = screen();
        s.mode = 7;
        letters(&mut s, rows);
        if let Some(w) = window {
            s.set_window(true, w).unwrap();
        }
        put(&mut s, "\x1b[44m");
        put(&mut s, seq);
        put(&mut s, "\x1b[0m");
        s
    };
    let s = run("\x1b[3;6H\x1b[J", 8, None);
    assert_eq!(text(&s, 2), "cdefg");
    assert_eq!(s.cell(5, 2).attr, 0x17);
    assert_eq!(s.cell(0, 7).attr, 0x17);
    assert_eq!(s.cell(0, 8).attr, 0x07);
    assert_eq!(s.cell(199, 2).attr, 0x17);
    let s = run("\x1b[3;6H\x1b[1K", 8, None);
    assert_eq!(text(&s, 2), "      ijklmn");
    let s = run("\x1b[3;6H\x1b[2J", 3, None);
    assert_eq!(s.cursor(), (5, 5));
    let s = run("\x1b[2;6H\x1b[2J", 3, None);
    assert_eq!(s.cursor(), (5, 4));
    assert_eq!(win(&s), (0, 3, 39, 10));
    assert_eq!(text(&s, 2), "cdefghijklmn");
    assert_eq!(s.cell(0, 3).attr, 0x17);
    assert_eq!(s.cell(0, 11).attr, 0x07);
    let s = run("\x1b[2;6H\x1b[2J", 0, None);
    assert_eq!(win(&s), (0, 0, 39, 7));
    let s = run("\x1b[2;6H\x1b[2J", 12, Some(Rect::new(0, 2, 39, 9)));
    assert_eq!(s.cursor(), (5, 5));
    assert_eq!(win(&s), (0, 4, 39, 11));
    assert_eq!(text(&s, 0), "ijklmnopqrst");
    let s = run("\x1b[3;6H\x1b[4X", 8, None);
    assert_eq!(text(&s, 2), "cdefg    lmn");
    let s = run("\x1b[3;6H\x1b[2@", 8, None);
    assert_eq!(&text(&s, 2)[..13], "cdefg  hijklm");
    let s = run("\x1b[3;6H\x1b[3P", 8, None);
    assert_eq!(text(&s, 2), "cdefgklmn");
    assert_eq!(s.cell(197, 2).attr, 0x17);
    let s = run("\x1b[3;6H\x1b[2L", 8, None);
    assert_eq!(s.cursor(), (0, 2));
    assert_eq!(text(&s, 4), "cdefghijklmn");
    assert_eq!(text(&s, 7), "fghijklmnopq");
    let s = run("\x1b[3;6H\x1b[M", 8, None);
    assert_eq!(text(&s, 2), "defghijklmno");
    assert_eq!(s.cell(0, 7).attr, 0x17);
    let s = run("\x1b[2S", 12, Some(Rect::new(0, 2, 39, 9)));
    assert_eq!(text(&s, 2), "efghijklmnop");
    assert_eq!(text(&s, 8), "");
    assert_eq!(text(&s, 10), "klmnopqrstuv");
    let s = run("\x1b[9;3H\n\n", 12, Some(Rect::new(0, 2, 39, 9)));
    assert_eq!(s.cursor(), (0, 11));
    assert_eq!(win(&s), (0, 4, 39, 11));
    assert_eq!(text(&s, 9), "jklmnopqrstu");
    assert_eq!(text(&s, 10), "");
    assert_eq!(s.cell(0, 11).attr, 0x17);
    let s = run("\x1b[1;3H\x1bM", 12, Some(Rect::new(0, 2, 39, 9)));
    assert_eq!(text(&s, 3), "cdefghijklmn");
    assert_eq!(text(&s, 9), "ijklmnopqrst");
    assert_eq!(text(&s, 10), "klmnopqrstuv");
}

#[test]
fn margins_saved_cursor_titles() {
    let mut s = screen();
    s.mode = 7;
    for y in 0..8 {
        let t: Vec<u16> = (0..12).map(|x| u16::from(b'a') + ((x + y) % 26) as u16).collect();
        s.write_cells((0, y), &t, false).unwrap();
    }
    put(&mut s, "\x1b[3;5r");
    assert_eq!(s.cursor(), (0, 0));
    put(&mut s, "\x1b[5;1H\nX\nY");
    assert_eq!(s.cursor(), (1, 4));
    put(&mut s, "\x1b[3;1H\x1bMZ");
    assert_eq!(s.cursor(), (1, 2));
    put(&mut s, "\x1b[S\x1b[r");
    assert_eq!(s.cursor(), (0, 0));
    assert_eq!(text(&s, 2), "efghijklmnop");
    assert_eq!(text(&s, 3), "X");
    assert_eq!(text(&s, 4), "");
    assert_eq!(text(&s, 5), "fghijklmnopq");

    let mut s = screen();
    s.mode = 7;
    put(&mut s, "\x1b[4;6H\x1b[31;44m\x1b7\x1b[1;1H\x1b[0m\x1b8x");
    assert_eq!((s.cursor(), s.attr), ((6, 3), 0x14));
    put(&mut s, "\x1b[2;2H\x1b[s\x1b[6;6H\x1b[uy");
    assert_eq!(s.cursor(), (2, 1));
    put(&mut s, "\x1b[?25l");
    assert!(!s.cursor_visible);
    put(&mut s, "\x1b[?25h\x1b[2 q");
    assert!(s.cursor_visible);
    assert_eq!(s.cursor_size, 25);
    let fx = put(&mut s, "\x1b]0;vt title\x07");
    assert_eq!(fx.title.as_deref(), Some(&"vt title".encode_utf16().collect::<Vec<u16>>()[..]));
    let fx = put(&mut s, "\x1b]2;second\x1b\\");
    assert_eq!(fx.title.as_deref(), Some(&"second".encode_utf16().collect::<Vec<u16>>()[..]));
    put(&mut s, "\x1b[?7l");
    assert_eq!(s.mode, 5);
    put(&mut s, "\x1b[?7h");
    assert_eq!(s.mode, 7);
    let fx = put(&mut s, "\x1b[3;7H\x1b[6n");
    assert_eq!(String::from_utf16(&fx.reply).unwrap(), "\x1b[3;7R");
}

#[test]
fn odd_and_split_sequences() {
    let mut s = screen();
    s.mode = 7;
    put(&mut s, "a\x1b[99zb\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18;19;20mc\x1b(0d\x1b(Be\x1b[?1hf\x1b[?1lg\x1b[?7lhi\x1b[?7h\x1b[1;199Hxyz");
    assert_eq!(s.cursor(), (1, 1));
    assert_eq!(s.cell(2, 0).attr, 0x400F);
    assert_eq!(s.cell(3, 0).ch, 0x240D);
    assert_eq!(text(&s, 1), "z");
    let mut s = screen();
    s.mode = 7;
    put(&mut s, "A\x1b[");
    put(&mut s, "3");
    put(&mut s, "1mB\x1b");
    put(&mut s, "[0mC");
    assert_eq!(text(&s, 0), "ABC");
    assert_eq!(s.cell(1, 0).attr, 4);
    let mut s = screen();
    s.mode = 7;
    put(&mut s, "\x1b(0lqkxmj\x1b(B");
    assert_eq!(s.read_cells((0, 0), 6, false), [0x250C, 0x2500, 0x2510, 0x2502, 0x2514, 0x2518]);
    let mut s = screen();
    s.mode = 7;
    put(&mut s, "x\x1bcy");
    assert_eq!(s.cursor(), (1, 0));
    assert_eq!(text(&s, 0), "y");
}

#[test]
fn alternate_screen() {
    let mut s = screen();
    s.mode = 7;
    put(&mut s, "main\x1b[?1049h");
    assert_eq!(s.size(), (40, 8));
    put(&mut s, "\x1b[Halt");
    assert_eq!(text(&s, 0), "alt");
    put(&mut s, "\x1b[?1049l");
    assert_eq!(s.size(), (W, H));
    assert_eq!(text(&s, 0), "main");
    assert_eq!(s.cursor(), (4, 0));
}

/// The Terminal's window resized while a program shows the alternate
/// screen: the alternate screen is the window's new size at once, and the
/// main screen comes back with the new size too (its window as wide as
/// the Terminal's, its text in place).
#[test]
fn alternate_screen_resized_with_the_window() {
    let mut s = Screen::new(100, 30, (100, 30), 7).unwrap();
    s.mode = 7;
    put(&mut s, "main line\r\n");
    put(&mut s, "\x1b[?1049h");
    assert_eq!(s.size(), (100, 30));
    s.host_resize(120, 40, false).unwrap();
    assert_eq!(s.size(), (120, 40), "the alternate screen is the window's size");
    assert_eq!(win(&s), (0, 0, 119, 39));
    put(&mut s, "\x1b[40;120Hz");
    assert_eq!(s.cell(119, 39).ch, u16::from(b'z'));
    s.host_resize(80, 20, false).unwrap();
    assert_eq!(s.size(), (80, 20), "smaller: no rows beyond the window");
    assert_eq!(win(&s), (0, 0, 79, 19));
    put(&mut s, "\x1b[?1049l");
    assert_eq!(s.size().0, 80, "the main screen took the new width");
    assert_eq!(win(&s).2 - win(&s).0 + 1, 80);
    assert_eq!(win(&s).3 - win(&s).1 + 1, 20);
    assert_eq!(text(&s, 0), "main line");
    assert_eq!(s.cursor(), (0, 1));
}

/// A snapshot of a very wide buffer copies only the window's columns, so
/// every row the Terminal shows fits in its reply.
#[test]
fn host_view_of_a_very_wide_buffer() {
    let mut s = Screen::new(32766, 40, (100, 30), 7).unwrap();
    s.largest = (32766, 40);
    s.set_window(true, Rect::new(500, 5, 599, 34)).unwrap();
    let room = 200_000 / 4;
    let v = s.host_view(0, 30, 0, 100, false, room);
    assert_eq!(v, View { first_row: 5, rows: 30, first_col: 500, cols: 100 });
    // Rows above the window (scrolled back), cut to the buffer.
    let v = s.host_view(-10, 30, 0, 100, false, room);
    assert_eq!(v, View { first_row: 0, rows: 30, first_col: 500, cols: 100 });
    // Absolute: a selection's rows and columns, cut to the buffer's edge.
    let v = s.host_view(38, 5, 32760, 20, true, room);
    assert_eq!(v, View { first_row: 38, rows: 2, first_col: 32760, cols: 6 });
    // Whole rows of the widest buffer: only as many as fit.
    let v = s.host_view(0, 30, -500, 32766, false, room);
    assert_eq!(v, View { first_row: 5, rows: 1, first_col: 0, cols: 32766 });
}
