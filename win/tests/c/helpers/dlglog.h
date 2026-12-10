/* Shared by the dialog tests: dialog templates written in memory
   (DLGTEMPLATE and DLGTEMPLATEEX), OpOS's fonts loaded privately from the
   files next to the program (so that both sides measure the same font),
   names for windows (class#id, so that no handle is printed), message
   names, controls subclassed to print some of their messages, and a
   watchdog that ends a program whose dialog was not closed.

   Only facts that do not depend on the host are printed: no activation
   messages (they depend on whether the test has the foreground), no
   painting, no mouse or keyboard input of the person using the host. */
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdio.h>
#include <string.h>

/* Prints what an expression gives and, when it gives 0 (the calls'
   failure), the last error it leaves (cleared first). After a call that
   succeeds the last error is not defined: Windows sometimes leaves one
   there (2 after EndDialog of a modeless dialog, depending on the host). */
#define CHECK(what, expr)                                                     \
    do {                                                                      \
        SetLastError(0);                                                      \
        long long v_ = (long long)(expr);                                     \
        DWORD e_ = GetLastError();                                            \
        if (v_ == 0)                                                          \
            printf("%s: %lld (error %lu)\n", what, v_, e_);                   \
        else                                                                  \
            printf("%s: %lld\n", what, v_);                                   \
    } while (0)

/* ------------------------------------------------------------ names -- */

static const char *dl_nm(HWND h)
{
    static char b[8][64];
    static int k;
    char *o = b[k++ & 7];
    char cls[48] = "";
    if (!h)
        return "null";
    if (!IsWindow(h))
        return "gone";
    GetClassNameA(h, cls, sizeof cls);
    if (GetWindowLongW(h, GWL_STYLE) & WS_CHILD)
        sprintf(o, "%s#%d", cls, GetDlgCtrlID(h));
    else
        sprintf(o, "%s", cls);
    return o;
}

static const char *dl_msg(UINT m)
{
    static char b[16];
    switch (m) {
#define N(x) case x: return #x;
    N(WM_CREATE) N(WM_DESTROY) N(WM_MOVE) N(WM_SIZE) N(WM_SETFOCUS) N(WM_KILLFOCUS) N(WM_ENABLE) N(WM_SETTEXT)
    N(WM_CLOSE) N(WM_SHOWWINDOW) N(WM_CANCELMODE) N(WM_NCCREATE) N(WM_NCDESTROY) N(WM_NCCALCSIZE) N(WM_GETDLGCODE)
    N(WM_KEYDOWN) N(WM_KEYUP) N(WM_CHAR) N(WM_SYSCHAR) N(WM_INITDIALOG) N(WM_COMMAND) N(WM_SYSCOMMAND) N(WM_ENTERIDLE)
    N(WM_SETFONT) N(WM_NEXTDLGCTL) N(WM_CHANGEUISTATE) N(WM_UPDATEUISTATE) N(WM_QUERYUISTATE) N(BM_SETSTYLE)
    N(BM_GETCHECK) N(BM_SETCHECK) N(BM_SETSTATE) N(BM_CLICK) N(EM_SETSEL) N(DM_GETDEFID) N(DM_SETDEFID) N(WM_HELP)
    N(WM_CAPTURECHANGED) N(WM_LBUTTONDOWN) N(WM_LBUTTONUP) N(WM_PARENTNOTIFY) N(WM_TIMER)
#undef N
    }
    sprintf(b, "0x%04x", m);
    return b;
}

/* -------------------------------------------------------- templates -- */

static __declspec(align(8)) WORD dl_tpl[4096];
static int dl_pos, dl_count_at;

static void dl_w(WORD w) { dl_tpl[dl_pos++] = w; }
static void dl_dw(DWORD d) { dl_w(LOWORD(d)); dl_w(HIWORD(d)); }
static void dl_str(const wchar_t *s) { do dl_w(*s); while (*s++); }
/* A sz_Or_Ord: NULL is none, a value below 0x10000 an ordinal. */
static void dl_sz(const wchar_t *s)
{
    if (!s)
        dl_w(0);
    else if ((ULONG_PTR)s < 0x10000) {
        dl_w(0xFFFF);
        dl_w((WORD)(ULONG_PTR)s);
    } else
        dl_str(s);
}
static void dl_align(void) { while (dl_pos & 1) dl_w(0); }

