/* Windows made maximized or minimized, and a window that becomes borderless
   over the whole screen and comes back, the ways games do it: the messages,
   the styles, the places and GetWindowPlacement. The windows stay hidden.
   Sizes near the screen's or the work area's far edges are printed relative
   to them (W+16 is 16 more than the width). */
// libs: user32
#include "helpers/wndlog.h"

/* The screen's size; for a window maximized with its frame the height that a
   taskbar leaves. */
static int sw, sh;

static const char *rel(long v, int y)
{
    static char buf[16][24];
    static int k;
    char *b = buf[k++ & 15];
    long ref = y ? sh : sw;
    if (v > ref - 100 && v < ref + 100)
        sprintf(b, "%c%+ld", y ? 'H' : 'W', v - ref);
    else
        sprintf(b, "%ld", v);
    return b;
}

static void four(const char *what, const RECT *r)
{
    printf(" %s %s %s %s %s", what, rel(r->left, 0), rel(r->top, 1), rel(r->right, 0), rel(r->bottom, 1));
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (wl_on && !wl_skip(m)) {
        const char *n = wl_msg(m);
        printf("  %s", n ? n : "?");
        if (!n)
            printf(" %04x", m);
        switch (m) {
        case WM_WINDOWPOSCHANGING:
        case WM_WINDOWPOSCHANGED: {
            WINDOWPOS *p = (WINDOWPOS *)lp;
            if (m == WM_WINDOWPOSCHANGING && p->cy > GetSystemMetrics(SM_CYSCREEN)) {
                printf(" pos %d %d size %s over the screen's height, flags %x", p->x, p->y, rel(p->cx, 0), p->flags);
                break;
            }
            printf(" pos %d %d size %s %s flags %x", p->x, p->y, rel(p->cx, 0), rel(p->cy, 1), p->flags & ~(m == WM_WINDOWPOSCHANGED ? SWP_NOZORDER : 0u));
            break;
        }
        case WM_NCCREATE:
        case WM_CREATE: {
            CREATESTRUCTA *c = (CREATESTRUCTA *)lp;
            printf(" pos %d %d size %s %s style %08lx", c->x, c->y, rel(c->cx, 0), rel(c->cy, 1), (unsigned long)c->style);
            break;
        }
        case WM_NCCALCSIZE:
            printf(" %d", (int)wp);
            four("new", (RECT *)lp);
            break;
        case WM_SIZE:
            printf(" %d %s %s", (int)wp, rel(LOWORD(lp), 0), rel(HIWORD(lp), 1));
            break;
        case WM_MOVE:
            printf(" %d %d", (short)LOWORD(lp), (short)HIWORD(lp));
            break;
        case WM_STYLECHANGING:
        case WM_STYLECHANGED: {
            STYLESTRUCT *s = (STYLESTRUCT *)lp;
            printf(" %d %08lx to %08lx", (int)wp, s->styleOld, s->styleNew);
            break;
        }
        case WM_SHOWWINDOW:
        case WM_ACTIVATE:
        case WM_NCACTIVATE:
            printf(" %d", (int)wp);
            break;
        }
        printf("\n");
    }
    return DefWindowProcA(h, m, wp, lp);
}

static void state(HWND h)
{
    WINDOWPLACEMENT p;
    RECT r, c;
    p.length = sizeof p;
    GetWindowPlacement(h, &p);
    GetWindowRect(h, &r);
    GetClientRect(h, &c);
    printf("  style %08lx zoomed %d iconic %d visible %d show %u flags %x min %ld %ld max %ld %ld", (unsigned long)GetWindowLongA(h, GWL_STYLE), IsZoomed(h), IsIconic(h), IsWindowVisible(h), p.showCmd, p.flags,
           p.ptMinPosition.x, p.ptMinPosition.y, p.ptMaxPosition.x, p.ptMaxPosition.y);
    four("normal", &p.rcNormalPosition);
    four("window", &r);
    four("client", &c);
    printf("\n");
}

static HWND make(const char *what, DWORD ex, DWORD style, HWND parent)
{
    HWND h;
    printf("-- %s\n", what);
    h = CreateWindowExA(ex, "full", what, style, 100, 90, 400, 300, parent, NULL, NULL, NULL);
    state(h);
    return h;
}

static void place(HWND h, HWND after, int x, int y, int w, int t, UINT flags)
{
    BOOL r = SetWindowPos(h, after, x, y, w, t, flags);
    printf("  SetWindowPos gives %d\n", r);
    state(h);
}

static void style(HWND h, DWORD s)
{
    LONG_PTR old = SetWindowLongPtrA(h, GWL_STYLE, (LONG_PTR)s);
    printf("  the style was %08lx\n", (unsigned long)old);
}

int main(void)
{
    WNDCLASSA wc = {0};
    HWND h, p;
    WINDOWPLACEMENT wpl;
    RECT work;
    int whole;

    setvbuf(stdout, NULL, _IONBF, 0);
    sw = GetSystemMetrics(SM_CXSCREEN), sh = GetSystemMetrics(SM_CYSCREEN);
    wc.lpfnWndProc = proc;
    wc.lpszClassName = "full";
    RegisterClassA(&wc);

    /* (WM_WINDOWPOSCHANGING still asks for the whole screen.) */
    SystemParametersInfoA(SPI_GETWORKAREA, 0, &work, 0);
    whole = sh, sh = work.bottom;
    h = make("maximized", 0, WS_OVERLAPPEDWINDOW | WS_MAXIMIZE, NULL);
    DestroyWindow(h);
    sh = whole;
    h = make("a maximized popup", 0, WS_POPUP | WS_MAXIMIZE, NULL);
    DestroyWindow(h);
    h = make("minimized", 0, WS_OVERLAPPEDWINDOW | WS_MINIMIZE, NULL);
    DestroyWindow(h);
    h = make("both", 0, WS_OVERLAPPEDWINDOW | WS_MINIMIZE | WS_MAXIMIZE, NULL);
    DestroyWindow(h);
    p = make("a parent", 0, WS_OVERLAPPEDWINDOW, NULL);
    h = make("a maximized child", 0, WS_CHILD | WS_MAXIMIZE, p);
    DestroyWindow(p);

    h = make("over the screen by its style", 0, WS_OVERLAPPEDWINDOW, NULL);
    wpl.length = sizeof wpl;
    GetWindowPlacement(h, &wpl);
    style(h, WS_POPUP);
    state(h);
    place(h, NULL, 0, 0, sw, sh, SWP_FRAMECHANGED | SWP_NOZORDER | SWP_NOACTIVATE);
    printf(" and back\n");
    style(h, WS_OVERLAPPEDWINDOW);
    /* (The place alone: SW_SHOWNORMAL, which it says, would show it.) */
    wpl.showCmd = SW_HIDE;
    wl_on = 0;
    SetWindowPlacement(h, &wpl);
    wl_on = 1;
    state(h);
    DestroyWindow(h);

    h = make("on top", 0, WS_OVERLAPPEDWINDOW, NULL);
    style(h, WS_POPUP);
    place(h, HWND_TOPMOST, 0, 0, sw, sh, SWP_FRAMECHANGED | SWP_NOACTIVATE);
    place(h, HWND_NOTOPMOST, 50, 60, 320, 240, SWP_FRAMECHANGED | SWP_NOACTIVATE);
    DestroyWindow(h);

    h = make("maximized by its style alone", 0, WS_OVERLAPPEDWINDOW, NULL);
    style(h, WS_OVERLAPPEDWINDOW | WS_MAXIMIZE);
    place(h, NULL, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    DestroyWindow(h);
    return 0;
}
