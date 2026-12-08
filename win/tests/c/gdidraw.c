/* GDI drawing into 32-bit DIB sections, read back pixel by pixel: lines
   and their end points (the last pixel is not drawn), polylines, the
   current position, rectangles with and without pen or brush, polygons in
   both fill modes, FillRect, FrameRect, InvertRect, PatBlt, SetPixel and
   GetPixel, the binary raster operations (SetROP2) with pens and brushes,
   clipping (SelectClipRgn, IntersectClipRect, ExcludeClipRect, the clip box
   and its complexity), and the viewport and window origins of MM_TEXT.
   Each picture is printed as rows of characters, one per pixel. */
// libs: gdi32 user32
#include <windows.h>
#include <stdio.h>

#define W 40
#define H 30
static DWORD *bits;
static HDC dc;
static HBITMAP bmp;

static void clear(DWORD c)
{
    for (int i = 0; i < W * H; i++)
        bits[i] = c;
}

/* One character per pixel; colours not in the table are printed as hex
   once each in a legend. */
static void picture(const char *what)
{
    static const struct {
        DWORD v;
        char c;
    } names[] = {{0x00FFFFFF, '.'}, {0x00000000, '#'}, {0x000000FF, 'b'}, {0x00FF0000, 'r'}, {0x0000FF00, 'g'}, {0x00FFFF00, 'y'},
                 {0x00FF00FF, 'm'}, {0x0000FFFF, 'c'}, {0x00808080, '+'}, {0x007F7F7F, '-'}, {0x00FFFF7F, 'Y'}, {0x00000080, 'n'}};
    DWORD other[16];
    int nother = 0;
    GdiFlush();
    printf("%s\n", what);
    for (int y = 0; y < H; y++) {
        char line[W + 1];
        for (int x = 0; x < W; x++) {
            DWORD p = bits[y * W + x];
            char c = 0;
            for (int i = 0; i < (int)(sizeof names / sizeof names[0]); i++)
                if (names[i].v == p)
                    c = names[i].c;
            if (!c) {
                int k;
                for (k = 0; k < nother && other[k] != p; k++)
                    ;
                if (k == nother && nother < 16)
                    other[nother++] = p;
                c = (char)('0' + k);
            }
            line[x] = c;
        }
        line[W] = 0;
        printf("  %s\n", line);
    }
    for (int k = 0; k < nother; k++)
        printf("  %d = %08lx\n", k, other[k]);
}

