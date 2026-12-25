/* DrawEdge and DrawState, drawn into a bitmap and shown as letters: which
   system colour each pixel has. */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define W 12
#define H 9
static HDC dc;
static DWORD *bits;

static char letter(DWORD p)
{
    static const struct { int index; char c; } names[] = {{COLOR_3DHIGHLIGHT, 'H'}, {COLOR_3DLIGHT, 'L'}, {COLOR_3DSHADOW, 'S'}, {COLOR_3DDKSHADOW, 'D'},
                                                         {COLOR_3DFACE, 'F'}, {COLOR_WINDOWFRAME, 'W'}};
    COLORREF c = RGB(p >> 16 & 255, p >> 8 & 255, p & 255);
    int i;
    if (c == RGB(1, 2, 3))
        return '.';
    if (!c)
        return 'k';
    if (c == RGB(255, 0, 0))
        return 'r';
    if (c == RGB(0, 0, 255))
        return 'b';
    for (i = 0; i < 6; i++)
        if (c == GetSysColor(names[i].index))
            return names[i].c;
    return '?';
}

static void clear(void)
{
    int i;
    GdiFlush();
    for (i = 0; i < W * H; i++)
        bits[i] = 0x010203;
}

static void show(void)
{
    int x, y;
    GdiFlush();
    for (y = 0; y < H; y++) {
        for (x = 0; x < W; x++)
            putchar(letter(bits[y * W + x] & 0xFFFFFF));
        putchar('\n');
    }
}

static void edge(UINT e, UINT f)
{
    RECT r = {1, 1, 11, 8};
    BOOL ok;
    clear();
    ok = DrawEdge(dc, &r, e, f);
    printf("edge %x flags %x: %d, %ld %ld %ld %ld\n", e, f, ok, r.left, r.top, r.right, r.bottom);
    show();
}

static BOOL CALLBACK draw(HDC d, LPARAM l, WPARAM w, int cx, int cy)
{
    RECT r = {0, 0, 3, 3};
    HBRUSH b = GetStockObject(BLACK_BRUSH);
    printf("  asked to draw: %ld %d, %d x %d\n", (long)l, (int)w, cx, cy);
    FillRect(d, &r, b);
    return TRUE;
}

static void state(const char *what, HBRUSH b, DRAWSTATEPROC p, LPARAM l, int cx, int cy, UINT f)
{
    BOOL ok;
    clear();
    ok = DrawStateW(dc, b, p, l, 7, 2, 1, cx, cy, f);
    printf("%s, flags %x: %d\n", what, f, ok);
    show();
}

int main(void)
{
    static const UINT edges[] = {EDGE_RAISED, EDGE_SUNKEN, EDGE_ETCHED, EDGE_BUMP, BDR_RAISEDOUTER, BDR_SUNKENOUTER, BDR_RAISEDINNER, BDR_SUNKENINNER, 0};
    static const UINT flags[] = {BF_RECT, BF_RECT | BF_SOFT, BF_RECT | BF_FLAT, BF_RECT | BF_MONO};
    static const UINT some[] = {BF_LEFT, BF_TOP, BF_RIGHT, BF_BOTTOM, BF_TOPLEFT, BF_BOTTOMRIGHT, BF_RECT | BF_MIDDLE, BF_RECT | BF_ADJUST, BF_RECT | BF_MIDDLE | BF_ADJUST | BF_FLAT,
                                BF_RECT | BF_MIDDLE | BF_MONO, BF_DIAGONAL_ENDTOPRIGHT, BF_DIAGONAL_ENDTOPLEFT, BF_DIAGONAL_ENDBOTTOMLEFT, BF_DIAGONAL_ENDBOTTOMRIGHT, 0};
    static const WORD mono[] = {0x60, 0xA0, 0xE0, 0x80};
    BITMAPINFO bi = {{sizeof bi.bmiHeader, W, -H, 1, 32}};
    HBITMAP image, marks;
    HDC d2;
    RECT r = {0, 0, 4, 3};
    HBRUSH blue = CreateSolidBrush(RGB(0, 0, 255)), red = CreateSolidBrush(RGB(255, 0, 0));
    int i, k;

    dc = CreateCompatibleDC(NULL);
    SelectObject(dc, CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&bits, NULL, 0));
    for (i = 0; i < 9; i++)
        for (k = 0; k < 4; k++)
            edge(edges[i], flags[k]);
    for (k = 0; k < 15; k++)
        edge(EDGE_RAISED, some[k]);

    image = CreateBitmap(4, 3, 1, 32, NULL);
    d2 = CreateCompatibleDC(NULL);
    SelectObject(d2, image);
    FillRect(d2, &r, red);
    r.left = r.top = 1;
    r.right = r.bottom = 2;
    FillRect(d2, &r, GetStockObject(WHITE_BRUSH));
    DeleteDC(d2);
    marks = CreateBitmap(4, 4, 1, 1, mono);
    state("bitmap", NULL, NULL, (LPARAM)image, 0, 0, DST_BITMAP);
    state("bitmap", NULL, NULL, (LPARAM)image, 0, 0, DST_BITMAP | DSS_DISABLED);
    state("bitmap", blue, NULL, (LPARAM)image, 0, 0, DST_BITMAP | DSS_MONO);
    state("bitmap", NULL, NULL, (LPARAM)image, 0, 0, DST_BITMAP | DSS_UNION);
    state("bitmap, a size", NULL, NULL, (LPARAM)image, 2, 2, DST_BITMAP);
    state("one colour", NULL, NULL, (LPARAM)marks, 0, 0, DST_BITMAP);
    state("one colour", NULL, NULL, (LPARAM)marks, 0, 0, DST_BITMAP | DSS_DISABLED);
    state("one colour", blue, NULL, (LPARAM)marks, 0, 0, DST_BITMAP | DSS_MONO);
    state("one colour", NULL, NULL, (LPARAM)marks, 0, 0, DST_BITMAP | DSS_RIGHT);
    state("own", NULL, draw, 42, 5, 4, DST_COMPLEX);
    state("own", NULL, draw, 42, 5, 4, DST_COMPLEX | DSS_DISABLED);
    state("own", blue, draw, 42, 5, 4, DST_COMPLEX | DSS_MONO);
    state("own", NULL, draw, 42, 5, 4, DST_COMPLEX | DSS_UNION);
    state("no bitmap", NULL, NULL, 0, 0, 0, DST_BITMAP);
    k = DrawStateW(dc, NULL, NULL, (LPARAM)L"text", 0, 0, 0, 0, 0, DST_TEXT);
    printf("text: %d", k);
    k = DrawStateA(dc, NULL, NULL, (LPARAM)"&text", 2, 0, 0, 0, 0, DST_PREFIXTEXT | DSS_DISABLED);
    printf(" %d", k);
    k = DrawStateW(dc, NULL, NULL, (LPARAM)L"", 0, 0, 0, 0, 0, DST_TEXT);
    printf(" none %d\n", k);
    return 0;
}
