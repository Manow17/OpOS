/* Hit testing without input: DefWindowProc's WM_NCHITTEST over the frames
   of each frame style (as runs of hit codes along rows and columns),
   WindowFromPoint and ChildWindowFromPoint(Ex) over children that are
   hidden, disabled or transparent to hit tests, what DefWindowProc
   returns for WM_SETCURSOR and WM_MOUSEACTIVATE, and the messages it
   turns mouse and key messages into (WM_CONTEXTMENU, WM_SYSCOMMAND,
   WM_CLOSE). The frame sizes are those of 96 DPI, at which the host's
   reference run must be made.

   WindowFromPoint looks at the screen, where other programs' windows may
   be: the test's windows are topmost, and a point that finds another
   program's window prints "?" and tells the harness not to compare. */
// libs: user32
#include "helpers/wndlog.h"

static int hit(HWND h, int x, int y)
{
    return (int)(short)SendMessageA(h, WM_NCHITTEST, 0, MAKELPARAM(x, y));
}

/* Hit codes along row y (screen) from x0 to x1, as runs "code@start". */
static void row(HWND h, int y, int x0, int x1)
{
    int last = 9999, start = x0;
    printf("  y%+d:", y);
    for (int x = x0; x <= x1 + 1; x++) {
        int c = x <= x1 ? hit(h, x, y) : 9998;
        if (c != last) {
            if (last != 9999)
                printf(" %d@%d", last, start);
            last = c;
            start = x;
        }
    }
    printf("\n");
}

static void col(HWND h, int x, int y0, int y1)
{
    int last = 9999, start = y0;
    printf("  x%+d:", x);
    for (int y = y0; y <= y1 + 1; y++) {
        int c = y <= y1 ? hit(h, x, y) : 9998;
        if (c != last) {
            if (last != 9999)
                printf(" %d@%d", last, start);
            last = c;
            start = y;
        }
    }
    printf("\n");
}

static LRESULT CALLBACK plain(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return DefWindowProcA(h, m, wp, lp);
}

/* A frame style: rows through the top of the frame and the caption, the
   bottom of the frame, and columns through the sides. */
static void style(const char *name, DWORD ex, DWORD st, int w, int hh)
{
    HWND h = CreateWindowExA(ex, "Plain", name, st, 100, 100, w, hh, NULL, NULL, NULL, NULL);
    RECT r, c;
    GetWindowRect(h, &r);
    GetClientRect(h, &c);
    POINT o = {0, 0};
    ClientToScreen(h, &o);
    printf("%s: rect %ld %ld %ld %ld client at %ld %ld size %ld %ld\n", name, r.left, r.top, r.right, r.bottom, o.x, o.y, c.right, c.bottom);
    for (int y = r.top - 2; y <= r.top + 36; y++)
        row(h, y, r.left - 2, r.right + 1);
    for (int y = r.bottom - 10; y <= r.bottom + 1; y++)
        row(h, y, r.left - 2, r.right + 1);
    for (int x = r.left; x < r.left + 12; x++)
        col(h, x, r.top - 1, r.bottom);
    for (int x = r.right - 12; x < r.right; x++)
        col(h, x, r.top - 1, r.bottom);
    col(h, (r.left + r.right) / 2, r.top - 1, r.bottom);
    DestroyWindow(h);
}

/* Children of the WindowFromPoint test. */
static HWND top, c_vis, c_hid, c_dis, c_tr, g_in, t_tr, other;
static int stranger;

static LRESULT CALLBACK transparent(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_NCHITTEST)
        return HTTRANSPARENT;
    return DefWindowProcA(h, m, wp, lp);
}

static void at(const char *what, int x, int y)
{
    POINT p = {x, y};
    HWND w = WindowFromPoint(p);
    const char *n = wl(w);
    if (n[0] == '?' && !stranger) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: another program's window is over the test's at %d,%d\n", x, y);
        stranger = 1;
    }
    POINT cp = {x, y};
    ScreenToClient(top, &cp);
    printf("  %-22s WindowFromPoint %-6s ChildWindowFromPoint %-6s skip-invisible %-6s skip-disabled %-6s skip-transparent %-6s real %s\n", what, n,
           wl(ChildWindowFromPoint(top, cp)), wl(ChildWindowFromPointEx(top, cp, CWP_SKIPINVISIBLE)),
           wl(ChildWindowFromPointEx(top, cp, CWP_SKIPDISABLED)), wl(ChildWindowFromPointEx(top, cp, CWP_SKIPTRANSPARENT)),
           wl(RealChildWindowFromPoint(top, cp)));
}

/* Messages DefWindowProc sends while it handles another: printed by the
   logging procedure; WM_CONTEXTMENU is not passed on (over a caption it
   would show the system menu). */
