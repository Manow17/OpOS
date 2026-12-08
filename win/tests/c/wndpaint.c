/* Painting: update regions (InvalidateRect, ValidateRect, GetUpdateRect,
   GetUpdateRgn), WM_PAINT and BeginPaint/EndPaint, WM_ERASEBKGND,
   UpdateWindow and RedrawWindow, children and WS_CLIPCHILDREN, window DCs
   and their clipping, and the pixels windows show, read back with
   GetPixel and BitBlt from their DCs. */
// libs: user32 gdi32
#include "helpers/wndlog.h"

#define W 120
#define H 80

static HWND w, kid;
/* What WM_PAINT does: fill the whole client area with this colour inside
   BeginPaint/EndPaint (so the update region shows), or (-1) leave it to
   DefWindowProc. */
static COLORREF fill_w = RGB(0x20, 0x40, 0x60), fill_kid = RGB(0x80, 0x10, 0x10);
static int use_default;

static void print_region(const char *what, HRGN r)
{
    char buf[1024];
    RGNDATA *d = (RGNDATA *)buf;
    DWORD n = GetRegionData(r, sizeof buf, d);
    printf("  %s:", what);
    if (!n) {
        printf(" (none)\n");
        return;
    }
    RECT *rc = (RECT *)d->Buffer;
    for (DWORD i = 0; i < d->rdh.nCount; i++)
        printf(" (%ld %ld %ld %ld)", rc[i].left, rc[i].top, rc[i].right, rc[i].bottom);
    printf("\n");
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_NCCREATE) {
        CREATESTRUCTA *c = (CREATESTRUCTA *)lp;
        wl_add(h, (const char *)c->lpCreateParams);
    }
    if (wl_on && !wl_skip(m)) {
        DWORD e = GetLastError();
        wl_print(h, m, wp, lp, 0);
        SetLastError(e);
    }
    if (m == WM_PAINT && !use_default) {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(h, &ps);
        RECT cb;
        int t = GetClipBox(dc, &cb);
        printf("  %s BeginPaint erase %d paint %ld %ld %ld %ld clip %d %ld %ld %ld %ld\n", wl(h), ps.fErase, ps.rcPaint.left, ps.rcPaint.top,
               ps.rcPaint.right, ps.rcPaint.bottom, t, cb.left, cb.top, cb.right, cb.bottom);
        RECT all;
        GetClientRect(h, &all);
        HBRUSH b = CreateSolidBrush(h == w ? fill_w : fill_kid);
        FillRect(dc, &all, b);
        DeleteObject(b);
        EndPaint(h, &ps);
        return 0;
    }
    return DefWindowProcA(h, m, wp, lp);
}

static void pump(const char *what)
{
    MSG m;
    printf("-- pump %s\n", what);
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
        /* (Windows posts timers of its own, to windows of its own.) */
        const char *n = wl(m.hwnd);
        if (!wl_skip(m.message) && m.message != WM_PAINT && n[0] != '?' && m.hwnd != NULL)
            printf("  (posted %s %04x)\n", n, m.message);
        DispatchMessageA(&m);
    }
}

static void update(HWND h)
{
    RECT r;
    BOOL any = GetUpdateRect(h, &r, FALSE);
    printf("  %s update %d %ld %ld %ld %ld\n", wl(h), any, r.left, r.top, r.right, r.bottom);
}

/* The client area of `w` as seen through its DC, one letter per 5x5
   pixels (the pixel at the block's top left). */
static void map(const char *what)
{
    static const struct {
        COLORREF c;
        char ch;
    } names[] = {{RGB(0xEE, 0xEE, 0xEE), '.'}, {RGB(0x20, 0x40, 0x60), 'a'}, {RGB(0x80, 0x10, 0x10), 'k'}, {RGB(0x30, 0xA0, 0x30), 'g'},
                 {RGB(0xF0, 0xD0, 0x00), 'y'}, {RGB(0, 0, 0), '#'}, {RGB(0x50, 0x50, 0xC0), 'b'}, {RGB(0xFF, 0xFF, 0xFF), 'w'}};
    HDC dc = GetDC(w);
    printf("  %s\n", what);
    for (int y = 0; y < H; y += 5) {
        char line[W / 5 + 1];
        for (int x = 0; x < W; x += 5) {
            COLORREF p = GetPixel(dc, x, y);
            char ch = '?';
            for (int i = 0; i < (int)(sizeof names / sizeof names[0]); i++)
                if (names[i].c == p)
                    ch = names[i].ch;
            line[x / 5] = ch;
        }
        line[W / 5] = 0;
        printf("    %s\n", line);
    }
    ReleaseDC(w, dc);
}

