/* SCROLLBAR controls and windows' own scroll bars (WS_HSCROLL,
   WS_VSCROLL): SetScrollInfo, GetScrollInfo, SetScrollPos,
   SetScrollRange, GetScrollRange, ShowScrollBar, EnableScrollBar and
   GetScrollBarInfo with their return values and errors, the SBM_*
   messages, the bars appearing and going as the range and page change
   (and the frame messages that brings), clicks on the arrows, the page
   areas and the thumb of a control and of a window's bar (the tracking
   loop takes the button's release from the queue: it is posted first),
   the keys a control takes, the WM_HSCROLL and WM_VSCROLL codes in
   order, and ScrollWindowEx and ScrollDC (what they report and
   invalidate). Input is made by sending and posting messages. */
// libs: user32 gdi32
#include "helpers/ctllog.h"

static void info(HWND h, int bar)
{
    SCROLLINFO si = {sizeof si, SIF_ALL};
    SetLastError(0);
    BOOL ok = GetScrollInfo(h, bar, &si);
    DWORD e = GetLastError();
    int pos = GetScrollPos(h, bar);
    int lo = -1, hi = -1;
    GetScrollRange(h, bar, &lo, &hi);
    printf("%s %s: %d (error %lu) min %d max %d page %u pos %d track %d getpos %d range %d %d style %08lx\n", wl(h),
           bar == SB_CTL ? "ctl" : bar == SB_HORZ ? "horz" : "vert", ok, e, si.nMin, si.nMax, si.nPage, si.nPos, si.nTrackPos, pos, lo, hi,
           (unsigned long)GetWindowLongA(h, GWL_STYLE));
}

static void barinfo(HWND h, LONG id)
{
    SCROLLBARINFO b = {sizeof b};
    SetLastError(0);
    BOOL ok = GetScrollBarInfo(h, id, &b);
    DWORD e = GetLastError();
    RECT w;
    GetWindowRect(h, &w);
    printf("%s bar info %ld: %d (error %lu) rect %ld %ld %ld %ld line %d thumb %d-%d states %lx %lx %lx %lx %lx %lx\n", wl(h), id, ok, e,
           b.rcScrollBar.left - w.left, b.rcScrollBar.top - w.top, b.rcScrollBar.right - w.left, b.rcScrollBar.bottom - w.top, b.dxyLineButton,
           b.xyThumbTop, b.xyThumbBottom, b.rgstate[0], b.rgstate[1], b.rgstate[2], b.rgstate[3], b.rgstate[4], b.rgstate[5]);
}

static int set(HWND h, int bar, UINT mask, int min, int max, UINT page, int pos, BOOL redraw)
{
    SCROLLINFO si = {sizeof si, mask, min, max, page, pos};
    /* (Windows leaves an arbitrary last error behind for scroll bar
       controls: not printed.) */
    int r = SetScrollInfo(h, bar, &si, redraw);
    printf("SetScrollInfo %s mask %x %d %d %u %d = %d\n", wl(h), mask, min, max, page, pos, r);
    return r;
}

static void client(HWND h)
{
    RECT r, c;
    GetWindowRect(h, &r);
    GetClientRect(h, &c);
    POINT o = {0, 0};
    ClientToScreen(h, &o);
    printf("%s window %ld %ld client at %ld %ld size %ld %ld\n", wl(h), r.right - r.left, r.bottom - r.top, o.x - r.left, o.y - r.top, c.right, c.bottom);
}

/* A click at (x, y) of window h's client area (nc: of the window, as a
   non-client click with the hit test given): the release is posted first,
   so the scroll bar's tracking loop finds it. */
static void click(HWND h, int x, int y)
{
    PostMessageA(h, WM_LBUTTONUP, 0, cl_pt(x, y));
    SendMessageA(h, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(x, y));
    cl_pump();
}

static void nc_click(HWND h, int hit, int x, int y)
{
    POINT p = {x, y};
    RECT w;
    GetWindowRect(h, &w);
    p.x += w.left;
    p.y += w.top;
    PostMessageA(h, WM_LBUTTONUP, 0, 0);
    SendMessageA(h, WM_NCLBUTTONDOWN, hit, MAKELPARAM(p.x, p.y));
    cl_pump();
}

static void key(HWND h, UINT vk)
{
    SendMessageA(h, WM_KEYDOWN, vk, 1 | (MapVirtualKeyA(vk, MAPVK_VK_TO_VSC) << 16));
    SendMessageA(h, WM_KEYUP, vk, 0xC0000001 | (MapVirtualKeyA(vk, MAPVK_VK_TO_VSC) << 16));
}

