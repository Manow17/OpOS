/* Rarer functions of gdi32: outline text metrics, float widths, the
   characters of a font, placement, glyph outlines and boxes, character sets,
   nearest colours, palettes, printing on a DC that cannot and metafile
   handles that are none. The fonts are OpOS's own, loaded privately from the
   files next to the test. */
// libs: gdi32
#include <windows.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>

static HDC dc;
static union { OUTLINETEXTMETRICW m; GLYPHSET set; BYTE bytes[8192]; DWORD words[2048]; } room;

static void result(const char *what, long long r)
{
    DWORD e = GetLastError();
    printf("%s: %lld error %lu\n", what, r, e);
    SetLastError(0);
}

static void font(int height, int weight, int italic)
{
    HFONT f = CreateFontW(height, 0, 0, 0, weight, italic, 0, 0, DEFAULT_CHARSET, 0, 0, ANTIALIASED_QUALITY, 0, L"Op Sans");
    DeleteObject(SelectObject(dc, f));
    printf("font %d %d %d\n", height, weight, italic);
}

static void numbers(const char *what, const void *p, int n)
{
    printf(" %s", what);
    for (int i = 0; i < n; i++)
        printf(" %d", ((const int *)p)[i]);
    printf("\n");
}

static void outline_metrics(void)
{
    const OUTLINETEXTMETRICW *m = &room.m;
    const size_t names[4] = {(size_t)&m->otmpFamilyName, (size_t)&m->otmpFaceName, (size_t)&m->otmpStyleName, (size_t)&m->otmpFullName};
    UINT size = GetOutlineTextMetricsW(dc, 0, NULL);
    result("size", size);
    memset(&room, 0xCC, sizeof room);
    result("filled", GetOutlineTextMetricsW(dc, sizeof room, &room.m));
    printf(" size %u panose", m->otmSize);
    for (int i = 0; i < 10; i++)
        printf(" %d", ((const BYTE *)&m->otmPanoseNumber)[i]);
    printf("\n");
    numbers("text", &m->otmTextMetrics, 11);
    numbers("selection to gap", &m->otmfsSelection, 9);
    numbers("box", &m->otmrcFontBox, 4);
    numbers("mac", &m->otmMacAscent, 4);
    numbers("sub and superscript", &m->otmptSubscriptSize, 8);
    numbers("lines", &m->otmsStrikeoutSize, 4);
    for (int i = 0; i < 4; i++) {
        size_t at = *(const size_t *)names[i];
        printf(" %u %ls\n", (unsigned)at, (const WCHAR *)(room.bytes + at));
    }
    memset(&room, 0xCC, sizeof room);
    result("a part", GetOutlineTextMetricsW(dc, 100, &room.m));
    printf(" %u %d\n", m->otmSize, room.bytes[100]);
    result("without names", GetOutlineTextMetricsW(dc, sizeof *m, &room.m));
    printf(" %u %d\n", m->otmSize, m->otmpFamilyName == NULL);
    result("some names", GetOutlineTextMetricsW(dc, sizeof *m + 20, &room.m));
    result("no DC", GetOutlineTextMetricsW(NULL, 0, NULL));
}

static void widths(void)
{
    ABCFLOAT f[4];
    result("float widths", GetCharABCWidthsFloatW(dc, 'K', 'N', f));
    for (int i = 0; i < 4; i++)
        printf(" %g %g %g\n", f[i].abcfA, f[i].abcfB, f[i].abcfC);
    result("ANSI", GetCharABCWidthsFloatA(dc, 'K', 'K', f));
    result("backwards", GetCharABCWidthsFloatW(dc, 'N', 'K', f));
    result("nowhere", GetCharABCWidthsFloatW(dc, 'K', 'K', NULL));
    result("no DC", GetCharABCWidthsFloatW(NULL, 'K', 'K', f));
    SetGraphicsMode(dc, GM_ADVANCED);
    {
        XFORM twice = {2, 0, 0, 2, 0, 0};
        SetWorldTransform(dc, &twice);
        GetCharABCWidthsFloatW(dc, 'K', 'K', f);
        printf(" twice as large %g %g %g\n", f[0].abcfA, f[0].abcfB, f[0].abcfC);
        ModifyWorldTransform(dc, NULL, MWT_IDENTITY);
    }
    SetGraphicsMode(dc, GM_COMPATIBLE);
}

static void characters(void)
{
    result("ranges", GetFontUnicodeRanges(dc, NULL));
    result("ranges", GetFontUnicodeRanges(dc, &room.set));
    printf(" %lu %lu %lu:", room.set.cbThis, room.set.flAccel, room.set.cGlyphsSupported);
    for (DWORD i = 0; i < room.set.cRanges; i++)
        printf(" %x+%u", room.set.ranges[i].wcLow, room.set.ranges[i].cGlyphs);
    printf("\n");
}

