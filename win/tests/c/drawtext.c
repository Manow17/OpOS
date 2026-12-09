/* DrawText and DrawTextEx with OpOS's own fonts (loaded privately from the
   files next to the test): the rectangles DT_CALCRECT works out and the
   heights returned, line breaks (newlines, DT_SINGLELINE, DT_WORDBREAK,
   long words), alignment (DT_CENTER, DT_RIGHT, DT_VCENTER, DT_BOTTOM),
   tabs (DT_EXPANDTABS, DT_TABSTOP, DRAWTEXTPARAMS), prefixes (&, DT_NOPREFIX,
   DT_HIDEPREFIX, DT_PREFIXONLY), ellipses (DT_END_ELLIPSIS, DT_PATH_ELLIPSIS,
   DT_WORD_ELLIPSIS with DT_MODIFYSTRING), DT_EXTERNALLEADING, DT_NOCLIP,
   margins, ANSI strings and bad arguments. Where text is drawn, the
   background of each line (opaque mode) shows where the line went, and
   prefix underlines are found below strings without descenders. */
// libs: gdi32 user32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define W 300
#define H 160
static DWORD *bits;
static HDC dc;
static wchar_t dir[MAX_PATH];

#define WHITE 0x00FFFFFF
#define BK 0x00FF0000 /* RGB(255, 0, 0) in a DIB */
#define INK 0x00000000

static void clear(void)
{
    for (int i = 0; i < W * H; i++)
        bits[i] = WHITE;
}

static int line_height;

/* The background of each line drawn: runs of rows holding background
   pixels, cut into lines of `line_height` rows, each printed as the
   rectangle its background pixels span (ink inside the cell does not
   change it, since no glyph covers a whole edge of its cell). */
static void bands(void)
{
    GdiFlush();
    int start = -1, l = W, r = -1;
    for (int y = 0; y <= H; y++) {
        int a = -1, b = -1;
        if (y < H)
            for (int x = 0; x < W; x++)
                if (bits[y * W + x] == BK) {
                    if (a < 0)
                        a = x;
                    b = x + 1;
                }
        if (start >= 0 && (a < 0 || y - start == line_height)) {
            printf("  line rows %d-%d: %d-%d\n", start, y, l, r);
            start = -1;
        }
        if (a >= 0) {
            if (start < 0) {
                start = y;
                l = W;
                r = -1;
            }
            if (a < l)
                l = a;
            if (b > r)
                r = b;
        }
    }
}

/* Runs of ink in row y that are at least `min` pixels long. */
static void underline(int y0, int y1, int min)
{
    GdiFlush();
    for (int y = y0; y < y1; y++) {
        int x = 0;
        while (x < W) {
            if (bits[y * W + x] != INK) {
                x++;
                continue;
            }
            int s = x;
            while (x < W && bits[y * W + x] == INK)
                x++;
            if (x - s >= min)
                printf("  ink run row %d: %d-%d\n", y, s, x);
        }
    }
}

static void calc(const wchar_t *what, const wchar_t *s, int n, int width, UINT f)
{
    RECT rc = {10, 20, 10 + width, 20};
    int h = DrawTextW(dc, s, n, &rc, f | DT_CALCRECT);
    printf("calc %-28ls %08x: %d -> %ld,%ld-%ld,%ld\n", what, f, h, rc.left, rc.top, rc.right, rc.bottom);
}

static void draw(const wchar_t *what, const wchar_t *s, int n, RECT rc, UINT f)
{
    clear();
    int h = DrawTextW(dc, s, n, &rc, f);
    printf("draw %-28ls %08x: %d, rect %ld,%ld-%ld,%ld\n", what, f, h, rc.left, rc.top, rc.right, rc.bottom);
    bands();
}

