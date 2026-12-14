/* CS_PARENTDC: the DC a child of such a class gets (GetDC, GetDCEx with
   and without DCX_USESTYLE, DCX_PARENTCLIP) clips to its parent's client
   area, children included, also when the parent has WS_CLIPCHILDREN or
   a DC of its own; the child's own WS_CLIPSIBLINGS or WS_CLIPCHILDREN
   turns that off. The standard controls' classes all have CS_PARENTDC.
   BeginPaint in such a child clips to the update region, unless the
   whole client area is invalid: then to the parent's whole client area
   (both with and without the parent's WS_CLIPCHILDREN). GetDCEx without
   DCX_USESTYLE takes nothing from the window's style: a child with
   WS_CLIPSIBLINGS keeps its siblings. The DCs' areas are printed as the
   rectangles of their system regions (GetRandomRgn), in client
   coordinates. */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>
#ifndef DCX_USESTYLE
#define DCX_USESTYLE 0x00010000L
#endif

static void rects(const char *what, HWND h, HDC dc)
{
    HRGN g = CreateRectRgn(0, 0, 0, 0);
    POINT o = {0, 0};
    char buf[2048];
    RGNDATA *d = (RGNDATA *)buf;
    int n = GetRandomRgn(dc, g, SYSRGN);
    ClientToScreen(h, &o);
    OffsetRgn(g, -o.x, -o.y);
    printf("  %s:", what);
    if (n == 1 && GetRegionData(g, sizeof buf, d)) {
        RECT *r = (RECT *)d->Buffer;
        for (DWORD i = 0; i < d->rdh.nCount; i++)
            printf(" (%ld,%ld)-(%ld,%ld)", r[i].left, r[i].top, r[i].right, r[i].bottom);
    } else
        printf(" GetRandomRgn %d", n);
    printf("\n");
    DeleteObject(g);
}

static LRESULT CALLBACK kid_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        HDC d = BeginPaint(h, &ps);
        printf("  WM_PAINT kid rcPaint %ld %ld %ld %ld\n", ps.rcPaint.left, ps.rcPaint.top, ps.rcPaint.right, ps.rcPaint.bottom);
        rects("BeginPaint's area", h, d);
        EndPaint(h, &ps);
        return 0;
    }
    if (m == WM_ERASEBKGND)
        return 1;
    return DefWindowProcA(h, m, w, l);
}

static LRESULT CALLBACK parent_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        HDC d = BeginPaint(h, &ps);
        RECT r;
        int t = GetClipBox(d, &r);
        printf("  WM_PAINT parent clip %d %ld %ld %ld %ld\n", t, r.left, r.top, r.right, r.bottom);
        EndPaint(h, &ps);
        return 0;
    }
    return DefWindowProcA(h, m, w, l);
}

static void clip(const char *what, HDC dc)
{
    RECT r;
    int t = GetClipBox(dc, &r);
    printf("  %s clip %d %ld %ld %ld %ld\n", what, t, r.left, r.top, r.right, r.bottom);
}

static void pump(void)
{
    MSG msg;
    while (PeekMessageA(&msg, NULL, 0, 0, PM_REMOVE))
        DispatchMessageA(&msg);
}

static void one(const char *what, const char *parent_class, DWORD parent_style, DWORD kid_style, int cache)
{
    printf("-- %s\n", what);
    HWND w = CreateWindowExA(0, parent_class, "parent", WS_POPUP | WS_VISIBLE | parent_style, 200, 200, 300, 200, NULL, NULL, NULL, NULL);
    HWND sib = CreateWindowExA(0, "Kid", "sibling", WS_CHILD | WS_VISIBLE, 40, 30, 40, 30, w, (HMENU)2, NULL, NULL);
    HWND kid = CreateWindowExA(0, "Kid", "kid", WS_CHILD | WS_VISIBLE | kid_style, 20, 20, 40, 30, w, (HMENU)1, NULL, NULL);
    pump();
    HDC d = GetDC(kid);
    clip("GetDC(kid)", d);
    ReleaseDC(kid, d);
    d = GetDCEx(kid, NULL, DCX_CACHE | DCX_USESTYLE);
    clip("GetDCEx(kid, DCX_CACHE | DCX_USESTYLE)", d);
    ReleaseDC(kid, d);
    if (cache) {
        d = GetDCEx(kid, NULL, DCX_CACHE);
        clip("GetDCEx(kid, DCX_CACHE)", d);
        ReleaseDC(kid, d);
    }
    d = GetDCEx(kid, NULL, DCX_CACHE | DCX_PARENTCLIP);
    clip("GetDCEx(kid, DCX_CACHE | DCX_PARENTCLIP)", d);
    ReleaseDC(kid, d);
    d = GetDC(sib);
    clip("GetDC(sibling)", d);
    ReleaseDC(sib, d);
    d = GetDCEx(kid, NULL, DCX_CACHE);
    rects("GetDCEx(kid, DCX_CACHE)'s area", kid, d);
    ReleaseDC(kid, d);
    d = GetDCEx(kid, NULL, DCX_CACHE | DCX_USESTYLE);
    rects("GetDCEx(kid, DCX_CACHE | DCX_USESTYLE)'s area", kid, d);
    ReleaseDC(kid, d);
    printf("  the kid's whole client area invalid\n");
    pump();
    ValidateRect(w, NULL);
    InvalidateRect(kid, NULL, TRUE);
    UpdateWindow(kid);
    printf("  part of it\n");
    {
        RECT r = {5, 4, 15, 12};
        InvalidateRect(kid, &r, TRUE);
        UpdateWindow(kid);
    }
    printf("  all of it as rectangles\n");
    {
        RECT r1 = {0, 0, 40, 15}, r2 = {0, 15, 40, 30};
        InvalidateRect(kid, &r1, TRUE);
        InvalidateRect(kid, &r2, TRUE);
        UpdateWindow(kid);
    }
    DestroyWindow(w);
    pump();
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSA c = {0};
    c.lpfnWndProc = parent_proc;
    c.hbrBackground = GetStockObject(WHITE_BRUSH);
    c.lpszClassName = "Parent";
    RegisterClassA(&c);
    c.lpszClassName = "OwnParent";
    c.style = CS_OWNDC;
    RegisterClassA(&c);
    c.lpfnWndProc = kid_proc;
    c.lpszClassName = "Kid";
    c.style = CS_PARENTDC;
    RegisterClassA(&c);
    const char *classes[] = {"Button", "Static", "ListBox", "Edit", "ComboBox", "ScrollBar"};
    for (int i = 0; i < 6; i++) {
        WNDCLASSA k;
        GetClassInfoA(NULL, classes[i], &k);
        printf("%s class CS_PARENTDC %d\n", classes[i], (k.style & CS_PARENTDC) != 0);
    }
    one("plain parent", "Parent", 0, 0, 1);
    one("parent WS_CLIPCHILDREN", "Parent", WS_CLIPCHILDREN, 0, 1);
    one("parent WS_CLIPCHILDREN, CS_OWNDC", "OwnParent", WS_CLIPCHILDREN, 0, 1);
    one("kid WS_CLIPSIBLINGS", "Parent", 0, WS_CLIPSIBLINGS, 1);
    one("kid WS_CLIPCHILDREN", "Parent", WS_CLIPCHILDREN, WS_CLIPCHILDREN, 1);
    printf("done\n");
    return 0;
}
