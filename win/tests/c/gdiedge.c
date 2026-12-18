/* GDI edge cases found in the Phase 6 review of piece 10, compared with
   Windows pixel for pixel in a small 32-bit DIB section: PolyBezier and
   PolyBezierTo with no points, a negative count or one that is not a
   whole number of curves; RoundRect of a huge rectangle and huge
   corners; long lines with a one pixel pen (from 2^27 pixels on, left
   out) and a wide one (Windows fails wide lines from somewhere under
   2^27 pixels, not always: those are not compared). */
// libs: gdi32
#include <windows.h>
#include <stdio.h>

#define W 24
#define H 16
static DWORD *bits;
static HDC dc;

static void clear(void)
{
    GdiFlush();
    for (int i = 0; i < W * H; i++)
        bits[i] = 0x00FFFFFF;
}

static void picture(const char *what)
{
    GdiFlush();
    printf("%s\n", what);
    for (int y = 0; y < H; y++) {
        char line[W + 1];
        for (int x = 0; x < W; x++) {
            DWORD p = bits[y * W + x];
            line[x] = p == 0x00FFFFFF ? '.' : p == 0 ? '#' : '?';
        }
        line[W] = 0;
        printf("  %s\n", line);
    }
}

int main(void)
{
    BITMAPINFO bi;
    ZeroMemory(&bi, sizeof bi);
    bi.bmiHeader.biSize = sizeof bi.bmiHeader;
    bi.bmiHeader.biWidth = W;
    bi.bmiHeader.biHeight = -H;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    dc = CreateCompatibleDC(NULL);
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&bits, NULL, 0);
    SelectObject(dc, bmp);
    SelectObject(dc, GetStockObject(BLACK_PEN));
    SelectObject(dc, GetStockObject(BLACK_BRUSH));

    POINT p[7] = {{1, 1}, {5, 10}, {10, 1}, {20, 12}, {2, 14}, {8, 3}, {22, 2}};
    clear();
    printf("PolyBezier, NULL, 4: %d\n", PolyBezier(dc, NULL, 4));
    printf("PolyBezier, -3: %d\n", PolyBezier(dc, p, (DWORD)-3));
    printf("PolyBezier, -2: %d\n", PolyBezier(dc, p, (DWORD)-2));
    printf("PolyBezier, 0: %d\n", PolyBezier(dc, p, 0));
    printf("PolyBezier, 5: %d\n", PolyBezier(dc, p, 5));
    printf("PolyBezierTo, NULL, 3: %d\n", PolyBezierTo(dc, NULL, 3));
    printf("PolyBezierTo, -3: %d\n", PolyBezierTo(dc, p, (DWORD)-3));
    printf("PolyBezierTo, 0: %d\n", PolyBezierTo(dc, p, 0));
    printf("PolyBezierTo, 4: %d\n", PolyBezierTo(dc, p, 4));
    picture("nothing drawn");
    printf("PolyBezier, 7: %d\n", PolyBezier(dc, p, 7));
    picture("PolyBezier of two curves");

    clear();
    printf("RoundRect, huge: %d\n", RoundRect(dc, -0x40000000, -0x40000000, 0x3FFFFFFF, 0x3FFFFFFF, 0x7FFFFFFF, 0x7FFFFFFF));
    picture("RoundRect, huge");
    clear();
    printf("RoundRect, 2^26 with huge corners: %d\n", RoundRect(dc, -0x2000000, -0x2000000, 0x2000000, 0x2000000, 0x7FFFFFFF, 0x7FFFFFFF));
    picture("RoundRect, 2^26 with huge corners");
    clear();
    printf("RoundRect, small with huge corners: %d\n", RoundRect(dc, 2, 2, 20, 14, 0x7FFFFFFF, -0x7FFFFFFF));
    picture("RoundRect, small with huge corners");

    HPEN wide = CreatePen(PS_SOLID, 3, RGB(0, 0, 0));
    static const struct {
        int half, wide;
    } lines[] = {{0x1000000, 1}, {0x2000000, 1}, {0x3FFFFFF, 0}, {0x4000000, 0}};
    for (int k = 0; k < (int)(sizeof lines / sizeof lines[0]); k++) {
        char what[80];
        clear();
        SelectObject(dc, lines[k].wide ? wide : GetStockObject(BLACK_PEN));
        MoveToEx(dc, -lines[k].half, 5, NULL);
        BOOL a = LineTo(dc, lines[k].half, 9);
        MoveToEx(dc, 12, -lines[k].half, NULL);
        BOOL b = LineTo(dc, 12, lines[k].half);
        sprintf(what, "lines through, half length %#x, %s pen: %d %d", lines[k].half, lines[k].wide ? "wide" : "thin", a, b);
        picture(what);
    }
    SelectObject(dc, GetStockObject(BLACK_PEN));
    DeleteObject(wide);
    DeleteDC(dc);
    DeleteObject(bmp);
    return 0;
}
