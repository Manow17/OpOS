/* The clipboard: registered formats and their names, what needs the
   clipboard open (and by whom), EmptyClipboard and the owner,
   SetClipboardData's answers for each kind of format and handle (and the
   terminator it writes into text), the formats synthesized at
   CloseClipboard (CF_LOCALE, CF_TEXT, CF_OEMTEXT, CF_UNICODETEXT) and
   their conversions in the clipboard locale's code pages, what
   GetClipboardData gives (the setter's own handle, or a fixed copy),
   delayed rendering (WM_RENDERFORMAT, WM_RENDERALLFORMATS when the owner
   goes, the delayed formats it leaves behind), WM_DESTROYCLIPBOARD (and
   one another thread sends by itself, which frees nothing), the handles
   the clipboard frees, the sequence number, format listeners,
   the viewer chain, and another process (this program started again as
   "clipbrd child") reading, emptying, promising and rendering.

   On Windows this runs on the host's desktop (helpers/cliphost.h): the
   host's text is put back at the end, what the test puts there is marked
   private, and when something else uses the clipboard meanwhile (the
   sequence number or the listener's count moves by itself, another
   program asks for a delayed format, another viewer is in the chain) the
   run is not compared. */
// libs: user32 gdi32
#include "helpers/cliphost.h"
#include <stdarg.h>

static DWORD err;
#define E(expr) (SetLastError(0), (expr), err = GetLastError())
#define CHECK(what, expr)                                                     \
    do {                                                                      \
        SetLastError(0);                                                      \
        long long v_ = (long long)(expr);                                     \
        DWORD e_ = GetLastError();                                            \
        printf("%s: %lld (error %lu)\n", what, v_, e_);                       \
    } while (0)

static HWND w1, w2, w3, lw, v1, v2, child_hwnd;
static UINT fmt_test, fmt_delay;
static const WCHAR *render_text;
static HGLOBAL rendered;
static HWND render_all;
static int log_destroy, updates;
static HWND next_of_v1, next_of_v2;
static DWORD seq0;

static const char *nm(HWND h)
{
    if (h == NULL)
        return "null";
    HWND known[] = {w1, w2, w3, lw, v1, v2, child_hwnd};
    const char *names[] = {"w1", "w2", "w3", "lw", "v1", "v2", "child"};
    for (int i = 0; i < 7; i++)
        if (h == known[i])
            return names[i];
    return "other";
}

static HGLOBAL mem(const void *p, SIZE_T n)
{
    HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE, n);
    memcpy(GlobalLock(g), p, n);
    GlobalUnlock(g);
    return g;
}

static HGLOBAL mem_w(const WCHAR *s)
{
    return mem(s, (wcslen(s) + 1) * sizeof(WCHAR));
}

static void pump(void)
{
    MSG m;
    while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
}

static void seq_mark(void)
{
    seq0 = GetClipboardSequenceNumber();
}

/* Starts counting changes afresh. */
static void reset(void)
{
    pump();
    seq_mark();
    updates = 0;
}

/* How much the sequence number moved (expected: `want`). */
static void seq_expect(const char *what, DWORD want)
{
    DWORD d = GetClipboardSequenceNumber() - seq0;
    printf("%s: sequence +%lu\n", what, d);
    if (d != want)
        ch_foreign("the sequence number moved by itself");
    seq_mark();
}

/* How many WM_CLIPBOARDUPDATE the listener got (expected: `want`). */
static void updates_expect(const char *what, int want)
{
    pump();
    printf("%s: %d WM_CLIPBOARDUPDATE\n", what, updates);
    if (updates != want)
        ch_foreign("the listener heard of changes from elsewhere");
    updates = 0;
}

/* The formats in order (the clipboard open). */
static void formats(const char *what)
{
    printf("%s: count %d:", what, CountClipboardFormats());
    SetLastError(0);
    for (UINT f = EnumClipboardFormats(0); f; f = EnumClipboardFormats(f))
        printf(" %s", ch_format(f));
    printf(" (error %lu)\n", GetLastError());
}

static void bytes(const char *what, HANDLE h)
{
    if (!h) {
        printf("%s: none (error %lu)\n", what, GetLastError());
        return;
    }
    SIZE_T n = GlobalSize(h);
    const unsigned char *p = GlobalLock(h);
    printf("%s: h&15 %llu flags %#x size %zu ", what, (unsigned long long)((UINT_PTR)h & 15), GlobalFlags(h), n);
    ch_text_a(p, n, 0);
    printf("\n");
    GlobalUnlock(h);
}

