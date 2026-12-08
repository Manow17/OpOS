/* Window rectangles without painting: MoveWindow and SetWindowPos on
   hidden windows and the messages they send (WM_WINDOWPOSCHANGING,
   WM_GETMINMAXINFO, WM_NCCALCSIZE, WM_WINDOWPOSCHANGED, WM_MOVE, WM_SIZE)
   with their flags, a procedure changing the WINDOWPOS, z-order changes of
   children, showing and hiding by SetWindowPos and ShowWindow, the
   rectangles and coordinate mapping, and AdjustWindowRectEx for the frame
   styles. The frame sizes are those of 96 DPI, at which the host's
   reference run must be made. */
// libs: user32
#include "helpers/wndlog.h"

static void adjust(const char *n, DWORD s, DWORD ex, BOOL menu)
{
    RECT r = {100, 100, 200, 200};
    AdjustWindowRectEx(&r, s, menu, ex);
    printf("  %-24s %ld %ld %ld %ld\n", n, r.left - 100, r.top - 100, r.right - 200, r.bottom - 200);
}

static LRESULT CALLBACK clamp_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_WINDOWPOSCHANGING) {
        WINDOWPOS *p = (WINDOWPOS *)lp;
        QPRINTF("  clamp WM_WINDOWPOSCHANGING pos %d %d size %d %d flags %x\n", p->x, p->y, p->cx, p->cy, p->flags);
        if (p->cx > 50)
            p->cx = 50;
        p->y = 7;
        return 0;
    }
    if (m == WM_WINDOWPOSCHANGED) {
        WINDOWPOS *p = (WINDOWPOS *)lp;
        QPRINTF("  clamp WM_WINDOWPOSCHANGED pos %d %d size %d %d flags %x\n", p->x, p->y, p->cx, p->cy, p->flags);
    }
    if (m == WM_SIZE || m == WM_MOVE)
        QPRINTF("  clamp %s %d %d\n", m == WM_SIZE ? "WM_SIZE" : "WM_MOVE", (short)LOWORD(lp), (short)HIWORD(lp));
    return DefWindowProcA(h, m, wp, lp);
}

