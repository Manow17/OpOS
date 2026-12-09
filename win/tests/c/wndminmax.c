/* Minimizing, maximizing and restoring windows: ShowWindow's SW_MAXIMIZE,
   SW_RESTORE, SW_MINIMIZE, SW_SHOWMINNOACTIVE, SW_SHOWMAXIMIZED,
   SW_SHOWMINIMIZED and SW_SHOWNORMAL, WM_SYSCOMMAND's SC_MAXIMIZE,
   SC_MINIMIZE and SC_RESTORE, a window minimized from maximized restored
   to maximized, MoveWindow on a maximized window, SetWindowPlacement,
   hidden windows shown maximized and restored, and a popup without a
   sizing frame maximized: the messages each sends (WM_QUERYOPEN, the
   activation handed on, WM_SIZE's kind), and the style, IsIconic,
   IsZoomed and GetWindowPlacement after it.

   Sizes and places near the screen's or the work area's far edges are
   printed relative to them (W+16 is 16 more than the width), so that
   screens and taskbars of other sizes print the same: what a window is
   asked to become (WM_WINDOWPOSCHANGING, from WM_GETMINMAXINFO) against
   the screen, what it becomes against the work area (which Windows fits
   maximized windows with a sizing frame into), or the screen for a window
   it does not fit. The work area must start at the screen's top-left
   corner (the taskbar at the bottom). As in wndshow.c, a run on Windows
   whose test lost the foreground is not compared. */
// libs: user32
#include "helpers/wndlog.h"

static RECT wa;
static int sw, sh;
static HWND d;
static int held, told;

/* A coordinate or size, `y` for the vertical ones, against the screen or
   the work area. */
static const char *rel(long v, int y, int screen)
{
    static char buf[16][24];
    static int k;
    char *b = buf[k++ & 15];
    long ref = y ? (screen ? sh : wa.bottom) : (screen ? sw : wa.right);
    if (v > ref - 100 && v < ref + 100)
        sprintf(b, "%c%+ld", y ? 'H' : 'W', v - ref);
    else
        sprintf(b, "%ld", v);
    return b;
}

static void rect4(const char *what, const RECT *r, int screen)
{
    wl_printf(" %s %s %s %s %s", what, rel(r->left, 0, screen), rel(r->top, 1, screen), rel(r->right, 0, screen), rel(r->bottom, 1, screen));
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_NCCREATE) {
        CREATESTRUCTA *c = (CREATESTRUCTA *)lp;
        wl_add(h, (const char *)c->lpCreateParams);
    }
    int screen = h == d;
    if (wl_on && !wl_skip(m)) {
        DWORD e = GetLastError();
        switch (m) {
        case WM_WINDOWPOSCHANGING:
        case WM_WINDOWPOSCHANGED: {
            WINDOWPOS *p = (WINDOWPOS *)lp;
            int s = m == WM_WINDOWPOSCHANGING || screen;
            UINT f = p->flags;
            if (m == WM_WINDOWPOSCHANGED)
                f &= ~SWP_NOZORDER;
            wl_printf("  %s %s pos %d %d size %s %s flags %x\n", wl(h), wl_msg(m), p->x, p->y, rel(p->cx, 0, s), rel(p->cy, 1, s), f);
            break;
        }
        case WM_NCCALCSIZE:
            if (wp) {
                NCCALCSIZE_PARAMS *p = (NCCALCSIZE_PARAMS *)lp;
                wl_printf("  %s WM_NCCALCSIZE TRUE", wl(h));
                rect4("new", &p->rgrc[0], screen);
                rect4("old", &p->rgrc[1], screen);
                rect4("client", &p->rgrc[2], screen);
                wl_printf("\n");
            } else {
                wl_print(h, m, wp, lp, 0);
            }
            break;
        case WM_SIZE:
            wl_printf("  %s WM_SIZE %llu %s %s\n", wl(h), (unsigned long long)wp, rel((short)LOWORD(lp), 0, screen), rel((short)HIWORD(lp), 1, screen));
            break;
        default:
            wl_print(h, m, wp, lp, 0);
        }
        SetLastError(e);
    }
    return DefWindowProcA(h, m, wp, lp);
}

