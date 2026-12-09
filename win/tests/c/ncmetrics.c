/* Non-client metrics: GetSystemMetrics for the frame, caption, caption
   button, border, edge and minimized-window sizes;
   SystemParametersInfo's SPI_GETNONCLIENTMETRICS in both character sets
   (the sizes it takes: with and without iPaddedBorderWidth),
   SPI_GETMINIMIZEDMETRICS, SPI_GETBORDER and SPI_GETICONTITLELOGFONT; and
   the window and client rectangles of windows of each frame style. At 96
   DPI (the host's reference run must be made at it). What depends on the
   screen's size is not printed. Programs made for Windows before Vista
   (the MinGW builds' subsystem version) get the older frames. */
// libs: user32
#include <windows.h>
#include <stdio.h>

static const struct {
    int i;
    const char *n;
} metrics[] = {
    {SM_CXVSCROLL, "SM_CXVSCROLL"}, {SM_CYHSCROLL, "SM_CYHSCROLL"}, {SM_CYCAPTION, "SM_CYCAPTION"},
    {SM_CXBORDER, "SM_CXBORDER"}, {SM_CYBORDER, "SM_CYBORDER"}, {SM_CXDLGFRAME, "SM_CXDLGFRAME"},
    {SM_CYDLGFRAME, "SM_CYDLGFRAME"}, {SM_CYVTHUMB, "SM_CYVTHUMB"}, {SM_CXHTHUMB, "SM_CXHTHUMB"},
    {SM_CYMENU, "SM_CYMENU"}, {SM_CYVSCROLL, "SM_CYVSCROLL"}, {SM_CXHSCROLL, "SM_CXHSCROLL"},
    {SM_CXMIN, "SM_CXMIN"}, {SM_CYMIN, "SM_CYMIN"}, {SM_CXSIZE, "SM_CXSIZE"}, {SM_CYSIZE, "SM_CYSIZE"},
    {SM_CXFRAME, "SM_CXFRAME"}, {SM_CYFRAME, "SM_CYFRAME"}, {SM_CXMINTRACK, "SM_CXMINTRACK"},
    {SM_CYMINTRACK, "SM_CYMINTRACK"}, {SM_CXEDGE, "SM_CXEDGE"}, {SM_CYEDGE, "SM_CYEDGE"},
    {SM_CXMINSPACING, "SM_CXMINSPACING"}, {SM_CYMINSPACING, "SM_CYMINSPACING"},
    {SM_CXSMICON, "SM_CXSMICON"}, {SM_CYSMICON, "SM_CYSMICON"}, {SM_CYSMCAPTION, "SM_CYSMCAPTION"},
    {SM_CXSMSIZE, "SM_CXSMSIZE"}, {SM_CYSMSIZE, "SM_CYSMSIZE"}, {SM_CXMENUSIZE, "SM_CXMENUSIZE"},
    {SM_CYMENUSIZE, "SM_CYMENUSIZE"}, {SM_ARRANGE, "SM_ARRANGE"}, {SM_CXMINIMIZED, "SM_CXMINIMIZED"},
    {SM_CYMINIMIZED, "SM_CYMINIMIZED"}, {SM_CXMENUCHECK, "SM_CXMENUCHECK"},
    {SM_CYMENUCHECK, "SM_CYMENUCHECK"}, {SM_CXFOCUSBORDER, "SM_CXFOCUSBORDER"},
    {SM_CYFOCUSBORDER, "SM_CYFOCUSBORDER"}, {SM_CXPADDEDBORDER, "SM_CXPADDEDBORDER"},
};

static void font(const char *n, const LOGFONTW *f)
{
    printf("  %-14s height %ld width %ld weight %ld italic %d charset %d quality %d pitch %d face %ls\n", n, f->lfHeight,
           f->lfWidth, f->lfWeight, f->lfItalic, f->lfCharSet, f->lfQuality, f->lfPitchAndFamily, f->lfFaceName);
}

static void fonta(const char *n, const LOGFONTA *f)
{
    printf("  %-14s height %ld weight %ld charset %d face %s\n", n, f->lfHeight, f->lfWeight, f->lfCharSet, f->lfFaceName);
}

static void ncm_w(UINT size)
{
    NONCLIENTMETRICSW m;
    memset(&m, 0xCC, sizeof m);
    m.cbSize = size;
    SetLastError(0);
    BOOL ok = SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, size, &m, 0);
    DWORD e = GetLastError();
    printf("NONCLIENTMETRICSW size %u: %d (error %lu)\n", size, ok, ok ? 0 : e);
    if (!ok)
        return;
    printf("  border %d scroll %d %d caption %d %d small caption %d %d menu %d %d\n", m.iBorderWidth, m.iScrollWidth,
           m.iScrollHeight, m.iCaptionWidth, m.iCaptionHeight, m.iSmCaptionWidth, m.iSmCaptionHeight, m.iMenuWidth,
           m.iMenuHeight);
    font("caption", &m.lfCaptionFont);
    font("small caption", &m.lfSmCaptionFont);
    font("menu", &m.lfMenuFont);
    font("status", &m.lfStatusFont);
    font("message", &m.lfMessageFont);
    if (size >= sizeof m)
        printf("  padded border %d\n", m.iPaddedBorderWidth);
    else
        printf("  padded border untouched: %d\n", m.iPaddedBorderWidth == (int)0xCCCCCCCC);
}

