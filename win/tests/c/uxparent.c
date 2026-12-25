/* DrawThemeParentBackground: which messages a control's parent gets, with
   which origin and clip region, and what lands in the bitmap. */
// libs: uxtheme user32 gdi32
#include <windows.h>
#include <uxtheme.h>
#include <stdio.h>

#ifndef DTPB_WINDOWDC
#define DTPB_WINDOWDC 1
#define DTPB_USECTLCOLORSTATIC 2
#define DTPB_USEERASEBKGND 4
#endif

static HWND control;
static HDC dc;
static int listening;

static LRESULT CALLBACK procedure(HWND w, UINT m, WPARAM a, LPARAM b)
{
    if (listening && (m == WM_ERASEBKGND || m == WM_PRINTCLIENT || m == WM_CTLCOLORSTATIC)) {
        POINT v, o;
        RECT c;
        int kind = GetClipBox(dc, &c);
        GetViewportOrgEx(dc, &v);
        GetWindowOrgEx(dc, &o);
        printf("  %x %d %d, origin %ld %ld %ld %ld, clip %d %ld %ld %ld %ld\n", m, (HDC)a == dc, m == WM_CTLCOLORSTATIC ? (HWND)b == control : (int)b, v.x, v.y, o.x, o.y, kind, c.left, c.top, c.right, c.bottom);
        if (m == WM_CTLCOLORSTATIC)
            return (LRESULT)GetStockObject(BLACK_BRUSH);
    }
    return DefWindowProcW(w, m, a, b);
}

int main(void)
{
    WNDCLASSW c = {0};
    BITMAPINFO info = {{sizeof(BITMAPINFOHEADER), 80, -80, 1, 32, BI_RGB, 0, 0, 0, 0, 0}, {{0}}};
    RECT r = {1, 2, 20, 15};
    HWND top, bad = (HWND)(ULONG_PTR)0x1234;
    POINT o;
    HRESULT h;
    void *bits;
    int flags;
    c.lpfnWndProc = procedure;
    c.lpszClassName = L"uxparent";
    c.hbrBackground = CreateSolidBrush(RGB(10, 20, 30));
    RegisterClassW(&c);
    top = CreateWindowExW(0, L"uxparent", L"", WS_OVERLAPPEDWINDOW, 0, 0, 200, 200, NULL, NULL, NULL, NULL);
    control = CreateWindowExW(0, L"uxparent", L"", WS_CHILD | WS_BORDER, 30, 40, 50, 50, top, NULL, NULL, NULL);
    dc = CreateCompatibleDC(NULL);
    SelectObject(dc, CreateDIBSection(NULL, &info, DIB_RGB_COLORS, &bits, NULL, 0));
    PatBlt(dc, 0, 0, 80, 80, WHITENESS);
    listening = 1;
    printf("a part\n");
    h = DrawThemeParentBackground(control, dc, &r);
    printf("%lx, inside %lx, outside %lx %lx\n", h, GetPixel(dc, 1, 2), GetPixel(dc, 0, 0), GetPixel(dc, 20, 15));
    printf("all\n");
    h = DrawThemeParentBackground(control, dc, NULL);
    printf("%lx %lx\n", h, GetPixel(dc, 0, 0));
    for (flags = 1; flags < 5; flags++) {
        printf("flags %d\n", flags);
        PatBlt(dc, 0, 0, 80, 80, WHITENESS);
        h = DrawThemeParentBackgroundEx(control, dc, flags, &r);
        printf("%lx, inside %lx, outside %lx\n", h, GetPixel(dc, 1, 2), GetPixel(dc, 0, 0));
    }
    SetViewportOrgEx(dc, 5, 5, NULL);
    printf("moved\n");
    h = DrawThemeParentBackground(control, dc, &r);
    GetViewportOrgEx(dc, &o);
    printf("%lx, back at %ld %ld\n", h, o.x, o.y);
    printf("without a parent: %lx", DrawThemeParentBackground(top, dc, &r));
    printf(", no window: %lx, bad: %lx, no DC: %lx\n", DrawThemeParentBackground(NULL, dc, &r), DrawThemeParentBackground(bad, dc, &r), DrawThemeParentBackground(control, NULL, &r));
    return 0;
}