static LRESULT CALLBACK logged(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_CONTEXTMENU) {
        RECT r;
        GetWindowRect(h, &r);
        QPRINTF("  %s WM_CONTEXTMENU %s at window%+d%+d\n", wl(h), wl((HWND)wp), (short)LOWORD(lp) - (int)r.left, (short)HIWORD(lp) - (int)r.top);
        return 0;
    }
    if (m == WM_SYSCOMMAND) {
        QPRINTF("  %s WM_SYSCOMMAND %04llx %lld\n", wl(h), (unsigned long long)wp, (long long)lp);
        /* SC_KEYMENU would start a menu loop. */
        if ((wp & 0xFFF0) == SC_KEYMENU)
            return 0;
    } else if (m == WM_CLOSE || m == WM_DESTROY) {
        QPRINTF("  %s %s\n", wl(h), wl_msg(m));
    }
    return DefWindowProcA(h, m, wp, lp);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = plain;
    wc.lpszClassName = "Plain";
    wc.hCursor = LoadCursorA(NULL, (LPCSTR)IDC_ARROW);
    RegisterClassA(&wc);
    wc.lpfnWndProc = transparent;
    wc.lpszClassName = "Transparent";
    RegisterClassA(&wc);
    wc.lpfnWndProc = logged;
    wc.lpszClassName = "Logged";
    RegisterClassA(&wc);

    printf("-- WM_NCHITTEST by frame style\n");
    style("overlappedwindow", 0, WS_OVERLAPPEDWINDOW, 300, 200);
    style("overlappedwindow-big", 0, WS_OVERLAPPEDWINDOW, 500, 400);
    style("caption", 0, WS_CAPTION, 300, 200);
    style("caption+sysmenu", 0, WS_CAPTION | WS_SYSMENU, 300, 200);
    style("caption+sysmenu+min", 0, WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX, 300, 200);
    style("caption+sysmenu+max", 0, WS_CAPTION | WS_SYSMENU | WS_MAXIMIZEBOX, 300, 200);
    style("popup+thick", 0, WS_POPUP | WS_THICKFRAME, 300, 200);
    style("popup+thick+caption", 0, WS_POPUP | WS_THICKFRAME | WS_CAPTION, 300, 200);
    style("popup+border", 0, WS_POPUP | WS_BORDER, 300, 200);
    style("popup+dlgframe", 0, WS_POPUP | WS_DLGFRAME, 300, 200);
    style("popup", 0, WS_POPUP, 300, 200);
    style("popup+clientedge", WS_EX_CLIENTEDGE, WS_POPUP, 300, 200);
    style("popup+scrollbars", 0, WS_POPUP | WS_VSCROLL | WS_HSCROLL, 300, 200);

    printf("-- hit tests of a child\n");
    HWND parent = CreateWindowExA(0, "Plain", "parent", WS_POPUP, 100, 100, 300, 200, NULL, NULL, NULL, NULL);
    HWND child = CreateWindowExA(0, "Plain", "child", WS_CHILD | WS_BORDER, 20, 30, 100, 80, parent, (HMENU)1, NULL, NULL);
    row(child, 130, 115, 245);
    row(child, 131, 115, 245);
    row(child, 209, 115, 245);
    row(child, 210, 115, 245);
    DestroyWindow(parent);

    printf("-- WindowFromPoint and ChildWindowFromPoint\n");
    top = CreateWindowExA(WS_EX_TOPMOST, "Plain", "top", WS_POPUP, 200, 150, 400, 300, NULL, NULL, NULL, NULL);
    wl_add(top, "top");
    c_vis = CreateWindowExA(0, "Plain", "vis", WS_CHILD | WS_VISIBLE, 10, 10, 100, 80, top, (HMENU)1, NULL, NULL);
    wl_add(c_vis, "vis");
    g_in = CreateWindowExA(0, "Plain", "grand", WS_CHILD | WS_VISIBLE, 5, 5, 30, 30, c_vis, (HMENU)2, NULL, NULL);
    wl_add(g_in, "grand");
    c_hid = CreateWindowExA(0, "Plain", "hidden", WS_CHILD, 120, 10, 100, 80, top, (HMENU)3, NULL, NULL);
    wl_add(c_hid, "hidden");
    c_dis = CreateWindowExA(0, "Plain", "disabled", WS_CHILD | WS_VISIBLE | WS_DISABLED, 230, 10, 100, 80, top, (HMENU)4, NULL, NULL);
    wl_add(c_dis, "disabled");
    c_tr = CreateWindowExA(WS_EX_TRANSPARENT, "Plain", "extrans", WS_CHILD | WS_VISIBLE, 10, 100, 100, 80, top, (HMENU)5, NULL, NULL);
    wl_add(c_tr, "extrans");
    t_tr = CreateWindowExA(0, "Transparent", "httrans", WS_CHILD | WS_VISIBLE, 120, 100, 100, 80, top, (HMENU)6, NULL, NULL);
    wl_add(t_tr, "httrans");
    /* A child under the transparent one. */
    other = CreateWindowExA(0, "Plain", "under", WS_CHILD | WS_VISIBLE, 150, 130, 100, 80, top, (HMENU)7, NULL, NULL);
    wl_add(other, "under");
    SetWindowPos(other, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    ShowWindow(top, SW_SHOWNOACTIVATE);
    at("client of top", 200 + 350, 150 + 250);
    at("visible child", 200 + 50, 150 + 60);
    at("grandchild", 200 + 20, 150 + 20);
    at("hidden child", 200 + 150, 150 + 40);
    at("disabled child", 200 + 260, 150 + 40);
    at("ws_ex_transparent", 200 + 50, 150 + 140);
    at("httransparent", 200 + 130, 150 + 110);
    at("httransparent over", 200 + 170, 150 + 150);
    at("only under", 200 + 240, 150 + 200);
    POINT out = {-5, -5};
    printf("  outside: ChildWindowFromPoint %s real %s\n", wl(ChildWindowFromPoint(top, out)), wl(RealChildWindowFromPoint(top, out)));
    DestroyWindow(top);

    printf("-- DefWindowProc: WM_SETCURSOR and WM_MOUSEACTIVATE\n");
    HWND a = CreateWindowExA(0, "Plain", "a", WS_OVERLAPPEDWINDOW, 100, 100, 300, 200, NULL, NULL, NULL, NULL);
    wl_add(a, "a");
    HWND ac = CreateWindowExA(0, "Plain", "ac", WS_CHILD | WS_VISIBLE, 10, 10, 50, 50, a, (HMENU)1, NULL, NULL);
    wl_add(ac, "ac");
    int hits[] = {HTCLIENT, HTCAPTION, HTSYSMENU, HTLEFT, HTTOPRIGHT, HTBOTTOM, HTCLOSE, HTNOWHERE, HTBORDER, HTVSCROLL};
    for (int i = 0; i < (int)(sizeof hits / sizeof hits[0]); i++) {
        LRESULT s = SendMessageA(a, WM_SETCURSOR, (WPARAM)a, MAKELPARAM(hits[i], WM_MOUSEMOVE));
        LRESULT m1 = SendMessageA(a, WM_MOUSEACTIVATE, (WPARAM)a, MAKELPARAM(hits[i], WM_LBUTTONDOWN));
        LRESULT m2 = SendMessageA(ac, WM_MOUSEACTIVATE, (WPARAM)a, MAKELPARAM(hits[i], WM_RBUTTONDOWN));
        printf("  hit %d: setcursor %lld mouseactivate %lld child %lld\n", hits[i], (long long)s, (long long)m1, (long long)m2);
    }
    printf("  child's setcursor %lld\n", (long long)SendMessageA(ac, WM_SETCURSOR, (WPARAM)ac, MAKELPARAM(HTCLIENT, WM_MOUSEMOVE)));
    DestroyWindow(a);

    printf("-- DefWindowProc turns messages into others\n");
    HWND l = CreateWindowExA(0, "Logged", "l", WS_OVERLAPPEDWINDOW, 100, 100, 300, 200, NULL, NULL, NULL, NULL);
    wl_add(l, "l");
    HWND lc = CreateWindowExA(0, "Logged", "lc", WS_CHILD | WS_VISIBLE, 10, 10, 50, 50, l, (HMENU)1, NULL, NULL);
    wl_add(lc, "lc");
    printf(" WM_RBUTTONUP on the child\n");
    SendMessageA(lc, WM_RBUTTONUP, 0, MAKELPARAM(5, 6));
    printf(" WM_RBUTTONUP on the parent\n");
    SendMessageA(l, WM_RBUTTONUP, 0, MAKELPARAM(100, 50));
    printf(" WM_RBUTTONDOWN\n");
    SendMessageA(l, WM_RBUTTONDOWN, MK_RBUTTON, MAKELPARAM(100, 50));
    printf(" WM_SYSKEYDOWN F4 without Alt\n");
    SendMessageA(lc, WM_SYSKEYDOWN, VK_F4, 0x003E0001);
    printf(" WM_KEYDOWN F4 with Alt\n");
    SendMessageA(lc, WM_KEYDOWN, VK_F4, 0x203E0001);
    printf(" WM_SYSKEYDOWN Alt+F4 on the child\n");
    SendMessageA(lc, WM_SYSKEYDOWN, VK_F4, 0x203E0001);
    printf(" WM_SYSKEYDOWN Alt+F4 posted\n");
    PostMessageA(l, WM_SYSKEYDOWN, VK_F4, 0x203E0001);
    MSG q;
    while (PeekMessageA(&q, NULL, 0, 0, PM_REMOVE))
        if (q.hwnd == l || q.hwnd == lc) {
            if (q.message == WM_SYSKEYDOWN)
                printf("  got WM_SYSKEYDOWN\n");
            DispatchMessageA(&q);
        }
    CHECK("IsWindow(l)", IsWindow(l));
    printf(" WM_SYSCHAR\n");
    SendMessageA(l, WM_SYSCHAR, 'x', 0x202D0001);
    SendMessageA(lc, WM_SYSCHAR, ' ', 0x20390001);
    printf(" Alt down and up\n");
    SendMessageA(l, WM_SYSKEYDOWN, VK_MENU, 0x20380001);
    SendMessageA(l, WM_SYSKEYUP, VK_MENU, 0xC0380001);
    printf(" F10 down and up\n");
    SendMessageA(l, WM_SYSKEYDOWN, VK_F10, 0x00440001);
    SendMessageA(l, WM_SYSKEYUP, VK_F10, 0xC0440001);
    printf(" F10 up again\n");
    SendMessageA(l, WM_SYSKEYUP, VK_F10, 0xC0440001);
    printf(" Alt down, Tab, Alt up\n");
    SendMessageA(l, WM_SYSKEYDOWN, VK_MENU, 0x20380001);
    SendMessageA(l, WM_SYSKEYDOWN, VK_TAB, 0x200F0001);
    SendMessageA(l, WM_SYSKEYUP, VK_MENU, 0xC0380001);
    printf(" Alt down, a key, Alt up\n");
    SendMessageA(l, WM_SYSKEYDOWN, VK_MENU, 0x20380001);
    SendMessageA(l, WM_KEYDOWN, 'A', 0x001E0001);
    SendMessageA(l, WM_SYSKEYUP, VK_MENU, 0xC0380001);
    printf(" Alt down twice (repeat), Alt up\n");
    SendMessageA(l, WM_SYSKEYDOWN, VK_MENU, 0x20380001);
    SendMessageA(l, WM_SYSKEYDOWN, VK_MENU, 0x60380001);
    SendMessageA(l, WM_SYSKEYUP, VK_MENU, 0xC0380001);
    printf(" Alt down on the child, up on the parent\n");
    SendMessageA(lc, WM_SYSKEYDOWN, VK_MENU, 0x20380001);
    SendMessageA(l, WM_SYSKEYUP, VK_MENU, 0xC0380001);
    HWND l2 = CreateWindowExA(0, "Logged", "l2", WS_OVERLAPPEDWINDOW, 100, 100, 300, 200, NULL, NULL, NULL, NULL);
    wl_add(l2, "l2");
    printf(" WM_SYSCOMMAND SC_CLOSE\n");
    SendMessageA(l2, WM_SYSCOMMAND, SC_CLOSE, 0);
    CHECK("IsWindow(l2)", IsWindow(l2));

    printf("-- capture and tracking without input\n");
    HWND k = CreateWindowExA(0, "Logged", "k", WS_POPUP, 100, 100, 300, 200, NULL, NULL, NULL, NULL);
    wl_add(k, "k");
    CHECK("GetCapture", GetCapture());
    TRACKMOUSEEVENT t = {sizeof t};
    t.dwFlags = TME_QUERY;
    CHECK("TrackMouseEvent(query)", TrackMouseEvent(&t));
    printf("  query: flags %lx hwnd %s hover %lu\n", t.dwFlags, wl(t.hwndTrack), t.dwHoverTime);
    t.cbSize = 8;
    CHECK("TrackMouseEvent(bad size)", TrackMouseEvent(&t));
    CHECK("GetDoubleClickTime", GetDoubleClickTime());
    CHECK("LoadCursor(arrow) != 0", LoadCursorA(NULL, (LPCSTR)IDC_ARROW) != NULL);
    CHECK("LoadCursor(arrow) == LoadCursor(arrow)", LoadCursorA(NULL, (LPCSTR)IDC_ARROW) == LoadCursorW(NULL, (LPCWSTR)IDC_ARROW));
    CHECK("LoadCursor(ibeam) != arrow", LoadCursorA(NULL, (LPCSTR)IDC_IBEAM) != LoadCursorA(NULL, (LPCSTR)IDC_ARROW));
    CHECK("LoadCursor(12345)", LoadCursorA(NULL, (LPCSTR)12345));
    DestroyWindow(k);
    return 0;
}
