/* Console screen buffers: ScrollConsoleScreenBuffer, ReadConsoleOutput and
   WriteConsoleOutput (also the rectangles they refuse), buffer sizes and
   windows, and writing without wrapping. Works on a screen buffer of its own (CreateConsoleScreenBuffer),
   200x12 with a 40x8 window: Windows will not make a screen buffer narrower
   than the console's window. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define W 200
#define H 12
static HANDLE b;

static void info(const char *what) {
    CONSOLE_SCREEN_BUFFER_INFO i;
    if (!GetConsoleScreenBufferInfo(b, &i)) {
        printf("%s: info failed %lu\n", what, GetLastError());
        return;
    }
    printf("%s: size %d %d cur %d %d attr %04x win %d %d %d %d\n", what, i.dwSize.X, i.dwSize.Y, i.dwCursorPosition.X, i.dwCursorPosition.Y, i.wAttributes,
           i.srWindow.Left, i.srWindow.Top, i.srWindow.Right, i.srWindow.Bottom);
}

/* Rows y0..y1 of the buffer, columns x0..x1: characters, then attributes
   where they change. */
static void dump(const char *what, int x0, int x1, int y0, int y1) {
    printf("%s:\n", what);
    for (SHORT y = (SHORT)y0; y <= y1; y++) {
        WCHAR line[256];
        WORD attrs[256];
        DWORD n = 0, m = 0;
        COORD at = {(SHORT)x0, y};
        ReadConsoleOutputCharacterW(b, line, x1 - x0 + 1, at, &n);
        ReadConsoleOutputAttribute(b, attrs, x1 - x0 + 1, at, &m);
        printf(" %2d |", y);
        for (DWORD k = 0; k < n; k++)
            putchar(line[k] < 32 ? '?' : line[k] < 127 ? (char)line[k] : '#');
        printf("|");
        WORD last = 0xFFFF;
        for (DWORD k = 0; k < m; k++) {
            if (attrs[k] != last) {
                printf(" %lu:%x", k + x0, attrs[k]);
                last = attrs[k];
            }
        }
        printf("\n");
    }
}

static void put(const char *s) {
    DWORD n = 0;
    BOOL ok = WriteConsoleA(b, s, (DWORD)strlen(s), &n, NULL);
    if (!ok || n != strlen(s))
        printf("write %d %lu err %lu\n", ok, n, GetLastError());
}

static void at(SHORT x, SHORT y) {
    COORD c = {x, y};
    if (!SetConsoleCursorPosition(b, c))
        printf("cursor %d %d failed %lu\n", x, y, GetLastError());
}

/* A pattern: row y holds letters starting at 'A' + y, attribute 0x10 * (y % 8) + x % 16. */
static void pattern(void) {
    for (SHORT y = 0; y < H; y++) {
        WCHAR line[W];
        WORD attrs[W];
        for (int x = 0; x < W; x++) {
            line[x] = (WCHAR)('A' + (y + x) % 26);
            attrs[x] = (WORD)(0x10 * (y % 8) + x % 16);
        }
        COORD c = {0, y};
        DWORD n;
        WriteConsoleOutputCharacterW(b, line, W, c, &n);
        WriteConsoleOutputAttribute(b, attrs, W, c, &n);
    }
}

static void window(SHORT l, SHORT t, SHORT r, SHORT bt) {
    SMALL_RECT w = {l, t, r, bt};
    if (!SetConsoleWindowInfo(b, TRUE, &w))
        printf("window %d %d %d %d failed %lu\n", l, t, r, bt, GetLastError());
}

static void scroll(const char *what, SHORT l, SHORT t, SHORT r, SHORT bt, const SMALL_RECT *clip, SHORT dx, SHORT dy, WCHAR ch, WORD attr) {
    SMALL_RECT s = {l, t, r, bt};
    COORD d = {dx, dy};
    CHAR_INFO fill;
    fill.Char.UnicodeChar = ch;
    fill.Attributes = attr;
    pattern();
    SetLastError(0);
    BOOL ok = ScrollConsoleScreenBufferW(b, &s, clip, d, &fill);
    DWORD e = GetLastError();
    printf("%s: %d err %lu rect %d %d %d %d\n", what, ok, e, s.Left, s.Top, s.Right, s.Bottom);
    dump(what, 0, 12, 0, 7);
}