static DLGTEMPLATE *dl_head(DWORD style, DWORD ex, int x, int y, int cx, int cy, const wchar_t *menu, const wchar_t *cls, const wchar_t *title, int pt, const wchar_t *face)
{
    dl_pos = 0;
    dl_dw(style);
    dl_dw(ex);
    dl_count_at = dl_pos;
    dl_w(0);
    dl_w((WORD)x); dl_w((WORD)y); dl_w((WORD)cx); dl_w((WORD)cy);
    dl_sz(menu);
    dl_sz(cls);
    dl_str(title);
    if (style & DS_SETFONT) {
        /* 0x7FFF points (the message font) has no face after it. */
        dl_w((WORD)pt);
        if (pt != 0x7FFF)
            dl_str(face);
    }
    return (DLGTEMPLATE *)dl_tpl;
}

static void dl_item(DWORD style, DWORD ex, int x, int y, int cx, int cy, WORD id, const wchar_t *cls, const wchar_t *text)
{
    dl_align();
    dl_dw(style);
    dl_dw(ex);
    dl_w((WORD)x); dl_w((WORD)y); dl_w((WORD)cx); dl_w((WORD)cy);
    dl_w(id);
    dl_sz(cls);
    dl_sz(text);
    dl_w(0);
    dl_tpl[dl_count_at]++;
}

static DLGTEMPLATE *dl_headex(DWORD style, DWORD ex, int x, int y, int cx, int cy, const wchar_t *title, int pt, int weight, int italic, int charset, const wchar_t *face)
{
    dl_pos = 0;
    dl_w(1);
    dl_w(0xFFFF);
    dl_dw(0);
    dl_dw(ex);
    dl_dw(style);
    dl_count_at = dl_pos;
    dl_w(0);
    dl_w((WORD)x); dl_w((WORD)y); dl_w((WORD)cx); dl_w((WORD)cy);
    dl_w(0);
    dl_w(0);
    dl_str(title);
    if (style & DS_SETFONT) {
        dl_w((WORD)pt);
        if (pt != 0x7FFF) {
            dl_w((WORD)weight);
            dl_w((WORD)(italic | (charset << 8)));
            dl_str(face);
        }
    }
    return (DLGTEMPLATE *)dl_tpl;
}

static void dl_itemex(DWORD style, DWORD ex, int x, int y, int cx, int cy, DWORD id, const wchar_t *cls, const wchar_t *text)
{
    dl_align();
    dl_dw(0);
    dl_dw(ex);
    dl_dw(style);
    dl_w((WORD)x); dl_w((WORD)y); dl_w((WORD)cx); dl_w((WORD)cy);
    dl_dw(id);
    dl_sz(cls);
    dl_sz(text);
    dl_w(0);
    dl_tpl[dl_count_at]++;
}

#define DL_BUTTON ((const wchar_t *)0x80)
#define DL_EDIT ((const wchar_t *)0x81)
#define DL_STATIC ((const wchar_t *)0x82)
#define DL_LISTBOX ((const wchar_t *)0x83)

/* ------------------------------------------------------------ fonts -- */

static void dl_fonts(void)
{
    wchar_t dir[MAX_PATH], p[MAX_PATH];
    GetModuleFileNameW(NULL, dir, MAX_PATH);
    wchar_t *slash = wcsrchr(dir, L'\\');
    if (slash)
        slash[1] = 0;
    const wchar_t *files[] = {L"OpSans-Regular.ttf", L"OpSans-Bold.ttf"};
    for (int i = 0; i < 2; i++) {
        wcscpy(p, dir);
        wcscat(p, files[i]);
        AddFontResourceExW(p, FR_PRIVATE, 0);
    }
}

/* ------------------------------------------------------ the logging -- */

static int dl_on;

