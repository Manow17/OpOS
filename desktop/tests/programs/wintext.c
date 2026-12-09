/* The desktop test's text program: a window of text drawn with gdi32 and
   user32 — OpOS's fonts at several sizes, bold (the bold face and
   synthetic emboldening), synthetic italic, underline and strikeout, the
   fixed-pitch face, Latin-1 and punctuation, colours with opaque and
   transparent backgrounds, non-antialiased text, Windows font names
   mapped to OpOS's fonts, and DrawText (word wrap, centring, an
   ellipsis, a prefix) — shown for the screenshot.

   Before that it measures, into a memory DC: rasterizing glyphs (the
   first TextOut of the printable ASCII characters at sizes not used
   before, less the same TextOut again) and TextOut of a 43-character
   line with its glyphs cached, and prints them as OPOS-METRIC lines.

   It works with the compositor's test through named events: it sets
   "OpGuiTextPainted" once its window is drawn and waits for "OpGuiTextClose"
   before closing it. Without them (run alone) it skips the waits. */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>
#include <wchar.h>

static HWND main_w;
static LARGE_INTEGER freq;

static double now_us(void)
{
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return (double)t.QuadPart * 1e6 / (double)freq.QuadPart;
}

static HFONT font(const wchar_t *face, int h, int weight, int italic, int under, int strike, int quality)
{
    return CreateFontW(h, 0, 0, 0, weight, italic, under, strike, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, quality,
                       DEFAULT_PITCH, face);
}

static void line(HDC dc, int x, int *y, HFONT f, COLORREF c, const wchar_t *s)
{
    HGDIOBJ o = SelectObject(dc, f);
    TEXTMETRICW tm;
    GetTextMetricsW(dc, &tm);
    SetTextColor(dc, c);
    TextOutW(dc, x, *y, s, (int)wcslen(s));
    *y += tm.tmHeight + 2;
    SelectObject(dc, o);
    DeleteObject(f);
}

