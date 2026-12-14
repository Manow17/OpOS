/* GDI drawing into 32-bit DIB sections, read back pixel by pixel: lines
   and their end points (the last pixel is not drawn), polylines, the
   current position, rectangles with and without pen or brush, polygons in
   both fill modes, FillRect, FrameRect, InvertRect, PatBlt, SetPixel and
   GetPixel, the binary raster operations (SetROP2) with pens and brushes,
   clipping (SelectClipRgn, IntersectClipRect, ExcludeClipRect, the clip box
   and its complexity), and the viewport and window origins of MM_TEXT.
   Each picture is printed as rows of characters, one per pixel.

   Then curves, compared pixel for pixel: Windows makes ellipses, rounded
   rectangles and Bezier curves into lines in 1/16 pixel, fills the
   polygon with the brush and draws each line with the pen. Ellipses of
   every size up to 40 x 40 (with a pen, with the NULL pen, with both under
   R2_XORPEN), those of the Orbits program and other large ones, rounded
   rectangles with corners small, large and larger than the rectangle,
   reversed corners, a dotted pen, Bezier curves (PolyBezier and
   PolyBezierTo), and shapes thousands of times larger than the bitmap
   (drawn only where they show), each printed as a hash of its pixels. */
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

/* A larger picture for the curves, hashed. */
#define CW 640
#define CH 480
static DWORD *cbits;
static HDC cdc;
/* The part cleared and hashed (the whole picture unless a sweep of small
   shapes sets less). */
static int aw = CW, ah = CH;

static void cclear(void)
{
    GdiFlush();
    for (int y = 0; y < ah; y++)
        for (int x = 0; x < aw; x++)
            cbits[y * CW + x] = 0x00FFFFFF;
}

static unsigned chash(void)
{
    unsigned h = 2166136261u;
    GdiFlush();
    for (int y = 0; y < ah; y++)
        for (int x = 0; x < aw; x++) {
            DWORD p = cbits[y * CW + x];
            for (int k = 0; k < 4; k++) {
                h ^= (p >> (8 * k)) & 0xFF;
                h *= 16777619u;
            }
        }
    return h;
}

/* Prints the pixels as rows of spans when a picture is small: what a
   difference looks like. */
static void cspans(const char *what)
{
    printf("%s:", what);
    GdiFlush();
    for (int y = 0; y < CH; y++) {
        int any = 0;
        for (int x = 0; x < CW; x++) {
            if (cbits[y * CW + x] != 0x00FFFFFF) {
                int x0 = x;
                DWORD c = cbits[y * CW + x];
                while (x < CW && cbits[y * CW + x] == c)
                    x++;
                printf("%s%d:%d-%d/%06lx", any ? " " : " |", y, x0, x, c & 0xFFFFFF);
                any = 1;
                x--;
            }
        }
    }
    printf("\n");
}