static void show_rect(const char *what, BOOL ok, SMALL_RECT r) {
    DWORD e = GetLastError();
    printf("%s: %d err %lu -> %d %d %d %d\n", what, ok, ok ? 0 : e, r.Left, r.Top, r.Right, r.Bottom);
}

/* The rectangles Read/WriteConsoleOutput refuse: region, array size and
   the place in it, read then written (the error and the rectangle handed
   back). The array is the middle of a larger one, so that no case reads
   or writes outside memory of ours. Left out: a place or array height
   near -32768, where Windows's read succeeds writing above the array,
   and an array with exactly 32767 cells of room to the right or below the
   place, where Windows's read succeeds and copies nothing. */
static CHAR_INFO edge_cells[4 * 65536];

static void edge(const char *what, SHORT ax, SHORT ay, SHORT cx, SHORT cy, SHORT l, SHORT t, SHORT r, SHORT bt) {
    for (int w = 0; w < 2; w++) {
        COORD bs = {ax, ay}, bc = {cx, cy};
        SMALL_RECT rr = {l, t, r, bt};
        CHAR_INFO *mid = edge_cells + 65536;
        char name[96];
        SetLastError(0);
        BOOL ok = w ? WriteConsoleOutputW(b, mid, bs, bc, &rr) : ReadConsoleOutputW(b, mid, bs, bc, &rr);
        snprintf(name, sizeof name, "%s %s", w ? "write" : "read", what);
        show_rect(name, ok, rr);
    }
}

static void edges(void) {
    edge("array 0 wide", 0, 4, 0, 0, 0, 0, 3, 3);
    edge("array -1 wide", -1, 4, 0, 0, 0, 0, 3, 3);
    edge("array -1 wide at -2", -1, 4, -2, 0, 0, 0, 3, 3);
    edge("place -1", 6, 4, -1, 0, 0, 0, 3, 3);
    edge("place y -1", 6, 4, 0, -1, 0, 0, 3, 3);
    edge("place past the array", 6, 4, 6, 0, 0, 0, 3, 3);
    edge("place below the array", 6, 4, 0, 4, 0, 0, 3, 3);
    edge("empty across", 6, 4, 0, 0, 5, 0, 3, 3);
    edge("empty down", 6, 4, 0, 0, 0, 5, 3, 3);
    edge("width -1, two rows", 6, 4, 0, 0, 5, 1, 3, 2);
    edge("width 0", 6, 4, 0, 0, 5, 1, 4, 2);
    edge("all negative", 6, 4, 0, 0, -5, -5, -1, -1);
    edge("left of the buffer", 6, 4, 0, 0, -5, 0, -1, 2);
    edge("above the buffer", 6, 4, 0, 0, 0, -5, 2, -1);
    edge("right of the buffer", 6, 4, 0, 0, W, 0, W + 3, 3);
    edge("below the buffer", 6, 4, 0, 0, 0, H, 3, H + 3);
    edge("huge width", 6, 4, 0, 0, -32768, 0, 32767, 2);
    edge("huge height", 6, 4, 0, 0, 0, -32768, 2, 32767);
    edge("width 32773", 6, 4, 0, 0, -5, 1, 32767, 2);
    edge("width 65535", 6, 4, 0, 0, -32767, 1, 32767, 2);
    edge("right edge wraps", 6, 4, 0, 0, 5, 1, -32768, 2);
    edge("left 32766", 6, 4, 0, 0, 32766, 1, -32768, 2);
    edge("left 32760", 6, 4, 0, 0, 32760, 0, 32767, 3);
    edge("left 32767", 6, 4, 0, 0, 32767, 0, 32767, 3);
    edge("one cell above left", 6, 4, 0, 0, -1, -1, -1, -1);
    edge("corner -32768", 6, 4, 0, 0, -32768, -32768, -32768, -32768);
    edge("array 32766 wide", 32766, 1, 0, 0, 0, 0, 3, 0);
    edge("array 2x32767 at 32766", 2, 32767, 0, 32766, 0, 0, 3, 0);
    edge("array -32768 wide", -32768, 1, 0, 0, 0, 0, 3, 0);
    edge("array -32768 at 1", -32768, 4, 1, 0, 2, 1, 5, 2);
    edge("array -32768 at 5", -32768, 4, 5, 0, 2, 1, 5, 2);
    edge("array 1x1", 1, 1, 0, 0, 0, 0, W - 1, H - 1);
    edge("array 400x400 at 100,100", 400, 400, 100, 100, 0, 0, W - 1, H - 1);
    {
        CHAR_INFO a[4];
        COORD s = {2, 2}, o = {0, 0};
        SMALL_RECT r = {5, 0, 3, 1};
        SetLastError(0);
        BOOL ok = ReadConsoleOutputA(b, a, s, o, &r);
        show_rect("read ansi empty", ok, r);
        r.Left = 5; r.Top = 0; r.Right = 3; r.Bottom = 1;
        SetLastError(0);
        ok = WriteConsoleOutputA(b, a, s, o, &r);
        show_rect("write ansi empty", ok, r);
        r.Left = 0; r.Top = 0; r.Right = 1; r.Bottom = 1;
        o.X = 3;
        SetLastError(0);
        ok = ReadConsoleOutputA(b, a, s, o, &r);
        show_rect("read ansi place past", ok, r);
        r.Left = 0; r.Top = 0; r.Right = 1; r.Bottom = 1;
        SetLastError(0);
        ok = WriteConsoleOutputA(b, a, s, o, &r);
        show_rect("write ansi place past", ok, r);
    }
}