static void placement(void)
{
    int dx[8], caret[8];
    UINT order[8];
    char class[8];
    WCHAR text[8], glyphs[8];
    GCP_RESULTSW r;
    memset(&r, 0, sizeof r);
    r.lStructSize = sizeof r;
    r.lpOutString = text;
    r.lpOrder = order;
    r.lpDx = dx;
    r.lpCaretPos = caret;
    r.lpClass = class;
    r.lpGlyphs = glyphs;
    r.nGlyphs = 8;
    glyphs[0] = 0;
    result("placement", GetCharacterPlacementW(dc, L"LKe x", 5, 0, &r, 0));
    printf(" %u %d\n", r.nGlyphs, r.nMaxFit);
    for (UINT i = 0; i < r.nGlyphs && i < 8; i++)
        printf(" %c %u %d %d %d %d\n", text[i], order[i], dx[i], caret[i], class[i], glyphs[i]);
    r.nGlyphs = 8;
    result("20 wide", GetCharacterPlacementW(dc, L"LKe x", 5, 20, &r, GCP_MAXEXTENT));
    printf(" %u %d\n", r.nGlyphs, r.nMaxFit);
    r.nGlyphs = 1;
    result("one of them", GetCharacterPlacementW(dc, L"LKe x", 5, 20, &r, GCP_MAXEXTENT));
    printf(" %u %d\n", r.nGlyphs, r.nMaxFit);
    r.nGlyphs = 8;
    result("none fits", GetCharacterPlacementW(dc, L"LKe x", 5, 2, &r, GCP_MAXEXTENT));
    printf(" %u %d\n", r.nGlyphs, r.nMaxFit);
    r.nGlyphs = 0;
    result("room for none", GetCharacterPlacementW(dc, L"LKe x", 5, 0, &r, 0));
    r.nGlyphs = 3;
    result("three", GetCharacterPlacementW(dc, L"LKe x", 5, 0, &r, 0));
    printf(" %u %d\n", r.nGlyphs, r.nMaxFit);
    result("the size alone", GetCharacterPlacementW(dc, L"LKe x", 5, 0, NULL, 0));
    result("nothing", GetCharacterPlacementW(dc, L"LKe x", 0, 0, &r, 0));
}

static MAT2 matrix(int a, int b, int c, int d)
{
    MAT2 m;
    memset(&m, 0, sizeof m);
    m.eM11.value = (short)a, m.eM12.value = (short)b, m.eM21.value = (short)c, m.eM22.value = (short)d;
    return m;
}

static void glyph_box(const char *what, UINT ch, UINT format, MAT2 m)
{
    GLYPHMETRICS g;
    DWORD n;
    memset(&g, 0, sizeof g);
    n = GetGlyphOutlineW(dc, ch, format, &g, 0, NULL, &m);
    printf("%s format %x: ", what, format);
    /* The size that comes with the metrics alone means nothing. */
    printf("%ld box %u %u origin %ld %ld step %d %d\n", (format & 7) == GGO_METRICS ? n != GDI_ERROR : (long)n, g.gmBlackBoxX, g.gmBlackBoxY,
        g.gmptGlyphOrigin.x, g.gmptGlyphOrigin.y, g.gmCellIncX, g.gmCellIncY);
}

static int whole(FIXED f)
{
    return f.value * 65536 + f.fract;
}

static void glyph_records(const char *what, UINT ch, UINT format)
{
    GLYPHMETRICS g;
    MAT2 m = matrix(1, 0, 0, 1);
    DWORD n = GetGlyphOutlineW(dc, ch, format, &g, sizeof room, &room, &m);
    printf("%s format %x: %ld\n", what, format, (long)n);
    for (DWORD at = 0; n != GDI_ERROR && at < n;) {
        const TTPOLYGONHEADER *h = (const void *)(room.bytes + at);
        DWORD end = at + h->cb;
        printf(" %lu from %d %d\n", h->dwType, whole(h->pfxStart.x), whole(h->pfxStart.y));
        for (at += sizeof *h; at < end;) {
            const TTPOLYCURVE *c = (const void *)(room.bytes + at);
            printf("  %d:", c->wType);
            for (int i = 0; i < c->cpfx; i++)
                printf(" %d %d", whole(c->apfx[i].x), whole(c->apfx[i].y));
            printf("\n");
            at += offsetof(TTPOLYCURVE, apfx) + c->cpfx * sizeof(POINTFX);
        }
    }
}

