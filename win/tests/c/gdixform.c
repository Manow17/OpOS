/* A DC's coordinates: map modes, window and viewport, SetWorldTransform
   and its kin, LPtoDP and DPtoLP there and back, and what lines, figures,
   fills, blits, clipping and text do under a scale, a mirror and a quarter
   turn. Only memory DCs; the fonts are OpOS's own, loaded privately from
   the files next to the test, and of text only what does not depend on
   glyph shapes is printed. */
// libs: gdi32 user32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define W 48
#define H 24

static DWORD *bits;
static HDC dc;

static HDC canvas(int w, int h, DWORD **out)
{
    BITMAPINFO info;
    HDC c = CreateCompatibleDC(NULL);
    memset(&info, 0, sizeof info);
    info.bmiHeader.biSize = sizeof info.bmiHeader;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    SelectObject(c, CreateDIBSection(c, &info, DIB_RGB_COLORS, (void **)out, NULL, 0));
    return c;
}

static void clear(void)
{
    for (int i = 0; i < W * H; i++)
        bits[i] = 0xFFFFFF;
}

/* The picture: a character for each pixel, the rows that hold any. */
static void show(const char *what, int ok)
{
    int top = H, bottom = -1;
    GdiFlush();
    for (int i = 0; i < W * H; i++)
        if (bits[i] != 0xFFFFFF) {
            if (i / W < top)
                top = i / W;
            bottom = i / W;
        }
    printf("%s: %d rows %d to %d\n", what, ok, top, bottom);
    for (int y = top; y <= bottom; y++) {
        char line[W + 1];
        for (int x = 0; x < W; x++) {
            DWORD p = bits[y * W + x];
            line[x] = p == 0xFFFFFF ? '.' : p == 0 ? '#' : p < 64 ? (char)('A' + p % 26) : 'o';
        }
        line[W] = 0;
        printf("  %s\n", line);
    }
    clear();
}

static void world(float a, float b, float c, float d, float x, float y)
{
    XFORM m;
    m.eM11 = a, m.eM12 = b, m.eM21 = c, m.eM22 = d, m.eDx = x, m.eDy = y;
    SetGraphicsMode(dc, GM_ADVANCED);
    if (!SetWorldTransform(dc, &m))
        printf("SetWorldTransform failed\n");
}

static void plain(void)
{
    ModifyWorldTransform(dc, NULL, MWT_IDENTITY);
    SetGraphicsMode(dc, GM_COMPATIBLE);
    SetMapMode(dc, MM_TEXT);
    SetWindowOrgEx(dc, 0, 0, NULL);
    SetViewportOrgEx(dc, 0, 0, NULL);
}

static void transform(const char *what, int ok)
{
    DWORD e = GetLastError();
    XFORM x;
    int got = GetWorldTransform(dc, &x);
    printf("%s: %d error %lu, %d: %g %g %g %g %g %g\n", what, ok, e, got, x.eM11, x.eM12, x.eM21, x.eM22, x.eDx, x.eDy);
    SetLastError(0);
}

static void world_transforms(void)
{
    XFORM x = {2, 0, 0, 3, 5, 7}, m = {1, 2, 3, 4, 5, 6}, flat = {1, 2, 2, 4, 0, 0}, r;
    int k;
    SetLastError(0);
    transform("compatible", SetWorldTransform(dc, &x));
    transform("mode 3", SetGraphicsMode(dc, 3));
    transform("advanced", SetGraphicsMode(dc, GM_ADVANCED));
    transform("set", SetWorldTransform(dc, &x));
    transform("left", ModifyWorldTransform(dc, &m, MWT_LEFTMULTIPLY));
    transform("right", ModifyWorldTransform(dc, &m, MWT_RIGHTMULTIPLY));
    transform("none", SetWorldTransform(dc, NULL));
    transform("flat", SetWorldTransform(dc, &flat));
    transform("mode 9", ModifyWorldTransform(dc, &m, 9));
    transform("no DC", SetWorldTransform(NULL, &m));
    k = SaveDC(dc);
    transform("identity", ModifyWorldTransform(dc, NULL, MWT_IDENTITY));
    transform("restored", RestoreDC(dc, k));
    transform("back to compatible", SetGraphicsMode(dc, GM_COMPATIBLE));
    SetGraphicsMode(dc, GM_ADVANCED);
    k = CombineTransform(&r, &x, &m);
    printf("CombineTransform %d: %g %g %g %g %g %g\n", k, r.eM11, r.eM12, r.eM21, r.eM22, r.eDx, r.eDy);
    plain();
}