static void units(const char *what, HANDLE h)
{
    if (!h) {
        printf("%s: none (error %lu)\n", what, GetLastError());
        return;
    }
    SIZE_T n = GlobalSize(h);
    const WCHAR *p = GlobalLock(h);
    printf("%s: h&15 %llu flags %#x size %zu ", what, (unsigned long long)((UINT_PTR)h & 15), GlobalFlags(h), n);
    ch_text_w(p, n / 2, 0);
    printf("\n");
    GlobalUnlock(h);
}

static void locale_of(HANDLE h)
{
    if (h)
        printf("CF_LOCALE: %#lx size %zu\n", *(DWORD *)GlobalLock(h), GlobalSize(h)), GlobalUnlock(h);
    else
        printf("CF_LOCALE: none\n");
}

/* Opens for the test (it must succeed: nothing else should hold it for
   long). */
static void open_(HWND h)
{
    if (!ch_open(h)) {
        ch_foreign("the clipboard stayed open");
        printf("cannot open the clipboard\n");
    }
}

/* Opens with `h`, empties and marks it private. */
static void fresh(HWND h)
{
    open_(h);
    EmptyClipboard();
    ch_mark();
}

static HGLOBAL locale_mem(DWORD lcid)
{
    return mem(&lcid, 4);
}

/* ------------------------------------------------------------ windows */

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    switch (m) {
    case WM_RENDERFORMAT: {
        HWND open = GetOpenClipboardWindow();
        if (ch_not_ours(open)) {
            ch_foreign("another program asked for a delayed format");
            return 0;
        }
        printf("  %s: WM_RENDERFORMAT %s (open window %s, owner %s)\n", nm(h), ch_format((UINT)wp), nm(open), nm(GetClipboardOwner()));
        if (render_text) {
            rendered = mem_w(render_text);
            SetLastError(0);
            HANDLE r = SetClipboardData((UINT)wp, rendered);
            printf("  %s: set it: %d (error %lu)\n", nm(h), r == rendered, GetLastError());
        }
        return 0;
    }
    case WM_RENDERALLFORMATS:
        printf("  %s: WM_RENDERALLFORMATS (owner %s)\n", nm(h), nm(GetClipboardOwner()));
        if (h == render_all && ch_open(h)) {
            SetClipboardData(CF_UNICODETEXT, mem_w(L"at the end"));
            printf("  %s: rendered, closing: %d\n", nm(h), CloseClipboard());
        }
        return 0;
    case WM_DESTROYCLIPBOARD:
        printf("  %s: WM_DESTROYCLIPBOARD (owner %s)\n", nm(h), nm(GetClipboardOwner()));
        return 0;
    case WM_DRAWCLIPBOARD: {
        printf("  %s: WM_DRAWCLIPBOARD owner %s\n", nm(h), nm((HWND)wp));
        HWND next = h == v1 ? next_of_v1 : next_of_v2;
        if (next)
            SendMessageTimeoutW(next, m, wp, lp, SMTO_ABORTIFHUNG, 1000, NULL);
        return 0;
    }
    case WM_CHANGECBCHAIN: {
        printf("  %s: WM_CHANGECBCHAIN %s %s\n", nm(h), nm((HWND)wp), nm((HWND)lp));
        HWND *next = h == v1 ? &next_of_v1 : &next_of_v2;
        if ((HWND)wp == *next)
            *next = (HWND)lp;
        else if (*next)
            SendMessageTimeoutW(*next, m, wp, lp, SMTO_ABORTIFHUNG, 1000, NULL);
        return 5;
    }
    case WM_CLIPBOARDUPDATE:
        updates++;
        return 0;
    case WM_DESTROY:
        if (log_destroy)
            printf("  %s: WM_DESTROY\n", nm(h));
        return 0;
    case WM_COPYDATA: {
        const COPYDATASTRUCT *c = (const COPYDATASTRUCT *)lp;
        if (c->dwData == 2)
            ch_foreign("another program asked the child for a delayed format");
        else
            printf("  child: %.*s\n", (int)c->cbData, (const char *)c->lpData);
        return 1;
    }
    }
    return DefWindowProcW(h, m, wp, lp);
}