static HWND make(const char *name, DWORD style, int x, int y, int cx, int cy)
{
    HWND h = CreateWindowExA(0, "MinMax", name, style, x, y, cx, cy, NULL, NULL, NULL, (void *)name);
    wl_add(h, name);
    return h;
}

static void state(const char *what, HWND h)
{
    HWND fg = GetForegroundWindow(), act = GetActiveWindow(), foc = GetFocus();
    const char *f = wl(fg);
    if (f[0] == '?' || fg == NULL)
        f = "-";
    if (held && f[0] == '-' && !told) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the test lost the foreground at \"%s\" (someone is using the desktop)\n", what);
        told = 1;
    }
    RECT r, c;
    GetWindowRect(h, &r);
    GetClientRect(h, &c);
    LONG s = GetWindowLongA(h, GWL_STYLE);
    int screen = h == d;
    printf("[%s] fg=%s active=%s focus=%s | %s style %s%s%s zoomed %d iconic %d\n", what, f, wl(act), wl(foc), wl(h), s & WS_VISIBLE ? "V" : "-",
           s & WS_MINIMIZE ? "m" : "-", s & WS_MAXIMIZE ? "M" : "-", IsZoomed(h), IsIconic(h));
    printf("  rect %s %s %s %s client %s %s\n", rel(r.left, 0, screen), rel(r.top, 1, screen), rel(r.right, 0, screen), rel(r.bottom, 1, screen),
           rel(c.right, 0, screen), rel(c.bottom, 1, screen));
    WINDOWPLACEMENT p = {sizeof p};
    GetWindowPlacement(h, &p);
    printf("  placement flags %u show %u min %ld %ld max %ld %ld normal %ld %ld %ld %ld\n", p.flags, p.showCmd, p.ptMinPosition.x, p.ptMinPosition.y,
           p.ptMaxPosition.x, p.ptMaxPosition.y, p.rcNormalPosition.left, p.rcNormalPosition.top, p.rcNormalPosition.right, p.rcNormalPosition.bottom);
}

/* Dispatches what is queued (the window procedure prints it). */
static void pump(void)
{
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
        DispatchMessageA(&m);
}

