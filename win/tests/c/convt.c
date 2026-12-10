/* Virtual terminal sequences (ENABLE_VIRTUAL_TERMINAL_PROCESSING) on a
   screen buffer of its own: SGR colours and their legacy attributes,
   cursor movement, erasing, inserting and deleting, scrolling, the
   deferred wrap at the end of a line, saved cursors, the cursor's
   visibility, titles. 200x12 with a 40x8 window: Windows will not make a
   screen buffer narrower than the console's window. */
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
    printf("%s: cur %d %d attr %04x win %d %d %d %d\n", what, i.dwCursorPosition.X, i.dwCursorPosition.Y, i.wAttributes, i.srWindow.Left, i.srWindow.Top,
           i.srWindow.Right, i.srWindow.Bottom);
}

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
    SetConsoleCursorPosition(b, c);
}

static void window(SHORT l, SHORT t, SHORT r, SHORT bt) {
    SMALL_RECT w = {l, t, r, bt};
    if (!SetConsoleWindowInfo(b, TRUE, &w))
        printf("window %d %d %d %d failed %lu\n", l, t, r, bt, GetLastError());
}

static void reset(void) {
    COORD o = {0, 0};
    DWORD n;
    FillConsoleOutputCharacterA(b, ' ', W * H, o, &n);
    FillConsoleOutputAttribute(b, 7, W * H, o, &n);
    SetConsoleTextAttribute(b, 7);
    window(0, 0, 39, 7);
    at(0, 0);
}

/* Fills rows 0..7 with a pattern of letters. */
static void letters(void) {
    for (SHORT y = 0; y < 8; y++) {
        char s[16];
        for (int x = 0; x < 12; x++)
            s[x] = (char)('a' + (x + y) % 26);
        COORD c = {0, y};
        DWORD n;
        WriteConsoleOutputCharacterA(b, s, 12, c, &n);
    }
}

