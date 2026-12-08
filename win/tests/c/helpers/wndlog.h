/* Shared by the window tests: names for windows (so no handle is printed)
   and a window procedure that prints the messages it gets.

   Windows sends a few messages of its own that are not documented or
   depend on the desktop (0x0060, 0x0090, WM_DWMNCRENDERINGCHANGED,
   WM_GETICON, WM_GETOBJECT, WM_SYNCPAINT, the IME's messages and
   registered ones); they are not printed. What depends on other programs'
   windows is printed so that it does not show: the window Windows puts in
   WINDOWPOS.hwndInsertAfter for HWND_TOP of a top-level window (the one
   above it, often another program's) is "top", WM_WINDOWPOSCHANGED of a
   top-level window is printed without SWP_NOZORDER (Windows's IME window
   moves around it), and a thread id in WM_ACTIVATEAPP is "this" or "-".

   On Windows the tests run on the host's own desktop, where the person
   using it may type or move the mouse over a test window; the tests make
   no input of their own, so keyboard and mouse messages are not printed
   (a test that makes input sets wl_input). Someone switching windows on
   the host while a test runs still changes its activation messages. */
#include <windows.h>
#include <stdio.h>

/* Prints what an expression gives and the last error it leaves (cleared
   first). */
#define CHECK(what, expr)                                                     \
    do {                                                                      \
        SetLastError(0);                                                      \
        long long v_ = (long long)(expr);                                     \
        DWORD e_ = GetLastError();                                            \
        printf("%s: %lld (error %lu)\n", what, v_, e_);                       \
    } while (0)

/* printf that leaves the last error alone, for callbacks. */
#define QPRINTF(...)                                                          \
    do {                                                                      \
        DWORD qe_ = GetLastError();                                           \
        printf(__VA_ARGS__);                                                  \
        SetLastError(qe_);                                                    \
    } while (0)

#define MAXW 64
static HWND wl_hwnd[MAXW];
static const char *wl_name[MAXW];
static int wl_count;
/* Messages are printed only while this is set. */
static int wl_on = 1;

static void wl_add(HWND h, const char *name)
{
    for (int i = 0; i < wl_count; i++)
        if (wl_hwnd[i] == h) {
            wl_name[i] = name;
            return;
        }
    if (wl_count < MAXW) {
        wl_hwnd[wl_count] = h;
        wl_name[wl_count++] = name;
    }
}

static const char *wl(HWND h)
{
    if (h == NULL)
        return "null";
    if (h == GetDesktopWindow())
        return "desktop";
    if (h == HWND_BOTTOM)
        return "bottom";
    for (int i = wl_count - 1; i >= 0; i--)
        if (wl_hwnd[i] == h)
            return wl_name[i];
    return "?";
}

static const char *wl_msg(UINT m)
{
    switch (m) {
    case WM_CREATE: return "WM_CREATE";
    case WM_DESTROY: return "WM_DESTROY";
    case WM_MOVE: return "WM_MOVE";
    case WM_SIZE: return "WM_SIZE";
    case WM_ENABLE: return "WM_ENABLE";
    case WM_SETTEXT: return "WM_SETTEXT";
    case WM_GETTEXT: return "WM_GETTEXT";
    case WM_GETTEXTLENGTH: return "WM_GETTEXTLENGTH";
    case WM_CLOSE: return "WM_CLOSE";
    case WM_SHOWWINDOW: return "WM_SHOWWINDOW";
    case WM_CHILDACTIVATE: return "WM_CHILDACTIVATE";
    case WM_GETMINMAXINFO: return "WM_GETMINMAXINFO";
    case WM_WINDOWPOSCHANGING: return "WM_WINDOWPOSCHANGING";
    case WM_WINDOWPOSCHANGED: return "WM_WINDOWPOSCHANGED";
    case WM_COPYDATA: return "WM_COPYDATA";
    case WM_STYLECHANGING: return "WM_STYLECHANGING";
    case WM_STYLECHANGED: return "WM_STYLECHANGED";
    case WM_NCCREATE: return "WM_NCCREATE";
    case WM_NCDESTROY: return "WM_NCDESTROY";
    case WM_NCCALCSIZE: return "WM_NCCALCSIZE";
    case WM_TIMER: return "WM_TIMER";
    case WM_PARENTNOTIFY: return "WM_PARENTNOTIFY";
    case WM_QUIT: return "WM_QUIT";
    case WM_NULL: return "WM_NULL";
    case WM_ACTIVATE: return "WM_ACTIVATE";
    case WM_SETFOCUS: return "WM_SETFOCUS";
    case WM_KILLFOCUS: return "WM_KILLFOCUS";
    case WM_PAINT: return "WM_PAINT";
    case WM_ERASEBKGND: return "WM_ERASEBKGND";
    case WM_ACTIVATEAPP: return "WM_ACTIVATEAPP";
    case WM_NCPAINT: return "WM_NCPAINT";
    case WM_NCACTIVATE: return "WM_NCACTIVATE";
    }
    return NULL;
}