static void points(const char *what)
{
    static const POINT in[6] = {{0, 0}, {1, 1}, {-1, -1}, {7, -13}, {100, 1000}, {-333, 77}};
    POINT p[6];
    int ok;
    memcpy(p, in, sizeof p);
    ok = LPtoDP(dc, p, 6);
    printf("%s: %d", what, ok);
    for (int i = 0; i < 6; i++)
        printf(" %ld,%ld", p[i].x, p[i].y);
    memcpy(p, in, sizeof p);
    ok = DPtoLP(dc, p, 6);
    printf(" back %d", ok);
    for (int i = 0; i < 6; i++)
        printf(" %ld,%ld", p[i].x, p[i].y);
    printf("\n");
}

static void extents(const char *what, int ok)
{
    SIZE w, v;
    GetWindowExtEx(dc, &w);
    GetViewportExtEx(dc, &v);
    printf("%s: %d mode %d window %ld,%ld viewport %ld,%ld\n", what, ok, GetMapMode(dc), w.cx, w.cy, v.cx, v.cy);
}

/* The metric modes depend on the screen: whether they fit its size. */
static void metric(int mode, int per_metre)
{
    HDC screen = GetDC(NULL);
    int mm = GetDeviceCaps(screen, HORZSIZE), px = GetDeviceCaps(screen, HORZRES);
    SIZE w, v;
    ReleaseDC(NULL, screen);
    SetMapMode(dc, mode);
    GetWindowExtEx(dc, &w);
    GetViewportExtEx(dc, &v);
    printf("mode %d: window %d viewport %d down %d\n", mode, w.cx == MulDiv(mm, per_metre, 25400), v.cx == px, v.cy < 0);
}

static void map_modes(void)
{
    SIZE old;
    int ok;
    extents("text", 1);
    extents("mode 0", SetMapMode(dc, 0));
    extents("mode 9", SetMapMode(dc, 9));
    extents("text keeps its extents", SetWindowExtEx(dc, 5, 5, NULL) + SetViewportExtEx(dc, 5, 5, NULL));
    metric(MM_LOMETRIC, 254000);
    metric(MM_HIMETRIC, 2540000);
    metric(MM_LOENGLISH, 100000);
    metric(MM_HIENGLISH, 1000000);
    metric(MM_TWIPS, 1440000);
    SetMapMode(dc, MM_TEXT);
    extents("anisotropic", SetMapMode(dc, MM_ANISOTROPIC));
    extents("window", SetWindowExtEx(dc, 100, 50, NULL));
    extents("viewport", SetViewportExtEx(dc, 300, -75, NULL));
    points("points");
    SetViewportOrgEx(dc, 10, 20, NULL);
    SetWindowOrgEx(dc, 3, -4, NULL);
    points("moved points");
    ok = ScaleWindowExtEx(dc, 7, 3, -1, 2, &old);
    printf("old %ld,%ld ", old.cx, old.cy);
    extents("scaled window", ok);
    extents("scaled viewport", ScaleViewportExtEx(dc, 1, 2, 5, 4, NULL));
    extents("by nothing", ScaleViewportExtEx(dc, 1, 0, 5, 4, NULL));
    extents("no viewport", SetViewportExtEx(dc, 0, 5, NULL));
    points("scaled points");
    SetMapMode(dc, MM_ISOTROPIC);
    SetWindowExtEx(dc, 1000, 1000, NULL);
    extents("isotropic", SetViewportExtEx(dc, 64, 32, NULL));
    extents("isotropic viewport", SetViewportExtEx(dc, -64, 33, NULL));
    extents("isotropic window", SetWindowExtEx(dc, 3, 7, NULL));
    extents("isotropic window", SetWindowExtEx(dc, -7, 3, NULL));
    extents("isotropic scaled", ScaleViewportExtEx(dc, 7, 3, 7, 3, NULL));
    plain();
    world(1.5f, 0, 0, 2, 4.25f, -3);
    points("world");
    world(0, 1, -1, 0, 9, 0);
    points("quarter turn");
    world(1.5f, 0.5f, -0.25f, 2, 3, 4);
    SetMapMode(dc, MM_ANISOTROPIC);
    SetWindowExtEx(dc, 2, 2, NULL);
    SetViewportExtEx(dc, 3, 5, NULL);
    SetViewportOrgEx(dc, 1, 2, NULL);
    points("world and page");
    plain();
}

