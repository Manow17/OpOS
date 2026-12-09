/* Drawing text into a 32-bit DIB section with OpOS's own fonts (loaded
   privately from the files next to the test): where TextOut and ExtTextOut
   put a string for each text alignment, the background they fill (opaque
   mode, ETO_OPAQUE, ETO_CLIPPED), the current position (TA_UPDATECP),
   explicit advances (lpDx, ETO_PDY), glyph indices, SetTextCharacterExtra
   and SetTextJustification, clipping by the clip region, the viewport
   origin, underlines and strikeouts, ANSI strings, return values.
   Only what does not depend on glyph shapes is printed: the rectangle of
   background pixels, whether ink fell outside the text's cell, the lines of
   underlines and strikeouts (drawn under spaces), and positions. */
// libs: gdi32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define W 240
#define H 100
static DWORD *bits;
static HDC dc;
static wchar_t dir[MAX_PATH];

#define WHITE 0x00FFFFFF
#define BK 0x00FF0000 /* RGB(255, 0, 0) in a DIB */

static void clear(void)
{
    for (int i = 0; i < W * H; i++)
        bits[i] = WHITE;
}

/* The rectangles holding background pixels and holding anything at all. */
static void report(const char *what, BOOL r)
{
    GdiFlush();
    int bl = W, bt = H, br = -1, bb = -1, al = W, at = H, ar = -1, ab = -1;
    for (int y = 0; y < H; y++)
        for (int x = 0; x < W; x++) {
            DWORD p = bits[y * W + x];
            if (p == WHITE)
                continue;
            if (x < al) al = x;
            if (x > ar) ar = x;
            if (y < at) at = y;
            if (y > ab) ab = y;
            if (p == BK) {
                if (x < bl) bl = x;
                if (x > br) br = x;
                if (y < bt) bt = y;
                if (y > bb) bb = y;
            }
        }
    printf("%-34s ret %d", what, r);
    if (br < 0)
        printf(" bk none");
    else
        printf(" bk %d,%d-%d,%d", bl, bt, br + 1, bb + 1);
    if (ar < 0)
        printf(" all none\n");
    else
        printf(" all %d,%d-%d,%d\n", al, at, ar + 1, ab + 1);
}

/* With a transparent background: the background pixels, and whether all
   the ink lies inside [l, r) x [t, b). */
static void inside(const char *what, BOOL ret, int l, int t, int r, int b)
{
    GdiFlush();
    int bl = W, bt = H, br = -1, bb = -1, ink = 0, out = 0;
    for (int y = 0; y < H; y++)
        for (int x = 0; x < W; x++) {
            DWORD p = bits[y * W + x];
            if (p == WHITE)
                continue;
            if (p == BK) {
                if (x < bl) bl = x;
                if (x > br) br = x;
                if (y < bt) bt = y;
                if (y > bb) bb = y;
                continue;
            }
            ink = 1;
            if (x < l || x >= r || y < t || y >= b)
                out = 1;
        }
    printf("%-34s ret %d", what, ret);
    if (br < 0)
        printf(" bk none");
    else
        printf(" bk %d,%d-%d,%d", bl, bt, br + 1, bb + 1);
    printf(" ink %s\n", !ink ? "none" : out ? "outside" : "inside");
}

/* Rows of the picture between x0 and x1 that hold ink, as runs; with
   `full`, only rows whose ink is one run of at least `full` pixels. */
static void lines(const char *what, int x0, int x1, int full)
{
    GdiFlush();
    printf("%s:", what);
    for (int y = 0; y < H; y++) {
        int first = -1, last = -1, n = 0;
        for (int x = x0; x < x1; x++)
            if (bits[y * W + x] != WHITE) {
                if (first < 0)
                    first = x;
                last = x;
                n++;
            }
        if (n && (!full || (n == last + 1 - first && n >= full)))
            printf(" y%d:%d-%d(%d)", y, first, last + 1, n);
    }
    printf("\n");
}

static HFONT make(const wchar_t *face, int h, int weight, int italic, int under, int strike)
{
    LOGFONTW lf = {0};
    lf.lfHeight = h;
    lf.lfWeight = weight;
    lf.lfItalic = (BYTE)italic;
    lf.lfUnderline = (BYTE)under;
    lf.lfStrikeOut = (BYTE)strike;
    lf.lfQuality = NONANTIALIASED_QUALITY;
    wcscpy(lf.lfFaceName, face);
    return CreateFontIndirectW(&lf);
}

static void opaque(void)
{
    SetBkMode(dc, OPAQUE);
    SetBkColor(dc, RGB(255, 0, 0));
    SetTextColor(dc, RGB(0, 0, 0));
}