/* Writes an SGR sequence and a letter, prints the attribute it got. */
static void sgr(const char *seq) {
    char s[64];
    reset();
    put("\x1b[0m");
    sprintf(s, "\x1b[%sm", seq);
    put(s);
    put("x");
    WORD a;
    DWORD n;
    COORD o = {0, 0};
    ReadConsoleOutputAttribute(b, &a, 1, o, &n);
    CONSOLE_SCREEN_BUFFER_INFO i;
    GetConsoleScreenBufferInfo(b, &i);
    printf("sgr %-14s -> %04x (now %04x)\n", seq, a, i.wAttributes);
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
    /* Without VT processing the escape is drawn. */
    reset();
    put("\x1b[31mA");
    info("no vt");
    dump("no vt", 0, 8, 0, 0);
    DWORD mode;
    SetLastError(0);
    BOOL ok = SetConsoleMode(b, ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
    GetConsoleMode(b, &mode);
    printf("vt mode: %d now %lx\n", ok, mode);

    /* SGR. */
    const char *seqs[] = {"31", "32", "33", "34", "35", "36", "37", "30", "90", "91", "97", "41", "42", "44", "47", "40", "100", "101", "107",
                          "1", "1;31", "31;1", "2", "4", "7", "7;31;42", "1;4;7", "22", "24", "27", "39", "49", "31;39", "41;49", "1;22", "4;24",
                          "7;27", "38;5;1", "38;5;9", "38;5;196", "38;5;21", "38;5;46", "38;5;250", "38;5;16", "38;5;231", "48;5;2", "48;5;226",
                          "38;2;255;0;0", "38;2;0;0;128", "38;2;10;200;10", "38;2;250;250;250", "48;2;0;0;255", "48;2;128;128;128", "3", "5",
                          "8", "9", "53", "", "0", "31;", ";31", "999", "38;5", "38;2;1;2", "21", "25", "28", "29", "55", "59"};
    for (unsigned k = 0; k < sizeof seqs / sizeof seqs[0]; k++)
        sgr(seqs[k]);
    /* SGR starting from a legacy attribute. */
    reset();
    SetConsoleTextAttribute(b, 0x1E);
    put("\x1b[31mz");
    put("\x1b[1mz");
    put("\x1b[44mz");
    put("\x1b[39mz");
    put("\x1b[49mz");
    put("\x1b[0mz");
    put("\x1b[7mz");
    dump("sgr from legacy", 0, 8, 0, 0);
    SetConsoleTextAttribute(b, 0xC07);
    put("\x1b[4mq");
    dump("sgr over lvb", 7, 8, 0, 0);
    reset();
    SetConsoleTextAttribute(b, 0x4000 | 0x1E);
    put("r");
    put("\x1b[27mr");
    dump("legacy reverse", 0, 2, 0, 0);
    put("\x1b[0m");

    /* Cursor movement (rows count from the window's top). */
    reset();
    letters();
    put("\x1b[3;5H");
    info("CUP 3;5");
    put("\x1b[H");
    info("CUP home");
    put("\x1b[;7H");
    info("CUP ;7");
    put("\x1b[99;999H");
    info("CUP far");
    put("\x1b[0;0H");
    info("CUP 0;0");
    put("\x1b[4;3f");
    info("HVP 4;3");
    put("\x1b[2A");
    info("CUU 2");
    put("\x1b[A");
    info("CUU");
    put("\x1b[9A");
    info("CUU 9");
    put("\x1b[0B");
    info("CUD 0");
    put("\x1b[3B");
    info("CUD 3");
    put("\x1b[20B");
    info("CUD 20");
    put("\x1b[5C");
    info("CUF 5");
    put("\x1b[999C");
    info("CUF 999");
    put("\x1b[3D");
    info("CUB 3");
    put("\x1b[999D");
    info("CUB 999");
    put("\x1b[4;4H\x1b[2E");
    info("CNL 2");
    put("\x1b[4;4H\x1b[F");
    info("CPL");
    put("\x1b[10G");
    info("CHA 10");
    put("\x1b[G");
    info("CHA");
    put("\x1b[3d");
    info("VPA 3");
    put("\x1b[5;5H\x1b[3`");
    info("HPA 3");
    put("\x1b[5;5H\x1b[2a");
    info("HPR 2");
    put("\x1b[5;5H\x1b[2e");
    info("VPR 2");
    /* The window lower in the buffer: rows count from its top. */
    window(0, 3, 39, 10);
    put("\x1b[2;2H");
    info("CUP 2;2 window at 3");
    put("\x1b[99;1H");
    info("CUP 99;1 window at 3");
    put("\x1b[H\x1b[5A");
    info("CUU above window");
    window(0, 0, 39, 7);

    /* Deferred wrap at the end of a line. */
    reset();
    at(W - 3, 0);
    put("abc");
    info("abc at end");
    put("d");
    info("then d");
    at(W - 3, 2);
    put("xyz\r");
    info("xyz then cr");
    at(W - 3, 3);
    put("xyz\n");
    info("xyz then lf");
    at(W - 3, 4);
    put("xyz\b");
    info("xyz then bs");
    at(W - 3, 5);
    put("xyz\x1b[2D");
    info("xyz then CUB 2");
    put("Q");
    info("then Q");
    at(W - 1, 6);
    put("1");
    info("1 in last column");
    put("\x1b[1;1H");
    info("then CUP");
    dump("deferred wrap", W - 4, W - 1, 0, 6);
    dump("deferred wrap start", 0, 3, 0, 7);
    /* Without wrapping. */
    reset();
    SetConsoleMode(b, ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
    at(W - 3, 0);
    put("abcdef");
    info("vt nowrap");
    dump("vt nowrap", W - 4, W - 1, 0, 1);
    SetConsoleMode(b, ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING);

    /* LF with and without DISABLE_NEWLINE_AUTO_RETURN. */
    reset();
    put("ab\ncd");
    info("lf");
    SetConsoleMode(b, ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN);
    put("\nef");
    info("lf without cr");
    put("\x1b" "D");
    info("IND");
    put("\x1b" "E");
    info("NEL");
    put("\x1b[3;3H\x1b" "M");
    info("RI");
    put("\x1bM\x1bM\x1bM");
    info("RI at top");
    dump("lf", 0, 6, 0, 4);
    SetConsoleMode(b, ENABLE_PROCESSED_OUTPUT | ENABLE_WRAP_AT_EOL_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING);

    /* Erasing (the erased cells take the current background). */
    const char *erase[] = {"\x1b[3;6H\x1b[K", "\x1b[3;6H\x1b[1K", "\x1b[3;6H\x1b[2K", "\x1b[3;6H\x1b[J", "\x1b[3;6H\x1b[1J", "\x1b[3;6H\x1b[2J",
                           "\x1b[3;6H\x1b[4X", "\x1b[3;6H\x1b[X", "\x1b[3;6H\x1b[2@", "\x1b[3;6H\x1b[3P", "\x1b[3;6H\x1b[2L", "\x1b[3;6H\x1b[M",
                           "\x1b[2S", "\x1b[T", "\x1b[3;6H\x1b[0K", "\x1b[3;6H\x1b[3J"};
    for (unsigned k = 0; k < sizeof erase / sizeof erase[0]; k++) {
        reset();
        letters();
        put("\x1b[44m");
        put(erase[k]);
        put("\x1b[0m");
        char name[32];
        sprintf(name, "erase %s", erase[k] + 6);
        info(name);
        dump(name, 0, 12, 0, 7);
    }

    /* Scroll margins. */
    reset();
    letters();
    put("\x1b[3;5r");
    info("DECSTBM 3;5");
    put("\x1b[5;1H\nX\nY");
    info("lf at bottom margin");
    put("\x1b[3;1H\x1bMZ");
    info("RI at top margin");
    put("\x1b[S");
    put("\x1b[r");
    info("margins reset");
    dump("margins", 0, 12, 0, 7);

    /* Saved cursor and attributes. */
    reset();
    put("\x1b[4;6H\x1b[31;44m\x1b" "7");
    put("\x1b[1;1H\x1b[0m");
    put("\x1b" "8x");
    info("DECRC");
    put("\x1b[2;2H\x1b[s\x1b[6;6H\x1b[uy");
    info("CSI u");
    dump("saved", 0, 8, 0, 4);

    /* Cursor visibility, shape. */
    CONSOLE_CURSOR_INFO ci;
    put("\x1b[?25l");
    GetConsoleCursorInfo(b, &ci);
    printf("?25l: %lu %d\n", ci.dwSize, ci.bVisible);
    put("\x1b[?25h");
    GetConsoleCursorInfo(b, &ci);
    printf("?25h: %lu %d\n", ci.dwSize, ci.bVisible);
    put("\x1b[2 q");
    GetConsoleCursorInfo(b, &ci);
    printf("DECSCUSR 2: %lu %d\n", ci.dwSize, ci.bVisible);
    put("\x1b[0 q");

    /* Titles. */
    char t[64];
    put("\x1b]0;vt title\x07");
    GetConsoleTitleA(t, sizeof t);
    printf("title: %s\n", t);
    put("\x1b]2;second\x1b\\");
    GetConsoleTitleA(t, sizeof t);
    printf("title: %s\n", t);

    /* Unknown and broken sequences. */
    reset();
    put("a\x1b[99zb\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18;19;20mc\x1b(0d\x1b(Be\x1b[?1hf\x1b" "cg");
    info("odd");
    dump("odd", 0, 12, 0, 0);
    /* A sequence split across writes. */
    reset();
    put("A\x1b[");
    put("3");
    put("1mB\x1b");
    put("[0mC");
    dump("split", 0, 4, 0, 0);
    /* DEC line drawing. */
    reset();
    put("\x1b(0lqkxmj\x1b(B");
    WCHAR dw[8];
    DWORD n;
    COORD o = {0, 0};
    ReadConsoleOutputCharacterW(b, dw, 6, o, &n);
    printf("line drawing %04x %04x %04x %04x %04x %04x\n", dw[0], dw[1], dw[2], dw[3], dw[4], dw[5]);
    /* Write with VT through WriteConsoleW. */
    reset();
    WriteConsoleW(b, L"\x1b[32mgr\x00fcn", 9, &n, NULL);
    printf("wide written %lu\n", n);
    dump("wide", 0, 4, 0, 0);
    CloseHandle(b);
    return 0;
}