static void ncm_a(UINT size)
{
    NONCLIENTMETRICSA m;
    memset(&m, 0xCC, sizeof m);
    m.cbSize = size;
    SetLastError(0);
    BOOL ok = SystemParametersInfoA(SPI_GETNONCLIENTMETRICS, size, &m, 0);
    DWORD e = GetLastError();
    printf("NONCLIENTMETRICSA size %u: %d (error %lu)\n", size, ok, ok ? 0 : e);
    if (!ok)
        return;
    printf("  border %d scroll %d %d caption %d %d small caption %d %d menu %d %d\n", m.iBorderWidth, m.iScrollWidth,
           m.iScrollHeight, m.iCaptionWidth, m.iCaptionHeight, m.iSmCaptionWidth, m.iSmCaptionHeight, m.iMenuWidth,
           m.iMenuHeight);
    fonta("caption", &m.lfCaptionFont);
    fonta("menu", &m.lfMenuFont);
    fonta("message", &m.lfMessageFont);
    if (size >= sizeof m)
        printf("  padded border %d\n", m.iPaddedBorderWidth);
}

static void rects(const char *n, DWORD style, DWORD ex)
{
    HWND h = CreateWindowExA(ex, "NcMetrics", n, style, 100, 100, 300, 200, NULL, NULL, NULL, NULL);
    RECT w, c;
    GetWindowRect(h, &w);
    GetClientRect(h, &c);
    POINT o = {0, 0};
    ClientToScreen(h, &o);
    RECT a = {0, 0, 100, 100};
    AdjustWindowRectEx(&a, style, FALSE, ex);
    printf("  %-22s window %ldx%ld client %ldx%ld at %ld,%ld adjust %ld %ld %ld %ld\n", n, w.right - w.left,
           w.bottom - w.top, c.right, c.bottom, o.x - w.left, o.y - w.top, a.left, a.top, a.right - 100, a.bottom - 100);
    DestroyWindow(h);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    for (int i = 0; i < (int)(sizeof metrics / sizeof metrics[0]); i++)
        printf("%-18s %d\n", metrics[i].n, GetSystemMetrics(metrics[i].i));

    ncm_w(sizeof(NONCLIENTMETRICSW));
    ncm_w(sizeof(NONCLIENTMETRICSW) - sizeof(int));
    ncm_w(sizeof(NONCLIENTMETRICSW) + 4);
    ncm_w(0);
    ncm_a(sizeof(NONCLIENTMETRICSA));
    ncm_a(sizeof(NONCLIENTMETRICSA) - sizeof(int));

    MINIMIZEDMETRICS mm = {sizeof mm};
    BOOL ok = SystemParametersInfoW(SPI_GETMINIMIZEDMETRICS, sizeof mm, &mm, 0);
    printf("MINIMIZEDMETRICS: %d width %d gaps %d %d arrange %d\n", ok, mm.iWidth, mm.iHorzGap, mm.iVertGap, mm.iArrange);
    mm.cbSize = 0;
    SetLastError(0);
    ok = SystemParametersInfoW(SPI_GETMINIMIZEDMETRICS, 0, &mm, 0);
    DWORD e = GetLastError();
    printf("MINIMIZEDMETRICS size 0: %d (error %lu)\n", ok, ok ? 0 : e);

    int border = -1;
    ok = SystemParametersInfoW(SPI_GETBORDER, 0, &border, 0);
    printf("SPI_GETBORDER: %d %d\n", ok, border);

    LOGFONTW lf;
    ok = SystemParametersInfoW(SPI_GETICONTITLELOGFONT, sizeof lf, &lf, 0);
    printf("SPI_GETICONTITLELOGFONT: %d\n", ok);
    font("icon title", &lf);
    LOGFONTA lfa;
    ok = SystemParametersInfoA(SPI_GETICONTITLELOGFONT, sizeof lfa, &lfa, 0);
    printf("SPI_GETICONTITLELOGFONT A: %d\n", ok);
    fonta("icon title", &lfa);

    WNDCLASSA wc = {0};
    wc.lpfnWndProc = DefWindowProcA;
    wc.lpszClassName = "NcMetrics";
    RegisterClassA(&wc);
    printf("windows:\n");
    rects("overlapped", WS_OVERLAPPEDWINDOW, 0);
    rects("caption", WS_CAPTION | WS_SYSMENU, 0);
    rects("caption min", WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX, 0);
    rects("dialog", WS_POPUP | WS_CAPTION | WS_SYSMENU, WS_EX_DLGMODALFRAME);
    rects("tool", WS_OVERLAPPEDWINDOW, WS_EX_TOOLWINDOW);
    rects("popup border", WS_POPUP | WS_BORDER, 0);
    rects("popup thick", WS_POPUP | WS_THICKFRAME, 0);
    rects("popup dlgframe", WS_POPUP | WS_DLGFRAME, 0);
    rects("client edge", WS_OVERLAPPEDWINDOW, WS_EX_CLIENTEDGE);
    rects("static edge", WS_POPUP, WS_EX_STATICEDGE);
    rects("scroll bars", WS_OVERLAPPEDWINDOW | WS_VSCROLL | WS_HSCROLL, 0);
    return 0;
}
