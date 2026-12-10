/* Console screen buffers: writing, the cursor, wrapping and scrolling,
   fills, characters and attributes read back. Works on a screen buffer of
   its own (CreateConsoleScreenBuffer), made 200x12 with a 40x8 window (Windows will not make a screen buffer narrower than
   the console's window), so
   what the host's console looks like does not matter. */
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

static void dump(const char *what) {
    CONSOLE_SCREEN_BUFFER_INFO i;
    GetConsoleScreenBufferInfo(b, &i);
    printf("%s:\n", what);
    for (SHORT y = 0; y < i.dwSize.Y; y++) {
        WCHAR line[256];
        WORD attrs[256];
        DWORD n = 0, m = 0;
        COORD at = {0, y};
        ReadConsoleOutputCharacterW(b, line, i.dwSize.X, at, &n);
        ReadConsoleOutputAttribute(b, attrs, i.dwSize.X, at, &m);
        DWORD len = n;
        while (len > 0 && line[len - 1] == ' ')
            len--;
        printf(" %2d |", y);
        for (DWORD k = 0; k < len; k++)
            putchar(line[k] < 32 ? '?' : line[k] < 127 ? (char)line[k] : '#');
        printf("|");
        WORD last = 0xFFFF;
        for (DWORD k = 0; k < m; k++) {
            if (attrs[k] != last) {
                printf(" %lu:%x", k, attrs[k]);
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

static void rep(char ch, int count) {
    char s[1024];
    memset(s, ch, count);
    s[count] = 0;
    put(s);
}

static void at(SHORT x, SHORT y) {
    COORD c = {x, y};
    if (!SetConsoleCursorPosition(b, c))
        printf("cursor %d %d failed %lu\n", x, y, GetLastError());
}

static void reset(void) {
    COORD o = {0, 0};
    DWORD n;
    CONSOLE_SCREEN_BUFFER_INFO i;
    GetConsoleScreenBufferInfo(b, &i);
    FillConsoleOutputCharacterA(b, ' ', i.dwSize.X * i.dwSize.Y, o, &n);
    FillConsoleOutputAttribute(b, 7, i.dwSize.X * i.dwSize.Y, o, &n);
    SetConsoleTextAttribute(b, 7);
    SMALL_RECT w = {0, 0, i.srWindow.Right - i.srWindow.Left, i.srWindow.Bottom - i.srWindow.Top};
    SetConsoleWindowInfo(b, TRUE, &w);
    at(0, 0);
}

int main(void) {
    b = CreateConsoleScreenBuffer(GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, CONSOLE_TEXTMODE_BUFFER, NULL);
    if (b == INVALID_HANDLE_VALUE) {
        printf("no screen buffer %lu\n", GetLastError());
        return 1;
    }
    DWORD mode = 0;
    GetConsoleMode(b, &mode);
    printf("new buffer mode %lx\n", mode);
    CONSOLE_CURSOR_INFO ci;
    GetConsoleCursorInfo(b, &ci);
    printf("cursor info %lu %d\n", ci.dwSize, ci.bVisible);
    {
        CONSOLE_SCREEN_BUFFER_INFO i;
        GetConsoleScreenBufferInfo(b, &i);
        printf("new buffer cur %d %d attr %04x\n", i.dwCursorPosition.X, i.dwCursorPosition.Y, i.wAttributes);
    }
    SMALL_RECT w = {0, 0, 39, 7};
    if (!SetConsoleWindowInfo(b, TRUE, &w))
        printf("window failed %lu\n", GetLastError());
    COORD size = {W, H};
    if (!SetConsoleScreenBufferSize(b, size)) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the host console refuses a %dx%d screen buffer (error %lu)\n", W, H, GetLastError());
        return 0;
    }
    info("made");
    reset();
    info("reset");

    /* Plain text, wrapping at the end of a line. */
    put("Hello, world");
    info("hello");
    rep('.', W - 14);
    put(" and more text that wraps");
    info("wrapped");
    dump("after wrap");

    /* Control characters with processed output. */
    reset();
    put("ab\rc\n");
    put("x\ty\tz\n");
    put("12345\b\b9\n");
    put("bell\a!\n");
    info("controls");
    dump("controls");
    /* Tab near the end of the line, backspace at the start of a line. */
    reset();
    rep('-', W - 3);
    put("\tX");
    info("tab at end");
    at(0, 3);
    put("\bQ");
    info("backspace at start");
    at(W - 1, 4);
    put("\t");
    info("tab at last column");
    dump("tab and backspace");

    /* Exactly filling a line: where the cursor goes. */
    reset();
    rep('=', W);
    info("full line");
    put("A");
    info("next char");
    at(0, 3);
    rep('+', W);
    put("\n");
    info("full line then newline");
    at(0, 5);
    rep('~', W);
    put("\r");
    info("full line then cr");
    at(0, 7);
    rep('^', W);
    put("\b");
    info("full line then backspace");
    dump("full line");

    /* Scrolling at the bottom of the buffer. */
    reset();
    for (int k = 0; k < H + 3; k++) {
        char s[16];
        sprintf(s, "line %d\n", k);
        put(s);
    }
    info("scrolled");
    dump("scrolled");

    /* Without wrapping: the last column is overwritten. */
    reset();
    SetConsoleMode(b, ENABLE_PROCESSED_OUTPUT);
    rep('0', W - 2);
    put("XYZ");
    info("nowrap");
    put("\nnext");
    info("nowrap newline");
    dump("nowrap");
    /* Without processing: control characters are drawn. */
    reset();
    SetConsoleMode(b, ENABLE_WRAP_AT_EOL_OUTPUT);
    put("a\rb\nc\td\be\a");
    info("raw");
    {
        WCHAR raw[16];
        DWORD n;
        COORD o = {0, 0};
        ReadConsoleOutputCharacterW(b, raw, 11, o, &n);
        printf("raw chars");
        for (DWORD k = 0; k < n; k++)
            printf(" %04x", raw[k]);
        printf("\n");
    }
    SetConsoleMode(b, 0);
    at(0, 2);
    rep('r', W + 2);
    info("raw nowrap");
    dump("raw");
    SetConsoleMode(b, ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT);

    /* Text attributes. */
    reset();
    SetConsoleTextAttribute(b, 0x1E);
    put("blue");
    SetConsoleTextAttribute(b, 0x0C);
    put("red\n");
    SetConsoleTextAttribute(b, 0xC0F0);
    put("lvb");
    info("attributes");
    SetConsoleTextAttribute(b, 0x4F);
    put("\n\tt");
    info("attributes newline");
    SetConsoleTextAttribute(b, 7);
    dump("attributes");

    /* Fills. */
    reset();
    COORD c = {W - 5, 1};
    DWORD n = 12345;
    BOOL ok = FillConsoleOutputCharacterA(b, '*', 10, c, &n);
    printf("fill char %d %lu\n", ok, n);
    c.X = 2; c.Y = 2;
    ok = FillConsoleOutputAttribute(b, 0x2F, W + 5, c, &n);
    printf("fill attr %d %lu\n", ok, n);
    c.X = W - 2; c.Y = H - 1;
    ok = FillConsoleOutputCharacterW(b, L'#', 100, c, &n);
    printf("fill past end %d %lu\n", ok, n);
    c.X = W; c.Y = 0;
    n = 12345;
    SetLastError(0);
    ok = FillConsoleOutputCharacterA(b, '!', 3, c, &n);
    printf("fill x out %d %lu err %lu\n", ok, n, GetLastError());
    c.X = 0; c.Y = H;
    n = 12345;
    SetLastError(0);
    ok = FillConsoleOutputCharacterA(b, '!', 3, c, &n);
    printf("fill y out %d %lu err %lu\n", ok, n, GetLastError());
    c.X = -1; c.Y = 0;
    n = 12345;
    SetLastError(0);
    ok = FillConsoleOutputAttribute(b, 0x11, 3, c, &n);
    printf("fill negative %d %lu err %lu\n", ok, n, GetLastError());
    c.X = 0; c.Y = 0;
    n = 12345;
    ok = FillConsoleOutputCharacterA(b, '!', 0, c, &n);
    printf("fill zero %d %lu\n", ok, n);
    c.X = 0; c.Y = 4;
    ok = FillConsoleOutputCharacterW(b, 0x00e9, 3, c, &n);
    printf("fill wide %d %lu\n", ok, n);
    c.X = 0; c.Y = 5;
    ok = FillConsoleOutputCharacterA(b, (char)0x82, 3, c, &n);
    printf("fill ansi 82 %d %lu\n", ok, n);
    c.X = 0; c.Y = 6;
    ok = FillConsoleOutputAttribute(b, 0xFFFF, 2, c, &n);
    printf("fill attr ffff %d %lu\n", ok, n);
    info("fills");
    dump("fills");
    {
        WCHAR rw[4];
        c.X = 0; c.Y = 5;
        ReadConsoleOutputCharacterW(b, rw, 1, c, &n);
        printf("ansi 82 reads as %04x\n", rw[0]);
    }

    /* Characters and attributes written at a place. */
    reset();
    c.X = W - 4; c.Y = 3;
    ok = WriteConsoleOutputCharacterA(b, "abcdefgh", 8, c, &n);
    printf("write chars %d %lu\n", ok, n);
    WORD attrs[6] = {0x10, 0x20, 0x30, 0x40, 0x50, 0x60};
    c.X = W - 2; c.Y = H - 1;
    ok = WriteConsoleOutputAttribute(b, attrs, 6, c, &n);
    printf("write attrs at end %d %lu\n", ok, n);
    c.X = 0; c.Y = 0;
    ok = WriteConsoleOutputCharacterW(b, L"\x263A\r\n\t", 4, c, &n);
    printf("write controls %d %lu\n", ok, n);
    c.X = W; c.Y = 0;
    SetLastError(0);
    ok = WriteConsoleOutputCharacterA(b, "zz", 2, c, &n);
    printf("write chars out %d %lu err %lu\n", ok, n, GetLastError());
    WCHAR rb[8] = {0};
    c.X = W - 3; c.Y = 3;
    ok = ReadConsoleOutputCharacterW(b, rb, 6, c, &n);
    printf("read chars %d %lu %04x %04x %04x %04x %04x %04x\n", ok, n, rb[0], rb[1], rb[2], rb[3], rb[4], rb[5]);
    c.X = W - 1; c.Y = H - 1;
    ok = ReadConsoleOutputCharacterW(b, rb, 6, c, &n);
    printf("read at end %d %lu\n", ok, n);
    c.X = 0; c.Y = H;
    SetLastError(0);
    n = 12345;
    ok = ReadConsoleOutputCharacterW(b, rb, 6, c, &n);
    printf("read out %d %lu err %lu\n", ok, n, GetLastError());
    char ra[8] = {0};
    c.X = 0; c.Y = 0;
    ok = ReadConsoleOutputCharacterA(b, ra, 4, c, &n);
    printf("read ansi %d %lu %02x %02x %02x %02x\n", ok, n, (unsigned char)ra[0], (unsigned char)ra[1], (unsigned char)ra[2], (unsigned char)ra[3]);
    WORD ar[4];
    c.X = W - 2; c.Y = H - 1;
    ok = ReadConsoleOutputAttribute(b, ar, 4, c, &n);
    printf("read attrs %d %lu %x %x\n", ok, n, ar[0], ar[1]);
    info("written at");
    dump("written at");

    /* The cursor: positions, out of range, and its shape. */
    reset();
    at(W - 1, H - 1);
    info("cursor corner");
    at(W, 0);
    at(0, H);
    at(-1, 0);
    info("cursor after bad");
    at(5, 10);
    info("cursor below window");
    at(5, 1);
    info("cursor back up");
    at(60, 1);
    info("cursor right of window");
    at(2, 1);
    info("cursor left again");
    at(5, 9);
    info("cursor just below");
    ci.dwSize = 0; ci.bVisible = TRUE;
    SetLastError(0);
    printf("cursor size 0: %d %lu\n", SetConsoleCursorInfo(b, &ci), GetLastError());
    ci.dwSize = 101;
    SetLastError(0);
    printf("cursor size 101: %d %lu\n", SetConsoleCursorInfo(b, &ci), GetLastError());
    ci.dwSize = 50; ci.bVisible = FALSE;
    printf("cursor size 50 hidden: %d\n", SetConsoleCursorInfo(b, &ci));
    ci.bVisible = 7;
    printf("cursor visible 7: %d\n", SetConsoleCursorInfo(b, &ci));
    GetConsoleCursorInfo(b, &ci);
    printf("cursor info %lu %d\n", ci.dwSize, ci.bVisible);
    ci.dwSize = 100; ci.bVisible = TRUE;
    printf("cursor size 100: %d\n", SetConsoleCursorInfo(b, &ci));
    GetConsoleCursorInfo(b, &ci);
    printf("cursor info %lu %d\n", ci.dwSize, ci.bVisible);

    /* Writing at the bottom right corner. */
    reset();
    at(W - 1, H - 1);
    put("Z");
    info("corner write");
    put("Y");
    info("corner write 2");
    dump("corner");

    /* A long write that scrolls several times. */
    reset();
    for (int k = 0; k < 250; k++)
        put("0123456789");
    info("long");
    dump("long");

    /* Wide text. */
    reset();
    WriteConsoleW(b, L"caf\x00e9 \x2500\x2502\x250c\x2510 \x00fc", 11, &n, NULL);
    printf("wide written %lu\n", n);
    info("wide");
    c.X = 0; c.Y = 0;
    ok = ReadConsoleOutputCharacterW(b, rb, 7, c, &n);
    printf("read wide %lu %04x %04x %04x %04x %04x %04x %04x\n", n, rb[0], rb[1], rb[2], rb[3], rb[4], rb[5], rb[6]);
    ok = ReadConsoleOutputCharacterA(b, ra, 7, c, &n);
    printf("read wide ansi %lu %02x %02x %02x %02x %02x %02x %02x\n", n, (unsigned char)ra[0], (unsigned char)ra[1], (unsigned char)ra[2], (unsigned char)ra[3],
           (unsigned char)ra[4], (unsigned char)ra[5], (unsigned char)ra[6]);

    /* Not a console: a file handle. */
    HANDLE f = CreateFileA("conout.tmp", GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    SetLastError(0);
    printf("file cursor %d %lu\n", SetConsoleCursorPosition(f, c), GetLastError());
    SetLastError(0);
    printf("file fill %d %lu\n", FillConsoleOutputCharacterA(f, 'x', 1, c, &n), GetLastError());
    CloseHandle(f);
    CloseHandle(b);
    return 0;
}