static void modify(const wchar_t *s, int width, UINT f)
{
    wchar_t buf[128];
    wcscpy(buf, s);
    RECT rc = {10, 10, 10 + width, 40};
    clear();
    int h = DrawTextW(dc, buf, -1, &rc, f | DT_MODIFYSTRING);
    printf("ellipsis %08x width %d: %d '%ls' rect %ld-%ld\n", f, width, h, buf, rc.left, rc.right);
    bands();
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
    LOGFONTW lf = {0};
    lf.lfHeight = -16;
    lf.lfWeight = 400;
    lf.lfQuality = NONANTIALIASED_QUALITY;
    wcscpy(lf.lfFaceName, L"Op Sans");
    HFONT font = CreateFontIndirectW(&lf);
    HGDIOBJ old = SelectObject(dc, font);
    SetBkMode(dc, OPAQUE);
    SetBkColor(dc, RGB(255, 0, 0));
    SetTextColor(dc, RGB(0, 0, 0));
    TEXTMETRICW tm;
    GetTextMetricsW(dc, &tm);
    line_height = tm.tmHeight;
    printf("height %ld ascent %ld external %ld average %ld\n", tm.tmHeight, tm.tmAscent, tm.tmExternalLeading, tm.tmAveCharWidth);
    const wchar_t *words[] = {L"Hello", L"World", L"The", L"quick", L"brown", L"fox", L"File", L"Edit", L" ", L"a", L"b", L"abc", L"&", L"...", L"x"};
    for (int i = 0; i < (int)(sizeof words / sizeof words[0]); i++) {
        SIZE sz;
        GetTextExtentPoint32W(dc, words[i], (int)wcslen(words[i]), &sz);
        printf("'%ls' %ld  ", words[i], sz.cx);
    }
    printf("\n");

    /* Rectangles. */
    calc(L"one line", L"Hello World", -1, 200, 0);
    calc(L"one line, count", L"Hello World", 5, 200, 0);
    calc(L"empty", L"", -1, 200, 0);
    calc(L"empty, singleline", L"", -1, 200, DT_SINGLELINE);
    calc(L"zero count", L"Hello", 0, 200, 0);
    calc(L"newline", L"Hello\nWorld", -1, 200, 0);
    calc(L"crlf", L"Hello\r\nWorld", -1, 200, 0);
    calc(L"cr", L"Hello\rWorld", -1, 200, 0);
    calc(L"lfcr", L"Hello\n\rWorld", -1, 200, 0);
    calc(L"two newlines", L"Hello\n\nWorld", -1, 200, 0);
    calc(L"trailing newline", L"Hello\n", -1, 200, 0);
    calc(L"only newline", L"\n", -1, 200, 0);
    calc(L"wordbreak wide", L"The quick brown fox", -1, 200, DT_WORDBREAK);
    calc(L"wordbreak 60", L"The quick brown fox", -1, 60, DT_WORDBREAK);
    calc(L"wordbreak 40", L"The quick brown fox", -1, 40, DT_WORDBREAK);
    calc(L"wordbreak 10", L"The quick brown fox", -1, 10, DT_WORDBREAK);
    calc(L"wordbreak 0", L"The quick brown fox", -1, 0, DT_WORDBREAK);
    calc(L"wordbreak spaces", L"The   quick    brown", -1, 50, DT_WORDBREAK);
    calc(L"wordbreak trailing", L"The quick ", -1, 50, DT_WORDBREAK);
    calc(L"wordbreak leading", L"   The quick", -1, 50, DT_WORDBREAK);
    calc(L"wordbreak newline", L"The quick\nbrown fox", -1, 60, DT_WORDBREAK);
    calc(L"wordbreak long word", L"Supercalifragilistic word", -1, 60, DT_WORDBREAK);
    calc(L"wordbreak edit", L"Supercalifragilistic word", -1, 60, DT_WORDBREAK | DT_EDITCONTROL);
    calc(L"wordbreak tab", L"The\tquick\tbrown", -1, 60, DT_WORDBREAK | DT_EXPANDTABS);
    calc(L"wordbreak hyphen", L"well-known fox-like", -1, 60, DT_WORDBREAK);
    calc(L"wordbreak singleline", L"The quick brown fox", -1, 60, DT_WORDBREAK | DT_SINGLELINE);
    calc(L"no wordbreak", L"The quick brown fox", -1, 60, 0);
    calc(L"external leading", L"Hello\nWorld", -1, 200, DT_EXTERNALLEADING);
    calc(L"tabs", L"a\tb\tc", -1, 200, DT_EXPANDTABS);
    calc(L"tabs unexpanded", L"a\tb\tc", -1, 200, 0);
    calc(L"tabstop 4", L"a\tb\tc", -1, 200, DT_EXPANDTABS | DT_TABSTOP | (4 << 8));
    calc(L"tab after long", L"Hello World\tb", -1, 200, DT_EXPANDTABS);
    calc(L"prefix", L"&File", -1, 200, 0);
    calc(L"double prefix", L"A&&B", -1, 200, 0);
    calc(L"trailing prefix", L"File&", -1, 200, 0);
    calc(L"noprefix", L"&File", -1, 200, DT_NOPREFIX);
    calc(L"two prefixes", L"&Fi&le", -1, 200, 0);
    calc(L"center", L"Hello", -1, 200, DT_CENTER);
    calc(L"right", L"Hello", -1, 200, DT_RIGHT);
    calc(L"center multi", L"Hello\nThe", -1, 200, DT_CENTER);
    calc(L"vcenter singleline", L"Hello", -1, 200, DT_VCENTER | DT_SINGLELINE);
    calc(L"bottom singleline", L"Hello", -1, 200, DT_BOTTOM | DT_SINGLELINE);
    {
        RECT rc = {10, 20, 210, 40};
        int h = DrawTextW(dc, L"Hello", -1, &rc, DT_CALCRECT | DT_SINGLELINE | DT_VCENTER);
        printf("calc keeps bottom? %d -> %ld,%ld-%ld,%ld\n", h, rc.left, rc.top, rc.right, rc.bottom);
        RECT r2 = {210, 40, 10, 20};
        h = DrawTextW(dc, L"Hello", -1, &r2, DT_CALCRECT);
        printf("calc inverted %d -> %ld,%ld-%ld,%ld\n", h, r2.left, r2.top, r2.right, r2.bottom);
    }

    /* Drawing. */
    RECT box = {20, 20, 220, 120};
    draw(L"left top", L"Hello World", -1, box, 0);
    draw(L"center", L"Hello World", -1, box, DT_CENTER);
    draw(L"right", L"Hello World", -1, box, DT_RIGHT);
    draw(L"vcenter", L"Hello World", -1, box, DT_VCENTER | DT_SINGLELINE);
    draw(L"bottom", L"Hello World", -1, box, DT_BOTTOM | DT_SINGLELINE);
    draw(L"center vcenter", L"Hello World", -1, box, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    draw(L"right bottom", L"Hello World", -1, box, DT_RIGHT | DT_BOTTOM | DT_SINGLELINE);
    draw(L"vcenter multiline", L"Hello\nWorld", -1, box, DT_VCENTER);
    draw(L"bottom multiline", L"Hello\nWorld", -1, box, DT_BOTTOM);
    draw(L"lines", L"Hello\nThe quick\nfox", -1, box, DT_CENTER);
    draw(L"wordbreak", L"The quick brown fox Hello World", -1, box, DT_WORDBREAK);
    draw(L"wordbreak right", L"The quick brown fox Hello World", -1, box, DT_WORDBREAK | DT_RIGHT);
    RECT narrow = {20, 20, 70, 120};
    draw(L"wordbreak narrow", L"The quick brown fox", -1, narrow, DT_WORDBREAK);
    draw(L"wordbreak narrow center", L"The quick brown fox", -1, narrow, DT_WORDBREAK | DT_CENTER);
    draw(L"long word clipped", L"Supercalifragilistic", -1, narrow, DT_WORDBREAK);
    draw(L"long word noclip", L"Supercalifragilistic", -1, narrow, DT_WORDBREAK | DT_NOCLIP);
    RECT tiny = {20, 20, 60, 30};
    draw(L"clipped", L"Hello\nWorld", -1, tiny, 0);
    draw(L"noclip", L"Hello\nWorld", -1, tiny, DT_NOCLIP);
    draw(L"tabs", L"a\tb\tc", -1, box, DT_EXPANDTABS);
    draw(L"external leading", L"Hello\nWorld", -1, box, DT_EXTERNALLEADING);
    draw(L"empty", L"", -1, box, 0);
    RECT inv = {220, 120, 20, 20};
    draw(L"inverted rect", L"Hello", -1, inv, 0);
    draw(L"inverted noclip", L"Hello", -1, inv, DT_NOCLIP);

    /* Prefixes: the underline goes below the baseline of "File". */
    draw(L"prefix", L"&File", -1, box, 0);
    underline(20 + tm.tmAscent, 20 + tm.tmHeight, 1);
    draw(L"prefix middle", L"Fi&le", -1, box, 0);
    underline(20 + tm.tmAscent, 20 + tm.tmHeight, 1);
    draw(L"prefix noprefix", L"&File", -1, box, DT_NOPREFIX);
    underline(20 + tm.tmAscent, 20 + tm.tmHeight, 1);
    draw(L"prefix hide", L"&File", -1, box, DT_HIDEPREFIX);
    underline(20 + tm.tmAscent, 20 + tm.tmHeight, 1);
    draw(L"prefix only", L"&File", -1, box, DT_PREFIXONLY);
    underline(20, 20 + tm.tmHeight, 1);
    draw(L"prefix double", L"A&&B", -1, box, 0);
    draw(L"prefix two", L"&Fi&le", -1, box, 0);
    underline(20 + tm.tmAscent, 20 + tm.tmHeight, 1);
    draw(L"prefix center", L"&Edit", -1, box, DT_CENTER);
    underline(20 + tm.tmAscent, 20 + tm.tmHeight, 1);

    /* Ellipses. */
    modify(L"The quick brown fox", 60, DT_END_ELLIPSIS);
    modify(L"The quick brown fox", 200, DT_END_ELLIPSIS);
    modify(L"The quick brown fox", 10, DT_END_ELLIPSIS);
    modify(L"The quick brown fox", 60, DT_WORD_ELLIPSIS);
    modify(L"C:\\Program Files\\Some App\\file.txt", 100, DT_PATH_ELLIPSIS);
    modify(L"C:\\Program Files\\Some App\\file.txt", 60, DT_PATH_ELLIPSIS);
    modify(L"C:\\Program Files\\Some App\\file.txt", 100, DT_END_ELLIPSIS);
    modify(L"The quick brown fox", 60, DT_END_ELLIPSIS | DT_SINGLELINE);
    modify(L"The quick\nbrown fox", 60, DT_END_ELLIPSIS);
    {
        wchar_t buf[64];
        wcscpy(buf, L"The quick brown fox");
        RECT rc = {10, 10, 70, 40};
        int h = DrawTextW(dc, buf, -1, &rc, DT_END_ELLIPSIS | DT_CALCRECT | DT_MODIFYSTRING);
        printf("ellipsis calc: %d '%ls' %ld,%ld-%ld,%ld\n", h, buf, rc.left, rc.top, rc.right, rc.bottom);
        wcscpy(buf, L"The quick brown fox");
        rc.right = 70;
        h = DrawTextW(dc, buf, -1, &rc, DT_END_ELLIPSIS);
        printf("ellipsis unmodified: %d '%ls'\n", h, buf);
    }

    /* DrawTextEx. */
    {
        DRAWTEXTPARAMS p = {sizeof p, 8, 5, 7, 0};
        RECT rc = {20, 20, 220, 120};
        clear();
        int h = DrawTextExW(dc, (wchar_t *)L"a\tb Hello", -1, &rc, DT_EXPANDTABS | DT_TABSTOP, &p);
        printf("drawtextex: %d drawn %u\n", h, p.uiLengthDrawn);
        bands();
        p.uiLengthDrawn = 0;
        RECT rc2 = {20, 20, 80, 120};
        h = DrawTextExW(dc, (wchar_t *)L"The quick brown fox", -1, &rc2, DT_WORDBREAK | DT_CALCRECT, &p);
        printf("drawtextex calc: %d drawn %u rect %ld,%ld-%ld,%ld\n", h, p.uiLengthDrawn, rc2.left, rc2.top, rc2.right, rc2.bottom);
        DRAWTEXTPARAMS bad = {0, 0, 0, 0, 0};
        SetLastError(0);
        h = DrawTextExW(dc, (wchar_t *)L"Hello", -1, &rc, 0, &bad);
        printf("drawtextex bad size: %d error %lu\n", h, GetLastError());
        h = DrawTextExW(dc, (wchar_t *)L"Hello", -1, &rc, DT_CALCRECT, NULL);
        printf("drawtextex no params: %d\n", h);
    }

    /* ANSI. */
    {
        RECT rc = {10, 20, 210, 20};
        int h = DrawTextA(dc, "Caf\xe9 \x80\nx", -1, &rc, DT_CALCRECT);
        printf("ansi calc %d -> %ld,%ld-%ld,%ld\n", h, rc.left, rc.top, rc.right, rc.bottom);
        char buf[64] = "The quick brown fox";
        RECT r2 = {10, 10, 70, 40};
        h = DrawTextA(dc, buf, -1, &r2, DT_END_ELLIPSIS | DT_MODIFYSTRING);
        printf("ansi ellipsis %d '%s'\n", h, buf);
    }

    /* Bad arguments. */
    {
        RECT rc = {10, 20, 210, 20};
        SetLastError(0);
        int h = DrawTextW(dc, L"Hello", -5, &rc, DT_CALCRECT);
        printf("count -5: %d error %lu rect %ld,%ld-%ld,%ld\n", h, GetLastError(), rc.left, rc.top, rc.right, rc.bottom);
        SetLastError(0);
        h = DrawTextW(NULL, L"Hello", -1, &rc, DT_CALCRECT);
        printf("null dc: %d error %lu\n", h, GetLastError());
    }

    /* The bold file and a fixed-pitch font. */
    lf.lfWeight = 700;
    HFONT bold = CreateFontIndirectW(&lf);
    SelectObject(dc, bold);
    calc(L"bold", L"Hello World\nThe quick", -1, 200, 0);
    wcscpy(lf.lfFaceName, L"Op Mono");
    lf.lfWeight = 400;
    HFONT mono = CreateFontIndirectW(&lf);
    SelectObject(dc, mono);
    calc(L"mono", L"Hello World\nThe quick", -1, 200, 0);
    calc(L"mono tabs", L"a\tbb\tccc\td", -1, 300, DT_EXPANDTABS);
    calc(L"mono wordbreak", L"The quick brown fox", -1, 60, DT_WORDBREAK);
    SelectObject(dc, old);
    DeleteObject(font);
    DeleteObject(bold);
    DeleteObject(mono);
    DeleteDC(dc);
    DeleteObject(bmp);
    return 0;
}