static void curves(void)
{
    BITMAPINFO bi = {0};
    HBITMAP cb, old;
    HPEN red = CreatePen(PS_SOLID, 1, RGB(255, 0, 0)), dot = CreatePen(PS_DOT, 1, RGB(0, 0, 255));
    HPEN white = CreatePen(PS_SOLID, 1, RGB(255, 255, 255));
    HBRUSH green = CreateSolidBrush(RGB(0, 200, 0)), whiteb = CreateSolidBrush(RGB(255, 255, 255));
    bi.bmiHeader.biSize = sizeof(bi.bmiHeader);
    bi.bmiHeader.biWidth = CW;
    bi.bmiHeader.biHeight = -CH;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    cdc = CreateCompatibleDC(NULL);
    cb = CreateDIBSection(cdc, &bi, DIB_RGB_COLORS, (void **)&cbits, NULL, 0);
    old = SelectObject(cdc, cb);

    printf("-- small ellipses, pictures\n");
    {
        static const int sz[][4] = {{2, 2, 0, 0}, {3, 3, 0, 0}, {4, 8, 0, 0}, {10, 8, 0, 0}, {13, 13, 0, 0}, {7, 20, 0, 0}};
        for (int i = 0; i < 6; i++) {
            char what[64];
            for (int k = 0; k < 3; k++) {
                cclear();
                SelectObject(cdc, k == 1 ? GetStockObject(NULL_PEN) : red);
                SelectObject(cdc, k == 0 ? GetStockObject(NULL_BRUSH) : green);
                Ellipse(cdc, 5, 5, 5 + sz[i][0], 5 + sz[i][1]);
                sprintf(what, "ellipse %dx%d %s", sz[i][0], sz[i][1], k == 0 ? "pen" : k == 1 ? "brush" : "both");
                cspans(what);
            }
        }
    }

    printf("-- every ellipse up to 40 x 40: a hash for each width\n");
    aw = ah = 48;
    cclear();
    for (int k = 0; k < 3; k++) {
        static const char *how[3] = {"pen only", "brush only (NULL pen)", "pen and brush, R2_XORPEN"};
        printf("%s\n", how[k]);
        for (int w = 0; w <= 40; w++) {
            unsigned h = 2166136261u;
            for (int hh = 0; hh <= 40; hh++) {
                cclear();
                SelectObject(cdc, k == 1 ? GetStockObject(NULL_PEN) : k == 2 ? white : red);
                SelectObject(cdc, k == 0 ? GetStockObject(NULL_BRUSH) : k == 2 ? whiteb : green);
                SetROP2(cdc, k == 2 ? R2_XORPEN : R2_COPYPEN);
                Ellipse(cdc, 3, 4, 3 + w, 4 + hh);
                h = (h ^ chash()) * 16777619u;
            }
            printf("  width %2d: %08x\n", w, h);
        }
        SetROP2(cdc, R2_COPYPEN);
    }
    aw = CW;
    ah = CH;

    printf("-- large ellipses\n");
    {
        /* Orbits' orbits, sun and planets, then others. */
        static const int big[][3] = {{192, 116, 1}, {316, 188, 1}, {444, 264, 1}, {18, 18, 1}, {30, 30, 1}, {22, 22, 1}, {8, 8, 1},
                                     {81, 81, 0}, {89, 89, 0}, {97, 97, 0}, {71, 71, 0}, {53, 53, 0}, {35, 35, 0},
                                     {100, 60, 1}, {61, 120, 0}, {200, 200, 1}, {255, 101, 2}, {333, 222, 2}};
        for (int i = 0; i < (int)(sizeof big / sizeof big[0]); i++) {
            cclear();
            SelectObject(cdc, big[i][2] == 0 ? GetStockObject(NULL_PEN) : red);
            SelectObject(cdc, big[i][2] == 1 ? GetStockObject(NULL_BRUSH) : green);
            Ellipse(cdc, 20, 30, 20 + big[i][0], 30 + big[i][1]);
            printf("  %dx%d %s: %08x\n", big[i][0], big[i][1], big[i][2] == 0 ? "brush" : big[i][2] == 1 ? "pen" : "both", chash());
        }
    }

    printf("-- rounded rectangles\n");
    {
        static const int rr[][6] = {{0, 0, 20, 10, 6, 4}, {0, 0, 20, 10, 7, 5}, {0, 0, 20, 10, 40, 40}, {0, 0, 20, 10, 0, 5},
                                    {0, 0, 20, 10, -6, 3}, {0, 0, 30, 30, 1, 1}, {0, 0, 30, 30, 2, 2}, {0, 0, 31, 17, 12, 30},
                                    {0, 0, 64, 40, 16, 16}, {0, 0, 101, 77, 33, 20}, {0, 0, 300, 200, 50, 60}, {0, 0, 3, 3, 2, 2}};
        for (int i = 0; i < (int)(sizeof rr / sizeof rr[0]); i++) {
            for (int k = 0; k < 3; k++) {
                char what[96];
                cclear();
                SelectObject(cdc, k == 1 ? GetStockObject(NULL_PEN) : red);
                SelectObject(cdc, k == 0 ? GetStockObject(NULL_BRUSH) : green);
                RoundRect(cdc, 7 + rr[i][0], 9 + rr[i][1], 7 + rr[i][2], 9 + rr[i][3], rr[i][4], rr[i][5]);
                sprintf(what, "  %dx%d corners %d %d %s", rr[i][2], rr[i][3], rr[i][4], rr[i][5], k == 0 ? "pen" : k == 1 ? "brush" : "both");
                if (rr[i][2] <= 31)
                    cspans(what);
                else
                    printf("%s: %08x\n", what, chash());
            }
        }
    }

    printf("-- corners given the other way round, a dotted pen, clipped\n");
    cclear();
    SelectObject(cdc, red);
    SelectObject(cdc, green);
    Ellipse(cdc, 30, 25, 10, 5);
    cspans("ellipse (30,25)-(10,5)");
    cclear();
    RoundRect(cdc, 30, 25, 10, 5, 8, 8);
    cspans("round rect (30,25)-(10,5)");
    cclear();
    SelectObject(cdc, dot);
    SelectObject(cdc, GetStockObject(NULL_BRUSH));
    Ellipse(cdc, 4, 4, 60, 40);
    printf("  dotted ellipse: %08x\n", chash());
    cclear();
    SelectObject(cdc, red);
    SelectObject(cdc, green);
    Ellipse(cdc, -50, -30, 70, 50);
    printf("  ellipse over the corner: %08x\n", chash());

    printf("-- Bezier curves\n");
    {
        static const POINT b1[] = {{10, 10}, {200, 10}, {10, 200}, {200, 200}};
        static const POINT b2[] = {{300, 50}, {600, 0}, {350, 400}, {620, 470}, {500, 300}, {400, 300}, {320, 460}};
        static const POINT b3[] = {{20, 300}, {20, 300}, {20, 300}};
        static const POINT b4[] = {{40, 100}, {41, 140}, {44, 99}, {90, 101}};
        cclear();
        printf("  PolyBezier 4 points %d", PolyBezier(cdc, b1, 4));
        printf(": %08x\n", chash());
        cclear();
        printf("  PolyBezier 7 points %d", PolyBezier(cdc, b2, 7));
        printf(": %08x\n", chash());
        cclear();
        printf("  PolyBezier 5 points %d\n", PolyBezier(cdc, b2, 5));
        cclear();
        PolyBezier(cdc, b4, 4);
        cspans("  small curve");
        cclear();
        MoveToEx(cdc, 10, 400, NULL);
        printf("  PolyBezierTo %d", PolyBezierTo(cdc, b3, 3));
        {
            POINT p;
            GetCurrentPositionEx(cdc, &p);
            printf(", now at %ld %ld", p.x, p.y);
        }
        printf(": %08x\n", chash());
        cclear();
        MoveToEx(cdc, 10, 400, NULL);
        PolyBezierTo(cdc, b1 + 1, 3);
        printf("  PolyBezierTo from elsewhere: %08x\n", chash());
        SelectObject(cdc, dot);
        cclear();
        PolyBezier(cdc, b2, 7);
        printf("  dotted: %08x\n", chash());
    }

    printf("-- shapes far larger than the bitmap\n");
    SelectObject(cdc, red);
    SelectObject(cdc, green);
    {
        DWORD t0 = GetTickCount();
        static const POINT tri[] = {{-50000000, -40000000}, {60000000, 300}, {100, 90000000}};
        static const POINT tri2[] = {{-50000000, -80000000}, {60000000, 300}, {100, 90000000}};
        int ok;
        cclear();
        Rectangle(cdc, -100000000, 10, 100000000, 300);
        printf("  rectangle: %08x\n", chash());
        cclear();
        MoveToEx(cdc, -60000000, -20000000, NULL);
        LineTo(cdc, 60000000, 20000120);
        printf("  line: %08x\n", chash());
        cclear();
        ok = Polygon(cdc, tri, 3);
        printf("  polygon %d: %08x\n", ok, chash());
        cclear();
        SelectObject(cdc, dot);
        MoveToEx(cdc, -60000001, 50, NULL);
        LineTo(cdc, 60000000, 50);
        printf("  dotted line: %08x\n", chash());
        /* Windows leaves out a line 2^27 pixels long or longer, and a
           polygon as tall or wide. */
        cclear();
        SelectObject(cdc, red);
        MoveToEx(cdc, -100000000, 30, NULL);
        ok = LineTo(cdc, 100000000, 30);
        printf("  a line too long %d: %08x\n", ok, chash());
        ok = Polygon(cdc, tri2, 3);
        printf("  a polygon too tall %d: %08x\n", ok, chash());
        printf("  all quickly: %s\n", GetTickCount() - t0 < 5000 ? "yes" : "no");
    }

    SelectObject(cdc, GetStockObject(BLACK_PEN));
    SelectObject(cdc, GetStockObject(WHITE_BRUSH));
    SelectObject(cdc, old);
    DeleteObject(cb);
    DeleteDC(cdc);
    DeleteObject(red);
    DeleteObject(dot);
    DeleteObject(white);
    DeleteObject(green);
    DeleteObject(whiteb);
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

    curves();
    return 0;
}