int main(void)
{
    GetModuleFileNameW(NULL, dir, MAX_PATH);
    wchar_t *slash = wcsrchr(dir, L'\\');
    if (slash)
        slash[1] = 0;
    const wchar_t *files[] = {L"OpSans-Regular.ttf", L"OpSans-Bold.ttf", L"OpMono-Regular.ttf"};
    for (int i = 0; i < 3; i++) {
        wchar_t p[MAX_PATH];
        wcscpy(p, dir);
        wcscat(p, files[i]);
        AddFontResourceExW(p, FR_PRIVATE, 0);
    }

    BITMAPINFO bi = {0};
    bi.bmiHeader.biSize = sizeof bi.bmiHeader;
    bi.bmiHeader.biWidth = W;
    bi.bmiHeader.biHeight = -H;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    dc = CreateCompatibleDC(NULL);
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, (void **)&bits, NULL, 0);
    SelectObject(dc, bmp);
    HFONT f16 = make(L"Op Sans", -16, 400, 0, 0, 0);
    HGDIOBJ old = SelectObject(dc, f16);
    TEXTMETRICW tm;
    GetTextMetricsW(dc, &tm);
    SIZE sz;
    GetTextExtentPoint32W(dc, L"Hello", 5, &sz);
    printf("Hello: %ld x %ld, ascent %ld\n", sz.cx, sz.cy, tm.tmAscent);

    /* Alignments, opaque. */
    static const struct {
        UINT a;
        const char *name;
    } aligns[] = {{TA_LEFT | TA_TOP, "left top"},         {TA_CENTER | TA_TOP, "center top"},
                  {TA_RIGHT | TA_TOP, "right top"},       {TA_LEFT | TA_BASELINE, "left baseline"},
                  {TA_CENTER | TA_BASELINE, "center baseline"}, {TA_RIGHT | TA_BASELINE, "right baseline"},
                  {TA_LEFT | TA_BOTTOM, "left bottom"},   {TA_CENTER | TA_BOTTOM, "center bottom"},
                  {TA_RIGHT | TA_BOTTOM, "right bottom"}};
    opaque();
    for (int i = 0; i < 9; i++) {
        clear();
        UINT prev = SetTextAlign(dc, aligns[i].a);
        BOOL r = TextOutW(dc, 120, 50, L"Hello", 5);
        char what[64];
        sprintf(what, "%s (was %u)", aligns[i].name, prev);
        report(what, r);
    }
    /* An odd width centred. */
    clear();
    SetTextAlign(dc, TA_CENTER | TA_TOP);
    GetTextExtentPoint32W(dc, L"Hell", 4, &sz);
    printf("Hell: %ld\n", sz.cx);
    report("center top, Hell", TextOutW(dc, 120, 50, L"Hell", 4));
    SetTextAlign(dc, TA_LEFT | TA_TOP);

    /* Transparent: ink only, inside the cell. */
    SetBkMode(dc, TRANSPARENT);
    clear();
    inside("transparent", TextOutW(dc, 10, 10, L"Hello", 5), 10, 10, 47, 29);
    opaque();

    /* The current position. */
    MoveToEx(dc, 10, 20, NULL);
    SetTextAlign(dc, TA_UPDATECP);
    clear();
    BOOL r = TextOutW(dc, 999, 999, L"Hi", 2);
    POINT cp;
    GetCurrentPositionEx(dc, &cp);
    report("updatecp left", r);
    printf("  cp %ld,%ld\n", cp.x, cp.y);
    clear();
    r = TextOutW(dc, 0, 0, L"Hi", 2);
    GetCurrentPositionEx(dc, &cp);
    report("updatecp left again", r);
    printf("  cp %ld,%ld\n", cp.x, cp.y);
    SetTextAlign(dc, TA_UPDATECP | TA_RIGHT);
    clear();
    r = TextOutW(dc, 0, 0, L"Hi", 2);
    GetCurrentPositionEx(dc, &cp);
    report("updatecp right", r);
    printf("  cp %ld,%ld\n", cp.x, cp.y);
    SetTextAlign(dc, TA_UPDATECP | TA_CENTER | TA_BASELINE);
    clear();
    r = TextOutW(dc, 0, 0, L"Hi", 2);
    GetCurrentPositionEx(dc, &cp);
    report("updatecp center baseline", r);
    printf("  cp %ld,%ld\n", cp.x, cp.y);
    SetTextAlign(dc, TA_UPDATECP);
    int dx3[3] = {20, 30, 40};
    clear();
    r = ExtTextOutW(dc, 0, 0, 0, NULL, L"abc", 3, dx3);
    GetCurrentPositionEx(dc, &cp);
    report("updatecp lpDx", r);
    printf("  cp %ld,%ld\n", cp.x, cp.y);
    SetTextAlign(dc, TA_LEFT | TA_TOP);

    /* ExtTextOut's rectangle. */
    RECT rc = {20, 20, 60, 40};
    clear();
    report("eto opaque", ExtTextOutW(dc, 30, 30, ETO_OPAQUE, &rc, L"Hello", 5, NULL));
    clear();
    report("eto clipped", ExtTextOutW(dc, 30, 30, ETO_CLIPPED, &rc, L"Hello", 5, NULL));
    clear();
    report("eto opaque clipped", ExtTextOutW(dc, 30, 30, ETO_OPAQUE | ETO_CLIPPED, &rc, L"Hello", 5, NULL));
    SetBkMode(dc, TRANSPARENT);
    clear();
    inside("eto opaque, transparent", ExtTextOutW(dc, 30, 30, ETO_OPAQUE, &rc, L"Hello", 5, NULL), 30, 30, 67, 49);
    clear();
    inside("eto clipped, transparent", ExtTextOutW(dc, 30, 30, ETO_CLIPPED, &rc, L"Hello", 5, NULL), 30, 30, 60, 40);
    opaque();
    clear();
    report("eto opaque, no text", ExtTextOutW(dc, 0, 0, ETO_OPAQUE, &rc, NULL, 0, NULL));
    clear();
    report("eto opaque, empty string", ExtTextOutW(dc, 0, 0, ETO_OPAQUE, &rc, L"", 0, NULL));
    clear();
    report("no text at all", ExtTextOutW(dc, 0, 0, 0, NULL, NULL, 0, NULL));
    clear();
    report("textout count 0", TextOutW(dc, 10, 10, L"Hello", 0));
    clear();
    SetLastError(0);
    r = TextOutW(dc, 10, 10, L"Hello", -1);
    printf("textout count -1: %d error %lu\n", r, GetLastError());
    clear();
    RECT bad = {60, 40, 20, 20};
    report("eto opaque, inverted rect", ExtTextOutW(dc, 30, 30, ETO_OPAQUE, &bad, L"Hi", 2, NULL));
    clear();
    report("eto clipped, inverted rect", ExtTextOutW(dc, 30, 30, ETO_CLIPPED, &bad, L"Hi", 2, NULL));
    clear();
    report("eto null rect, opaque flag", ExtTextOutW(dc, 30, 30, ETO_OPAQUE, NULL, L"Hi", 2, NULL));

    /* Advances. */
    int dx[5] = {20, 0, 15, -5, 30};
    clear();
    report("lpDx", ExtTextOutW(dc, 30, 30, 0, NULL, L"Hello", 5, dx));
    int pdy[10] = {20, 5, 15, -3, 10, 0, 12, 8, 30, 0};
    printf("lpDx pdy: %d\n", ExtTextOutW(dc, 30, 30, ETO_PDY, NULL, L"Hello", 5, pdy));
    WORD gi[5];
    DWORD n = GetGlyphIndicesW(dc, L"Hello", 5, gi, 0);
    printf("glyph indices %lu: %u %u %u %u %u\n", n, gi[0], gi[1], gi[2], gi[3], gi[4]);
    clear();
    report("glyph indices", ExtTextOutW(dc, 30, 30, ETO_GLYPH_INDEX, NULL, (LPCWSTR)gi, 5, NULL));
    WORD gm[3];
    n = GetGlyphIndicesW(dc, L"a\x4e00z", 3, gm, GGI_MARK_NONEXISTING_GLYPHS);
    printf("marked %lu: %u %u %u\n", n, gm[0], gm[1], gm[2]);
    n = GetGlyphIndicesW(dc, L"a\x4e00z", 3, gm, 0);
    printf("unmarked %lu: %u %u %u\n", n, gm[0], gm[1], gm[2]);

    /* Extra spacing. */
    int prev = SetTextCharacterExtra(dc, 3);
    GetTextExtentPoint32W(dc, L"Hello", 5, &sz);
    printf("char extra (was %d): extent %ld, get %d\n", prev, sz.cx, GetTextCharacterExtra(dc));
    clear();
    report("char extra", TextOutW(dc, 30, 30, L"Hello", 5));
    clear();
    report("char extra, lpDx", ExtTextOutW(dc, 30, 30, 0, NULL, L"Hello", 5, dx));
    SetTextCharacterExtra(dc, -2);
    GetTextExtentPoint32W(dc, L"Hello", 5, &sz);
    printf("char extra -2: extent %ld\n", sz.cx);
    SetTextCharacterExtra(dc, 0);
    r = SetTextJustification(dc, 10, 2);
    GetTextExtentPoint32W(dc, L"a b c", 5, &sz);
    printf("justification %d: extent %ld\n", r, sz.cx);
    clear();
    report("justification", TextOutW(dc, 30, 30, L"a b c", 5));
    clear();
    report("justification again", TextOutW(dc, 30, 30, L"a b c", 5));
    SetTextJustification(dc, 0, 0);
    GetTextExtentPoint32W(dc, L"a b c", 5, &sz);
    printf("no justification: extent %ld\n", sz.cx);

    /* Clipping. */
    HRGN clip = CreateRectRgn(40, 0, 70, 100);
    SelectClipRgn(dc, clip);
    clear();
    report("clip region", TextOutW(dc, 30, 30, L"Hello", 5));
    clear();
    report("clip region, eto opaque", ExtTextOutW(dc, 30, 30, ETO_OPAQUE, &rc, L"Hello", 5, NULL));
    SelectClipRgn(dc, NULL);
    DeleteObject(clip);
    SetViewportOrgEx(dc, 7, 3, NULL);
    clear();
    report("viewport origin", TextOutW(dc, 30, 30, L"Hello", 5));
    clear();
    report("viewport origin, eto", ExtTextOutW(dc, 30, 30, ETO_OPAQUE, &rc, L"Hello", 5, NULL));
    SetViewportOrgEx(dc, 0, 0, NULL);
    clear();
    report("off the left", TextOutW(dc, -20, 30, L"Hello", 5));
    clear();
    report("off the bottom", TextOutW(dc, 30, 90, L"Hello", 5));

    /* ANSI. */
    GetTextExtentPoint32A(dc, "Caf\xe9 \x80", 6, &sz);
    SIZE szw;
    GetTextExtentPoint32W(dc, L"Caf\xe9 \x20ac", 6, &szw);
    printf("ansi extent %ld, wide %ld\n", sz.cx, szw.cx);
    clear();
    report("ansi", TextOutA(dc, 30, 30, "Caf\xe9 \x80", 6));
    clear();
    report("ansi eto", ExtTextOutA(dc, 30, 30, ETO_OPAQUE, &rc, "Caf\xe9", 4, NULL));

    /* Underlines and strikeouts, under spaces. */
    SetBkMode(dc, TRANSPARENT);
    static const struct {
        const wchar_t *face;
        int h, weight;
    } us[] = {{L"Op Sans", -11, 400}, {L"Op Sans", -12, 400}, {L"Op Sans", -16, 400}, {L"Op Sans", -16, 700}, {L"Op Sans", -16, 600},
              {L"Op Sans", -21, 400}, {L"Op Sans", -33, 400}, {L"Op Sans", -33, 700}, {L"Op Sans", 20, 400},  {L"Op Mono", -16, 400},
              {L"Op Sans", -64, 400}, {L"Op Sans", -6, 400}};
    for (int i = 0; i < (int)(sizeof us / sizeof us[0]); i++) {
        for (int k = 1; k <= 3; k++) {
            HFONT u = make(us[i].face, us[i].h, us[i].weight, 0, k & 1, k >> 1);
            SelectObject(dc, u);
            clear();
            r = TextOutW(dc, 10, 5, L"    ", 4);
            GetTextExtentPoint32W(dc, L"    ", 4, &sz);
            char what[80];
            sprintf(what, "%ls %d %d %s ext %ld ret %d", us[i].face, us[i].h, us[i].weight, k == 1 ? "under" : k == 2 ? "strike" : "both",
                    sz.cx, r);
            lines(what, 0, W, 0);
            SelectObject(dc, f16);
            DeleteObject(u);
        }
    }
    /* An underline under letters, and with lpDx. */
    HFONT u = make(L"Op Sans", -16, 400, 0, 1, 0);
    SelectObject(dc, u);
    clear();
    TextOutW(dc, 10, 5, L"Hello", 5);
    lines("underlined Hello, full rows", 0, W, 20);
    clear();
    ExtTextOutW(dc, 10, 5, 0, NULL, L"    ", 4, dx);
    lines("underline with lpDx", 0, W, 0);
    SetTextAlign(dc, TA_RIGHT | TA_BASELINE);
    clear();
    TextOutW(dc, 100, 40, L"    ", 4);
    lines("underline right baseline", 0, W, 0);
    SetTextAlign(dc, TA_LEFT | TA_TOP);
    opaque();
    clear();
    report("underlined, opaque", TextOutW(dc, 10, 5, L"    ", 4));
    SelectObject(dc, old);
    DeleteObject(u);
    DeleteObject(f16);
    DeleteDC(dc);
    DeleteObject(bmp);
    return 0;
}
