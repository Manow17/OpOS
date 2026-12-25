/* Paths: what BeginPath to EndPath records (lines, curves, figures, arcs,
   text), FillPath, StrokePath, StrokeAndFillPath, SelectClipPath,
   PathToRegion, FlattenPath, WidenPath, the errors without a path, SaveDC;
   Arc, Pie and Chord drawn, joins and SetMiterLimit. Only memory DCs; the
   font is OpOS's own, loaded privately from the file next to the test. */
// libs: gdi32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define W 48
#define H 26

static DWORD *bits;
static HDC dc;

static void clear(void)
{
    GdiFlush();
    for (int i = 0; i < W * H; i++)
        bits[i] = 0xFFFFFF;
}

static void result(const char *what, int ok)
{
    printf("%s: %d error %lu\n", what, ok, GetLastError());
    SetLastError(0);
}

/* The picture: a character for each pixel, the rows that hold any. */
static void show(const char *what, int ok)
{
    result(what, ok);
    GdiFlush();
    for (int y = 0; y < H; y++) {
        char line[W + 1];
        int any = 0;
        for (int x = 0; x < W; x++) {
            DWORD p = bits[y * W + x];
            line[x] = p == 0xFFFFFF ? '.' : p == 0 ? '#' : 'o';
            any |= p != 0xFFFFFF;
        }
        line[W] = 0;
        if (any)
            printf("%3d %s\n", y, line);
    }
    clear();
}

/* The finished path. */
static void path(const char *what)
{
    static POINT p[200];
    static BYTE t[200];
    int n;
    result(what, EndPath(dc));
    n = GetPath(dc, p, t, 200);
    printf(" %d:", n);
    for (int i = 0; i < n; i++)
        printf(" %ld,%ld%s%s", p[i].x, p[i].y, (t[i] & 6) == PT_MOVETO ? "m" : (t[i] & 6) == PT_LINETO ? "l" : "b", t[i] & 1 ? "x" : "");
    printf("\n");
    AbortPath(dc);
}

static void errors(void)
{
    POINT p;
    BYTE t;
    float f = 0;
    result("EndPath", EndPath(dc));
    result("CloseFigure", CloseFigure(dc));
    result("FillPath", FillPath(dc));
    result("StrokePath", StrokePath(dc));
    result("StrokeAndFillPath", StrokeAndFillPath(dc));
    result("SelectClipPath", SelectClipPath(dc, RGN_COPY));
    result("PathToRegion", PathToRegion(dc) != NULL);
    result("FlattenPath", FlattenPath(dc));
    result("WidenPath", WidenPath(dc));
    result("GetPath", GetPath(dc, NULL, NULL, 0));
    result("AbortPath", AbortPath(dc));
    result("no DC", BeginPath(NULL));
    result("BeginPath", BeginPath(dc));
    result("again", BeginPath(dc));
    result("fill an open path", FillPath(dc));
    LineTo(dc, 9, 9);
    result("EndPath", EndPath(dc));
    result("EndPath", EndPath(dc));
    result("size", GetPath(dc, NULL, NULL, 0));
    result("too small", GetPath(dc, &p, &t, 1));
    result("clip mode 9", SelectClipPath(dc, 9));
    result("kept", GetPath(dc, NULL, NULL, 0));
    result("StrokePath", StrokePath(dc));
    result("gone", GetPath(dc, NULL, NULL, 0));
    BeginPath(dc);
    EndPath(dc);
    result("empty clip", SelectClipPath(dc, RGN_COPY));
    result("gone", GetPath(dc, NULL, NULL, 0));
    BeginPath(dc);
    EndPath(dc);
    result("empty region", PathToRegion(dc) != NULL);
    BeginPath(dc);
    EndPath(dc);
    result("empty fill", FillPath(dc));
    result("miter limit", GetMiterLimit(dc, &f));
    printf(" %g\n", f);
    result("set", SetMiterLimit(dc, 3.5f, &f));
    printf(" %g\n", f);
    result("too low", SetMiterLimit(dc, .5f, &f));
    GetMiterLimit(dc, &f);
    printf(" %g\n", f);
    SetMiterLimit(dc, 10, NULL);
    clear();
}