static void glyphs(void)
{
    MAT2 one = matrix(1, 0, 0, 1);
    GLYPHMETRICS g;
    DWORD n;
    for (UINT format = 0; format < 8; format++) {
        glyph_box("L", 'L', format, one);
        glyph_box("e", 'e', format, one);
        glyph_box("space", ' ', format, one);
    }
    glyph_box("missing", 0x4E00, GGO_METRICS, one);
    glyph_box("index 40", 40, GGO_METRICS | GGO_GLYPH_INDEX, one);
    glyph_box("twice", 'L', GGO_GRAY4_BITMAP, matrix(2, 0, 0, 2));
    glyph_box("turned", 'L', GGO_GRAY4_BITMAP, matrix(0, 1, -1, 0));
    glyph_box("turned", 'L', GGO_NATIVE, matrix(0, 1, -1, 0));
    glyph_box("upside down", 'L', GGO_GRAY4_BITMAP, matrix(1, 0, 0, -1));
    glyph_records("L", 'L', GGO_NATIVE);
    glyph_records("e", 'e', GGO_NATIVE);
    glyph_records("e", 'e', GGO_BEZIER);
    n = GetGlyphOutlineW(dc, 'L', GGO_BITMAP, &g, sizeof room, &room, &one);
    for (DWORD i = 0; n != GDI_ERROR && i < n / 4; i++)
        printf(" %02x %02x %02x %02x\n", room.bytes[4 * i], room.bytes[4 * i + 1], room.bytes[4 * i + 2], room.bytes[4 * i + 3]);
    /* Gray: whether the stem is dark and the space above the foot empty. */
    n = GetGlyphOutlineW(dc, 'L', GGO_GRAY8_BITMAP, &g, sizeof room, &room, &one);
    printf("gray %ld: stem %d, empty %d\n", (long)n, room.bytes[5 * 8] > 48, room.bytes[5 * 8 + 4] == 0);
    printf("too small %ld\n", (long)GetGlyphOutlineW(dc, 'L', GGO_NATIVE, &g, 10, &room, &one));
    printf("a space %ld %ld\n", (long)GetGlyphOutlineW(dc, ' ', GGO_NATIVE, &g, 10, &room, &one),
        (long)GetGlyphOutlineW(dc, ' ', GGO_BITMAP, &g, 10, &room, &one));
    printf("no matrix %ld\n", (long)GetGlyphOutlineW(dc, 'L', GGO_NATIVE, &g, 0, NULL, NULL));
    printf("ANSI %ld\n", (long)GetGlyphOutlineA(dc, 'L', GGO_NATIVE, &g, 0, NULL, &one));
}

static void charsets(void)
{
    CHARSETINFO c;
    DWORD two[2] = {5, 0};
    memset(&c, 0, sizeof c);
    for (DWORD i = 0; i < 256; i++)
        if (TranslateCharsetInfo((DWORD *)(size_t)i, &c, TCI_SRCCHARSET))
            printf("set %lu: %u %u %lx %lx\n", i, c.ciCharset, c.ciACP, c.fs.fsCsb[0], c.fs.fsCsb[1]);
    for (DWORD i = 0; i < 65536; i++)
        if (TranslateCharsetInfo((DWORD *)(size_t)i, &c, TCI_SRCCODEPAGE))
            printf("page %lu: %u\n", i, c.ciCharset);
    for (int i = 0; i < 32; i++) {
        DWORD bits[2] = {1u << i, 0};
        if (TranslateCharsetInfo(bits, &c, TCI_SRCFONTSIG))
            printf("bit %d: %u\n", i, c.ciCharset);
    }
    result("two bits", TranslateCharsetInfo(two, &c, TCI_SRCFONTSIG));
    printf("American English %d", TranslateCharsetInfo((DWORD *)0x409, &c, 0x1000));
    printf(" %u\n", c.ciACP);
    SetLastError(0);
    result("flag 7", TranslateCharsetInfo(NULL, &c, 7));
}

static void palettes(void)
{
    struct { WORD version, count; PALETTEENTRY e[2]; } two = {0x300, 2, {{1, 2, 3, 0}, {4, 5, 6, 0}}};
    HPALETTE p = CreatePalette((const LOGPALETTE *)&two);
    HBITMAP mono = CreateBitmap(8, 8, 1, 1, NULL);
    HGDIOBJ old;
    PALETTEENTRY e[4];
    result("resize 4", ResizePalette(p, 4));
    printf(" %u entries", GetPaletteEntries(p, 0, 4, e));
    for (int i = 0; i < 4; i++)
        printf(" %d %d %d", e[i].peRed, e[i].peGreen, e[i].peBlue);
    printf("\n");
    result("resize 1", ResizePalette(p, 1));
    result("resize 0", ResizePalette(p, 0));
    result("resize 1025", ResizePalette(p, 1025));
    result("entries", GetPaletteEntries(p, 0, 0, NULL));
    result("stock", ResizePalette(GetStockObject(DEFAULT_PALETTE), 3));
    result("unrealize", UnrealizeObject(p));
    result("a brush", UnrealizeObject(GetStockObject(BLACK_BRUSH)));
    result("a pen", UnrealizeObject(GetStockObject(BLACK_PEN)));
    result("nothing", UnrealizeObject(NULL));
    result("system palette", GetSystemPaletteUse(dc));
    result("set", SetSystemPaletteUse(dc, SYSPAL_NOSTATIC));
    result("update", UpdateColors(dc));
    DeleteObject(p);
    result("nearest", GetNearestColor(dc, 0x123456));
    result("of an index", GetNearestColor(dc, PALETTEINDEX(3)));
    result("of a palette", GetNearestColor(dc, 0x02123456));
    old = SelectObject(dc, mono);
    result("two colours, dark", GetNearestColor(dc, 0x123456));
    result("light", GetNearestColor(dc, 0xF0F0F0));
    SelectObject(dc, old);
    DeleteObject(mono);
    result("no DC", GetNearestColor(NULL, 0x123456));
}