/* The pieces of a message worth printing. */
static void wl_print(HWND h, UINT m, WPARAM wp, LPARAM lp, int unicode)
{
    const char *n = wl_msg(m);
    if (n)
        printf("  %s %s", wl(h), n);
    else if (m >= WM_USER)
        printf("  %s WM_USER+%u", wl(h), m - WM_USER);
    else
        printf("  %s msg %04x", wl(h), m);
    switch (m) {
    case WM_NCCREATE:
    case WM_CREATE: {
        CREATESTRUCTA *c = (CREATESTRUCTA *)lp;
        printf(" pos %d %d size %d %d style %08lx ex %08lx parent %s menu %llu", c->x, c->y, c->cx, c->cy, (unsigned long)c->style,
               (unsigned long)c->dwExStyle, c->hwndParent == HWND_MESSAGE ? "HWND_MESSAGE" : wl(c->hwndParent), (unsigned long long)(ULONG_PTR)c->hMenu);
        if (unicode)
            printf(" name \"%ls\"", c->lpszName ? (const WCHAR *)c->lpszName : L"(null)");
        else
            printf(" name \"%s\"", c->lpszName ? c->lpszName : "(null)");
        printf(" instance %s param %s", c->hInstance == GetModuleHandleA(NULL) ? "exe" : c->hInstance ? "other" : "null",
               c->lpCreateParams ? (const char *)c->lpCreateParams : "null");
        break;
    }
    case WM_NCCALCSIZE:
        if (wp) {
            NCCALCSIZE_PARAMS *p = (NCCALCSIZE_PARAMS *)lp;
            printf(" TRUE new %ld %ld %ld %ld old %ld %ld %ld %ld client %ld %ld %ld %ld", p->rgrc[0].left, p->rgrc[0].top, p->rgrc[0].right,
                   p->rgrc[0].bottom, p->rgrc[1].left, p->rgrc[1].top, p->rgrc[1].right, p->rgrc[1].bottom, p->rgrc[2].left, p->rgrc[2].top,
                   p->rgrc[2].right, p->rgrc[2].bottom);
        } else {
            RECT *r = (RECT *)lp;
            printf(" FALSE %ld %ld %ld %ld", r->left, r->top, r->right, r->bottom);
        }
        break;
    case WM_GETMINMAXINFO: {
        /* The maximized size is the parent's client area (the screen's
           for top-level windows) and the frame. */
        MINMAXINFO *i = (MINMAXINFO *)lp;
        int sw = GetSystemMetrics(SM_CXSCREEN), sh = GetSystemMetrics(SM_CYSCREEN);
        RECT pr = {0, 0, sw, sh};
        HWND par = GetAncestor(h, GA_PARENT);
        if (par && par != GetDesktopWindow())
            GetClientRect(par, &pr);
        printf(" maxsize parent%+ld%+ld maxpos %ld %ld mintrack %ld %ld maxtrack screen%+ld%+ld", i->ptMaxSize.x - pr.right, i->ptMaxSize.y - pr.bottom,
               i->ptMaxPosition.x, i->ptMaxPosition.y, i->ptMinTrackSize.x, i->ptMinTrackSize.y, i->ptMaxTrackSize.x - sw, i->ptMaxTrackSize.y - sh);
        break;
    }
    case WM_WINDOWPOSCHANGING:
    case WM_WINDOWPOSCHANGED: {
        WINDOWPOS *p = (WINDOWPOS *)lp;
        const char *after = wl(p->hwndInsertAfter);
        UINT flags = p->flags;
        if ((GetWindowLongA(p->hwnd, GWL_STYLE) & WS_CHILD) == 0) {
            if (p->hwndInsertAfter == NULL || after[0] == '?')
                after = "top";
            /* Whether a top-level window's place in the z-order changed
               depends on Windows's own windows around it (the IME's). */
            if (m == WM_WINDOWPOSCHANGED)
                flags &= ~SWP_NOZORDER;
        }
        printf(" %s after %s pos %d %d size %d %d flags %x", wl(p->hwnd), after, p->x, p->y, p->cx, p->cy, flags);
        break;
    }
    case WM_ACTIVATE:
        printf(" %u minimized %u %s", LOWORD(wp), HIWORD(wp), wl((HWND)lp));
        break;
    case WM_NCACTIVATE:
        printf(" %d %s", (int)wp, wl((HWND)lp));
        break;
    case WM_ACTIVATEAPP:
        printf(" %d %s", (int)wp, (DWORD)lp == GetCurrentThreadId() ? "this" : "-");
        break;
    case WM_SETFOCUS:
    case WM_KILLFOCUS:
        printf(" %s", wl((HWND)wp));
        break;
    case WM_NCPAINT:
        printf(" %s", wp == 1 ? "1" : wp ? "region" : "0");
        break;
    case WM_ERASEBKGND:
        printf(" %s", wp ? "hdc" : "null");
        break;
    case WM_PAINT:
        break;
    case WM_STYLECHANGING:
    case WM_STYLECHANGED: {
        STYLESTRUCT *s = (STYLESTRUCT *)lp;
        printf(" %d old %08lx new %08lx", (int)wp, (unsigned long)s->styleOld, (unsigned long)s->styleNew);
        break;
    }
    case WM_SIZE:
    case WM_MOVE:
        printf(" %llu %d %d", (unsigned long long)wp, (short)LOWORD(lp), (short)HIWORD(lp));
        break;
    case WM_PARENTNOTIFY:
        printf(" %s id %u %s", wl_msg(LOWORD(wp)) ? wl_msg(LOWORD(wp)) : "?", HIWORD(wp), wl((HWND)lp));
        break;
    case WM_SETTEXT:
        if (unicode)
            printf(" \"%ls\"", lp ? (const WCHAR *)lp : L"(null)");
        else
            printf(" \"%s\"", lp ? (const char *)lp : "(null)");
        break;
    default:
        printf(" %lld %lld", (long long)wp, (long long)lp);
    }
    printf("\n");
}