static HWND make(const WCHAR *title)
{
    return CreateWindowExW(0, L"CbTest", title, WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
}

/* ------------------------------------------------------------- child */

static HWND parent_main;

static void say(DWORD kind, const char *fmt, ...)
{
    char buf[256];
    va_list a;
    va_start(a, fmt);
    int n = _vsnprintf(buf, sizeof buf, fmt, a);
    va_end(a);
    COPYDATASTRUCT c = {kind, (DWORD)(n < 0 ? 0 : n), buf};
    SendMessageW(parent_main, WM_COPYDATA, 0, (LPARAM)&c);
}

static LRESULT CALLBACK child_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    switch (m) {
    case WM_USER + 1: {
        parent_main = (HWND)wp;
        if (!ch_open(h)) {
            say(1, "cannot open");
            return 0;
        }
        HANDLE g = GetClipboardData(CF_UNICODETEXT);
        HANDLE t1 = GetClipboardData(CF_TEXT), t2 = GetClipboardData(CF_TEXT);
        say(1, "the same again: CF_UNICODETEXT %d, CF_TEXT %d", GetClipboardData(CF_UNICODETEXT) == g, t1 && t1 == t2);
        if (g) {
            const WCHAR *p = GlobalLock(g);
            char t[64];
            int n = 0;
            for (; p[n] && n < 63; n++)
                t[n] = (char)p[n];
            t[n] = 0;
            say(1, "read \"%s\" h&15 %d flags %#x size %d, the owner is the parent's %d", t, (int)((UINT_PTR)g & 15), GlobalFlags(g), (int)GlobalSize(g),
                GetClipboardOwner() == parent_main);
            GlobalUnlock(g);
        } else {
            say(1, "no text (error %lu)", GetLastError());
        }
        CloseClipboard();
        return 1;
    }
    case WM_USER + 2: {
        if (!ch_open(h)) {
            say(1, "cannot open");
            return 0;
        }
        EmptyClipboard();
        SetLastError(0);
        HANDLE r = SetClipboardData(CF_UNICODETEXT, NULL);
        DWORD e = GetLastError();
        ch_mark();
        CloseClipboard();
        say(1, "promised CF_UNICODETEXT: %d (error %lu), the owner is the child %d", r != NULL, e, GetClipboardOwner() == h);
        return 1;
    }
    case WM_RENDERFORMAT: {
        if (GetOpenClipboardWindow() != parent_main) {
            say(2, "foreign");
            return 0;
        }
        say(1, "WM_RENDERFORMAT %u, the parent has the clipboard open", (unsigned)wp);
        SetLastError(0);
        HGLOBAL g = mem_w(L"from the child");
        HANDLE r = SetClipboardData((UINT)wp, g);
        DWORD e = GetLastError();
        say(1, "set it: %d (error %lu)", r == g, e);
        return 0;
    }
    case WM_RENDERALLFORMATS:
        say(1, "WM_RENDERALLFORMATS");
        return 0;
    case WM_DESTROYCLIPBOARD:
        say(1, "WM_DESTROYCLIPBOARD");
        return 0;
    case WM_USER + 3:
        DestroyWindow(h);
        return 1;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static int child(void)
{
    WNDCLASSW c = {0};
    c.lpfnWndProc = child_proc;
    c.lpszClassName = L"CbChild";
    RegisterClassW(&c);
    ch_exclude = RegisterClipboardFormatA("ExcludeClipboardContentFromMonitorProcessing");
    ch_history = RegisterClipboardFormatA("CanIncludeInClipboardHistory");
    ch_cloud = RegisterClipboardFormatA("CanUploadToCloudClipboard");
    CreateWindowExW(0, L"CbChild", L"clipbrd child", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    MSG m;
    while (GetMessageW(&m, NULL, 0, 0) > 0)
        DispatchMessageW(&m);
    return 0;
}

static DWORD WINAPI other_thread(LPVOID p)
{
    (void)p;
    printf("another thread:\n");
    CHECK("  OpenClipboard", OpenClipboard(NULL));
    CHECK("  GetClipboardData", GetClipboardData(CF_UNICODETEXT) != NULL);
    CHECK("  EnumClipboardFormats", EnumClipboardFormats(0));
    CHECK("  EmptyClipboard", EmptyClipboard());
    CHECK("  CloseClipboard", CloseClipboard());
    HGLOBAL g = mem("other", 6);
    CHECK("  SetClipboardData (the clipboard is open)", SetClipboardData(fmt_test, g) == g);
    return 0;
}

/* Sends the owner a WM_DESTROYCLIPBOARD of its own (no EmptyClipboard). */
static DWORD WINAPI forge_thread(LPVOID p)
{
    SendMessageW((HWND)p, WM_DESTROYCLIPBOARD, 0, 0);
    return 0;
}

/* -------------------------------------------------------------- main */

int main(int argc, char **argv)
{
    if (argc > 1 && strcmp(argv[1], "child") == 0)
        return child();
    setvbuf(stdout, NULL, _IONBF, 0);
    ch_save();
    if (LOWORD((UINT_PTR)GetKeyboardLayout(0)) != 0x0409)
        ch_foreign("the keyboard's language is not en-US (the synthesized CF_LOCALE)");
    WNDCLASSW c = {0};
    c.lpfnWndProc = proc;
    c.lpszClassName = L"CbTest";
    RegisterClassW(&c);
    w1 = make(L"w1");
    w2 = make(L"w2");
    lw = make(L"lw");
    v1 = make(L"v1");
    v2 = make(L"v2");
    HWND gone = make(L"gone");
    DestroyWindow(gone);
    CHECK("AddClipboardFormatListener", AddClipboardFormatListener(lw));

    printf("-- registered formats\n");
    fmt_test = RegisterClipboardFormatA("OpOSClipTest");
    fmt_delay = RegisterClipboardFormatW(L"OpOSClipDelayed");
    printf("from 0xC000: %d %d\n", fmt_test >= 0xC000, fmt_delay >= 0xC000);
    printf("the same as the window message: %d\n", RegisterWindowMessageA("OpOSClipTest") == fmt_test);
    printf("again: %d\n", RegisterClipboardFormatW(L"OpOSClipTest") == fmt_test);
    SetLastError(1234);
    UINT r0 = RegisterClipboardFormatA("");
    printf("empty name: %u (error %lu)\n", r0, GetLastError());
    CHECK("null name", RegisterClipboardFormatA(NULL));
    char buf[64];
    WCHAR wbuf[64];
    CHECK("GetClipboardFormatNameA", GetClipboardFormatNameA(fmt_test, buf, 64));
    printf("  \"%s\"\n", buf);
    CHECK("GetClipboardFormatNameW", GetClipboardFormatNameW(fmt_delay, wbuf, 64));
    printf("  \"%ls\"\n", wbuf);
    CHECK("name of CF_TEXT", GetClipboardFormatNameA(CF_TEXT, buf, 64));
    CHECK("name of 0xBFFF", GetClipboardFormatNameA(0xBFFF, buf, 64));
    CHECK("capacity 0", GetClipboardFormatNameA(fmt_test, buf, 0));
    memset(buf, 'x', 8);
    CHECK("capacity 1", GetClipboardFormatNameA(fmt_test, buf, 1));
    printf("  untouched %d\n", buf[0] == 'x');
    CHECK("capacity 4", GetClipboardFormatNameA(fmt_test, buf, 4));
    printf("  \"%s\"\n", buf);
    CHECK("W capacity 3", GetClipboardFormatNameW(fmt_test, wbuf, 3));
    printf("  \"%ls\"\n", wbuf);

    printf("-- not open\n");
    CHECK("EmptyClipboard", EmptyClipboard());
    CHECK("CloseClipboard", CloseClipboard());
    CHECK("GetClipboardData", GetClipboardData(CF_UNICODETEXT) != NULL);
    CHECK("EnumClipboardFormats", EnumClipboardFormats(0));
    CHECK("OpenClipboard with a destroyed window", OpenClipboard(gone));

    printf("-- opening\n");
    open_(w1);
    printf("open window %s\n", nm(GetOpenClipboardWindow()));
    CHECK("open again with the same window", OpenClipboard(w1));
    CHECK("open with another window", OpenClipboard(w2));
    CHECK("open with no window", OpenClipboard(NULL));
    seq_mark();
    updates = 0;
    CHECK("EmptyClipboard", EmptyClipboard());
    printf("owner %s, count %d\n", nm(GetClipboardOwner()), CountClipboardFormats());
    ch_mark();
    HANDLE t = CreateThread(NULL, 0, other_thread, NULL, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    formats("formats");
    CHECK("CloseClipboard", CloseClipboard());
    CHECK("CloseClipboard again", CloseClipboard());
    seq_expect("opening", 5);
    updates_expect("opening", 1);

    printf("-- viewers\n");
    HWND before = SetClipboardViewer(v1);
    if (before)
        ch_foreign("another clipboard viewer is in the chain");
    next_of_v1 = before;
    printf("SetClipboardViewer(v1): the one before %s\n", before ? "other" : "null");
    updates_expect("SetClipboardViewer", 1);
    HWND b2 = SetClipboardViewer(v2);
    next_of_v2 = b2;
    printf("SetClipboardViewer(v2): %s, GetClipboardViewer %s\n", nm(b2), nm(GetClipboardViewer()));
    updates_expect("SetClipboardViewer", 1);
    seq_expect("viewers", 0);

    printf("-- text\n");
    open_(w1);
    CHECK("EmptyClipboard", EmptyClipboard());
    ch_mark();
    HGLOBAL u = mem_w(L"Gr\x00fc\x00df" L"e \x00e9\x00e4\x00f1\x00a3 \x4e2d!");
    CHECK("SetClipboardData(CF_UNICODETEXT)", SetClipboardData(CF_UNICODETEXT, u) == u);
    CHECK("CF_TEXT before closing", IsClipboardFormatAvailable(CF_TEXT));
    CHECK("GetClipboardData(CF_TEXT) before closing", GetClipboardData(CF_TEXT) != NULL);
    CHECK("SetClipboardData(CF_LOCALE)", SetClipboardData(CF_LOCALE, locale_mem(0x0409)) != NULL);
    formats("before closing");
    CHECK("CloseClipboard", CloseClipboard());
    seq_expect("text", 8);
    updates_expect("text", 1);
    open_(NULL);
    formats("after closing");
    printf("the same handle back: %d\n", GetClipboardData(CF_UNICODETEXT) == u);
    HANDLE ta = GetClipboardData(CF_TEXT);
    bytes("CF_TEXT", ta);
    printf("the same again: %d\n", GetClipboardData(CF_TEXT) == ta);
    bytes("CF_OEMTEXT", GetClipboardData(CF_OEMTEXT));
    locale_of(GetClipboardData(CF_LOCALE));
    SetLastError(0);
    HANDLE none = GetClipboardData(CF_DIB);
    printf("CF_DIB: %d (error %lu)\n", none != NULL, GetLastError());
    CHECK("IsClipboardFormatAvailable(CF_DIB)", IsClipboardFormatAvailable(CF_DIB));
    CloseClipboard();
    bytes("CF_TEXT after closing", ta);
    seq_expect("reading", 0);
    updates_expect("reading", 0);

    printf("-- other code pages\n");
    fresh(w1);
    SetClipboardData(CF_UNICODETEXT, mem_w(L"\x00f8\x00e9 \x00df"));
    SetClipboardData(CF_LOCALE, locale_mem(0x0407));
    CloseClipboard();
    open_(NULL);
    bytes("CF_TEXT (de-DE)", GetClipboardData(CF_TEXT));
    bytes("CF_OEMTEXT (de-DE)", GetClipboardData(CF_OEMTEXT));
    CloseClipboard();
    fresh(w1);
    SetClipboardData(CF_TEXT, mem("caf\xe9 \xa3", 7));
    CloseClipboard();
    open_(NULL);
    formats("from CF_TEXT");
    HANDLE lh = GetClipboardData(CF_LOCALE);
    printf("CF_LOCALE is the keyboard's language: %d\n", lh && *(DWORD *)GlobalLock(lh) == LOWORD((UINT_PTR)GetKeyboardLayout(0)));
    if (lh)
        GlobalUnlock(lh);
    units("CF_UNICODETEXT", GetClipboardData(CF_UNICODETEXT));
    bytes("CF_OEMTEXT", GetClipboardData(CF_OEMTEXT));
    CloseClipboard();
    fresh(w1);
    SetClipboardData(CF_OEMTEXT, mem("\x82\x81", 3));
    SetClipboardData(CF_TEXT, mem("\xe0\xe8", 3));
    CloseClipboard();
    open_(NULL);
    formats("from CF_OEMTEXT and CF_TEXT");
    units("CF_UNICODETEXT", GetClipboardData(CF_UNICODETEXT));
    CloseClipboard();
    fresh(w1);
    {
        WCHAR in[] = {'a', 'b', 0, 'c', 'd', 'e'};
        HGLOBAL g = mem(in, sizeof in);
        SetClipboardData(CF_UNICODETEXT, g);
        const WCHAR *p = GlobalLock(g);
        printf("the caller's CF_UNICODETEXT after: %d %d %d %d %d %d\n", p[0], p[1], p[2], p[3], p[4], p[5]);
        GlobalUnlock(g);
        HGLOBAL odd = mem("xyz", 3);
        SetClipboardData(CF_TEXT, odd);
        const char *q = GlobalLock(odd);
        printf("the caller's CF_TEXT after: %d %d %d\n", q[0], q[1], q[2]);
        GlobalUnlock(odd);
        HGLOBAL other = mem("xyz", 3);
        SetClipboardData(fmt_test, other);
        q = GlobalLock(other);
        printf("the caller's private format after: %d %d %d\n", q[0], q[1], q[2]);
        GlobalUnlock(other);
    }
    CloseClipboard();
    open_(NULL);
    formats("NULs inside");
    bytes("CF_OEMTEXT", GetClipboardData(CF_OEMTEXT));
    CloseClipboard();
    seq_expect("code pages", (4 + 2 + 2) + (4 + 1 + 3) + (4 + 2 + 2) + (4 + 3 + 2));
    updates_expect("code pages", 4);

    printf("-- SetClipboardData\n");
    fresh(w1);
    {
        HGLOBAL z = GlobalAlloc(GMEM_MOVEABLE, 0);
        CHECK("CF_UNICODETEXT of size 0", SetClipboardData(CF_UNICODETEXT, z) != NULL);
        CHECK("CF_TEXT of size 0", SetClipboardData(CF_TEXT, z) != NULL);
        CHECK("count", CountClipboardFormats());
        CHECK("a bad handle", SetClipboardData(CF_TEXT, (HANDLE)0x12345678) != NULL);
        CHECK("format 0", SetClipboardData(0, mem("z", 2)) != NULL);
        CHECK("CF_ENHMETAFILE of memory", SetClipboardData(CF_ENHMETAFILE, mem("emf", 4)) != NULL);
        CHECK("CF_METAFILEPICT of nonsense", SetClipboardData(CF_METAFILEPICT, mem("\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0", 16)) != NULL);
        HGLOBAL d = mem("dib", 4);
        CHECK("CF_DIB", SetClipboardData(CF_DIB, d) == d);
        HBITMAP bmp = CreateBitmap(2, 2, 1, 1, NULL);
        CHECK("CF_BITMAP", SetClipboardData(CF_BITMAP, bmp) == bmp);
        printf("CF_DIB: the same %d\n", GetClipboardData(CF_DIB) == d);
        printf("CF_BITMAP: the same %d\n", GetClipboardData(CF_BITMAP) == bmp);
        CHECK("EmptyClipboard", EmptyClipboard());
        printf("the bitmap deleted: %d\n", GetObjectType(bmp) == 0);
        DeleteObject(bmp);
        SetLastError(0);
        UINT fl = GlobalFlags(d);
        printf("CF_DIB freed: flags %#x (error %lu)\n", fl, GetLastError());
        ch_mark();
        HGLOBAL a = mem("first", 6);
        CHECK("CF_TEXT", SetClipboardData(CF_TEXT, a) == a);
        CHECK("delayed private format", SetClipboardData(fmt_delay, NULL) != NULL);
        CHECK("  available", IsClipboardFormatAvailable(fmt_delay));
        HGLOBAL f = GlobalAlloc(GMEM_FIXED, 7);
        memcpy(f, "second", 7);
        CHECK("CF_TEXT again, fixed memory", SetClipboardData(CF_TEXT, f) == f);
        SetLastError(0);
        fl = GlobalFlags(a);
        printf("the first CF_TEXT freed: flags %#x (error %lu)\n", fl, GetLastError());
        formats("formats");
        CloseClipboard();
        seq_expect("set", 4 + 2 + 1 + 3 + 3 + 3);
        updates_expect("set", 1);
        open_(w2);
        formats("formats");
        printf("CF_TEXT: the fixed block %d\n", GetClipboardData(CF_TEXT) == f);
        HANDLE dr = GetClipboardData(fmt_delay);
        printf("the delayed format nobody renders: %d, still there %d\n", dr != NULL, IsClipboardFormatAvailable(fmt_delay));
        units("CF_UNICODETEXT", GetClipboardData(CF_UNICODETEXT));
        CHECK("EmptyClipboard", EmptyClipboard());
        printf("owner %s\n", nm(GetClipboardOwner()));
        CloseClipboard();
        seq_expect("emptied", 1);
        updates_expect("emptied", 1);
    }

    printf("-- delayed\n");
    fresh(w1);
    CHECK("SetClipboardData(CF_UNICODETEXT, NULL)", SetClipboardData(CF_UNICODETEXT, NULL) != NULL);
    SetClipboardData(fmt_test, mem("data", 5));
    CloseClipboard();
    seq_expect("promised", 4 + 1 + 1 + 3);
    updates_expect("promised", 1);
    open_(w2);
    formats("formats");
    render_text = L"rendered";
    bytes("CF_TEXT", GetClipboardData(CF_TEXT));
    HANDLE ru = GetClipboardData(CF_UNICODETEXT);
    printf("CF_UNICODETEXT: what w1 rendered %d\n", ru == rendered);
    render_text = NULL;
    CloseClipboard();
    seq_expect("rendered", 0);
    updates_expect("rendered", 0);

    printf("-- the owner goes\n");
    w3 = make(L"w3");
    fresh(w3);
    SetClipboardData(CF_UNICODETEXT, NULL);
    SetClipboardData(fmt_test, mem("kept", 5));
    CloseClipboard();
    seq_expect("w3's", 4 + 1 + 1 + 3);
    updates_expect("w3's", 1);
    log_destroy = 1;
    DestroyWindow(w3);
    printf("owner %s\n", nm(GetClipboardOwner()));
    open_(NULL);
    formats("after w3");
    CloseClipboard();
    seq_expect("w3 gone", 1);
    updates_expect("w3 gone", 1);
    w3 = make(L"w3");
    render_all = w3;
    fresh(w3);
    SetClipboardData(CF_UNICODETEXT, NULL);
    CloseClipboard();
    seq_expect("w3's", 4 + 1 + 3);
    updates_expect("w3's", 1);
    DestroyWindow(w3);
    printf("owner %s\n", nm(GetClipboardOwner()));
    open_(NULL);
    formats("after w3 rendered all");
    units("CF_UNICODETEXT", GetClipboardData(CF_UNICODETEXT));
    CloseClipboard();
    seq_expect("w3 gone", 1);
    updates_expect("w3 gone", 1);
    w3 = make(L"w3");
    fresh(w3);
    SetClipboardData(fmt_test, mem("plain", 6));
    CloseClipboard();
    reset();
    DestroyWindow(w3);
    seq_expect("w3 with nothing delayed gone", 0);
    updates_expect("w3 with nothing delayed gone", 0);
    w3 = make(L"w3");
    open_(w3);
    DestroyWindow(w3);
    printf("w3 had it open: open window %s\n", nm(GetOpenClipboardWindow()));
    CHECK("CloseClipboard", CloseClipboard());
    log_destroy = 0;
    seq_expect("w3 open gone", 0);
    updates_expect("w3 open gone", 0);

    printf("-- WM_DESTROYCLIPBOARD\n");
    fresh(w1);
    CloseClipboard();
    fresh(w1);
    printf("owner %s\n", nm(GetClipboardOwner()));
    CloseClipboard();
    fresh(w2);
    printf("owner %s\n", nm(GetClipboardOwner()));
    CloseClipboard();
    fresh(NULL);
    printf("owner %s\n", nm(GetClipboardOwner()));
    CloseClipboard();
    seq_expect("emptied four times", 16);
    updates_expect("emptied four times", 4);

    printf("-- no owner\n");
    fresh(NULL);
    HGLOBAL mine = mem_w(L"mine");
    SetClipboardData(CF_UNICODETEXT, mine);
    CloseClipboard();
    printf("after closing: the handle is still there, flags %#x\n", GlobalFlags(mine));
    open_(NULL);
    {
        HANDLE got = GetClipboardData(CF_UNICODETEXT);
        SetLastError(0);
        UINT mf = GlobalFlags(mine);
        DWORD me = GetLastError();
        printf("GetClipboardData: the handle given %d, h&15 %llu; the handle given freed: flags %#x (error %lu)\n", got == mine,
               (unsigned long long)((UINT_PTR)got & 15), mf, me);
    }
    CloseClipboard();
    seq_expect("no owner", 4 + 1 + 3);
    updates_expect("no owner", 1);

    printf("-- WM_DESTROYCLIPBOARD sent by another thread, not by EmptyClipboard\n");
    fresh(w1);
    {
        HGLOBAL kept = mem_w(L"kept");
        SetClipboardData(CF_UNICODETEXT, kept);
        CloseClipboard();
        HANDLE t = CreateThread(NULL, 0, forge_thread, w1, 0, NULL);
        while (MsgWaitForMultipleObjects(1, &t, FALSE, INFINITE, QS_ALLINPUT) == WAIT_OBJECT_0 + 1)
            pump();
        CloseHandle(t);
        SetLastError(0);
        UINT kf = GlobalFlags(kept);
        printf("the handle given: flags %#x (error %lu)\n", kf, GetLastError());
        open_(NULL);
        units("the text", GetClipboardData(CF_UNICODETEXT));
        CloseClipboard();
    }
    reset();

    printf("-- enumerating\n");
    fresh(w1);
    SetClipboardData(CF_UNICODETEXT, mem_w(L"x"));
    CloseClipboard();
    CHECK("CountClipboardFormats (closed)", CountClipboardFormats());
    CHECK("IsClipboardFormatAvailable(CF_TEXT)", IsClipboardFormatAvailable(CF_TEXT));
    CHECK("IsClipboardFormatAvailable(0)", IsClipboardFormatAvailable(0));
    {
        UINT list[] = {fmt_delay, CF_DIB, CF_TEXT, CF_UNICODETEXT};
        CHECK("GetPriorityClipboardFormat", GetPriorityClipboardFormat(list, 4));
        CHECK("GetPriorityClipboardFormat, none there", GetPriorityClipboardFormat(list, 2));
        CHECK("GetPriorityClipboardFormat(NULL, 0)", GetPriorityClipboardFormat(NULL, 0));
        UINT got[16], n = 99;
        CHECK("GetUpdatedClipboardFormats", GetUpdatedClipboardFormats(got, 16, &n));
        printf("  %u:", n);
        for (UINT i = 0; i < n && i < 16; i++)
            printf(" %s", ch_format(got[i]));
        printf("\n");
        n = 99;
        CHECK("GetUpdatedClipboardFormats, too few", GetUpdatedClipboardFormats(got, 2, &n));
        printf("  %u\n", n);
        open_(NULL);
        UINT last = 0;
        for (UINT f = EnumClipboardFormats(0); f; f = EnumClipboardFormats(f))
            last = f;
        CHECK("EnumClipboardFormats after the last", EnumClipboardFormats(last));
        CHECK("EnumClipboardFormats of one not there", EnumClipboardFormats(CF_DIB));
        CHECK("EmptyClipboard", EmptyClipboard());
        CloseClipboard();
        CHECK("GetPriorityClipboardFormat, empty", GetPriorityClipboardFormat(list, 4));
        CHECK("CountClipboardFormats, empty", CountClipboardFormats());
    }
    seq_expect("enumerating", 4 + 1 + 3 + 1);
    updates_expect("enumerating", 2);

    printf("-- listeners\n");
    CHECK("AddClipboardFormatListener again", AddClipboardFormatListener(lw));
    CHECK("AddClipboardFormatListener(NULL)", AddClipboardFormatListener(NULL));
    CHECK("RemoveClipboardFormatListener of one not listening", RemoveClipboardFormatListener(w2));

    printf("-- another process\n");
    fresh(w1);
    HGLOBAL keep = mem_w(L"parent text");
    SetClipboardData(CF_UNICODETEXT, keep);
    CloseClipboard();
    reset();
    char path[MAX_PATH], cmd[MAX_PATH + 16];
    GetModuleFileNameA(NULL, path, MAX_PATH);
    snprintf(cmd, sizeof cmd, "\"%s\" child", path);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
        printf("CreateProcess failed: %lu\n", GetLastError());
        return 1;
    }
    for (int i = 0; i < 500 && !child_hwnd; i++) {
        Sleep(10);
        child_hwnd = FindWindowW(L"CbChild", L"clipbrd child");
    }
    printf("the child's window: %d\n", child_hwnd != NULL);
    SendMessageW(child_hwnd, WM_USER + 1, (WPARAM)w1, 0);
    SendMessageW(child_hwnd, WM_USER + 2, (WPARAM)w1, 0);
    SetLastError(0);
    UINT kf = GlobalFlags(keep);
    printf("the parent's handle freed: flags %#x (error %lu)\n", kf, GetLastError());
    printf("owner %s\n", nm(GetClipboardOwner()));
    seq_expect("the child's", 1 + 1 + 3 + 3);
    updates_expect("the child's", 1);
    open_(w1);
    units("CF_UNICODETEXT", GetClipboardData(CF_UNICODETEXT));
    bytes("CF_TEXT", GetClipboardData(CF_TEXT));
    CloseClipboard();
    seq_expect("rendered by the child", 0);
    updates_expect("rendered by the child", 0);
    SendMessageW(child_hwnd, WM_USER + 3, 0, 0);
    WaitForSingleObject(pi.hProcess, 10000);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    printf("the child is gone; owner %s\n", nm(GetClipboardOwner()));
    open_(NULL);
    units("CF_UNICODETEXT", GetClipboardData(CF_UNICODETEXT));
    CloseClipboard();
    seq_expect("the child gone", 0);
    updates_expect("the child gone", 0);

    printf("-- leaving the chain\n");
    CHECK("ChangeClipboardChain(v1, its next)", ChangeClipboardChain(v1, next_of_v1));
    CHECK("ChangeClipboardChain(v2, its next)", ChangeClipboardChain(v2, next_of_v2));
    printf("GetClipboardViewer: %s\n", nm(GetClipboardViewer()));
    CHECK("RemoveClipboardFormatListener", RemoveClipboardFormatListener(lw));
    CHECK("RemoveClipboardFormatListener again", RemoveClipboardFormatListener(lw));
    seq_expect("leaving", 0);
    updates_expect("leaving", 0);
    DestroyWindow(w1);
    DestroyWindow(w2);
    DestroyWindow(lw);
    DestroyWindow(v1);
    DestroyWindow(v2);
    printf("done\n");
    return 0;
}
