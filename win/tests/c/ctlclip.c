/* EDIT and the clipboard: WM_COPY, WM_CUT, WM_PASTE and WM_CLEAR in ANSI
   and Unicode, single-line and multi-line edits; what they put on the
   clipboard (the formats in order, the owner, the text and its size, how
   much the sequence number moved), what a paste takes (Unicode text, ANSI
   text only, line breaks in a single-line edit, a NUL, the text limit,
   ES_NUMBER, ES_UPPERCASE, read-only and password edits, an empty
   clipboard), the EN_* notifications the parent gets, Ctrl+C, Ctrl+X
   and Ctrl+V as characters, undo after a paste, and a combo box's edit.

   On Windows this runs on the host's desktop (helpers/cliphost.h): the
   host's clipboard text is put back at the end, what the test copies is
   marked private at once, and another program changing the clipboard
   meanwhile makes the run not compared. */
// libs: user32 gdi32
#include "helpers/ctllog.h"
#include "helpers/cliphost.h"

static DWORD seq_before;
static HWND g_cb, g_cbedit;

static void text(HWND h)
{
    cl_quiet();
    WCHAR t[512];
    int n = GetWindowTextW(h, t, 512);
    printf("%s text ", wl(h));
    ch_text_w(t, n, 0);
    DWORD s = 0, e = 0;
    SendMessageW(h, EM_GETSEL, (WPARAM)&s, (LPARAM)&e);
    printf(" (%d) sel %lu %lu\n", n, s, e);
    cl_loud();
}

/* What is on the clipboard now: owner, formats and the text formats'
   contents. */
static void show(const char *what)
{
    cl_quiet();
    HWND owner = GetClipboardOwner();
    if (ch_not_ours(owner))
        ch_foreign("another program owns the clipboard");
    if (!ch_open(NULL)) {
        ch_foreign("the clipboard stayed open");
        printf("%s: cannot open\n", what);
        cl_loud();
        return;
    }
    printf("%s: owner %s count %d formats", what, wl(owner), CountClipboardFormats());
    for (UINT f = EnumClipboardFormats(0); f; f = EnumClipboardFormats(f))
        printf(" %s", ch_format(f));
    printf("\n");
    HANDLE u = GetClipboardData(CF_UNICODETEXT);
    if (u) {
        SIZE_T n = GlobalSize(u);
        printf("  unicode size %zu flags %#x ", n, GlobalFlags(u) & ~0xFF);
        ch_text_w(GlobalLock(u), n / 2, 0);
        GlobalUnlock(u);
        printf("\n");
    }
    HANDLE a = GetClipboardData(CF_TEXT);
    if (a) {
        SIZE_T n = GlobalSize(a);
        printf("  text size %zu ", n);
        ch_text_a(GlobalLock(a), n, 0);
        GlobalUnlock(a);
        printf("\n");
    }
    CloseClipboard();
    cl_loud();
}

static void before(void)
{
    seq_before = GetClipboardSequenceNumber();
}

/* How much the sequence number moved since before(). */
static void moved(void)
{
    DWORD d = GetClipboardSequenceNumber() - seq_before;
    printf("  sequence +%lu\n", d);
}

/* Opens the clipboard for the edit that will open it itself (so that it
   finds it free: on Windows another program may have it open for a
   moment after each change). The edit opening it again works, and its
   CloseClipboard closes it. */
static HWND preopen(HWND h, UINT m, int keys)
{
    if (!keys && m != WM_COPY && m != WM_CUT && m != WM_PASTE)
        return NULL;
    HWND w = h == g_cb ? g_cbedit : h;
    return ch_open(w) ? w : NULL;
}

/* After the message: closes what the edit left open, and marks what it
   copied as private. */
static void after(HWND pre, const char *what)
{
    DWORD s = GetClipboardSequenceNumber() - seq_before;
    HWND owner = GetClipboardOwner();
    HWND open = GetOpenClipboardWindow();
    int left = 0;
    if (pre && open == pre) {
        left = 1;
        CloseClipboard();
    }
    if (s)
        ch_mark_now();
    printf("  %ssequence +%lu owner %s%s\n", what, s, wl(owner), left ? " (left open)" : "");
}

/* Sends a clipboard message to `h` (Unicode or ANSI) and prints what
   follows. */
static void op(HWND h, const char *name, UINT m, int unicode)
{
    printf("-- %s %s\n", wl(h), name);
    HWND pre = preopen(h, m, 0);
    before();
    LRESULT r = unicode ? SendMessageW(h, m, 0, 0) : SendMessageA(h, m, 0, 0);
    char what[64];
    sprintf(what, "result %lld ", (long long)r);
    after(pre, what);
    text(h);
}

/* Sends a control character (Ctrl+C, Ctrl+X, Ctrl+V). */
static void key(HWND h, const char *name, WPARAM c, LPARAM lp)
{
    printf("-- %s %s\n", wl(h), name);
    HWND pre = preopen(h, 0, 1);
    before();
    SendMessageA(h, WM_CHAR, c, lp);
    after(pre, "");
    text(h);
}