static void clip(const char *what, HDC dc)
{
    RECT r;
    int t = GetClipBox(dc, &r);
    printf("  %s clip %d %ld %ld %ld %ld\n", what, t, r.left, r.top, r.right, r.bottom);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSA c = {0};
    c.lpfnWndProc = proc;
    c.lpszClassName = "Paint";
    c.hbrBackground = CreateSolidBrush(RGB(0xEE, 0xEE, 0xEE));
    RegisterClassA(&c);

    /* Shown without activation: another program taking the foreground
       while the test runs would otherwise deactivate it (wndshow.c tests
       activation). */
    printf("-- a popup shown without activation\n");
    w = CreateWindowExA(0, "Paint", "w", WS_POPUP, 200, 200, W, H, NULL, NULL, NULL, "w");
    ShowWindow(w, SW_SHOWNOACTIVATE);
    update(w);
    map("erased");
    pump("1");
    update(w);
    map("painted");

    printf("-- two rectangles\n");
    RECT r1 = {10, 10, 50, 40}, r2 = {30, 20, 90, 60};
    CHECK("InvalidateRect", InvalidateRect(w, &r1, TRUE));
    CHECK("InvalidateRect", InvalidateRect(w, &r2, FALSE));
    update(w);
    HRGN rgn = CreateRectRgn(0, 0, 0, 0);
    CHECK("GetUpdateRgn", GetUpdateRgn(w, rgn, FALSE));
    print_region("update region", rgn);
    fill_w = RGB(0x30, 0xA0, 0x30);
    printf("-- UpdateWindow\n");
    CHECK("UpdateWindow", UpdateWindow(w));
    update(w);
    map("after UpdateWindow");
    printf("-- UpdateWindow with nothing to paint\n");
    CHECK("UpdateWindow", UpdateWindow(w));

    printf("-- invalidated, then validated\n");
    InvalidateRect(w, NULL, TRUE);
    CHECK("ValidateRect", ValidateRect(w, NULL));
    update(w);
    pump("2");
    InvalidateRect(w, NULL, FALSE);
    RECT left = {0, 0, 60, H};
    CHECK("ValidateRect left half", ValidateRect(w, &left));
    update(w);
    HRGN part = CreateRectRgn(60, 0, 90, 30);
    CHECK("ValidateRgn", ValidateRgn(w, part));
    CHECK("GetUpdateRgn", GetUpdateRgn(w, rgn, FALSE));
    print_region("update region", rgn);
    fill_w = RGB(0xF0, 0xD0, 0x00);
    pump("3");
    map("right part yellow");
    printf("-- InvalidateRgn\n");
    HRGN el = CreateRectRgn(5, 5, 25, 15);
    CHECK("InvalidateRgn", InvalidateRgn(w, el, TRUE));
    update(w);
    fill_w = RGB(0x50, 0x50, 0xC0);
    pump("4");
    map("blue rectangle");

    printf("-- RedrawWindow\n");
    CHECK("RDW_INTERNALPAINT", RedrawWindow(w, NULL, NULL, RDW_INTERNALPAINT));
    update(w);
    pump("5");
    RECT r3 = {0, 0, 20, 20};
    CHECK("RDW_INVALIDATE | RDW_ERASE | RDW_ERASENOW", RedrawWindow(w, &r3, NULL, RDW_INVALIDATE | RDW_ERASE | RDW_ERASENOW));
    update(w);
    map("erased now");
    fill_w = RGB(0x20, 0x40, 0x60);
    pump("6");
    CHECK("RDW_INVALIDATE | RDW_UPDATENOW", RedrawWindow(w, &r3, NULL, RDW_INVALIDATE | RDW_UPDATENOW));
    CHECK("RDW_INVALIDATE | RDW_FRAME | RDW_ERASE | RDW_UPDATENOW", RedrawWindow(w, NULL, NULL, RDW_INVALIDATE | RDW_FRAME | RDW_ERASE | RDW_UPDATENOW));
    CHECK("RDW_INVALIDATE then RDW_VALIDATE", RedrawWindow(w, NULL, NULL, RDW_INVALIDATE | RDW_ERASE));
    CHECK("RDW_VALIDATE | RDW_NOERASE", RedrawWindow(w, NULL, NULL, RDW_VALIDATE | RDW_NOERASE));
    update(w);
    pump("7");
    printf("-- GetUpdateRect erasing\n");
    InvalidateRect(w, &r3, TRUE);
    CHECK("GetUpdateRect", GetUpdateRect(w, NULL, TRUE));
    update(w);
    pump("8");

    printf("-- a child\n");
    kid = CreateWindowExA(0, "Paint", "kid", WS_CHILD | WS_VISIBLE, 20, 20, 40, 30, w, (HMENU)1, NULL, "kid");
    update(w);
    update(kid);
    pump("9");
    map("with the child");
    printf("-- the parent invalidated\n");
    InvalidateRect(w, NULL, TRUE);
    update(kid);
    pump("10");
    printf("-- WS_CLIPCHILDREN\n");
    SetWindowLongA(w, GWL_STYLE, GetWindowLongA(w, GWL_STYLE) | WS_CLIPCHILDREN);
    InvalidateRect(w, NULL, TRUE);
    update(kid);
    pump("11");
    CHECK("RDW_INVALIDATE | RDW_ALLCHILDREN", RedrawWindow(w, NULL, NULL, RDW_INVALIDATE | RDW_ALLCHILDREN));
    update(kid);
    printf("-- UpdateWindow of the parent\n");
    CHECK("UpdateWindow", UpdateWindow(w));
    update(kid);
    pump("12");
    InvalidateRect(kid, NULL, TRUE);
    printf("-- UpdateWindow of the parent, only the child invalid\n");
    CHECK("UpdateWindow", UpdateWindow(w));
    update(kid);
    SetWindowLongA(w, GWL_STYLE, GetWindowLongA(w, GWL_STYLE) & ~WS_CLIPCHILDREN);

    printf("-- DCs\n");
    HDC d1 = GetDC(w);
    clip("GetDC(w)", d1);
    ReleaseDC(w, d1);
    HDC d2 = GetDC(kid);
    clip("GetDC(kid)", d2);
    POINT org;
    GetDCOrgEx(d2, &org);
    printf("  kid DC origin %ld %ld\n", org.x - 200, org.y - 200);
    ReleaseDC(kid, d2);
    HDC d3 = GetDCEx(w, NULL, DCX_CACHE | DCX_CLIPCHILDREN);
    clip("GetDCEx(w, DCX_CACHE | DCX_CLIPCHILDREN)", d3);
    HRGN cr = CreateRectRgn(0, 0, 0, 0);
    printf("  GetRandomRgn %d\n", GetRandomRgn(d3, cr, SYSRGN));
    OffsetRgn(cr, -200, -200);
    print_region("visible region", cr);
    ReleaseDC(w, d3);
    HDC d4 = GetWindowDC(w);
    clip("GetWindowDC(w)", d4);
    ReleaseDC(w, d4);
    HRGN lim = CreateRectRgn(210, 205, 260, 230);
    HDC d5 = GetDCEx(w, lim, DCX_CACHE | DCX_INTERSECTRGN);
    clip("GetDCEx(w, DCX_CACHE | DCX_INTERSECTRGN), screen region", d5);
    ReleaseDC(w, d5);
    HRGN ex = CreateRectRgn(210, 205, 260, 230);
    HDC d6 = GetDCEx(w, ex, DCX_CACHE | DCX_EXCLUDERGN);
    clip("GetDCEx(w, DCX_CACHE | DCX_EXCLUDERGN)", d6);
    ReleaseDC(w, d6);
    CHECK("GetDCEx without DCX_CACHE", GetDCEx(w, NULL, 0) != NULL);
    HDC d7 = GetDCEx(kid, NULL, DCX_CACHE | DCX_PARENTCLIP);
    clip("GetDCEx(kid, DCX_CACHE | DCX_PARENTCLIP)", d7);
    ReleaseDC(kid, d7);
    CHECK("ReleaseDC twice", ReleaseDC(w, d1));
    HDC mem0 = CreateCompatibleDC(NULL);
    CHECK("ReleaseDC of a memory DC", ReleaseDC(w, mem0));
    DeleteDC(mem0);
    HDC d8 = GetDC(w);
    printf("  WindowFromDC is w: %d\n", WindowFromDC(d8) == w);
    CHECK("DeleteDC of a window DC", DeleteDC(d8));
    CHECK("ReleaseDC after DeleteDC", ReleaseDC(w, d8));

    printf("-- drawing outside WM_PAINT\n");
    HDC d = GetDC(w);
    HBRUSH yb = CreateSolidBrush(RGB(0xF0, 0xD0, 0x00));
    RECT band = {0, 60, W, 70};
    FillRect(d, &band, yb);
    SelectObject(d, GetStockObject(BLACK_PEN));
    SelectObject(d, yb);
    Rectangle(d, 70, 5, 110, 35);
    ReleaseDC(w, d);
    DeleteObject(yb);
    map("a band and a rectangle");
    printf("-- read back with BitBlt\n");
    BITMAPINFO bi = {0};
    bi.bmiHeader.biSize = sizeof bi.bmiHeader;
    bi.bmiHeader.biWidth = W;
    bi.bmiHeader.biHeight = -H;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    void *bits;
    HBITMAP dib = CreateDIBSection(NULL, &bi, DIB_RGB_COLORS, &bits, NULL, 0);
    HDC mem = CreateCompatibleDC(NULL);
    SelectObject(mem, dib);
    d = GetDC(w);
    CHECK("BitBlt", BitBlt(mem, 0, 0, W, H, d, 0, 0, SRCCOPY));
    ReleaseDC(w, d);
    GdiFlush();
    DWORD sum = 0, *px = (DWORD *)bits;
    for (int i = 0; i < W * H; i++)
        sum = sum * 31 + (px[i] & 0xFFFFFF);
    printf("  checksum %08lx, pixels %06lx %06lx %06lx %06lx\n", sum, px[0] & 0xFFFFFF, px[25 * W + 30] & 0xFFFFFF, px[65 * W + 5] & 0xFFFFFF,
           px[10 * W + 80] & 0xFFFFFF);
    DeleteDC(mem);
    DeleteObject(dib);

    printf("-- moving the child\n");
    CHECK("SetWindowPos", SetWindowPos(kid, NULL, 60, 30, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE));
    update(w);
    update(kid);
    fill_w = RGB(0x50, 0x50, 0xC0);
    pump("13");
    map("the child moved");

    printf("-- DefWindowProc's WM_PAINT\n");
    use_default = 1;
    InvalidateRect(w, &r3, TRUE);
    pump("14");
    update(w);
    map("erased by DefWindowProc's BeginPaint");
    use_default = 0;

    printf("-- BeginPaint with nothing to paint\n");
    PAINTSTRUCT ps;
    HDC pd = BeginPaint(w, &ps);
    printf("  erase %d paint %ld %ld %ld %ld\n", ps.fErase, ps.rcPaint.left, ps.rcPaint.top, ps.rcPaint.right, ps.rcPaint.bottom);
    clip("BeginPaint", pd);
    EndPaint(w, &ps);

    printf("-- hidden\n");
    ShowWindow(w, SW_HIDE);
    pump("15");
    InvalidateRect(w, NULL, TRUE);
    update(w);
    update(kid);
    d = GetDC(w);
    clip("GetDC(hidden)", d);
    ReleaseDC(w, d);

    printf("-- errors\n");
    CHECK("InvalidateRect bad window", InvalidateRect((HWND)(ULONG_PTR)0x1234567, NULL, TRUE));
    CHECK("GetUpdateRect bad window", GetUpdateRect((HWND)(ULONG_PTR)0x1234567, NULL, FALSE));
    CHECK("UpdateWindow bad window", UpdateWindow((HWND)(ULONG_PTR)0x1234567));
    CHECK("GetDC bad window", GetDC((HWND)(ULONG_PTR)0x1234567) != NULL);
    CHECK("ReleaseDC not a DC", ReleaseDC(w, (HDC)(ULONG_PTR)0x1234567));

    DestroyWindow(w);
    pump("end");
    return 0;
}