static int CALLBACK each(HDC to, HANDLETABLE *table, const ENHMETARECORD *record, int handles, LPARAM param)
{
    return to && table && record && handles && param;
}

static void refusals(void)
{
    DOCINFOW doc = {sizeof doc, L"x", NULL, NULL, 0};
    int query = PASSTHROUGH;
    RECT r = {0, 0, 9, 9};
    result("StartDoc", StartDocW(dc, &doc));
    result("no DC", StartDocW(NULL, &doc));
    result("StartPage", StartPage(dc));
    result("EndPage", EndPage(dc));
    result("EndDoc", EndDoc(dc));
    result("AbortDoc", AbortDoc(dc));
    result("SetAbortProc", SetAbortProc(dc, NULL));
    result("Escape", Escape(dc, QUERYESCSUPPORT, sizeof query, (LPCSTR)&query, NULL));
    result("ExtEscape", ExtEscape(dc, QUERYESCSUPPORT, sizeof query, (LPCSTR)&query, 0, NULL));
    result("CancelDC", CancelDC(dc));
    result("no DC", CancelDC(NULL));
    result("close", CloseEnhMetaFile(NULL) != NULL);
    result("close a bitmap's DC", CloseEnhMetaFile(dc) != NULL);
    result("delete", DeleteEnhMetaFile(NULL));
    result("header", GetEnhMetaFileHeader(NULL, 0, NULL));
    result("bits", GetEnhMetaFileBits(NULL, 0, NULL));
    result("enumerate", EnumEnhMetaFile(dc, NULL, each, NULL, &r));
    result("from bits", SetEnhMetaFileBits(4, (const BYTE *)"abcd") != NULL);
    result("comment", GdiComment(dc, 4, (const BYTE *)"abcd"));
}

static void several(void)
{
    POLYTEXTW t[2] = {{1, 2, 1, L"a", 0, {0, 0, 0, 0}, NULL}, {20, 2, 2, L"bc", 0, {0, 0, 0, 0}, NULL}};
    struct { BITMAPINFOHEADER h; DWORD colours[2], rows[8]; } *dib;
    HGLOBAL block = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, sizeof *dib);
    HBRUSH brush;
    LOGBRUSH l;
    result("two texts", PolyTextOutW(dc, t, 2));
    result("none", PolyTextOutW(dc, t, 0));
    result("no DC", PolyTextOutW(NULL, t, 1));
    dib = GlobalLock(block);
    dib->h.biSize = sizeof dib->h;
    dib->h.biWidth = dib->h.biHeight = 8;
    dib->h.biPlanes = dib->h.biBitCount = 1;
    dib->colours[1] = 0xFFFFFF;
    GlobalUnlock(block);
    brush = CreateDIBPatternBrush(block, DIB_RGB_COLORS);
    printf("brush %d", brush != NULL);
    GetObjectW(brush, sizeof l, &l);
    printf(" style %u\n", l.lbStyle);
    result("of nothing", CreateDIBPatternBrush(NULL, DIB_RGB_COLORS) != NULL);
}

int main(void)
{
    BITMAPINFO info;
    void *bits;
    memset(&info, 0, sizeof info);
    info.bmiHeader.biSize = sizeof info.bmiHeader;
    info.bmiHeader.biWidth = 64;
    info.bmiHeader.biHeight = -32;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    dc = CreateCompatibleDC(NULL);
    SelectObject(dc, CreateDIBSection(dc, &info, DIB_RGB_COLORS, &bits, NULL, 0));
    AddFontResourceExW(L"OpSans-Regular.ttf", FR_PRIVATE, NULL);
    SetLastError(0);
    font(-1000, 400, 0);
    outline_metrics();
    font(-40, 600, 1);
    outline_metrics();
    widths();
    font(-16, 400, 0);
    outline_metrics();
    widths();
    characters();
    placement();
    glyphs();
    charsets();
    palettes();
    refusals();
    several();
    return 0;
}
