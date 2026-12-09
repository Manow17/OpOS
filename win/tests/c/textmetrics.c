/* Fonts and text metrics with OpOS's own fonts, which the test loads
   privately from the files next to it, so that both sides measure the same
   font files: AddFontResourceEx and RemoveFontResourceEx, CreateFont,
   CreateFontIndirect and GetObject, font mapping by face name, cell and
   character heights, weights (the bold file and synthetic emboldening),
   italics and widths, GetTextMetrics (W and A), GetTextFace,
   GetCharWidth32, GetCharABCWidths, GetGlyphIndices, GetFontData,
   GetTextExtentPoint32, GetTextExtentExPoint and SetTextCharacterExtra.
   Everything printed follows from the font files and the request, not from
   how a rasterizer draws the glyphs. */
// libs: gdi32
#include <windows.h>
#include <stdio.h>
#include <string.h>

static HDC dc;
static wchar_t dir[MAX_PATH];

static void path(wchar_t *out, const wchar_t *file)
{
    wcscpy(out, dir);
    wcscat(out, file);
}

static HFONT make(const wchar_t *face, int h, int weight, int italic, int width)
{
    LOGFONTW lf = {0};
    lf.lfHeight = h;
    lf.lfWidth = width;
    lf.lfWeight = weight;
    lf.lfItalic = (BYTE)italic;
    lf.lfQuality = NONANTIALIASED_QUALITY;
    wcscpy(lf.lfFaceName, face);
    return CreateFontIndirectW(&lf);
}

static void metrics(const wchar_t *face, int h, int weight, int italic, int width)
{
    HFONT f = make(face, h, weight, italic, width);
    HGDIOBJ old = SelectObject(dc, f);
    TEXTMETRICW t;
    BOOL ok = GetTextMetricsW(dc, &t);
    wchar_t name[64];
    int n = GetTextFaceW(dc, 64, name);
    SIZE sz;
    GetTextExtentPoint32W(dc, L"Hello World", 11, &sz);
    INT w[4];
    GetCharWidth32W(dc, L'a', L'd', w);
    printf("%ls %d %d %d %d: ok%d '%ls'/%d H%ld A%ld D%ld IL%ld EL%ld avg%ld max%ld wt%ld ov%ld asp%ld/%ld fc%u lc%u dc%u bc%u it%u ul%u "
           "so%u pf%02x cs%u ext%ld,%ld a-d %d %d %d %d\n",
           face, h, weight, italic, width, ok, name, n, t.tmHeight, t.tmAscent, t.tmDescent, t.tmInternalLeading, t.tmExternalLeading,
           t.tmAveCharWidth, t.tmMaxCharWidth, t.tmWeight, t.tmOverhang, t.tmDigitizedAspectX, t.tmDigitizedAspectY, t.tmFirstChar,
           t.tmLastChar, t.tmDefaultChar, t.tmBreakChar, t.tmItalic, t.tmUnderlined, t.tmStruckOut, t.tmPitchAndFamily, t.tmCharSet, sz.cx,
           sz.cy, w[0], w[1], w[2], w[3]);
    SelectObject(dc, old);
    DeleteObject(f);
}

static void widths(const wchar_t *face, int h, int weight, int italic, int width, int first, int last)
{
    HFONT f = make(face, h, weight, italic, width);
    HGDIOBJ old = SelectObject(dc, f);
    INT w[256];
    BOOL ok = GetCharWidth32W(dc, first, last, w);
    printf("widths %ls %d %d %d %d %04x-%04x ok%d:", face, h, weight, italic, width, first, last, ok);
    for (int c = 0; c <= last - first; c++)
        printf(" %d", w[c]);
    printf("\n");
    SelectObject(dc, old);
    DeleteObject(f);
}