static void records(void)
{
    static const POINT three[] = {{1, 1}, {9, 3}, {4, 8}}, four[] = {{1, 1}, {9, 3}, {4, 8}, {7, 20}};
    POINT at;
    int k;
    BeginPath(dc);
    MoveToEx(dc, 2, 2, NULL);
    LineTo(dc, 20, 2);
    LineTo(dc, 20, 12);
    CloseFigure(dc);
    GetCurrentPositionEx(dc, &at);
    printf("at %ld %ld\n", at.x, at.y);
    LineTo(dc, 30, 20);
    path("lines");
    BeginPath(dc);
    LineTo(dc, 9, 9);
    Rectangle(dc, 2, 2, 5, 5);
    LineTo(dc, 1, 1);
    Polyline(dc, three, 3);
    LineTo(dc, 5, 1);
    PolylineTo(dc, three, 3);
    path("after figures");
    BeginPath(dc);
    MoveToEx(dc, 5, 5, NULL);
    MoveToEx(dc, 6, 6, NULL);
    LineTo(dc, 9, 9);
    MoveToEx(dc, 1, 1, NULL);
    path("moves");
    BeginPath(dc);
    Polygon(dc, three, 3);
    PolyBezier(dc, four, 4);
    PolyBezierTo(dc, four, 3);
    path("polygon and curves");
    BeginPath(dc);
    SetPixel(dc, 3, 3, 0);
    PatBlt(dc, 5, 3, 3, 2, BLACKNESS);
    path("not recorded");
    show("but drawn", 1);
    for (int way = AD_COUNTERCLOCKWISE; way <= AD_CLOCKWISE; way++) {
        SetArcDirection(dc, way);
        printf("way %d\n", way);
        BeginPath(dc);
        Rectangle(dc, 10, 8, 2, 2);
        path("rectangle");
        BeginPath(dc);
        Ellipse(dc, 2, 2, 20, 12);
        path("ellipse");
        BeginPath(dc);
        Ellipse(dc, -20, -12, -2, -2);
        path("negative");
        BeginPath(dc);
        RoundRect(dc, 2, 2, 30, 20, 8, 6);
        path("round rectangle");
        BeginPath(dc);
        RoundRect(dc, 2, 2, 30, 20, 0, 6);
        path("without corners");
        BeginPath(dc);
        Arc(dc, 2, 2, 32, 22, 40, 12, 17, 0);
        path("a quarter");
        BeginPath(dc);
        Arc(dc, 2, 2, 32, 22, 17, 0, 0, 12);
        path("from the top");
        BeginPath(dc);
        Arc(dc, 1, 1, 25, 25, 13, 13, 0, 13);
        path("from the middle");
        BeginPath(dc);
        Pie(dc, 3, 2, 43, 23, 10, 30, 60, 2);
        path("pie");
        BeginPath(dc);
        Chord(dc, 3, 2, 43, 23, 60, 20, 60, 20);
        path("chord");
    }
    SetArcDirection(dc, AD_COUNTERCLOCKWISE);
    SelectObject(dc, GetStockObject(NULL_PEN));
    BeginPath(dc);
    Ellipse(dc, 2, 2, 20, 12);
    Rectangle(dc, 2, 2, 20, 12);
    path("without a pen");
    SelectObject(dc, GetStockObject(BLACK_PEN));
    BeginPath(dc);
    MoveToEx(dc, 1, 1, NULL);
    LineTo(dc, 4, 4);
    SetViewportOrgEx(dc, 10, 5, NULL);
    LineTo(dc, 4, 4);
    path("origin moved");
    SetViewportOrgEx(dc, 0, 0, NULL);
    BeginPath(dc);
    LineTo(dc, 4, 4);
    k = SaveDC(dc);
    LineTo(dc, 5, 5);
    AbortPath(dc);
    RestoreDC(dc, k);
    LineTo(dc, 6, 6);
    path("saved");
    BeginPath(dc);
    Ellipse(dc, 2, 2, 20, 12);
    EndPath(dc);
    result("flatten", FlattenPath(dc));
    result("points", GetPath(dc, NULL, NULL, 0));
    AbortPath(dc);
}

static void text(void)
{
    LOGFONTW l;
    HFONT font;
    memset(&l, 0, sizeof l);
    printf("font %d\n", AddFontResourceExW(L"OpSans-Regular.ttf", FR_PRIVATE, NULL));
    l.lfHeight = -16;
    l.lfUnderline = 1;
    l.lfCharSet = DEFAULT_CHARSET;
    lstrcpyW(l.lfFaceName, L"Op Sans");
    font = CreateFontIndirectW(&l);
    SelectObject(dc, font);
    BeginPath(dc);
    TextOutW(dc, 2, 3, L"L", 1);
    path("opaque text");
    SetBkMode(dc, TRANSPARENT);
    BeginPath(dc);
    TextOutW(dc, 2, 3, L"LT ", 3);
    path("text");
    BeginPath(dc);
    MoveToEx(dc, 1, 1, NULL);
    LineTo(dc, 3, 3);
    ExtTextOutW(dc, 2, 3, 0, NULL, L"H", 1, NULL);
    LineTo(dc, 5, 3);
    path("text between lines");
    BeginPath(dc);
    TextOutW(dc, 2, 3, L"LTH", 3);
    EndPath(dc);
    SelectObject(dc, GetStockObject(LTGRAY_BRUSH));
    show("filled text", FillPath(dc));
    SelectObject(dc, GetStockObject(SYSTEM_FONT));
    DeleteObject(font);
    SetBkMode(dc, OPAQUE);
}