int main(void) {
    b = CreateConsoleScreenBuffer(GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, CONSOLE_TEXTMODE_BUFFER, NULL);
    if (b == INVALID_HANDLE_VALUE) {
        printf("no screen buffer %lu\n", GetLastError());
        return 1;
    }
    window(0, 0, 39, 7);
    COORD size = {W, H};
    if (!SetConsoleScreenBufferSize(b, size)) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the host console refuses a %dx%d screen buffer (error %lu)\n", W, H, GetLastError());
        return 0;
    }
    info("made");

    /* Scrolling rectangles. */
    scroll("up 2", 0, 2, 9, 6, NULL, 0, 0, L'.', 0x07);
    scroll("down 1 right 2", 1, 1, 5, 4, NULL, 3, 2, L'-', 0x4E);
    SMALL_RECT clip = {2, 1, 6, 5};
    scroll("clipped", 0, 0, 9, 6, &clip, 1, 2, L'+', 0x2A);
    scroll("source off left", -3, 1, 3, 3, NULL, 5, 5, L'!', 0x17);
    scroll("dest off top", 2, 2, 6, 4, NULL, 4, -2, L'*', 0x71);
    scroll("no overlap", 0, 0, 2, 1, NULL, 8, 4, L'~', 0x5F);
    scroll("empty source", 5, 5, 4, 6, NULL, 0, 0, L'x', 0x07);
    scroll("source outside", 300, 0, 310, 3, NULL, 0, 0, L'x', 0x07);
    SMALL_RECT clip2 = {9, 9, 3, 3};
    scroll("empty clip", 0, 0, 5, 5, &clip2, 1, 1, L'x', 0x07);
    scroll("whole buffer up", 0, 0, W - 1, H - 1, NULL, 0, -3, L' ', 0x07);
    {
        SMALL_RECT s = {0, 0, 5, 5};
        COORD d = {1, 1};
        CHAR_INFO fill;
        fill.Char.AsciiChar = (CHAR)0x82;
        fill.Attributes = 0x07;
        pattern();
        BOOL ok = ScrollConsoleScreenBufferA(b, &s, NULL, d, &fill);
        printf("ansi fill: %d\n", ok);
        dump("ansi fill", 0, 7, 0, 2);
        WCHAR c;
        DWORD n;
        COORD o = {0, 0};
        ReadConsoleOutputCharacterW(b, &c, 1, o, &n);
        printf("ansi fill char %04x\n", c);
    }

    /* ReadConsoleOutput and WriteConsoleOutput. */
    pattern();
    CHAR_INFO cells[6 * 4];
    memset(cells, 0xEE, sizeof cells);
    COORD bs = {6, 4}, bc = {0, 0};
    SMALL_RECT r = {2, 1, 5, 2};
    SetLastError(0);
    BOOL ok = ReadConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("read 4x2", ok, r);
    for (int k = 0; k < 24; k++)
        printf("%s%04x/%04x", k % 6 ? " " : "\n ", cells[k].Char.UnicodeChar, cells[k].Attributes);
    printf("\n");
    memset(cells, 0xEE, sizeof cells);
    r.Left = W - 2; r.Top = H - 2; r.Right = W + 5; r.Bottom = H + 5;
    bc.X = 1; bc.Y = 1;
    SetLastError(0);
    ok = ReadConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("read clipped by buffer", ok, r);
    for (int k = 0; k < 24; k++)
        printf("%s%04x/%04x", k % 6 ? " " : "\n ", cells[k].Char.UnicodeChar, cells[k].Attributes);
    printf("\n");
    r.Left = 0; r.Top = 0; r.Right = 9; r.Bottom = 9;
    bc.X = 4; bc.Y = 2;
    SetLastError(0);
    ok = ReadConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("read clipped by array", ok, r);
    r.Left = 0; r.Top = 0; r.Right = 3; r.Bottom = 3;
    bc.X = 6; bc.Y = 0;
    SetLastError(0);
    ok = ReadConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("read coord outside array", ok, r);
    r.Left = 5; r.Top = 5; r.Right = 3; r.Bottom = 3;
    bc.X = 0; bc.Y = 0;
    SetLastError(0);
    ok = ReadConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("read empty", ok, r);
    r.Left = W; r.Top = 0; r.Right = W + 3; r.Bottom = 3;
    SetLastError(0);
    ok = ReadConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("read outside buffer", ok, r);
    r.Left = -2; r.Top = -1; r.Right = 1; r.Bottom = 1;
    memset(cells, 0xEE, sizeof cells);
    SetLastError(0);
    ok = ReadConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("read negative", ok, r);
    for (int k = 0; k < 24; k++)
        printf("%s%04x/%04x", k % 6 ? " " : "\n ", cells[k].Char.UnicodeChar, cells[k].Attributes);
    printf("\n");

    for (int k = 0; k < 24; k++) {
        cells[k].Char.UnicodeChar = (WCHAR)('a' + k);
        cells[k].Attributes = (WORD)(0x40 + k);
    }
    pattern();
    r.Left = 1; r.Top = 1; r.Right = 3; r.Bottom = 2;
    bc.X = 2; bc.Y = 1;
    SetLastError(0);
    ok = WriteConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("write 3x2", ok, r);
    r.Left = W - 2; r.Top = H - 1; r.Right = W + 2; r.Bottom = H + 2;
    bc.X = 0; bc.Y = 0;
    SetLastError(0);
    ok = WriteConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("write clipped", ok, r);
    r.Left = 6; r.Top = 3; r.Right = 20; r.Bottom = 20;
    bc.X = 3; bc.Y = 2;
    SetLastError(0);
    ok = WriteConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("write clipped by array", ok, r);
    r.Left = -3; r.Top = 5; r.Right = 1; r.Bottom = 5;
    bc.X = 0; bc.Y = 0;
    SetLastError(0);
    ok = WriteConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("write negative", ok, r);
    r.Left = 0; r.Top = 6; r.Right = 3; r.Bottom = 6;
    bc.X = 7; bc.Y = 0;
    SetLastError(0);
    ok = WriteConsoleOutputW(b, cells, bs, bc, &r);
    show_rect("write coord outside", ok, r);
    dump("written", 0, 12, 0, 7);
    dump("written corner", W - 4, W - 1, H - 2, H - 1);
    {
        CHAR_INFO a[3];
        a[0].Char.AsciiChar = (CHAR)0x82; a[0].Attributes = 0x1F;
        a[1].Char.AsciiChar = (CHAR)0xC4; a[1].Attributes = 0x2F;
        a[2].Char.AsciiChar = 'q'; a[2].Attributes = 0x3F;
        COORD s3 = {3, 1}, o = {0, 0};
        SMALL_RECT r3 = {0, 8, 2, 8};
        ok = WriteConsoleOutputA(b, a, s3, o, &r3);
        show_rect("write ansi", ok, r3);
        WCHAR wb[3];
        DWORD n;
        COORD c8 = {0, 8};
        ReadConsoleOutputCharacterW(b, wb, 3, c8, &n);
        printf("ansi written as %04x %04x %04x\n", wb[0], wb[1], wb[2]);
        memset(a, 0, sizeof a);
        r3.Left = 0; r3.Top = 8; r3.Right = 2; r3.Bottom = 8;
        ok = ReadConsoleOutputA(b, a, s3, o, &r3);
        printf("ansi read %d %02x/%x %02x/%x %02x/%x\n", ok, (unsigned char)a[0].Char.AsciiChar, a[0].Attributes, (unsigned char)a[1].Char.AsciiChar,
               a[1].Attributes, (unsigned char)a[2].Char.AsciiChar, a[2].Attributes);
    }

    /* What they refuse. */
    pattern();
    edges();
    dump("after the refused rectangles", 0, 12, 0, 3);

    /* Sizes and windows. */
    pattern();
    at(10, 5);
    window(0, 0, 39, 7);
    info("before size");
    size.X = W; size.Y = 9;
    SetLastError(0);
    ok = SetConsoleScreenBufferSize(b, size);
    printf("shrink height: %d err %lu\n", ok, ok ? 0 : GetLastError());
    info("shrunk");
    dump("shrunk", 0, 8, 0, 8);
    size.X = W; size.Y = H;
    ok = SetConsoleScreenBufferSize(b, size);
    printf("grow: %d\n", ok);
    info("grown");
    dump("grown", 0, 8, 6, 11);
    /* Text only in the top rows, the cursor above the new bottom: nothing
       has to go. (Windows also joins wrapped lines again when the width
       changes, which OpOS does not do; no width changes here with text.) */
    pattern();
    {
        COORD o = {0, 5};
        DWORD n;
        FillConsoleOutputCharacterA(b, ' ', W * (H - 5), o, &n);
    }
    at(10, 2);
    size.X = W; size.Y = 9;
    ok = SetConsoleScreenBufferSize(b, size);
    printf("shrink below text: %d\n", ok);
    {
        /* Where Windows puts the window here (one row down) is left out:
           OpOS keeps it where it was. */
        CONSOLE_SCREEN_BUFFER_INFO i;
        GetConsoleScreenBufferInfo(b, &i);
        printf("shrunk below text: size %d %d cur %d %d\n", i.dwSize.X, i.dwSize.Y, i.dwCursorPosition.X, i.dwCursorPosition.Y);
    }
    dump("shrunk below text", 0, 8, 0, 8);
    size.X = W; size.Y = H;
    SetConsoleScreenBufferSize(b, size);
    size.X = W; size.Y = 7;
    SetLastError(0);
    ok = SetConsoleScreenBufferSize(b, size);
    printf("smaller than window: %d err %lu\n", ok, ok ? 0 : GetLastError());
    at(5, 11);
    info("cursor at bottom");
    size.X = W; size.Y = 10;
    ok = SetConsoleScreenBufferSize(b, size);
    printf("shrink under cursor: %d\n", ok);
    info("cursor clipped");
    size.X = W; size.Y = H;
    SetConsoleScreenBufferSize(b, size);

    window(0, 0, 39, 7);
    SMALL_RECT rel = {2, 1, 2, 1};
    ok = SetConsoleWindowInfo(b, FALSE, &rel);
    printf("relative: %d\n", ok);
    info("relative");
    SMALL_RECT bad = {0, 0, W, 5};
    SetLastError(0);
    ok = SetConsoleWindowInfo(b, TRUE, &bad);
    printf("window wider than buffer: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SMALL_RECT bad2 = {5, 0, 4, 5};
    SetLastError(0);
    ok = SetConsoleWindowInfo(b, TRUE, &bad2);
    printf("window inverted: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SMALL_RECT bad3 = {-1, 0, 10, 5};
    SetLastError(0);
    ok = SetConsoleWindowInfo(b, TRUE, &bad3);
    printf("window negative: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SMALL_RECT one = {3, 3, 3, 3};
    ok = SetConsoleWindowInfo(b, TRUE, &one);
    printf("window 1x1: %d\n", ok);
    info("one cell");
    SMALL_RECT bottom = {160, 4, 199, 11};
    ok = SetConsoleWindowInfo(b, TRUE, &bottom);
    printf("window bottom right: %d\n", ok);
    info("bottom right");
    SMALL_RECT rel2 = {-200, -20, -200, -20};
    SetLastError(0);
    ok = SetConsoleWindowInfo(b, FALSE, &rel2);
    printf("relative too far: %d err %lu\n", ok, ok ? 0 : GetLastError());
    info("after relative too far");

    /* Without wrapping: what happens at the end of a line. */
    window(0, 0, 39, 7);
    SetConsoleMode(b, ENABLE_PROCESSED_OUTPUT);
    {
        COORD o = {0, 0};
        DWORD n;
        FillConsoleOutputCharacterA(b, ' ', W * H, o, &n);
        FillConsoleOutputAttribute(b, 7, W * H, o, &n);
    }
    at(W - 4, 0);
    put("ABCDEFG");
    info("nowrap 7 from W-4");
    at(W - 4, 1);
    put("ABC");
    info("nowrap 3 from W-4");
    put("DE");
    info("nowrap then 2");
    at(W - 1, 2);
    put("X");
    info("nowrap last col");
    put("Y");
    info("nowrap last col 2");
    put("\tT");
    info("nowrap tab");
    at(W - 2, 3);
    put("12\b3");
    info("nowrap backspace");
    dump("nowrap", W - 8, W - 1, 0, 4);
    SetConsoleMode(b, 0);
    at(W - 4, 5);
    put("abcdefg");
    info("raw nowrap 7 from W-4");
    at(W - 2, 6);
    put("\r\n12");
    info("raw nowrap controls");
    dump("raw nowrap", W - 8, W - 1, 5, 6);
    dump("raw nowrap start", 0, 7, 5, 7);
    SetConsoleMode(b, ENABLE_WRAP_AT_EOL_OUTPUT);
    at(W - 2, 8);
    put("wxyz");
    info("raw wrap");
    dump("raw wrap", 0, 4, 8, 9);
    SetConsoleMode(b, ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT);

    /* Scrolling at the bottom keeps the attribute of what scrolls in. */
    SetConsoleTextAttribute(b, 0x5A);
    at(0, H - 1);
    put("bottom\n");
    info("scroll attr");
    dump("scroll attr", 0, 8, H - 3, H - 1);
    SetConsoleTextAttribute(b, 7);

    /* Modes of a screen buffer. */
    DWORD m;
    for (DWORD v = 0; v <= 0x40; v = v ? v << 1 : 1) {
        SetLastError(0);
        ok = SetConsoleMode(b, v);
        DWORD e = GetLastError();
        GetConsoleMode(b, &m);
        printf("output mode %lx: %d err %lu now %lx\n", v, ok, ok ? 0 : e, m);
    }
    SetLastError(0);
    ok = SetConsoleMode(b, 0x1F);
    GetConsoleMode(b, &m);
    printf("output mode 1f: %d now %lx\n", ok, m);
    CloseHandle(b);
    return 0;
}