static void abc(const wchar_t *face, int h, int weight, int italic, const wchar_t *chars)
{
    HFONT f = make(face, h, weight, italic, 0);
    HGDIOBJ old = SelectObject(dc, f);
    printf("abc %ls %d %d %d:", face, h, weight, italic);
    for (const wchar_t *p = chars; *p; p++) {
        ABC a;
        GetCharABCWidthsW(dc, *p, *p, &a);
        printf(" %lc=%d,%u,%d", *p, a.abcA, a.abcB, a.abcC);
    }
    printf("\n");
    SelectObject(dc, old);
    DeleteObject(f);
}

int main(void)
{
    GetModuleFileNameW(NULL, dir, MAX_PATH);
    wchar_t *slash = wcsrchr(dir, L'\\');
    if (slash)
        slash[1] = 0;
    dc = CreateCompatibleDC(NULL);

    const wchar_t *files[] = {L"OpSans-Regular.ttf", L"OpSans-Bold.ttf", L"OpMono-Regular.ttf"};
    for (int i = 0; i < 3; i++) {
        wchar_t p[MAX_PATH];
        path(p, files[i]);
        int n = AddFontResourceExW(p, FR_PRIVATE, 0);
        printf("AddFontResourceEx %ls: %d\n", files[i], n);
    }
    {
        wchar_t p[MAX_PATH];
        path(p, L"no-such-font.ttf");
        SetLastError(0);
        int n = AddFontResourceExW(p, FR_PRIVATE, 0);
        DWORD e = GetLastError();
        printf("AddFontResourceEx missing: %d error %lu\n", n, e);
        path(p, L"textmetrics.c");
    }

    /* Character heights (negative), cell heights (positive) and the default. */
    int hs[] = {-1, -2, -3, -6, -9, -11, -12, -13, -16, -21, -24, -33, -48, -100, 0, 1, 2, 3, 5, 10, 12, 13, 16, 20, 24, 40, 64, 99};
    for (int k = 0; k < (int)(sizeof hs / sizeof hs[0]); k++) {
        metrics(L"Op Sans", hs[k], 400, 0, 0);
        metrics(L"Op Sans", hs[k], 700, 0, 0);
        metrics(L"Op Mono", hs[k], 400, 0, 0);
    }
    /* Weights: the regular file, synthetic emboldening, the bold file. */
    int wts[] = {0, 1, 100, 400, 500, 549, 550, 551, 599, 600, 601, 611, 612, 649, 650, 651, 699, 700, 701, 1000, 1001, -5};
    for (int k = 0; k < (int)(sizeof wts / sizeof wts[0]); k++) {
        metrics(L"Op Sans", -16, wts[k], 0, 0);
        metrics(L"Op Mono", -16, wts[k], 0, 0);
    }
    /* Italics and widths. */
    metrics(L"Op Sans", -16, 400, 1, 0);
    metrics(L"Op Sans", -16, 700, 1, 0);
    metrics(L"Op Mono", -16, 600, 1, 0);
    metrics(L"Op Sans", -16, 400, 200, 0);
    int ws[] = {-8, 1, 3, 5, 8, 12, 16, 20, 33};
    for (int k = 0; k < (int)(sizeof ws / sizeof ws[0]); k++) {
        metrics(L"Op Sans", -16, 400, 0, ws[k]);
        metrics(L"Op Mono", 20, 400, 0, ws[k]);
    }

    /* Advance widths. */
    widths(L"Op Sans", -16, 400, 0, 0, 0, 255);
    widths(L"Op Sans", 64, 400, 0, 0, 32, 255);
    widths(L"Op Sans", 99, 700, 0, 0, 32, 255);
    widths(L"Op Sans", -13, 600, 0, 0, 32, 127);
    widths(L"Op Sans", -16, 400, 0, 7, 32, 127);
    widths(L"Op Sans", -16, 400, 0, 0, 0x2010, 0x2030);
    widths(L"Op Sans", -16, 400, 0, 0, 0x4E00, 0x4E03);

    /* Black boxes. */
    const wchar_t *some = L"AHOWagjlmox17.,;/@|_-~";
    int as[] = {-9, -11, -12, -13, -16, -21, -33, -64, 20};
    for (int k = 0; k < (int)(sizeof as / sizeof as[0]); k++) {
        abc(L"Op Sans", as[k], 400, 0, some);
        abc(L"Op Sans", as[k], 700, 0, some);
        abc(L"Op Mono", as[k], 400, 0, some);
    }
    abc(L"Op Sans", -16, 600, 0, some);
    abc(L"Op Sans", -16, 400, 1, some);
    abc(L"Op Mono", -16, 400, 1, some);

    /* Characters the font lacks, control characters. */
    HFONT f = make(L"Op Sans", -16, 400, 0, 0);
    HGDIOBJ old = SelectObject(dc, f);
    const wchar_t *odd[] = {L"\x01", L"\t", L"\n", L"\x1f", L"\x2011", L"\xad", L"\xa0", L"a\x01\x02z", L"\xd800", L"\xffff"};
    for (int i = 0; i < (int)(sizeof odd / sizeof odd[0]); i++) {
        SIZE sz;
        int len = (int)wcslen(odd[i]);
        GetTextExtentPoint32W(dc, odd[i], len, &sz);
        INT w = -1;
        GetCharWidth32W(dc, odd[i][0], odd[i][0], &w);
        ABC a = {0};
        GetCharABCWidthsW(dc, odd[i][0], odd[i][0], &a);
        printf("char %04x (%d): extent %ld width %d abc %d,%u,%d\n", odd[i][0], len, sz.cx, w, a.abcA, a.abcB, a.abcC);
    }

    /* The ANSI metrics, names, objects, raw tables. */
    TEXTMETRICA ta;
    BOOL ok = GetTextMetricsA(dc, &ta);
    printf("metrics A: ok%d H%ld A%ld avg%ld max%ld fc%u lc%u dc%u bc%u pf%02x cs%u\n", ok, ta.tmHeight, ta.tmAscent, ta.tmAveCharWidth,
           ta.tmMaxCharWidth, (BYTE)ta.tmFirstChar, (BYTE)ta.tmLastChar, (BYTE)ta.tmDefaultChar, (BYTE)ta.tmBreakChar, ta.tmPitchAndFamily,
           ta.tmCharSet);
    wchar_t wn[8] = L"#######";
    int n = GetTextFaceW(dc, 3, wn);
    printf("GetTextFaceW 3: %d '%ls'\n", n, wn);
    printf("GetTextFaceW 0 NULL: %d\n", GetTextFaceW(dc, 0, NULL));
    printf("GetTextFaceW 100 NULL: %d\n", GetTextFaceW(dc, 100, NULL));
    char an[8] = "#######";
    n = GetTextFaceA(dc, 3, an);
    printf("GetTextFaceA 3: %d '%s'\n", n, an);
    printf("GetTextFaceA 0 NULL: %d\n", GetTextFaceA(dc, 0, NULL));
    char an2[64];
    printf("GetTextFaceA 64: %d", GetTextFaceA(dc, 64, an2));
    printf(" '%s'\n", an2);
    printf("GetObjectW size %d, GetObjectA size %d\n", GetObjectW(f, 0, NULL), GetObjectA(f, 0, NULL));
    LOGFONTW lw;
    n = GetObjectW(f, sizeof lw, &lw);
    printf("GetObjectW %d: h%ld w%ld wt%ld q%u '%ls'\n", n, lw.lfHeight, lw.lfWidth, lw.lfWeight, lw.lfQuality, lw.lfFaceName);
    LOGFONTA la;
    n = GetObjectA(f, sizeof la, &la);
    printf("GetObjectA %d: h%ld '%s'\n", n, la.lfHeight, la.lfFaceName);
    printf("GetTextCharset %d\n", GetTextCharset(dc));
    DWORD size = GetFontData(dc, 0, 0, NULL, 0);
    BYTE head[54];
    DWORD got = GetFontData(dc, 0x64616568, 0, head, sizeof head);
    printf("GetFontData: file %lu, head %lu: version %02x%02x%02x%02x units %u\n", size, got, head[0], head[1], head[2], head[3],
           head[18] << 8 | head[19]);
    printf("GetFontData head size %lu, missing table %ld\n", GetFontData(dc, 0x64616568, 0, NULL, 0),
           (long)GetFontData(dc, 0x31313131, 0, NULL, 0));
    BYTE part[4];
    got = GetFontData(dc, 0x64616568, 50, part, 4);
    printf("GetFontData head at 50: %lu: %02x %02x %02x %02x\n", got, part[0], part[1], part[2], part[3]);

    /* Extents. */
    SIZE sz;
    INT fit = -1, dx[11];
    ok = GetTextExtentExPointW(dc, L"Hello World", 11, 40, &fit, dx, &sz);
    printf("GetTextExtentExPoint 40: ok%d fit %d size %ld,%ld dx", ok, fit, sz.cx, sz.cy);
    for (int i = 0; i < fit && i < 11; i++)
        printf(" %d", dx[i]);
    printf("\n");
    fit = -1;
    ok = GetTextExtentExPointW(dc, L"Hello World", 11, 0, &fit, NULL, &sz);
    printf("GetTextExtentExPoint 0: ok%d fit %d size %ld\n", ok, fit, sz.cx);
    fit = -1;
    ok = GetTextExtentExPointW(dc, L"Hello World", 11, -1, &fit, NULL, &sz);
    printf("GetTextExtentExPoint -1: ok%d fit %d size %ld\n", ok, fit, sz.cx);
    fit = -1;
    ok = GetTextExtentExPointW(dc, L"Hello World", 11, 1000, &fit, NULL, &sz);
    printf("GetTextExtentExPoint 1000: ok%d fit %d size %ld\n", ok, fit, sz.cx);
    ok = GetTextExtentExPointA(dc, "Caf\xe9", 4, 20, &fit, dx, &sz);
    printf("GetTextExtentExPointA 20: ok%d fit %d size %ld dx %d %d\n", ok, fit, sz.cx, dx[0], dx[1]);
    ok = GetTextExtentPointW(dc, L"Hello", 5, &sz);
    printf("GetTextExtentPoint: ok%d %ld,%ld\n", ok, sz.cx, sz.cy);
    ok = GetTextExtentPoint32W(dc, L"Hello", 0, &sz);
    printf("GetTextExtentPoint32 count 0: ok%d %ld,%ld\n", ok, sz.cx, sz.cy);
    SetLastError(0);
    ok = GetTextExtentPoint32W(dc, L"Hello", -1, &sz);
    printf("GetTextExtentPoint32 count -1: ok%d error %lu\n", ok, GetLastError());
    INT cw[3];
    ok = GetCharWidthA(dc, 0x80, 0x82, cw);
    printf("GetCharWidthA 80-82: ok%d %d %d %d\n", ok, cw[0], cw[1], cw[2]);
    ok = GetCharWidthW(dc, L'a', L'c', cw);
    printf("GetCharWidthW a-c: ok%d %d %d %d\n", ok, cw[0], cw[1], cw[2]);
    ABC aa[2];
    ok = GetCharABCWidthsA(dc, 0x80, 0x81, aa);
    printf("GetCharABCWidthsA 80-81: ok%d %d,%u,%d %d,%u,%d\n", ok, aa[0].abcA, aa[0].abcB, aa[0].abcC, aa[1].abcA, aa[1].abcB, aa[1].abcC);
    SetLastError(0);
    ok = GetCharWidth32W(dc, L'c', L'a', cw);
    printf("GetCharWidth32W reversed: ok%d error %lu\n", ok, GetLastError());
    SelectObject(dc, old);
    DeleteObject(f);

    for (int i = 0; i < 3; i++) {
        wchar_t p[MAX_PATH];
        path(p, files[i]);
        int a = RemoveFontResourceExW(p, FR_PRIVATE, 0);
        int b = RemoveFontResourceExW(p, FR_PRIVATE, 0);
        printf("RemoveFontResourceEx %ls: %d then %d\n", files[i], a, b);
    }
    return 0;
}