/* A star that crosses itself, and an open figure. */
static void star(void)
{
    static const POINT p[] = {{20, 1}, {30, 23}, {3, 9}, {37, 9}, {10, 23}};
    BeginPath(dc);
    Polygon(dc, p, 5);
    MoveToEx(dc, 40, 2, NULL);
    LineTo(dc, 46, 2);
    LineTo(dc, 46, 12);
    EndPath(dc);
}

static void drawing(void)
{
    static const POINT corner[] = {{8, 6}, {28, 6}, {14, 20}};
    LOGBRUSH black = {BS_SOLID, 0, 0};
    HRGN rgn;
    RECT box;
    HPEN pen;
    SelectObject(dc, GetStockObject(LTGRAY_BRUSH));
    SetPolyFillMode(dc, ALTERNATE);
    star();
    show("alternate", FillPath(dc));
    SetPolyFillMode(dc, WINDING);
    star();
    show("winding", FillPath(dc));
    star();
    show("stroke", StrokePath(dc));
    star();
    show("both", StrokeAndFillPath(dc));
    star();
    rgn = PathToRegion(dc);
    result("region", GetRgnBox(rgn, &box));
    printf(" %ld %ld %ld %ld\n", box.left, box.top, box.right, box.bottom);
    show("painted", PaintRgn(dc, rgn));
    DeleteObject(rgn);
    star();
    result("clip", SelectClipPath(dc, RGN_COPY));
    BeginPath(dc);
    Ellipse(dc, 8, 4, 34, 18);
    EndPath(dc);
    result("and", SelectClipPath(dc, RGN_AND));
    show("clipped", PatBlt(dc, 0, 0, W, H, BLACKNESS));
    SelectClipRgn(dc, NULL);
    show("arc", Arc(dc, 2, 2, 32, 22, 40, 0, 0, 0));
    show("pie", Pie(dc, 2, 2, 32, 22, 40, 0, 0, 0));
    show("chord", Chord(dc, 2, 2, 32, 22, 40, 0, 0, 0));
    show("large pie", Pie(dc, 2, 2, 42, 22, 0, 0, 40, 0));
    SetArcDirection(dc, AD_CLOCKWISE);
    show("the other way", Pie(dc, 2, 2, 42, 22, 0, 0, 40, 0));
    SetArcDirection(dc, AD_COUNTERCLOCKWISE);
    result("no DC", Arc(NULL, 2, 2, 32, 22, 40, 0, 0, 0));
    SelectObject(dc, GetStockObject(NULL_PEN));
    show("pie without a pen", Pie(dc, 2, 2, 32, 22, 0, 0, 40, 0));
    /* Joins: a right angle (exact on every side), and the tip a limit
       cuts off. */
    pen = ExtCreatePen(PS_GEOMETRIC | PS_ENDCAP_FLAT | PS_JOIN_MITER, 6, &black, 0, NULL);
    SelectObject(dc, pen);
    BeginPath(dc);
    MoveToEx(dc, 6, 6, NULL);
    LineTo(dc, 30, 6);
    LineTo(dc, 30, 20);
    EndPath(dc);
    show("miter", StrokePath(dc));
    Polyline(dc, corner, 3);
    printf("tip %d\n", GetPixel(dc, 33, 4) == 0);
    clear();
    SetMiterLimit(dc, 1.5f, NULL);
    Polyline(dc, corner, 3);
    printf("cut off %d\n", GetPixel(dc, 33, 4) != 0);
    clear();
    SetMiterLimit(dc, 10, NULL);
    BeginPath(dc);
    MoveToEx(dc, 6, 8, NULL);
    LineTo(dc, 30, 8);
    EndPath(dc);
    result("widen", WidenPath(dc));
    show("filled", FillPath(dc));
    SelectObject(dc, ExtCreatePen(PS_COSMETIC, 1, &black, 0, NULL));
    BeginPath(dc);
    LineTo(dc, 30, 8);
    EndPath(dc);
    result("widen, cosmetic", WidenPath(dc));
    result("kept", GetPath(dc, NULL, NULL, 0));
    AbortPath(dc);
    DeleteObject(SelectObject(dc, GetStockObject(BLACK_PEN)));
    DeleteObject(pen);
}

int main(void)
{
    BITMAPINFO info;
    memset(&info, 0, sizeof info);
    info.bmiHeader.biSize = sizeof info.bmiHeader;
    info.bmiHeader.biWidth = W;
    info.bmiHeader.biHeight = -H;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    dc = CreateCompatibleDC(NULL);
    SelectObject(dc, CreateDIBSection(dc, &info, DIB_RGB_COLORS, (void **)&bits, NULL, 0));
    clear();
    SetLastError(0);
    errors();
    records();
    text();
    drawing();
    return 0;
}
