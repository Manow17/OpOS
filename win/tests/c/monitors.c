/* Monitors: GetMonitorInfo's two structures and their sizes,
   EnumDisplayMonitors with and without a rectangle and a DC, and
   MonitorFromPoint, MonitorFromRect and MonitorFromWindow for places on the
   screen, beside it and touching it, with each default. No size is printed,
   only how the answers agree with GetSystemMetrics and the work area; the
   screen on the host must be the only one and start at 0, 0. The windows
   stay hidden. */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>
#include <string.h>

static HMONITOR only;
static RECT screen;

static void answer(const char *what, HMONITOR m)
{
    DWORD e = GetLastError();
    printf("%s: %s (error %lu)\n", what, m == only ? "the monitor" : m ? "another" : "none", e);
}

static void sizes(int wide)
{
    static const DWORD all[] = {0, 39, 40, 41, 72, 73, 103, 104, 105, 200};
    unsigned char b[256];
    int i, n;
    for (i = 0; i < (int)(sizeof all / sizeof *all); i++) {
        MONITORINFO *p = (MONITORINFO *)b;
        BOOL r;
        DWORD e;
        memset(b, 0xCC, sizeof b);
        p->cbSize = all[i];
        SetLastError(77);
        r = wide ? GetMonitorInfoW(only, p) : GetMonitorInfoA(only, p);
        e = GetLastError();
        for (n = sizeof b; n > 4 && b[n - 1] == 0xCC; n--)
            ;
        printf("GetMonitorInfo%c size %lu: %d (error %lu), wrote up to %d\n", wide ? 'W' : 'A', all[i], r, e, n > 4 ? n : 0);
    }
}

static BOOL CALLBACK each(HMONITOR m, HDC dc, RECT *r, LPARAM go_on)
{
    printf("  %s, %s dc, ", m == only ? "the monitor" : "another", dc ? "a" : "no");
    if (EqualRect(r, &screen))
        printf("the screen\n");
    else
        printf("%ld %ld %ld %ld\n", r->left, r->top, r->right, r->bottom);
    return (BOOL)go_on;
}

static void enumerate(const char *what, HDC dc, const RECT *clip, LPARAM go_on)
{
    BOOL r;
    DWORD e;
    printf("EnumDisplayMonitors %s\n", what);
    SetLastError(77);
    r = EnumDisplayMonitors(dc, clip, each, go_on);
    e = GetLastError();
    printf("  gives %d (error %lu)\n", r, e);
}

static void rect(int l, int t, int r, int b)
{
    RECT q;
    char s[80];
    SetRect(&q, l, t, r, b);
    sprintf(s, "MonitorFromRect %d %d %d %d", l, t, r, b);
    SetLastError(77);
    answer(s, MonitorFromRect(&q, MONITOR_DEFAULTTONULL));
}

int main(void)
{
    MONITORINFOEXW w;
    MONITORINFOEXA a;
    RECT work, r;
    POINT p;
    HWND h, c, m;
    HDC dc;
    DWORD f;
    BOOL ok;

    setvbuf(stdout, NULL, _IONBF, 0);
    p.x = p.y = 0;
    only = MonitorFromPoint(p, MONITOR_DEFAULTTONULL);
    printf("a monitor at 0, 0: %d; monitors: %d\n", only != NULL, GetSystemMetrics(SM_CMONITORS));
    SetRect(&screen, 0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));

    sizes(1);
    sizes(0);
    w.cbSize = sizeof w;
    ok = GetMonitorInfoW(only, (MONITORINFO *)&w);
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &work, 0);
    printf("W: %d, the screen %d, the work area %d, flags %lx, %ls\n", ok, EqualRect(&w.rcMonitor, &screen), EqualRect(&w.rcWork, &work), w.dwFlags, w.szDevice);
    a.cbSize = sizeof a;
    ok = GetMonitorInfoA(only, (MONITORINFO *)&a);
    printf("A: %d, the screen %d, %s\n", ok, EqualRect(&a.rcMonitor, &screen), a.szDevice);
    for (f = 0; f < 2; f++) {
        DWORD e;
        SetLastError(77);
        ok = GetMonitorInfoW((HMONITOR)(ULONG_PTR)(f * 0x1234), (MONITORINFO *)&w);
        e = GetLastError();
        printf("no monitor: %d (error %lu)\n", ok, e);
    }

    enumerate("all", NULL, NULL, 1);
    enumerate("until 0", NULL, NULL, 0);
    SetRect(&r, 10, 20, 110, 220);
    enumerate("in a rectangle", NULL, &r, 1);
    SetRect(&r, -10, -20, -1, -2);
    enumerate("outside", NULL, &r, 1);
    SetRect(&r, 10, 20, 10, 20);
    enumerate("in nothing", NULL, &r, 1);
    dc = GetDC(NULL);
    enumerate("of the screen's DC", dc, NULL, 1);
    SetRect(&r, 10, 20, 110, 220);
    enumerate("of a part of it", dc, &r, 1);
    ReleaseDC(NULL, dc);
    dc = CreateCompatibleDC(NULL);
    enumerate("of a memory DC", dc, NULL, 1);
    DeleteDC(dc);

    for (f = 0; f < 4; f++) {
        char s[60];
        p.x = p.y = -5000;
        sprintf(s, "MonitorFromPoint outside, flags %lu", f);
        SetLastError(77);
        answer(s, MonitorFromPoint(p, f));
    }
    p.x = screen.right - 1, p.y = screen.bottom - 1;
    SetLastError(77);
    answer("the last pixel", MonitorFromPoint(p, 0));
    p.x++;
    answer("the one after it", MonitorFromPoint(p, 0));

    rect(10, 10, 20, 20);
    rect(10, 10, 10, 10);
    rect(50, 50, 10, 10);
    rect(-100, -100, 0, 0);
    rect(-100, -100, 1, 1);
    rect(-100, 0, -50, 0);
    rect(-10, 5, -10, 5);

    h = CreateWindowA("STATIC", "", WS_OVERLAPPEDWINDOW, 100, 100, 300, 200, NULL, NULL, NULL, NULL);
    c = CreateWindowA("STATIC", "", WS_CHILD, 1, 1, 30, 20, h, NULL, NULL, NULL);
    m = CreateWindowA("STATIC", "", 0, 1, 1, 30, 20, HWND_MESSAGE, NULL, NULL, NULL);
    SetLastError(77);
    for (f = 0; f < 4; f++) {
        char s[60];
        sprintf(s, "MonitorFromWindow, flags %lu", f);
        SetLastError(77);
        answer(s, MonitorFromWindow(h, f));
        sprintf(s, "  no window, flags %lu", f);
        SetLastError(77);
        answer(s, MonitorFromWindow(NULL, f));
        sprintf(s, "  a wrong window, flags %lu", f);
        SetLastError(77);
        answer(s, MonitorFromWindow((HWND)(ULONG_PTR)0x1234, f));
    }
    SetLastError(77);
    answer("a child", MonitorFromWindow(c, 0));
    answer("a message-only window", MonitorFromWindow(m, 0));
    answer("the desktop", MonitorFromWindow(GetDesktopWindow(), 0));
    SetWindowPos(h, NULL, -3000, -3000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    SetLastError(77);
    answer("a window outside", MonitorFromWindow(h, 0));
    answer("  its child", MonitorFromWindow(c, 0));
    answer("  or the nearest", MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST));
    return 0;
}