static void select_(HWND h, int s, int e)
{
    cl_quiet();
    SendMessageW(h, EM_SETSEL, s, e);
    cl_loud();
}

static void settext(HWND h, const WCHAR *t)
{
    cl_quiet();
    SetWindowTextW(h, t);
    cl_loud();
}

static HWND make_w(const WCHAR *text, DWORD style, int y, UINT id, const char *name)
{
    HWND h = CreateWindowExW(0, L"EDIT", text, WS_CHILD | WS_VISIBLE | style, 10, y, 200, 24, cl_parent, (HMENU)(UINT_PTR)id, GetModuleHandleW(NULL), NULL);
    wl_add(h, name);
    return h;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    ch_save();
    cl_setup();
    HWND a1 = cl_make("EDIT", "Hello world", WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL, 10, 10, 200, 24, 301, "a1");
    HWND w1 = make_w(L"Gr\x00fc\x00df" L"e \x20ac" L"5", ES_AUTOHSCROLL, 40, 302, "w1");
    HWND pw = cl_make("EDIT", "secret", WS_CHILD | WS_VISIBLE | ES_PASSWORD | ES_AUTOHSCROLL, 10, 70, 200, 24, 303, "pw");
    HWND ro = cl_make("EDIT", "fixed text", WS_CHILD | WS_VISIBLE | ES_READONLY | ES_AUTOHSCROLL, 10, 100, 200, 24, 304, "ro");
    HWND num = cl_make("EDIT", "12", WS_CHILD | WS_VISIBLE | ES_NUMBER | ES_AUTOHSCROLL, 10, 130, 200, 24, 305, "num");
    HWND up = cl_make("EDIT", "", WS_CHILD | WS_VISIBLE | ES_UPPERCASE | ES_AUTOHSCROLL, 10, 160, 200, 24, 306, "up");
    HWND lim = cl_make("EDIT", "abc", WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL, 10, 190, 200, 24, 307, "lim");
    HWND m1 = cl_make("EDIT", "", WS_CHILD | WS_VISIBLE | ES_MULTILINE | ES_AUTOVSCROLL | ES_AUTOHSCROLL, 220, 10, 170, 100, 308, "m1");
    HWND cb = cl_make("COMBOBOX", "", WS_CHILD | WS_VISIBLE | CBS_DROPDOWN | CBS_AUTOHSCROLL, 220, 120, 170, 100, 309, "cb");
    COMBOBOXINFO ci = {sizeof ci};
    GetComboBoxInfo(cb, &ci);
    wl_add(ci.hwndItem, "cbedit");
    g_cb = cb;
    g_cbedit = ci.hwndItem;
    SendMessageA(lim, EM_SETLIMITTEXT, 6, 0);
    HWND all[] = {a1, w1, pw, ro, num, up, lim, m1, cb, ci.hwndItem};
    for (int i = 0; i < (int)(sizeof all / sizeof all[0]); i++)
        cl_subclass(all[i]);
    cl_sub_on = 1;

    printf("== copy\n");
    select_(a1, 0, 5);
    op(a1, "WM_COPY", WM_COPY, 0);
    show("after a1 copy");
    select_(w1, 0, -1);
    op(w1, "WM_COPY", WM_COPY, 1);
    show("after w1 copy");
    select_(a1, 3, 3);
    op(a1, "WM_COPY no selection", WM_COPY, 0);
    show("after empty copy");
    select_(pw, 0, -1);
    op(pw, "WM_COPY password", WM_COPY, 0);
    select_(ro, 0, 5);
    op(ro, "WM_COPY read-only", WM_COPY, 0);
    show("after read-only copy");
    settext(m1, L"one\r\ntwo\r\nthree");
    select_(m1, 2, 9);
    op(m1, "WM_COPY lines", WM_COPY, 0);
    show("after m1 copy");

    printf("== cut\n");
    select_(a1, 5, 11);
    op(a1, "WM_CUT", WM_CUT, 0);
    show("after a1 cut");
    select_(a1, 2, 2);
    op(a1, "WM_CUT no selection", WM_CUT, 0);
    select_(ro, 0, 5);
    op(ro, "WM_CUT read-only", WM_CUT, 0);
    show("after read-only cut");
    select_(pw, 0, 3);
    op(pw, "WM_CUT password", WM_CUT, 0);
    op(pw, "EM_CANUNDO", EM_CANUNDO, 0);

    printf("== paste\n");
    ch_put_w(L"XY");
    select_(a1, 1, 3);
    op(a1, "WM_PASTE", WM_PASTE, 0);
    op(a1, "EM_CANUNDO", EM_CANUNDO, 0);
    op(a1, "EM_UNDO", EM_UNDO, 0);
    ch_put_w(L"\x00e9t\x00e9 \x20ac" L"1");
    select_(w1, 0, 0);
    op(w1, "WM_PASTE unicode", WM_PASTE, 1);
    select_(a1, 0, 0);
    op(a1, "WM_PASTE unicode", WM_PASTE, 0);
    ch_put_a("caf\xe9!");
    select_(w1, 0, 0);
    op(w1, "WM_PASTE ansi only", WM_PASTE, 1);
    show("after ansi put");
    ch_put_w(L"ab\r\ncd\r\nef");
    select_(lim, 0, 0);
    op(lim, "WM_PASTE lines in single-line", WM_PASTE, 0);
    settext(m1, L"");
    op(m1, "WM_PASTE lines in multi-line", WM_PASTE, 0);
    ch_put_w(L"ab\ncd");
    settext(lim, L"");
    op(lim, "WM_PASTE LF in single-line", WM_PASTE, 0);
    settext(m1, L"");
    op(m1, "WM_PASTE LF in multi-line", WM_PASTE, 0);
    ch_put_w(L"\r\nxy");
    settext(lim, L"");
    op(lim, "WM_PASTE leading break", WM_PASTE, 0);
    ch_put_w(L"ab\rcd");
    settext(lim, L"");
    op(lim, "WM_PASTE CR in single-line", WM_PASTE, 0);
    settext(m1, L"");
    op(m1, "WM_PASTE CR in multi-line", WM_PASTE, 0);
    {
        WCHAR nul[] = {'p', 'q', 0, 'r', 's', 0};
        ch_put(NULL, CF_UNICODETEXT, nul, sizeof nul);
    }
    settext(lim, L"");
    op(lim, "WM_PASTE NUL inside", WM_PASTE, 0);
    ch_put_w(L"12");
    settext(lim, L"abc");
    select_(lim, 3, 3);
    op(lim, "WM_PASTE under the limit", WM_PASTE, 0);
    ch_put_w(L"1234");
    settext(lim, L"abc");
    select_(lim, 3, 3);
    op(lim, "WM_PASTE one past the limit", WM_PASTE, 0);
    ch_put_w(L"12345678");
    settext(lim, L"abc");
    select_(lim, 3, 3);
    op(lim, "WM_PASTE past the limit", WM_PASTE, 0);
    select_(lim, 1, 2);
    op(lim, "WM_PASTE at the limit, replacing", WM_PASTE, 0);
    select_(lim, 6, 6);
    op(lim, "WM_PASTE when full", WM_PASTE, 0);
    settext(m1, L"");
    SendMessageA(m1, EM_SETLIMITTEXT, 5, 0);
    op(m1, "WM_PASTE multi-line past the limit", WM_PASTE, 0);
    ch_put_w(L"9a8");
    select_(num, 2, 2);
    op(num, "WM_PASTE ES_NUMBER", WM_PASTE, 0);
    ch_put_w(L"MiXeD \x00e9");
    op(up, "WM_PASTE ES_UPPERCASE", WM_PASTE, 0);
    select_(ro, 0, 2);
    op(ro, "WM_PASTE read-only", WM_PASTE, 0);
    select_(pw, 0, -1);
    op(pw, "WM_PASTE password", WM_PASTE, 0);
    ch_empty();
    select_(a1, 0, 0);
    op(a1, "WM_PASTE empty clipboard", WM_PASTE, 0);
    ch_put_w(L"");
    op(a1, "WM_PASTE empty text", WM_PASTE, 0);

    printf("== clear\n");
    settext(a1, L"Hello world");
    select_(a1, 0, 6);
    op(a1, "WM_CLEAR", WM_CLEAR, 0);
    select_(ro, 0, 2);
    op(ro, "WM_CLEAR read-only", WM_CLEAR, 0);

    printf("== keys\n");
    settext(a1, L"keys here");
    select_(a1, 0, 4);
    key(a1, "Ctrl+C", 3, 0x2E0001);
    show("after Ctrl+C");
    select_(a1, 5, 9);
    key(a1, "Ctrl+X", 0x18, 0x2D0001);
    show("after Ctrl+X");
    select_(a1, 0, 0);
    key(a1, "Ctrl+V", 0x16, 0x2F0001);

    printf("== combo\n");
    SetWindowTextA(cb, "combo text");
    SendMessageA(cb, CB_SETEDITSEL, 0, MAKELPARAM(0, 5));
    op(cb, "WM_COPY", WM_COPY, 0);
    show("after combo copy");
    SendMessageA(cb, CB_SETEDITSEL, 0, MAKELPARAM(5, 10));
    op(cb, "WM_CUT", WM_CUT, 0);
    SendMessageA(cb, CB_SETEDITSEL, 0, MAKELPARAM(0, 0));
    op(cb, "WM_PASTE", WM_PASTE, 0);
    op(cb, "WM_CLEAR", WM_CLEAR, 0);

    printf("== owner goes\n");
    select_(a1, 0, 4);
    op(a1, "WM_COPY", WM_COPY, 0);
    cl_sub_on = 0;
    DestroyWindow(a1);
    show("after a1 destroyed");
    DestroyWindow(cl_parent);
    printf("done\n");
    return 0;
}
