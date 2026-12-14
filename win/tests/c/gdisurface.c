/* BitBlt between two DCs on one surface: a window's DC and its child's,
   whose origins differ, copying an area of the window onto an overlapping
   one through the child's DC (up and to the left, and down and to the
   right, where the rows must be copied from the bottom). The window's
   pixels are read back through a memory DC and printed as a hash and a
   few values. */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>

#define W 200
#define H 100

static DWORD *pixels;
static HDC mem;

/* Paints a pattern over the whole window (each pixel its own value). */
static void pattern(HDC dc)
{
    for (int y = 0; y < H; y++)
        for (int x = 0; x < W; x++)
            pixels[y * W + x] = (DWORD)((x * 5) & 0xFF) << 16 | (DWORD)((y * 7) & 0xFF) << 8 | (DWORD)((x + 3 * y) & 0xFF);
    BitBlt(dc, 0, 0, W, H, mem, 0, 0, SRCCOPY);
}

static void show(const char *what, HDC dc)
{
    for (int i = 0; i < W * H; i++)
        pixels[i] = 0;
    BitBlt(mem, 0, 0, W, H, dc, 0, 0, SRCCOPY);
    GdiFlush();
    DWORD h = 2166136261u;
    for (int i = 0; i < W * H; i++)
        h = (h ^ (pixels[i] & 0xFFFFFF)) * 16777619u;
    printf("%s: hash %08lx", what, h);
    int pts[][2] = {{20, 10}, {59, 39}, {30, 20}, {69, 49}, {25, 15}, {45, 35}, {65, 45}};
    for (int k = 0; k < 7; k++)
        printf(" (%d,%d)=%06lx", pts[k][0], pts[k][1], pixels[pts[k][1] * W + pts[k][0]] & 0xFFFFFF);
    printf("\n");
}

int main(void)
{
    WNDCLASSW c = {0};
    c.lpfnWndProc = DefWindowProcW;
    c.lpszClassName = L"SurfaceParent";
    c.hbrBackground = (HBRUSH)GetStockObject(BLACK_BRUSH);
    RegisterClassW(&c);
    c.lpszClassName = L"SurfaceKid";
    c.hbrBackground = NULL;
    RegisterClassW(&c);
    RECT r = {0, 0, W, H};
    AdjustWindowRectEx(&r, WS_POPUP, FALSE, WS_EX_TOOLWINDOW);
    HWND p = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, L"SurfaceParent", L"", WS_POPUP | WS_VISIBLE, 40, 40, r.right - r.left, r.bottom - r.top, NULL,
                             NULL, NULL, NULL);
    HWND k = CreateWindowExW(0, L"SurfaceKid", L"", WS_CHILD | WS_VISIBLE, 20, 10, 100, 60, p, NULL, NULL, NULL);
    UpdateWindow(p);
    MSG m;
    while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE))
        DispatchMessageW(&m);
    BITMAPINFO bi = {{sizeof(BITMAPINFOHEADER), W, -H, 1, 32, BI_RGB}};
    mem = CreateCompatibleDC(NULL);
    HBITMAP b = CreateDIBSection(mem, &bi, DIB_RGB_COLORS, (void **)&pixels, NULL, 0);
    SelectObject(mem, b);
    HDC pd = GetDC(p), kd = GetDC(k);
    POINT po = {0, 0};
    GetDCOrgEx(kd, &po);
    POINT pp = {0, 0};
    GetDCOrgEx(pd, &pp);
    printf("the child's DC is %ld,%ld from the window's\n", po.x - pp.x, po.y - pp.y);

    pattern(pd);
    show("the pattern", pd);
    /* The child's (0,0) is the window's (20,10): from the window's (30,15),
       up and to the left. */
    printf("BitBlt up and left: %d\n", BitBlt(kd, 0, 0, 40, 30, pd, 30, 15, SRCCOPY));
    show("after it", pd);

    pattern(pd);
    /* The child's (10,10) is the window's (30,20): from the window's
       (20,10), down and to the right, overlapping. */
    printf("BitBlt down and right: %d\n", BitBlt(kd, 10, 10, 40, 30, pd, 20, 10, SRCCOPY));
    show("after it", pd);

    pattern(pd);
    /* Straight down by one row, through the child's DC. */
    printf("BitBlt down one row: %d\n", BitBlt(kd, 0, 1, 60, 40, pd, 20, 10, SRCCOPY));
    show("after it", pd);

    ReleaseDC(k, kd);
    ReleaseDC(p, pd);
    DeleteDC(mem);
    DeleteObject(b);
    DestroyWindow(p);
    return 0;
}