#define STEP(what, expr)                                                                                                                             \
    do {                                                                                                                                             \
        printf("-- %s\n", what);                                                                                                                     \
        SetLastError(0);                                                                                                                             \
        long long v_ = (long long)(expr);                                                                                                            \
        DWORD e_ = GetLastError();                                                                                                                   \
        printf("  = %d (error %lu)\n", v_ != 0, e_);                                                                                                  \
    } while (0)

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    SystemParametersInfoA(SPI_GETWORKAREA, 0, &wa, 0);
    sw = GetSystemMetrics(SM_CXSCREEN);
    sh = GetSystemMetrics(SM_CYSCREEN);
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = proc;
    wc.lpszClassName = "MinMax";
    RegisterClassA(&wc);

    wl_on = 0;
    HWND b = make("b", WS_OVERLAPPEDWINDOW, 60, 60, 300, 200);
    ShowWindow(b, SW_SHOW);
    HWND a = make("a", WS_OVERLAPPEDWINDOW, 100, 100, 300, 200);
    ShowWindow(a, SW_SHOW);
    pump();
    wl_on = 1;
    held = 1;
    state("start", a);

    STEP("ShowWindow(a, SW_MAXIMIZE)", ShowWindow(a, SW_MAXIMIZE));
    state("maximized", a);
    pump();
    STEP("ShowWindow(a, SW_MAXIMIZE) again", ShowWindow(a, SW_MAXIMIZE));
    STEP("ShowWindow(a, SW_RESTORE)", ShowWindow(a, SW_RESTORE));
    state("restored", a);
    pump();
    STEP("SC_MAXIMIZE", SendMessageA(a, WM_SYSCOMMAND, SC_MAXIMIZE, 0));
    state("maximized", a);
    pump();
    STEP("SC_RESTORE", SendMessageA(a, WM_SYSCOMMAND, SC_RESTORE, 0));
    state("restored", a);
    pump();
    STEP("ShowWindow(a, SW_MINIMIZE)", ShowWindow(a, SW_MINIMIZE));
    state("minimized", a);
    state("minimized (b)", b);
    pump();
    STEP("ShowWindow(a, SW_MINIMIZE) again", ShowWindow(a, SW_MINIMIZE));
    STEP("ShowWindow(a, SW_RESTORE)", ShowWindow(a, SW_RESTORE));
    state("restored", a);
    pump();
    STEP("SC_MINIMIZE", SendMessageA(a, WM_SYSCOMMAND, SC_MINIMIZE, 0));
    state("minimized", a);
    pump();
    STEP("SC_RESTORE", SendMessageA(a, WM_SYSCOMMAND, SC_RESTORE, 0));
    state("restored", a);
    pump();
    STEP("ShowWindow(a, SW_SHOWMINNOACTIVE)", ShowWindow(a, SW_SHOWMINNOACTIVE));
    state("minimized", a);
    pump();
    STEP("ShowWindow(a, SW_SHOWMAXIMIZED)", ShowWindow(a, SW_SHOWMAXIMIZED));
    state("maximized", a);
    pump();
    STEP("ShowWindow(a, SW_SHOWMINIMIZED)", ShowWindow(a, SW_SHOWMINIMIZED));
    state("minimized", a);
    pump();
    STEP("ShowWindow(a, SW_RESTORE) (it was maximized)", ShowWindow(a, SW_RESTORE));
    state("restored", a);
    pump();
    STEP("ShowWindow(a, SW_SHOWNORMAL)", ShowWindow(a, SW_SHOWNORMAL));
    state("normal", a);
    pump();
    STEP("ShowWindow(a, SW_MAXIMIZE)", ShowWindow(a, SW_MAXIMIZE));
    STEP("MoveWindow(a, 10, 20, 400, 300)", MoveWindow(a, 10, 20, 400, 300, TRUE));
    state("moved", a);
    pump();
    STEP("ShowWindow(a, SW_RESTORE)", ShowWindow(a, SW_RESTORE));
    state("restored", a);
    pump();

    WINDOWPLACEMENT p = {sizeof p};
    GetWindowPlacement(a, &p);
    p.rcNormalPosition.left += 20;
    p.rcNormalPosition.right += 40;
    p.showCmd = SW_SHOWNORMAL;
    STEP("SetWindowPlacement(normal, moved)", SetWindowPlacement(a, &p));
    state("placed", a);
    pump();
    p.showCmd = SW_SHOWMAXIMIZED;
    STEP("SetWindowPlacement(maximized)", SetWindowPlacement(a, &p));
    state("placed maximized", a);
    pump();
    p.showCmd = SW_SHOWNORMAL;
    STEP("SetWindowPlacement(normal)", SetWindowPlacement(a, &p));
    state("placed normal", a);
    pump();

    HWND c = make("c", WS_OVERLAPPEDWINDOW, 200, 150, 250, 150);
    STEP("ShowWindow(c (hidden), SW_SHOWMAXIMIZED)", ShowWindow(c, SW_SHOWMAXIMIZED));
    state("c maximized", c);
    pump();
    STEP("ShowWindow(c, SW_HIDE)", ShowWindow(c, SW_HIDE));
    state("c hidden", c);
    STEP("ShowWindow(c, SW_SHOWNORMAL)", ShowWindow(c, SW_SHOWNORMAL));
    state("c shown", c);
    pump();

    d = make("d", WS_POPUP | WS_CAPTION | WS_SYSMENU, 300, 200, 200, 100);
    STEP("ShowWindow(d (no sizing frame), SW_SHOWMAXIMIZED)", ShowWindow(d, SW_SHOWMAXIMIZED));
    state("d maximized", d);
    pump();
    STEP("SC_MAXIMIZE to d", SendMessageA(d, WM_SYSCOMMAND, SC_MAXIMIZE, 0));
    state("d", d);
    pump();
    held = 0;
    wl_on = 0;
    DestroyWindow(d);
    DestroyWindow(c);
    DestroyWindow(a);
    DestroyWindow(b);
    printf("done\n");
    return 0;
}