static void cp(const char *what)
{
    POINT p;
    GetCurrentPositionEx(dc, &p);
    printf("%s: current position %ld %ld\n", what, p.x, p.y);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    BITMAPINFO bi = {0};
    bi.bmiHeader.biSize = sizeof(bi.bmiHeader);
    bi.bmiHeader.biWidth = W;
    bi.bmiHeader.biHeight = -H;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    dc = CreateCompatibleDC(NULL);
    bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&bits, NULL, 0);
    HGDIOBJ old = SelectObject(dc, bmp);
    BITMAP ob;
    printf("old bitmap: type %lu size %d", GetObjectType(old), GetObject(old, sizeof ob, &ob));
    printf(" %ldx%ld %d bits\n", ob.bmWidth, ob.bmHeight, ob.bmBitsPixel);

    HPEN black = CreatePen(PS_SOLID, 1, RGB(0, 0, 0));
    HPEN red = CreatePen(PS_SOLID, 0, RGB(0, 0, 255)); /* DIB bytes B,G,R: RGB(0,0,255) is 0x0000FF ... */
    HBRUSH blue = CreateSolidBrush(RGB(0, 0, 255));
    HBRUSH redb = CreateSolidBrush(RGB(255, 0, 0));

    printf("-- lines and the current position\n");
    clear(0xFFFFFF);
    SelectObject(dc, black);
    cp("start");
    POINT prev;
    printf("MoveToEx %d", MoveToEx(dc, 2, 2, &prev));
    printf(" previous %ld %ld\n", prev.x, prev.y);
    printf("LineTo %d\n", LineTo(dc, 20, 9));
    cp("after LineTo");
    LineTo(dc, 20, 2);
    LineTo(dc, 2, 2);
    MoveToEx(dc, 5, 25, NULL);
    LineTo(dc, 37, 12);
    MoveToEx(dc, 30, 28, NULL);
    LineTo(dc, 24, 13);
    MoveToEx(dc, 38, 1, NULL);
    LineTo(dc, 26, 7);
    picture("lines");
    clear(0xFFFFFF);
    POINT pl[] = {{1, 1}, {10, 4}, {3, 12}, {14, 20}, {14, 8}, {38, 26}};
    printf("Polyline %d\n", Polyline(dc, pl, 6));
    cp("after Polyline (unchanged)");
    printf("PolylineTo %d\n", PolylineTo(dc, pl + 3, 3));
    cp("after PolylineTo");
    picture("polylines");

    printf("-- rectangles\n");
    clear(0xFFFFFF);
    SelectObject(dc, blue);
    printf("Rectangle %d\n", Rectangle(dc, 1, 1, 10, 8));
    Rectangle(dc, 12, 1, 13, 2);
    Rectangle(dc, 15, 1, 17, 6);
    Rectangle(dc, 30, 9, 20, 1);
    SelectObject(dc, GetStockObject(NULL_PEN));
    Rectangle(dc, 1, 12, 10, 18);
    SelectObject(dc, black);
    SelectObject(dc, GetStockObject(NULL_BRUSH));
    Rectangle(dc, 12, 12, 20, 20);
    SelectObject(dc, GetStockObject(GRAY_BRUSH));
    Rectangle(dc, 22, 12, 30, 20);
    HPEN wide = CreatePen(PS_SOLID, 3, RGB(0, 0, 0));
    SelectObject(dc, wide);
    SelectObject(dc, GetStockObject(WHITE_BRUSH));
    Rectangle(dc, 2, 21, 14, 29);
    HPEN inside = CreatePen(PS_INSIDEFRAME, 3, RGB(0, 0, 0));
    SelectObject(dc, inside);
    SelectObject(dc, blue);
    Rectangle(dc, 20, 21, 32, 29);
    picture("rectangles");
    SelectObject(dc, black);
    DeleteObject(wide);
    DeleteObject(inside);

    printf("-- polygons\n");
    clear(0xFFFFFF);
    POINT star[] = {{20, 1}, {26, 28}, {3, 10}, {37, 10}, {14, 28}};
    printf("GetPolyFillMode %d\n", GetPolyFillMode(dc));
    SelectObject(dc, blue);
    Polygon(dc, star, 5);
    printf("SetPolyFillMode %d\n", SetPolyFillMode(dc, WINDING));
    OffsetViewportOrgEx(dc, 0, 0, NULL);
    picture("star, alternate");
    clear(0xFFFFFF);
    Polygon(dc, star, 5);
    SetPolyFillMode(dc, ALTERNATE);
    picture("star, winding");
    clear(0xFFFFFF);
    SelectObject(dc, GetStockObject(NULL_PEN));
    POINT tri[] = {{2, 2}, {30, 6}, {9, 27}};
    Polygon(dc, tri, 3);
    POINT counts[] = {{32, 2}, {38, 2}, {38, 8}, {32, 8}, {33, 20}, {38, 20}, {35, 28}};
    INT nc[] = {4, 3};
    PolyPolygon(dc, counts, nc, 2);
    SelectObject(dc, black);
    picture("triangle and PolyPolygon, null pen");

    printf("-- FillRect, FrameRect, InvertRect, PatBlt\n");
    clear(0xFFFFFF);
    RECT r1 = {1, 1, 12, 9}, r2 = {14, 1, 25, 9}, r3 = {5, 4, 20, 14}, r4 = {30, 2, 30, 9}, r5 = {27, 12, 22, 3};
    printf("FillRect %d\n", FillRect(dc, &r1, blue));
    printf("FrameRect %d\n", FrameRect(dc, &r2, redb));
    printf("InvertRect %d\n", InvertRect(dc, &r3));
    printf("FillRect empty %d\n", FillRect(dc, &r4, blue));
    printf("FillRect reversed %d\n", FillRect(dc, &r5, redb));
    printf("FillRect with a colour index %d\n", FillRect(dc, &r4, (HBRUSH)(COLOR_WINDOW + 1)));
    SelectObject(dc, redb);
    printf("PatBlt PATCOPY %d\n", PatBlt(dc, 2, 16, 10, 5, PATCOPY));
    printf("PatBlt PATINVERT %d\n", PatBlt(dc, 8, 18, 10, 6, PATINVERT));
    printf("PatBlt DSTINVERT %d\n", PatBlt(dc, 20, 16, 6, 6, DSTINVERT));
    printf("PatBlt BLACKNESS %d\n", PatBlt(dc, 28, 16, 4, 4, BLACKNESS));
    printf("PatBlt WHITENESS %d\n", PatBlt(dc, 29, 17, 2, 2, WHITENESS));
    printf("PatBlt negative size %d\n", PatBlt(dc, 38, 28, -4, -3, PATCOPY));
    SetLastError(0);
    printf("PatBlt SRCCOPY %d error %lu\n", PatBlt(dc, 0, 0, 2, 2, SRCCOPY), GetLastError());
    picture("fills");

    printf("-- pixels\n");
    clear(0xFFFFFF);
    printf("SetPixel %08lx\n", SetPixel(dc, 3, 3, RGB(10, 20, 30)));
    printf("SetPixel outside %08lx\n", SetPixel(dc, -1, 3, RGB(10, 20, 30)));
    printf("SetPixel outside %08lx\n", SetPixel(dc, W, 3, RGB(10, 20, 30)));
    printf("SetPixelV %d\n", SetPixelV(dc, 4, 3, RGB(255, 255, 0)));
    printf("SetPixel PALETTEINDEX %08lx\n", SetPixel(dc, 5, 3, PALETTEINDEX(1)));
    printf("GetPixel %08lx %08lx %08lx %08lx\n", GetPixel(dc, 3, 3), GetPixel(dc, 4, 3), GetPixel(dc, 6, 3), GetPixel(dc, 5, 3));
    printf("GetPixel outside %08lx %08lx\n", GetPixel(dc, -1, 0), GetPixel(dc, 0, H));
    bits[7 * W + 7] = 0xAA123456;
    printf("GetPixel of a pixel with alpha %08lx\n", GetPixel(dc, 7, 7));
    printf("raw after SetPixel %08lx\n", bits[3 * W + 3]);

    printf("-- raster operations\n");
    clear(0xFFFFFF);
    for (int y = 0; y < H; y++)
        for (int x = 20; x < W; x++)
            bits[y * W + x] = 0x0000FF;
    for (int y = 15; y < H; y++)
        for (int x = 0; x < W; x++)
            bits[y * W + x] ^= 0xFFFF00;
    HPEN gp = CreatePen(PS_SOLID, 1, RGB(255, 0, 0));
    SelectObject(dc, gp);
    for (int rop = R2_BLACK; rop <= R2_WHITE; rop++) {
        printf("SetROP2 %d", SetROP2(dc, rop));
        printf(" now %d\n", GetROP2(dc));
        MoveToEx(dc, 1, rop + 4, NULL);
        LineTo(dc, 39, rop + 4);
    }
    SetROP2(dc, R2_XORPEN);
    SelectObject(dc, redb);
    Rectangle(dc, 2, 1, 12, 4);
    POINT xp[] = {{25, 1}, {33, 1}, {33, 3}, {25, 3}};
    Polygon(dc, xp, 4);
    SetROP2(dc, R2_NOT);
    MoveToEx(dc, 14, 1, NULL);
    LineTo(dc, 18, 1);
    LineTo(dc, 18, 3);
    LineTo(dc, 14, 1);
    SetROP2(dc, R2_COPYPEN);
    picture("binary raster operations");
    SelectObject(dc, black);
    DeleteObject(gp);

    printf("-- clipping\n");
    clear(0xFFFFFF);
    RECT cb;
    printf("GetClipBox %d", GetClipBox(dc, &cb));
    printf(" %ld %ld %ld %ld\n", cb.left, cb.top, cb.right, cb.bottom);
    HRGN cr = CreateRectRgn(5, 5, 30, 25);
    printf("SelectClipRgn %d\n", SelectClipRgn(dc, cr));
    printf("IntersectClipRect %d\n", IntersectClipRect(dc, 0, 0, 25, 20));
    printf("ExcludeClipRect %d\n", ExcludeClipRect(dc, 10, 10, 15, 15));
    printf("GetClipBox %d", GetClipBox(dc, &cb));
    printf(" %ld %ld %ld %ld\n", cb.left, cb.top, cb.right, cb.bottom);
    HRGN got = CreateRectRgn(0, 0, 0, 0);
    printf("GetClipRgn %d\n", GetClipRgn(dc, got));
    printf("PtVisible %d %d\n", PtVisible(dc, 6, 6), PtVisible(dc, 12, 12));
    RECT rv = {0, 0, 6, 6};
    printf("RectVisible %d\n", RectVisible(dc, &rv));
    SelectObject(dc, blue);
    PatBlt(dc, 0, 0, W, H, PATCOPY);
    MoveToEx(dc, 0, 0, NULL);
    LineTo(dc, 39, 29);
    picture("clipped fill and line");
    printf("SelectClipRgn NULL %d\n", SelectClipRgn(dc, NULL));
    printf("GetClipRgn %d\n", GetClipRgn(dc, got));
    printf("GetClipBox %d", GetClipBox(dc, &cb));
    printf(" %ld %ld %ld %ld\n", cb.left, cb.top, cb.right, cb.bottom);
    printf("ExcludeClipRect without a clip region %d\n", ExcludeClipRect(dc, 0, 0, 40, 30));
    printf("GetClipBox %d", GetClipBox(dc, &cb));
    printf(" %ld %ld %ld %ld\n", cb.left, cb.top, cb.right, cb.bottom);
    SelectClipRgn(dc, NULL);

    printf("-- origins\n");
    clear(0xFFFFFF);
    POINT po;
    printf("SetViewportOrgEx %d", SetViewportOrgEx(dc, 10, 5, &po));
    printf(" old %ld %ld\n", po.x, po.y);
    printf("SetWindowOrgEx %d", SetWindowOrgEx(dc, 3, -2, &po));
    printf(" old %ld %ld\n", po.x, po.y);
    printf("OffsetViewportOrgEx %d", OffsetViewportOrgEx(dc, 1, 1, &po));
    printf(" old %ld %ld\n", po.x, po.y);
    POINT pts[2] = {{0, 0}, {5, 7}};
    LPtoDP(dc, pts, 2);
    printf("LPtoDP %ld %ld %ld %ld\n", pts[0].x, pts[0].y, pts[1].x, pts[1].y);
    DPtoLP(dc, pts, 2);
    printf("DPtoLP %ld %ld %ld %ld\n", pts[0].x, pts[0].y, pts[1].x, pts[1].y);
    printf("GetMapMode %d\n", GetMapMode(dc));
    HRGN oc = CreateRectRgn(0, 0, 12, 12);
    SelectClipRgn(dc, oc); /* device coordinates */
    SelectObject(dc, black);
    Rectangle(dc, 0, 0, 8, 6);
    IntersectClipRect(dc, 0, 0, 100, 100); /* logical */
    GetClipBox(dc, &cb);
    printf("GetClipBox %ld %ld %ld %ld\n", cb.left, cb.top, cb.right, cb.bottom);
    printf("SetPixel %08lx\n", SetPixel(dc, 0, 0, RGB(255, 0, 0)));
    printf("GetPixel %08lx\n", GetPixel(dc, 0, 0));
    SelectClipRgn(dc, NULL);
    Rectangle(dc, 10, 10, 14, 13);
    picture("with origins");
    SetViewportOrgEx(dc, 0, 0, NULL);
    SetWindowOrgEx(dc, 0, 0, NULL);
    DeleteObject(oc);

    printf("-- SaveDC and RestoreDC\n");
    int s1 = SaveDC(dc);
    SetROP2(dc, R2_XORPEN);
    SetViewportOrgEx(dc, 4, 4, NULL);
    SelectObject(dc, redb);
    int s2 = SaveDC(dc);
    SetROP2(dc, R2_BLACK);
    printf("SaveDC %d %d\n", s1, s2);
    printf("RestoreDC -1 %d", RestoreDC(dc, -1));
    printf(" rop %d\n", GetROP2(dc));
    GetViewportOrgEx(dc, &po);
    printf("viewport %ld %ld\n", po.x, po.y);
    printf("RestoreDC %d %d", s1, RestoreDC(dc, s1));
    printf(" rop %d\n", GetROP2(dc));
    GetViewportOrgEx(dc, &po);
    printf("viewport %ld %ld brush is red %d\n", po.x, po.y, GetCurrentObject(dc, OBJ_BRUSH) == redb);
    SetLastError(0);
    printf("RestoreDC past the bottom %d error %lu\n", RestoreDC(dc, 5), GetLastError());

    SelectObject(dc, old);
    DeleteObject(bmp);
    DeleteDC(dc);
    return 0;
}