/* Prints a message to a window (while dl_on), keeping the last error. */
static void dl_print(const char *who, HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (!dl_on)
        return;
    DWORD e = GetLastError();
    printf("  %s %s %s", who, dl_nm(h), dl_msg(m));
    switch (m) {
    case WM_SETFOCUS:
    case WM_KILLFOCUS:
        printf(" (%s)", dl_nm((HWND)wp));
        break;
    case WM_COMMAND:
        printf(" id %d code %d from %s", LOWORD(wp), HIWORD(wp), dl_nm((HWND)lp));
        break;
    case WM_NEXTDLGCTL:
        if (LOWORD(lp))
            printf(" %s, 1", dl_nm((HWND)wp));
        else
            printf(" %lld, 0", (long long)wp);
        break;
    case WM_SETFONT:
        printf(" (font) %lld", (long long)lp);
        break;
    case WM_INITDIALOG:
        printf(" %s %lld", dl_nm((HWND)wp), (long long)lp);
        break;
    case WM_ENTERIDLE:
        printf(" %lld %s", (long long)wp, dl_nm((HWND)lp));
        break;
    case WM_GETDLGCODE:
        printf(" %llx%s", (unsigned long long)wp, lp ? " msg" : "");
        break;
    default:
        printf(" %llx %llx", (unsigned long long)wp, (unsigned long long)lp);
    }
    printf("\n");
    SetLastError(e);
}

/* Controls subclassed (SetWindowLongPtr) to print the messages a test
   wants to see. */
static UINT dl_watch[32];
static int dl_nwatch;
static WNDPROC dl_old[256];
static HWND dl_sub[256];
static int dl_nsub;

static int dl_watched(UINT m)
{
    for (int i = 0; i < dl_nwatch; i++)
        if (dl_watch[i] == m)
            return 1;
    return 0;
}

static LRESULT CALLBACK dl_subproc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    int i;
    for (i = 0; i < dl_nsub; i++)
        if (dl_sub[i] == h)
            break;
    if (dl_watched(m))
        dl_print("ctl", h, m, wp, lp);
    LRESULT r = CallWindowProcW(dl_old[i], h, m, wp, lp);
    if (dl_on && m == WM_GETDLGCODE && dl_watched(m)) {
        DWORD e = GetLastError();
        printf("    = %llx\n", (unsigned long long)r);
        SetLastError(e);
    }
    return r;
}

/* Subclasses every child of `dlg` (and of its WS_EX_CONTROLPARENT
   children). */
static void dl_subclass(HWND dlg)
{
    for (HWND c = GetWindow(dlg, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT)) {
        if (GetWindowLongW(c, GWL_EXSTYLE) & WS_EX_CONTROLPARENT)
            dl_subclass(c);
        else if (dl_nsub < 256) {
            dl_sub[dl_nsub] = c;
            dl_old[dl_nsub++] = (WNDPROC)SetWindowLongPtrW(c, GWLP_WNDPROC, (LONG_PTR)dl_subproc);
        }
    }
}

/* ---------------------------------------------------------- watchdog -- */

static DWORD WINAPI dl_dog(void *p)
{
    Sleep((DWORD)(ULONG_PTR)p);
    printf("WATCHDOG: a dialog was not closed\n");
    fflush(stdout);
    ExitProcess(3);
    return 0;
}

/* Ends the program after `ms` milliseconds (a dialog left open). */
static void dl_watchdog(DWORD ms)
{
    CreateThread(NULL, 0, dl_dog, (void *)(ULONG_PTR)ms, 0, NULL);
}

/* Sends a built key message through IsDialogMessage (no input is made). */
static BOOL dl_key(HWND dlg, UINT msg, WPARAM vk, int shift)
{
    BYTE ks[256];
    GetKeyboardState(ks);
    ks[VK_SHIFT] = ks[VK_LSHIFT] = shift ? 0x80 : 0;
    ks[VK_CONTROL] = 0;
    ks[VK_MENU] = msg == WM_SYSCHAR ? 0x80 : 0;
    SetKeyboardState(ks);
    MSG m = {0};
    m.hwnd = GetFocus();
    if (!m.hwnd)
        m.hwnd = dlg;
    m.message = msg;
    m.wParam = vk;
    m.lParam = 1 | (MapVirtualKeyW((UINT)vk, 0) << 16) | (msg == WM_SYSCHAR ? (1 << 29) : 0);
    BOOL r = IsDialogMessageW(dlg, &m);
    ks[VK_SHIFT] = ks[VK_LSHIFT] = ks[VK_MENU] = 0;
    SetKeyboardState(ks);
    return r;
}