/* Set by a test that makes input: keyboard and mouse messages are then
   printed. */
static int wl_input = 0;

/* Keyboard and mouse messages, and those the system sends for the mouse
   (hit testing, the cursor, activation by a click). */
static int wl_is_input(UINT m)
{
    return m == WM_KEYDOWN || m == WM_KEYUP || m == WM_SYSKEYDOWN || m == WM_SYSKEYUP || m == WM_INPUT || m == WM_SETCURSOR ||
           m == WM_MOUSEACTIVATE || m == WM_NCHITTEST || m == WM_CONTEXTMENU || (m >= WM_NCMOUSEMOVE && m <= WM_NCXBUTTONDBLCLK) ||
           (m >= WM_MOUSEFIRST && m <= WM_MOUSELAST) || (m >= WM_NCMOUSEHOVER && m <= WM_MOUSELEAVE);
}

static int wl_skip(UINT m)
{
    return m == 0x0060 || m == 0x0090 || m == 0x031F || m == WM_GETICON || m == WM_GETOBJECT || m == WM_SYNCPAINT || m == WM_IME_SETCONTEXT ||
           m == WM_IME_NOTIFY || m >= 0xC000 || (!wl_input && wl_is_input(m));
}

/* What WM_NCCREATE and WM_CREATE return for the next window: set to 0 or -1
   to make creation fail. */