static void kids(HWND h)
{
    printf("  children of %s:", wl(h));
    for (HWND c = GetWindow(h, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT))
        printf(" %s", wl(c));
    printf("\n");
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    wl_register();
    WNDCLASSA cc = {0};
    cc.lpfnWndProc = clamp_proc;
    cc.lpszClassName = "Clamp";
    RegisterClassA(&cc);

    wl_on = 0;
    HWND p = wl_make("p", 0, WS_POPUP, 100, 100, 400, 300, NULL, 0);
    HWND t = wl_make("t", 0, WS_POPUP | WS_THICKFRAME, 50, 50, 200, 100, NULL, 0);
    HWND c1 = wl_make("c1", 0, WS_CHILD | WS_BORDER, 10, 10, 50, 50, p, 1);
    HWND c2 = wl_make("c2", 0, WS_CHILD, 70, 10, 50, 50, p, 2);
    HWND c3 = wl_make("c3", 0, WS_CHILD | WS_CAPTION, 130, 10, 200, 100, p, 3);
    HWND g = wl_make("g", 0, WS_CHILD, 5, 5, 10, 10, c1, 4);
    wl_on = 1;

    printf("-- MoveWindow, popup\n");
    CHECK("MoveWindow", MoveWindow(p, 110, 120, 400, 300, FALSE));
    wl_rect(p);
    wl_rect(c1);
    wl_rect(g);
    CHECK("MoveWindow size", MoveWindow(p, 110, 120, 300, 200, TRUE));
    wl_rect(p);
    printf("-- the same rectangle\n");
    CHECK("MoveWindow", MoveWindow(p, 110, 120, 300, 200, FALSE));
    printf("-- sizing frame\n");
    CHECK("MoveWindow", MoveWindow(t, 60, 60, 500, 3, FALSE));
    wl_rect(t);
    wl_on = 0;
    CHECK("MoveWindow too big", MoveWindow(t, 60, 60, 50000, 3, FALSE));
    wl_on = 1;
    RECT tr;
    GetWindowRect(t, &tr);
    printf("  width screen%+ld\n", tr.right - tr.left - GetSystemMetrics(SM_CXSCREEN));
    printf("-- child\n");
    CHECK("MoveWindow", MoveWindow(c1, 20, 30, 60, 70, FALSE));
    wl_rect(c1);
    wl_rect(g);
    CHECK("MoveWindow captioned child", MoveWindow(c3, 130, 10, 220, 120, FALSE));
    wl_rect(c3);
    printf("-- SetWindowPos flags\n");
    CHECK("NOMOVE", SetWindowPos(c2, NULL, 1, 1, 40, 45, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE));
    CHECK("NOSIZE", SetWindowPos(c2, NULL, 75, 15, 1, 1, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE));
    wl_rect(c2);
    CHECK("FRAMECHANGED", SetWindowPos(c2, NULL, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED));
    CHECK("negative size", SetWindowPos(c2, NULL, 0, 0, -5, -5, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE));
    wl_rect(c2);
    CHECK("bad window", SetWindowPos((HWND)(ULONG_PTR)0x1234567, NULL, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER));
    printf("-- z-order of children\n");
    kids(p);
    CHECK("c1 to the bottom", SetWindowPos(c1, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE));
    kids(p);
    CHECK("c1 to the top", SetWindowPos(c1, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE));
    kids(p);
    CHECK("c3 after c1", SetWindowPos(c3, c1, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE));
    kids(p);
    printf("-- a procedure changing the WINDOWPOS\n");
    wl_on = 0;
    HWND k = CreateWindowExA(0, "Clamp", "k", WS_CHILD, 0, 0, 10, 10, p, (HMENU)5, NULL, NULL);
    wl_add(k, "k");
    wl_on = 1;
    CHECK("MoveWindow", MoveWindow(k, 3, 4, 100, 20, FALSE));
    wl_rect(k);
    printf("-- showing and hiding a child of a hidden window\n");
    CHECK("SWP_SHOWWINDOW", SetWindowPos(c2, NULL, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW));
    printf("  style visible %d, IsWindowVisible %d\n", (GetWindowLongA(c2, GWL_STYLE) & WS_VISIBLE) != 0, IsWindowVisible(c2));
    CHECK("SWP_SHOWWINDOW again", SetWindowPos(c2, NULL, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW));
    CHECK("SWP_HIDEWINDOW", SetWindowPos(c2, NULL, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW));
    CHECK("ShowWindow SW_SHOW", ShowWindow(c2, SW_SHOW) != 0);
    CHECK("ShowWindow SW_SHOW again", ShowWindow(c2, SW_SHOW) != 0);
    CHECK("ShowWindow SW_HIDE", ShowWindow(c2, SW_HIDE) != 0);
    CHECK("ShowWindow SW_HIDE again", ShowWindow(c2, SW_HIDE) != 0);
    CHECK("ShowWindow bad window", ShowWindow((HWND)(ULONG_PTR)0x1234567, SW_SHOW));

    printf("-- mapping\n");
    POINT pt = {1, 2};
    CHECK("ClientToScreen", ClientToScreen(c1, &pt));
    printf("  %ld %ld\n", pt.x, pt.y);
    CHECK("ScreenToClient", ScreenToClient(g, &pt));
    printf("  %ld %ld\n", pt.x, pt.y);
    POINT pts[2] = {{0, 0}, {10, 10}};
    CHECK("MapWindowPoints c1 -> c2 (dx|dy<<16)", MapWindowPoints(c1, c2, pts, 2));
    printf("  %ld %ld %ld %ld\n", pts[0].x, pts[0].y, pts[1].x, pts[1].y);
    pts[0].x = pts[0].y = 0;
    CHECK("MapWindowPoints g -> desktop", MapWindowPoints(g, NULL, pts, 1));
    printf("  %ld %ld\n", pts[0].x, pts[0].y);
    RECT r;
    CHECK("GetClientRect bad window", GetClientRect((HWND)(ULONG_PTR)0x1234567, &r));
    CHECK("GetWindowRect bad window", GetWindowRect((HWND)(ULONG_PTR)0x1234567, &r));
    CHECK("GetWindowRect desktop", GetWindowRect(GetDesktopWindow(), &r));
    printf("  is the screen: %d\n", r.left == 0 && r.top == 0 && r.right == GetSystemMetrics(SM_CXSCREEN) && r.bottom == GetSystemMetrics(SM_CYSCREEN));

    printf("-- AdjustWindowRectEx\n");
    adjust("none", WS_POPUP, 0, FALSE);
    adjust("border", WS_POPUP | WS_BORDER, 0, FALSE);
    adjust("dlgframe", WS_POPUP | WS_DLGFRAME, 0, FALSE);
    adjust("thickframe", WS_POPUP | WS_THICKFRAME, 0, FALSE);
    adjust("thickframe border", WS_POPUP | WS_THICKFRAME | WS_BORDER, 0, FALSE);
    adjust("caption", WS_POPUP | WS_CAPTION, 0, FALSE);
    adjust("overlappedwindow", WS_OVERLAPPEDWINDOW, 0, FALSE);
    adjust("overlappedwindow menu", WS_OVERLAPPEDWINDOW, 0, TRUE);
    adjust("overlapped (no caption)", WS_OVERLAPPED, 0, FALSE);
    adjust("modalframe", WS_POPUP, WS_EX_DLGMODALFRAME, FALSE);
    adjust("clientedge", WS_POPUP, WS_EX_CLIENTEDGE, FALSE);
    adjust("staticedge", WS_POPUP, WS_EX_STATICEDGE, FALSE);
    adjust("thick staticedge", WS_POPUP | WS_THICKFRAME, WS_EX_STATICEDGE, FALSE);
    adjust("caption staticedge", WS_POPUP | WS_CAPTION, WS_EX_STATICEDGE, FALSE);
    adjust("caption clientedge", WS_POPUP | WS_CAPTION, WS_EX_CLIENTEDGE, FALSE);
    adjust("dlgframe clientedge", WS_POPUP | WS_DLGFRAME, WS_EX_CLIENTEDGE, FALSE);
    adjust("toolwindow caption", WS_POPUP | WS_CAPTION, WS_EX_TOOLWINDOW, FALSE);
    adjust("child caption", WS_CHILD | WS_CAPTION, 0, FALSE);
    adjust("windowedge", WS_POPUP, WS_EX_WINDOWEDGE, FALSE);
    printf("-- metrics\n");
    int sm[] = {SM_CXBORDER, SM_CXDLGFRAME, SM_CXFRAME, SM_CXPADDEDBORDER, SM_CYCAPTION, SM_CXEDGE, SM_CYMENU, SM_CXMINTRACK, SM_CYMINTRACK, SM_CXVSCROLL};
    for (int i = 0; i < (int)(sizeof sm / sizeof sm[0]); i++)
        printf("  metric %d = %d\n", sm[i], GetSystemMetrics(sm[i]));
    printf("  max track is screen%+d%+d\n", GetSystemMetrics(SM_CXMAXTRACK) - GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYMAXTRACK) - GetSystemMetrics(SM_CYSCREEN));

    wl_on = 0;
    DestroyWindow(p);
    DestroyWindow(t);
    (void)c3;
    printf("done\n");
    return 0;
}