int main(void)
{
    cl_setup();
    cl_show();

    printf("-- controls\n");
    HWND hs = cl_make("SCROLLBAR", "", WS_CHILD | WS_VISIBLE | SBS_HORZ, 10, 10, 200, 17, 601, "hs");
    HWND vs = cl_make("SCROLLBAR", "", WS_CHILD | WS_VISIBLE | SBS_VERT | WS_TABSTOP, 220, 10, 17, 150, 602, "vs");
    HWND top = cl_make("SCROLLBAR", "", WS_CHILD | WS_VISIBLE | SBS_HORZ | SBS_TOPALIGN, 10, 40, 200, 40, 603, "top");
    HWND bottom = cl_make("SCROLLBAR", "", WS_CHILD | WS_VISIBLE | SBS_HORZ | SBS_BOTTOMALIGN, 10, 90, 200, 40, 604, "bottom");
    HWND box = cl_make("SCROLLBAR", "", WS_CHILD | WS_VISIBLE | SBS_SIZEBOX, 250, 10, 30, 30, 605, "box");
    HWND grip = cl_make("SCROLLBAR", "", WS_CHILD | WS_VISIBLE | SBS_SIZEGRIP, 250, 50, 30, 30, 606, "grip");
    HWND all[] = {hs, vs, top, bottom, box, grip};
    for (int i = 0; i < 6; i++) {
        RECT r;
        GetWindowRect(all[i], &r);
        printf("%s size %ld %ld dlgcode %llx\n", wl(all[i]), r.right - r.left, r.bottom - r.top,
               (unsigned long long)SendMessageA(all[i], WM_GETDLGCODE, 0, 0));
        info(all[i], SB_CTL);
    }
    barinfo(hs, OBJID_CLIENT);
    barinfo(vs, OBJID_CLIENT);
    info(hs, SB_HORZ);
    for (int i = 0; i < 6; i++)
        cl_subclass(all[i]);
    cl_sub_on = 1;

    printf("-- setting\n");
    set(hs, SB_CTL, SIF_RANGE, 0, 50, 0, 0, TRUE);
    info(hs, SB_CTL);
    set(hs, SB_CTL, SIF_PAGE, 0, 0, 10, 0, TRUE);
    info(hs, SB_CTL);
    set(hs, SB_CTL, SIF_POS, 0, 0, 0, 45, TRUE);
    info(hs, SB_CTL);
    set(hs, SB_CTL, SIF_POS, 0, 0, 0, -5, TRUE);
    set(hs, SB_CTL, SIF_ALL, 10, 20, 30, 15, TRUE);
    info(hs, SB_CTL);
    set(hs, SB_CTL, SIF_ALL, 20, 10, 3, 15, TRUE);
    info(hs, SB_CTL);
    set(hs, SB_CTL, SIF_ALL, 0, 100, 10, 50, TRUE);
    set(hs, SB_CTL, 0, 0, 0, 0, 0, TRUE);
    set(hs, SB_CTL, SIF_TRACKPOS, 0, 0, 0, 0, TRUE);
    {
        SCROLLINFO bad = {sizeof bad - 4, SIF_POS, 0, 0, 0, 10};
        int r = SetScrollInfo(hs, SB_CTL, &bad, TRUE);
        printf("SetScrollInfo bad size = %d\n", r);
    }
    printf("SetScrollPos = %d\n", SetScrollPos(hs, SB_CTL, 70, TRUE));
    printf("SetScrollPos beyond = %d\n", SetScrollPos(hs, SB_CTL, 1000, TRUE));
    info(hs, SB_CTL);
    printf("SetScrollRange = %d\n", SetScrollRange(hs, SB_CTL, 5, 60, TRUE));
    info(hs, SB_CTL);
    printf("SetScrollRange too big = %d\n", SetScrollRange(hs, SB_CTL, 0, 0x7FFFFFFF, TRUE));
    info(hs, SB_CTL);
    SetScrollRange(hs, SB_CTL, 0, 100, TRUE);
    printf("SetScrollPos on SB_HORZ of a control = %d\n", SetScrollPos(hs, SB_HORZ, 5, TRUE));
    cl_send(hs, "SBM_SETPOS", SBM_SETPOS, 30, TRUE);
    cl_send(hs, "SBM_GETPOS", SBM_GETPOS, 0, 0);
    cl_send(hs, "SBM_SETRANGE", SBM_SETRANGE, 0, 200);
    cl_send(hs, "SBM_SETRANGEREDRAW", SBM_SETRANGEREDRAW, 0, 100);
    {
        int lo = 0, hi = 0;
        LRESULT r = SendMessageA(hs, SBM_GETRANGE, (WPARAM)&lo, (LPARAM)&hi);
        printf("SBM_GETRANGE = %lld %d %d\n", (long long)r, lo, hi);
        SCROLLINFO si = {sizeof si, SIF_ALL | SIF_DISABLENOSCROLL};
        r = SendMessageA(hs, SBM_GETSCROLLINFO, 0, (LPARAM)&si);
        printf("SBM_GETSCROLLINFO = %lld %d %d %u %d\n", (long long)r, si.nMin, si.nMax, si.nPage, si.nPos);
        si.fMask = SIF_POS;
        si.nPos = 40;
        r = SendMessageA(hs, SBM_SETSCROLLINFO, TRUE, (LPARAM)&si);
        printf("SBM_SETSCROLLINFO = %lld\n", (long long)r);
    }
    barinfo(hs, OBJID_CLIENT);
    printf("EnableScrollBar disable left = %d\n", EnableScrollBar(hs, SB_CTL, ESB_DISABLE_LTUP));
    printf("EnableScrollBar disable left again = %d\n", EnableScrollBar(hs, SB_CTL, ESB_DISABLE_LTUP));
    barinfo(hs, OBJID_CLIENT);
    printf("EnableScrollBar enable = %d\n", EnableScrollBar(hs, SB_CTL, ESB_ENABLE_BOTH));
    cl_send(hs, "SBM_ENABLE_ARROWS", SBM_ENABLE_ARROWS, ESB_DISABLE_BOTH, 0);
    barinfo(hs, OBJID_CLIENT);
    printf("style %08lx\n", (unsigned long)GetWindowLongA(hs, GWL_STYLE));
    cl_send(hs, "SBM_ENABLE_ARROWS", SBM_ENABLE_ARROWS, ESB_ENABLE_BOTH, 0);
    EnableWindow(hs, FALSE);
    barinfo(hs, OBJID_CLIENT);
    EnableWindow(hs, TRUE);
    printf("ShowScrollBar ctl hide = %d\n", ShowScrollBar(hs, SB_CTL, FALSE));
    printf("visible %d\n", IsWindowVisible(hs));
    printf("ShowScrollBar ctl show = %d\n", ShowScrollBar(hs, SB_CTL, TRUE));
    set(vs, SB_CTL, SIF_ALL, 0, 9, 3, 0, TRUE);
    barinfo(vs, OBJID_CLIENT);

    printf("-- clicks on a control\n");
    set(hs, SB_CTL, SIF_ALL, 0, 100, 10, 50, TRUE);
    barinfo(hs, OBJID_CLIENT);
    click(hs, 5, 8);
    click(hs, 195, 8);
    click(hs, 40, 8);
    click(hs, 160, 8);
    info(hs, SB_CTL);
    {
        SCROLLBARINFO b = {sizeof b};
        GetScrollBarInfo(hs, OBJID_CLIENT, &b);
        int mid = (b.xyThumbTop + b.xyThumbBottom) / 2;
        /* (Windows's thumb tracking follows the cursor itself, not the
           mouse messages posted to the bar: only a press and release.) */
        printf("-- thumb pressed at %d\n", mid);
        PostMessageA(hs, WM_LBUTTONUP, 0, cl_pt(mid, 8));
        SendMessageA(hs, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(mid, 8));
        cl_pump();
        info(hs, SB_CTL);
    }
    printf("capture %s focus %s\n", wl(GetCapture()), wl(GetFocus()));
    click(vs, 8, 140);
    printf("capture %s focus %s\n", wl(GetCapture()), wl(GetFocus()));

    printf("-- keys on a control\n");
    SetFocus(vs);
    key(vs, VK_DOWN);
    key(vs, VK_UP);
    key(vs, VK_NEXT);
    key(vs, VK_PRIOR);
    key(vs, VK_HOME);
    key(vs, VK_END);
    key(vs, VK_LEFT);
    key(vs, VK_RIGHT);
    SetFocus(hs);
    key(hs, VK_RIGHT);
    key(hs, VK_DOWN);
    SetFocus(NULL);
    cl_sub_on = 0;

    printf("-- window scroll bars\n");
    HWND w = CreateWindowExA(0, "LogA", "w", WS_CHILD | WS_VISIBLE | WS_HSCROLL | WS_VSCROLL | WS_BORDER, 10, 140, 200, 150, cl_parent, (HMENU)610, NULL,
                             (void *)"w");
    wl_add(w, "w");
    client(w);
    info(w, SB_VERT);
    info(w, SB_HORZ);
    barinfo(w, OBJID_VSCROLL);
    barinfo(w, OBJID_HSCROLL);
    set(w, SB_VERT, SIF_RANGE | SIF_PAGE, 0, 9, 10, 0, TRUE);
    client(w);
    info(w, SB_VERT);
    set(w, SB_HORZ, SIF_RANGE | SIF_PAGE, 0, 9, 10, 0, TRUE);
    client(w);
    set(w, SB_VERT, SIF_RANGE | SIF_PAGE, 0, 99, 10, 0, TRUE);
    client(w);
    set(w, SB_VERT, SIF_RANGE | SIF_PAGE | SIF_DISABLENOSCROLL, 0, 5, 10, 0, TRUE);
    client(w);
    barinfo(w, OBJID_VSCROLL);
    set(w, SB_VERT, SIF_RANGE | SIF_PAGE, 0, 99, 10, 0, TRUE);
    barinfo(w, OBJID_VSCROLL);
    printf("ShowScrollBar both hide = %d\n", ShowScrollBar(w, SB_BOTH, FALSE));
    client(w);
    printf("ShowScrollBar vert show = %d\n", ShowScrollBar(w, SB_VERT, TRUE));
    client(w);
    info(w, SB_VERT);
    printf("SetScrollPos vert 20 = %d\n", SetScrollPos(w, SB_VERT, 20, TRUE));
    printf("EnableScrollBar vert = %d\n", EnableScrollBar(w, SB_VERT, ESB_DISABLE_DOWN));
    barinfo(w, OBJID_VSCROLL);
    EnableScrollBar(w, SB_VERT, ESB_ENABLE_BOTH);
    printf("-- clicks on a window's bar\n");
    {
        SCROLLBARINFO b = {sizeof b};
        GetScrollBarInfo(w, OBJID_VSCROLL, &b);
        RECT wr;
        GetWindowRect(w, &wr);
        int x = (b.rcScrollBar.left + b.rcScrollBar.right) / 2 - wr.left;
        int y0 = b.rcScrollBar.top - wr.top;
        printf("hit tests: arrow %lld\n", (long long)SendMessageA(w, WM_NCHITTEST, 0, MAKELPARAM(wr.left + x, wr.top + y0 + 3)));
        nc_click(w, HTVSCROLL, x, y0 + 3);
        nc_click(w, HTVSCROLL, x, b.rcScrollBar.bottom - wr.top - 3);
        nc_click(w, HTVSCROLL, x, b.xyThumbBottom + y0 + 5);
        info(w, SB_VERT);
    }
    printf("-- ScrollWindowEx\n");
    UpdateWindow(w);
    HWND child = CreateWindowExA(0, "LogA", "c", WS_CHILD | WS_VISIBLE, 20, 20, 30, 30, w, NULL, NULL, (void *)"c");
    wl_add(child, "c");
    UpdateWindow(w);
    RECT upd;
    HRGN rgn = CreateRectRgn(0, 0, 0, 0);
    int r = ScrollWindowEx(w, 0, -10, NULL, NULL, rgn, &upd, 0);
    RECT box2;
    GetRgnBox(rgn, &box2);
    printf("ScrollWindowEx 0 -10 = %d update %ld %ld %ld %ld region %ld %ld %ld %ld\n", r, upd.left, upd.top, upd.right, upd.bottom, box2.left, box2.top,
           box2.right, box2.bottom);
    GetUpdateRect(w, &upd, FALSE);
    printf("update rect %ld %ld %ld %ld\n", upd.left, upd.top, upd.right, upd.bottom);
    r = ScrollWindowEx(w, 5, 0, NULL, NULL, NULL, NULL, SW_INVALIDATE | SW_SCROLLCHILDREN);
    printf("ScrollWindowEx 5 0 children = %d\n", r);
    GetUpdateRect(w, &upd, FALSE);
    printf("update rect %ld %ld %ld %ld\n", upd.left, upd.top, upd.right, upd.bottom);
    wl_rect(child);
    ValidateRect(w, NULL);
    RECT part = {0, 0, 50, 50};
    r = ScrollWindowEx(w, 0, 10, &part, &part, NULL, &upd, SW_INVALIDATE | SW_ERASE);
    printf("ScrollWindowEx part = %d update %ld %ld %ld %ld\n", r, upd.left, upd.top, upd.right, upd.bottom);
    printf("ScrollWindow = %d\n", ScrollWindow(w, -3, -4, NULL, NULL));
    GetUpdateRect(w, &upd, FALSE);
    printf("update rect %ld %ld %ld %ld\n", upd.left, upd.top, upd.right, upd.bottom);
    wl_rect(child);
    {
        HDC dc = GetDC(w);
        RECT sc = {0, 0, 40, 40};
        int ok = ScrollDC(dc, 4, 4, &sc, &sc, rgn, &upd);
        GetRgnBox(rgn, &box2);
        printf("ScrollDC = %d update %ld %ld %ld %ld region %ld %ld %ld %ld\n", ok, upd.left, upd.top, upd.right, upd.bottom, box2.left, box2.top,
               box2.right, box2.bottom);
        ReleaseDC(w, dc);
    }
    DeleteObject(rgn);
    DestroyWindow(cl_parent);
    printf("done\n");
    return 0;
}