/* Lines, figures, fills and blits under the transform set. */
static void drawings(const char *name)
{
    char what[80];
    HPEN wide = CreatePen(PS_SOLID, 2, 0), thin = CreatePen(PS_SOLID, 0, 0);
    HBRUSH brush = CreateSolidBrush(RGB(200, 200, 200));
    RECT r = {2, 2, 8, 6}, box;
    POINT zigzag[4] = {{1, 1}, {9, 3}, {4, 8}, {10, 8}};
    DWORD *from;
    HDC src = canvas(8, 4, &from);
    HRGN region = CreateRectRgn(2, 2, 6, 5);
    int ok;
    for (int i = 0; i < 32; i++)
        from[i] = (DWORD)i + 1;
#define CASE(title, call)                    \
    do {                                     \
        ok = call;                           \
        sprintf(what, "%s %s", name, title); \
        show(what, ok);                      \
    } while (0)
    SelectObject(dc, brush);
    SelectObject(dc, thin);
    CASE("rectangle", Rectangle(dc, 2, 2, 8, 6));
    CASE("lines", Polyline(dc, zigzag, 4));
    CASE("polygon", Polygon(dc, zigzag, 4));
    SelectObject(dc, wide);
    if (strcmp(name, "stretched")) /* Windows's pen is an ellipse there. */
        CASE("wide line", MoveToEx(dc, 2, 3, NULL) && LineTo(dc, 9, 3));
    SelectObject(dc, GetStockObject(NULL_PEN));
    CASE("rectangle without a pen", Rectangle(dc, 2, 2, 8, 6));
    CASE("fill", FillRect(dc, &r, (HBRUSH)GetStockObject(BLACK_BRUSH)));
    CASE("PatBlt", PatBlt(dc, 3, 2, 5, 3, BLACKNESS));
    CASE("region", FillRgn(dc, region, brush));
    CASE("BitBlt", BitBlt(dc, 2, 1, 8, 4, src, 0, 0, SRCCOPY));
    CASE("StretchBlt", StretchBlt(dc, 2, 1, 6, 6, src, 1, 0, 6, 3, SRCCOPY));
    CASE("pixel", SetPixelV(dc, 3, 3, 0));
    SaveDC(dc);
    CASE("clipped", IntersectClipRect(dc, 3, 2, 7, 5) && PatBlt(dc, 0, 0, 40, 40, BLACKNESS));
    ok = GetClipBox(dc, &box);
    printf("clip box %d: %ld %ld %ld %ld visible %d %d\n", ok != ERROR, box.left, box.top, box.right, box.bottom, PtVisible(dc, 4, 3), PtVisible(dc, 8, 3));
    RestoreDC(dc, -1);
#undef CASE
    SelectObject(dc, GetStockObject(WHITE_BRUSH));
    SelectObject(dc, GetStockObject(BLACK_PEN));
    DeleteObject(region);
    DeleteObject(brush);
    DeleteObject(wide);
    DeleteObject(thin);
    DeleteObject(GetCurrentObject(src, OBJ_BITMAP));
    DeleteDC(src);
}

/* The rectangle of pixels a string with an opaque background fills, and how
   it is measured. */
static void text(const char *name)
{
    static const wchar_t s[] = L"  ";
    static const int dx[2] = {5, 8};
    TEXTMETRICW m;
    SIZE z;
    POINT p;
    int w;
    GetTextMetricsW(dc, &m);
    GetTextExtentPoint32W(dc, L"Hello", 5, &z);
    GetCharWidth32W(dc, 'H', 'H', &w);
    printf("%s text: height %ld ascent %ld extent %ld,%ld width %d\n", name, m.tmHeight, m.tmAscent, z.cx, z.cy, w);
    SetTextAlign(dc, TA_UPDATECP);
    MoveToEx(dc, 2, 1, NULL);
    ExtTextOutW(dc, 0, 0, 0, NULL, s, 2, dx);
    GetCurrentPositionEx(dc, &p);
    printf("position %ld,%ld ", p.x, p.y);
    SetTextAlign(dc, TA_LEFT);
    show("spaces", 1);
    ExtTextOutW(dc, 2, 1, 0, NULL, s, 2, dx);
    show("again", 1);
}

int main(void)
{
    wchar_t path[MAX_PATH];
    HFONT font;
    GetModuleFileNameW(NULL, path, MAX_PATH);
    wcscpy(wcsrchr(path, L'\\') + 1, L"OpSans-Regular.ttf");
    AddFontResourceExW(path, FR_PRIVATE, 0);
    dc = canvas(W, H, &bits);
    font = CreateFontW(-8, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, NONANTIALIASED_QUALITY, 0, L"Op Sans");
    SelectObject(dc, font);
    SetBkColor(dc, RGB(0, 0, 255));
    clear();
    world_transforms();
    map_modes();
    SetGraphicsMode(dc, GM_ADVANCED);
    drawings("advanced");
    world(2, 0, 0, 2, 0, 0);
    drawings("doubled");
    text("doubled");
    world(-1, 0, 0, 1, 20, 0);
    drawings("mirrored");
    world(0, 1, -1, 0, 14, 0);
    drawings("turned");
    plain();
    SetMapMode(dc, MM_ANISOTROPIC);
    SetWindowExtEx(dc, 1, 1, NULL);
    SetViewportExtEx(dc, 3, 2, NULL);
    SetViewportOrgEx(dc, 1, 0, NULL);
    drawings("stretched");
    text("stretched");
    plain();
    return 0;
}
