/* Console screen buffers and the console's own state: several screen
   buffers and the active one, GetConsoleScreenBufferInfoEx and
   SetConsoleScreenBufferInfoEx, input and output modes, titles, handles
   that are not consoles. The host's console comes back as it was. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define W 200
#define H 12

static void info(HANDLE b, const char *what) {
    CONSOLE_SCREEN_BUFFER_INFO i;
    if (!GetConsoleScreenBufferInfo(b, &i)) {
        printf("%s: info failed %lu\n", what, GetLastError());
        return;
    }
    printf("%s: size %d %d cur %d %d attr %04x win %d %d %d %d\n", what, i.dwSize.X, i.dwSize.Y, i.dwCursorPosition.X, i.dwCursorPosition.Y, i.wAttributes,
           i.srWindow.Left, i.srWindow.Top, i.srWindow.Right, i.srWindow.Bottom);
}

static HANDLE make(void) {
    HANDLE b = CreateConsoleScreenBuffer(GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, CONSOLE_TEXTMODE_BUFFER, NULL);
    SMALL_RECT w = {0, 0, 39, 7};
    SetConsoleWindowInfo(b, TRUE, &w);
    COORD size = {W, H};
    if (!SetConsoleScreenBufferSize(b, size)) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the host console refuses a %dx%d screen buffer (error %lu)\n", W, H, GetLastError());
        ExitProcess(0);
    }
    return b;
}

static void put(HANDLE b, const char *s) {
    DWORD n = 0;
    if (!WriteConsoleA(b, s, (DWORD)strlen(s), &n, NULL))
        printf("write failed %lu\n", GetLastError());
}

static void row(HANDLE b, const char *what, SHORT y) {
    char line[16] = {0};
    DWORD n;
    COORD at = {0, y};
    ReadConsoleOutputCharacterA(b, line, 12, at, &n);
    printf("%s: [%s]\n", what, line);
}

int main(void) {
    setvbuf(stdout, NULL, _IONBF, 0);
    /* Creation: bad arguments. */
    SetLastError(0);
    HANDLE x = CreateConsoleScreenBuffer(GENERIC_READ | GENERIC_WRITE, 0, NULL, 4, NULL);
    printf("flags 4: %s err %lu\n", x == INVALID_HANDLE_VALUE ? "invalid" : "handle", GetLastError());
    SetLastError(0);
    x = CreateConsoleScreenBuffer(0, 0, NULL, CONSOLE_TEXTMODE_BUFFER, NULL);
    printf("no access: %s err %lu\n", x == INVALID_HANDLE_VALUE ? "invalid" : "handle", GetLastError());
    if (x != INVALID_HANDLE_VALUE) {
        CONSOLE_SCREEN_BUFFER_INFO i;
        SetLastError(0);
        BOOL ok = GetConsoleScreenBufferInfo(x, &i);
        printf("no access info: %d err %lu\n", ok, ok ? 0 : GetLastError());
        DWORD n;
        SetLastError(0);
        ok = WriteConsoleA(x, "a", 1, &n, NULL);
        printf("no access write: %d err %lu\n", ok, ok ? 0 : GetLastError());
        CloseHandle(x);
    }
    SetLastError(0);
    x = CreateConsoleScreenBuffer(GENERIC_WRITE, 0, NULL, CONSOLE_TEXTMODE_BUFFER, NULL);
    if (x != INVALID_HANDLE_VALUE) {
        CONSOLE_SCREEN_BUFFER_INFO i;
        SetLastError(0);
        BOOL ok = GetConsoleScreenBufferInfo(x, &i);
        printf("write only info: %d err %lu\n", ok, ok ? 0 : GetLastError());
        DWORD n;
        ok = WriteConsoleA(x, "a", 1, &n, NULL);
        printf("write only write: %d\n", ok);
        char c;
        COORD o = {0, 0};
        SetLastError(0);
        ok = ReadConsoleOutputCharacterA(x, &c, 1, o, &n);
        printf("write only read: %d err %lu\n", ok, ok ? 0 : GetLastError());
        CloseHandle(x);
    }

    /* Two buffers of our own, each with its own state. */
    HANDLE a = make(), b = make();
    SetConsoleTextAttribute(a, 0x1F);
    put(a, "first buffer\nline 2");
    put(b, "second");
    info(a, "a");
    info(b, "b");
    row(a, "a row 0", 0);
    row(b, "b row 0", 0);
    DWORD ma, mb;
    SetConsoleMode(b, ENABLE_PROCESSED_OUTPUT);
    GetConsoleMode(a, &ma);
    GetConsoleMode(b, &mb);
    printf("modes a %lx b %lx\n", ma, mb);
    CONSOLE_CURSOR_INFO ci = {60, FALSE};
    SetConsoleCursorInfo(a, &ci);
    GetConsoleCursorInfo(b, &ci);
    printf("b cursor %lu %d\n", ci.dwSize, ci.bVisible);

    /* A duplicated handle is the same buffer. */
    HANDLE d;
    DuplicateHandle(GetCurrentProcess(), a, GetCurrentProcess(), &d, 0, FALSE, DUPLICATE_SAME_ACCESS);
    put(d, "+dup");
    info(a, "a after dup write");
    CloseHandle(d);

    /* The active buffer: CONOUT$ opens whichever is active. */
    HANDLE out0 = CreateFileW(L"CONOUT$", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    SetLastError(0);
    BOOL ok = SetConsoleActiveScreenBuffer(b);
    printf("activate b: %d\n", ok);
    HANDLE out1 = CreateFileW(L"CONOUT$", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    put(out1, "+conout");
    row(b, "b row 0 after conout", 0);
    info(out1, "conout while b is active");
    CloseHandle(out1);
    HANDLE in = CreateFileW(L"CONIN$", GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    SetLastError(0);
    ok = SetConsoleActiveScreenBuffer(in);
    printf("activate input: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SetLastError(0);
    ok = SetConsoleActiveScreenBuffer(NULL);
    printf("activate null: %d err %lu\n", ok, ok ? 0 : GetLastError());
    ok = SetConsoleActiveScreenBuffer(out0);
    printf("activate original: %d\n", ok);

    /* GetConsoleScreenBufferInfoEx and SetConsoleScreenBufferInfoEx. */
    CONSOLE_SCREEN_BUFFER_INFOEX e;
    memset(&e, 0, sizeof e);
    e.cbSize = sizeof e - 4;
    SetLastError(0);
    ok = GetConsoleScreenBufferInfoEx(a, &e);
    printf("ex small cbSize: %d err %lu\n", ok, ok ? 0 : GetLastError());
    e.cbSize = sizeof e + 4;
    SetLastError(0);
    ok = GetConsoleScreenBufferInfoEx(a, &e);
    printf("ex large cbSize: %d err %lu\n", ok, ok ? 0 : GetLastError());
    e.cbSize = sizeof e;
    ok = GetConsoleScreenBufferInfoEx(a, &e);
    {
        /* The largest window depends on the screen: the maximum window is
           the buffer's size, cut to it. */
        COORD l = GetLargestConsoleWindowSize(a);
        int fits = e.dwMaximumWindowSize.X == (e.dwSize.X < l.X ? e.dwSize.X : l.X) && e.dwMaximumWindowSize.Y == (e.dwSize.Y < l.Y ? e.dwSize.Y : l.Y);
        printf("ex: %d cb %lu size %d %d cur %d %d attr %04x win %d %d %d %d max %s full %d\n", ok, e.cbSize, e.dwSize.X, e.dwSize.Y, e.dwCursorPosition.X,
               e.dwCursorPosition.Y, e.wAttributes, e.srWindow.Left, e.srWindow.Top, e.srWindow.Right, e.srWindow.Bottom, fits ? "buffer cut to largest" : "other",
               e.bFullscreenSupported);
    }
    /* Set it back as it came: the window's right and bottom grow by one? */
    ok = SetConsoleScreenBufferInfoEx(a, &e);
    printf("set ex unchanged: %d\n", ok);
    info(a, "a after set ex");
    e.dwCursorPosition.X = 3;
    e.dwCursorPosition.Y = 4;
    e.wAttributes = 0x2E;
    e.srWindow.Left = 1;
    e.srWindow.Top = 1;
    e.srWindow.Right = 21;
    e.srWindow.Bottom = 6;
    ok = SetConsoleScreenBufferInfoEx(a, &e);
    printf("set ex changed: %d\n", ok);
    info(a, "a after set ex changed");
    e.dwSize.X = W + 6;
    e.dwSize.Y = H + 2;
    ok = SetConsoleScreenBufferInfoEx(a, &e);
    printf("set ex size: %d\n", ok);
    info(a, "a after set ex size");
    e.cbSize = 4;
    SetLastError(0);
    ok = SetConsoleScreenBufferInfoEx(a, &e);
    printf("set ex bad cbSize: %d err %lu\n", ok, ok ? 0 : GetLastError());
    e.cbSize = sizeof e;
    e.dwCursorPosition.X = W + 50;
    SetLastError(0);
    ok = SetConsoleScreenBufferInfoEx(a, &e);
    printf("set ex cursor out: %d err %lu\n", ok, ok ? 0 : GetLastError());
    info(a, "a after cursor out");

    /* Modes: output modes on an input handle and the other way round. */
    DWORD m;
    GetConsoleMode(in, &m);
    DWORD original_in = m;
    for (DWORD v = 1; v <= 0x400; v <<= 1) {
        SetLastError(0);
        ok = SetConsoleMode(in, v);
        DWORD err = GetLastError();
        GetConsoleMode(in, &m);
        printf("input mode %lx: %d err %lu now %lx\n", v, ok, ok ? 0 : err, m);
    }
    SetLastError(0);
    ok = SetConsoleMode(in, ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT);
    printf("echo line: %d\n", ok);
    SetLastError(0);
    ok = SetConsoleMode(in, ENABLE_ECHO_INPUT);
    printf("echo alone: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SetConsoleMode(in, original_in);
    SetLastError(0);
    ok = SetConsoleMode(a, 0x1F);
    printf("output all: %d\n", ok);
    SetLastError(0);
    ok = SetConsoleMode(a, 0x20);
    printf("output 20: %d err %lu\n", ok, ok ? 0 : GetLastError());

    /* Handles that are not consoles. */
    HANDLE f = CreateFileA("conbufs.tmp", GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    COORD c0 = {0, 0};
    DWORD n;
    SetLastError(0);
    ok = SetConsoleCursorPosition(f, c0);
    printf("file cursor: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SetLastError(0);
    ok = FillConsoleOutputCharacterA(f, 'x', 1, c0, &n);
    printf("file fill: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SetLastError(0);
    ok = SetConsoleActiveScreenBuffer(f);
    printf("file activate: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SetLastError(0);
    ok = GetConsoleMode(f, &m);
    printf("file mode: %d err %lu\n", ok, ok ? 0 : GetLastError());
    CloseHandle(f);
    SetLastError(0);
    ok = SetConsoleTextAttribute(in, 7);
    printf("input attribute: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SetLastError(0);
    ok = SetConsoleCursorPosition(in, c0);
    printf("input cursor: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SetLastError(0);
    ok = WriteConsoleA(in, "x", 1, &n, NULL);
    printf("input write: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SetLastError(0);
    ok = GetConsoleScreenBufferInfo(in, (CONSOLE_SCREEN_BUFFER_INFO *)&e);
    printf("input info: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SetLastError(0);
    ok = GetNumberOfConsoleInputEvents(a, &n);
    printf("output events: %d err %lu\n", ok, ok ? 0 : GetLastError());
    SetLastError(0);
    ok = FlushConsoleInputBuffer(a);
    printf("output flush: %d err %lu\n", ok, ok ? 0 : GetLastError());

    /* Titles. */
    WCHAR saved[1024];
    DWORD saved_len = GetConsoleTitleW(saved, 1024);
    SetLastError(0);
    ok = SetConsoleTitleA("OpOS console test");
    printf("set title: %d\n", ok);
    char t[64];
    memset(t, 'x', sizeof t);
    SetLastError(0);
    DWORD len = GetConsoleTitleA(t, sizeof t);
    printf("title A: %lu [%s] err %lu\n", len, t, GetLastError());
    memset(t, 'x', sizeof t);
    SetLastError(0);
    len = GetConsoleTitleA(t, 5);
    printf("title A in 5: %lu [%.8s] err %lu\n", len, t, GetLastError());
    WCHAR tw[64];
    memset(tw, 'x', sizeof tw);
    SetLastError(0);
    len = GetConsoleTitleW(tw, 5);
    printf("title W in 5: %lu [%c%c%c%c%c] %04x err %lu\n", len, tw[0], tw[1], tw[2], tw[3], tw[4], tw[5], GetLastError());
    SetLastError(0);
    len = GetConsoleTitleW(tw, 0);
    printf("title W in 0: %lu err %lu\n", len, GetLastError());
    SetLastError(0);
    len = GetConsoleTitleA(t, 0);
    printf("title A in 0: %lu err %lu\n", len, GetLastError());
    SetConsoleTitleW(L"caf\x00e9 \x2500");
    memset(t, 0, sizeof t);
    len = GetConsoleTitleA(t, sizeof t);
    printf("title wide as A: %lu %02x %02x %02x %02x %02x %02x %02x\n", len, (unsigned char)t[0], (unsigned char)t[3], (unsigned char)t[4], (unsigned char)t[5],
           (unsigned char)t[6], (unsigned char)t[7], (unsigned char)t[8]);
    len = GetConsoleTitleW(tw, 64);
    printf("title W: %lu %04x %04x\n", len, tw[3], tw[5]);
    SetConsoleTitleA("");
    SetLastError(0);
    len = GetConsoleTitleW(tw, 64);
    printf("empty title: %lu err %lu\n", len, GetLastError());
    {
        static char longt[40000];
        memset(longt, 'L', sizeof longt - 1);
        SetLastError(0);
        ok = SetConsoleTitleA(longt);
        printf("long title: %d err %lu\n", ok, ok ? 0 : GetLastError());
        static WCHAR back[40000];
        len = GetConsoleTitleW(back, 40000);
        printf("long title back: %lu\n", len);
    }
    SetConsoleTitleW(saved_len ? saved : L"");

    CloseHandle(a);
    CloseHandle(b);
    CloseHandle(in);
    CloseHandle(out0);
    return 0;
}