static LRESULT wl_nccreate_result = 1;
static LRESULT wl_create_result = 0;

/* Window procedures (ANSI and Unicode) that print and pass on to
   DefWindowProc. A window is named by its lpCreateParams (a string) from
   WM_NCCREATE on; before that it is "new". */
static LRESULT wl_common(HWND h, UINT m, WPARAM wp, LPARAM lp, int unicode)
{
    if (m == WM_NCCREATE) {
        CREATESTRUCTA *c = (CREATESTRUCTA *)lp;
        if (c->lpCreateParams)
            wl_add(h, (const char *)c->lpCreateParams);
    }
    if (wl_on && !wl_skip(m)) {
        /* Printing may change the last error (the C runtime asks whether
           standard output is a console). */
        DWORD e = GetLastError();
        wl_print(h, m, wp, lp, unicode);
        SetLastError(e);
    }
    if (m == WM_NCCREATE && wl_nccreate_result != 1) {
        LRESULT r = wl_nccreate_result;
        wl_nccreate_result = 1;
        return r;
    }
    if (m == WM_CREATE && wl_create_result != 0) {
        LRESULT r = wl_create_result;
        wl_create_result = 0;
        return r;
    }
    return unicode ? DefWindowProcW(h, m, wp, lp) : DefWindowProcA(h, m, wp, lp);
}

static LRESULT CALLBACK wl_proc_a(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return wl_common(h, m, wp, lp, 0);
}

static LRESULT CALLBACK wl_proc_w(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return wl_common(h, m, wp, lp, 1);
}

/* Registers ANSI class "LogA" and Unicode class "LogW". */
static void wl_register(void)
{
    WNDCLASSA a = {0};
    a.lpfnWndProc = wl_proc_a;
    a.lpszClassName = "LogA";
    RegisterClassA(&a);
    WNDCLASSW w = {0};
    w.lpfnWndProc = wl_proc_w;
    w.lpszClassName = L"LogW";
    RegisterClassW(&w);
}

/* Creates a window of class LogA named `name`. */
static HWND wl_make(const char *name, DWORD ex, DWORD style, int x, int y, int cx, int cy, HWND parent, UINT_PTR id)
{
    HWND h = CreateWindowExA(ex, "LogA", name, style, x, y, cx, cy, parent, (HMENU)id, NULL, (void *)name);
    if (h)
        wl_add(h, name);
    return h;
}

/* A window's rectangle relative to its parent's client area (the screen
   for top-level windows). */
static void wl_rect(HWND h)
{
    RECT r, c;
    GetWindowRect(h, &r);
    GetClientRect(h, &c);
    HWND p = GetAncestor(h, GA_PARENT);
    POINT o = {0, 0};
    if (p && p != GetDesktopWindow() && (GetWindowLongA(h, GWL_STYLE) & WS_CHILD))
        ClientToScreen(p, &o);
    POINT co = {0, 0};
    ClientToScreen(h, &co);
    printf("  %s rect %ld %ld %ld %ld client at %ld %ld size %ld %ld\n", wl(h), r.left - o.x, r.top - o.y, r.right - o.x, r.bottom - o.y, co.x - o.x,
           co.y - o.y, c.right, c.bottom);
}