static void paint(HWND h, HDC dc)
{
    RECT c;
    GetClientRect(h, &c);
    SetBkMode(dc, TRANSPARENT);
    int y = 8;
    const wchar_t *fox = L"The quick brown fox jumps over the lazy dog. 0123456789";
    int sizes[] = {-11, -12, -13, -16, -21};
    for (int i = 0; i < 5; i++)
        line(dc, 12, &y, font(L"Op Sans", sizes[i], 400, 0, 0, 0, 0), RGB(0x20, 0x20, 0x20), fox);
    line(dc, 12, &y, font(L"Op Sans", -16, 700, 0, 0, 0, 0), RGB(0x10, 0x10, 0x10), L"Bold: Sphinx of black quartz, judge my vow.");
    line(dc, 12, &y, font(L"Op Sans", -16, 600, 0, 0, 0, 0), RGB(0x10, 0x10, 0x10), L"Emboldened (600): Sphinx of black quartz, judge my vow.");
    line(dc, 12, &y, font(L"Op Sans", -16, 400, 1, 0, 0, 0), RGB(0x10, 0x10, 0x10), L"Italic: Pack my box with five dozen liquor jugs.");
    line(dc, 12, &y, font(L"Op Sans", -16, 400, 0, 1, 0, 0), RGB(0x10, 0x10, 0x10), L"Underlined text, and");
    y -= 21;
    line(dc, 170, &y, font(L"Op Sans", -16, 400, 0, 0, 1, 0), RGB(0xB0, 0x20, 0x20), L"struck-out text");
    line(dc, 12, &y, font(L"Op Mono", -13, 400, 0, 0, 0, 0), RGB(0x10, 0x40, 0x10), L"Mono: for (int i = 0; i < n; i++) x[i] = 0x1F;");
    line(dc, 12, &y, font(L"Op Sans", -16, 400, 0, 0, 0, 0), RGB(0x20, 0x20, 0x20),
         L"\x00c0\x00e9\x00ee\x00f5\x00fc \x00c7\x00d1 \x00c6\x0152 \x00e6\x0153 \x00df \x00bc\x00bd\x00be \x20ac\x00a3\x00a5 \x00a9\x00ae\x2122 "
         L"\x00ab\x00bb \x201c\x201d \x2014 \x2026");
    line(dc, 12, &y, font(L"Tahoma", -11, 400, 0, 0, 0, 0), RGB(0x20, 0x20, 0x60), L"Tahoma 8 pt (shown as Op Sans): OK  Cancel  Apply  Help");
    line(dc, 12, &y, font(L"Courier New", -12, 400, 0, 0, 0, 0), RGB(0x20, 0x20, 0x60), L"Courier New (shown as Op Mono): C:\\Windows\\System32");
    line(dc, 12, &y, font(L"Op Sans", -16, 400, 0, 0, 0, NONANTIALIASED_QUALITY), RGB(0, 0, 0), L"Non-antialiased: every pixel on or off.");
    line(dc, 12, &y, font(L"Op Sans", -33, 400, 0, 0, 0, 0), RGB(0x2B, 0x57, 0x9A), L"Op Sans 33 px Ag");

    /* Colours: an opaque background band, and white on blue. */
    SetBkMode(dc, OPAQUE);
    HFONT b = font(L"Op Sans", -16, 700, 0, 0, 0, 0);
    HGDIOBJ o = SelectObject(dc, b);
    SetBkColor(dc, RGB(0x2B, 0x57, 0x9A));
    SetTextColor(dc, RGB(0xFF, 0xFF, 0xFF));
    RECT band = {12, y, 300, y + 26};
    ExtTextOutW(dc, 20, y + 4, ETO_OPAQUE, &band, L"White on blue (ETO_OPAQUE)", 26, NULL);
    SetBkColor(dc, RGB(0xF2, 0xC8, 0x3C));
    SetTextColor(dc, RGB(0x80, 0x10, 0x10));
    TextOutW(dc, 316, y + 4, L"Red on yellow (opaque)", 22);
    SelectObject(dc, o);
    DeleteObject(b);

    /* DrawText in a box on the right. */
    SetBkMode(dc, TRANSPARENT);
    HFONT d = font(L"Op Sans", -13, 400, 0, 0, 0, 0);
    o = SelectObject(dc, d);
    SetTextColor(dc, RGB(0x20, 0x20, 0x20));
    RECT box = {c.right - 200, 8, c.right - 12, 120};
    FrameRect(dc, &box, (HBRUSH)GetStockObject(GRAY_BRUSH));
    RECT in = {box.left + 6, box.top + 4, box.right - 6, box.bottom - 4};
    DrawTextW(dc, L"DrawText wraps this paragraph at word boundaries and centres each line in the box.", -1, &in,
              DT_WORDBREAK | DT_CENTER);
    RECT e = {c.right - 200, 128, c.right - 12, 150};
    FrameRect(dc, &e, (HBRUSH)GetStockObject(GRAY_BRUSH));
    RECT ein = {e.left + 6, e.top, e.right - 6, e.bottom};
    DrawTextW(dc, L"A long line that ends with an ellipsis because it does not fit", -1, &ein, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    RECT m = {c.right - 200, 158, c.right - 12, 180};
    DrawTextW(dc, L"&File   &Edit   &View   &Help", -1, &m, DT_SINGLELINE | DT_VCENTER | DT_CENTER);
    SelectObject(dc, o);
    DeleteObject(d);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(h, &ps);
        paint(h, dc);
        EndPaint(h, &ps);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static void pump(void)
{
    MSG m;
    while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
}

/* Handles messages until `e` is set (at once without the event). */
static void wait_for(HANDLE e)
{
    if (!e)
        return;
    while (MsgWaitForMultipleObjects(1, &e, FALSE, INFINITE, QS_ALLINPUT) != WAIT_OBJECT_0)
        pump();
}

/* The timings, into a 32-bit DIB section. */
static void measure(void)
{
    BITMAPINFO bi = {0};
    bi.bmiHeader.biSize = sizeof bi.bmiHeader;
    bi.bmiHeader.biWidth = 1200;
    bi.bmiHeader.biHeight = -64;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    void *bits;
    HDC dc = CreateCompatibleDC(NULL);
    HBITMAP bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &bits, NULL, 0);
    HGDIOBJ ob = SelectObject(dc, bmp);
    SetBkMode(dc, TRANSPARENT);
    wchar_t ascii[95];
    for (int i = 0; i < 95; i++)
        ascii[i] = (wchar_t)(32 + i);
    /* Rasterizing: sizes the window does not use, each drawn twice. */
    int sizes[] = {-14, -15, -17, -18, -19, -20, -22, -24};
    double first = 0, again = 0;
    int glyphs = 0;
    for (int k = 0; k < 8; k++) {
        HFONT f = font(L"Op Sans", sizes[k], 400, 0, 0, 0, 0);
        HGDIOBJ o = SelectObject(dc, f);
        double t0 = now_us();
        TextOutW(dc, 0, 0, ascii, 95);
        double t1 = now_us();
        TextOutW(dc, 0, 0, ascii, 95);
        double t2 = now_us();
        first += t1 - t0;
        again += t2 - t1;
        glyphs += 94; /* the space has no outline */
        SelectObject(dc, o);
        DeleteObject(f);
    }
    printf("OPOS-METRIC text_glyphs glyphs=%d raster_us_per_glyph=%.2f first_textout_us=%.0f cached_textout_us=%.0f sizes=8\n", glyphs,
           (first - again) / glyphs, first / 8, again / 8);
    /* TextOut of a line with its glyphs cached. */
    const wchar_t *fox = L"The quick brown fox jumps over the lazy dog.";
    int n = (int)wcslen(fox);
    HFONT f = font(L"Op Sans", -12, 400, 0, 0, 0, 0);
    HGDIOBJ o = SelectObject(dc, f);
    TextOutW(dc, 0, 0, fox, n);
    int reps = 500;
    double t0 = now_us();
    for (int i = 0; i < reps; i++)
        TextOutW(dc, 0, 0, fox, n);
    double t1 = now_us();
    SIZE sz;
    for (int i = 0; i < reps; i++)
        GetTextExtentPoint32W(dc, fox, n, &sz);
    double t2 = now_us();
    printf("OPOS-METRIC text_textout chars=%d cached_us=%.1f ns_per_char=%.0f extent_us=%.2f reps=%d\n", n, (t1 - t0) / reps,
           (t1 - t0) * 1000 / reps / n, (t2 - t1) / reps, reps);
    SelectObject(dc, o);
    DeleteObject(f);
    SelectObject(dc, ob);
    DeleteObject(bmp);
    DeleteDC(dc);
}

int main(void)
{
    HANDLE painted = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, L"OpGuiTextPainted");
    HANDLE quit = OpenEventW(SYNCHRONIZE, FALSE, L"OpGuiTextClose");
    QueryPerformanceFrequency(&freq);
    measure();

    WNDCLASSW c = {0};
    c.lpfnWndProc = proc;
    c.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    c.lpszClassName = L"WinText";
    RegisterClassW(&c);
    main_w = CreateWindowExW(0, L"WinText", L"Text", WS_OVERLAPPEDWINDOW, 40, 30, 760, 520, NULL, NULL, NULL, NULL);
    ShowWindow(main_w, SW_SHOWNORMAL);
    UpdateWindow(main_w);
    pump();
    GdiFlush();
    if (painted)
        SetEvent(painted);
    wait_for(quit);
    DestroyWindow(main_w);
    pump();
    return 0;
}
