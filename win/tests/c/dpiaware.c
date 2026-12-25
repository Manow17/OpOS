/* DPI awareness: what a process and its threads say of it before and after
   each way to set it (each in a process of its own), the documented
   contexts, windows made by threads that differ, and the sizes for other
   DPIs: GetSystemMetricsForDpi, AdjustWindowRectExForDpi and
   SystemParametersInfoForDpi. The host's screen must have 96 DPI. The
   windows stay hidden. */
// libs: user32
// toolchains: mt md
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

#define CTX(n) ((DPI_AWARENESS_CONTEXT)(LONG_PTR)(n))

/* The documented constant that stands for a context. */
static int which(DPI_AWARENESS_CONTEXT c)
{
    int k;
    for (k = -1; k >= -5; k--)
        if (AreDpiAwarenessContextsEqual(c, CTX(k)))
            return k;
    return 0;
}

static void say(const char *when)
{
    DPI_AWARENESS_CONTEXT t = GetThreadDpiAwarenessContext();
    printf("  %s: thread %d, awareness %d, dpi %u; process %d, aware %d; system %u\n", when, which(t), GetAwarenessFromDpiAwarenessContext(t), GetDpiFromDpiAwarenessContext(t),
           which(GetDpiAwarenessContextForProcess(GetCurrentProcess())), IsProcessDPIAware(), GetDpiForSystem());
}

static void set(int k)
{
    BOOL r;
    DWORD e;
    SetLastError(77);
    r = SetProcessDpiAwarenessContext(CTX(k));
    e = GetLastError();
    printf("  SetProcessDpiAwarenessContext %d: %d (error %lu)\n", k, r, e);
}

static void old(void)
{
    BOOL r;
    DWORD e;
    SetLastError(77);
    r = SetProcessDPIAware();
    e = GetLastError();
    printf("  SetProcessDPIAware: %d (error %lu)\n", r, e);
}

static HWND window(void)
{
    return CreateWindowA("STATIC", "", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
}

static void one(int k)
{
    HWND h;
    if (k == 0) {
        say("at first");
        old();
    } else if (k == -7) {
        window();
        say("with a window");
        set(-3);
    } else {
        set(k);
    }
    say("then");
    old();
    set(-4);
    h = window();
    printf("  a window: dpi %u, context %d\n", GetDpiForWindow(h), which(GetWindowDpiAwarenessContext(h)));
    say("at the end");
}

static void thread(void)
{
    static const int order[] = {-4, -2, -3, -1, -5, 0, -6};
    DPI_AWARENESS_CONTEXT first = NULL, was;
    HWND h;
    int i;
    for (i = 0; i < 7; i++) {
        DWORD e;
        SetLastError(77);
        was = SetThreadDpiAwarenessContext(CTX(order[i]));
        e = GetLastError();
        if (i == 0)
            first = was;
        printf("  SetThreadDpiAwarenessContext %d: was %d (error %lu), aware %d\n", order[i], which(was), e, IsProcessDPIAware());
    }
    SetThreadDpiAwarenessContext(CTX(-3));
    h = window();
    printf("  back: was %d\n", which(SetThreadDpiAwarenessContext(first)));
    say("back");
    printf("  its window: %d, a later one: %d\n", which(GetWindowDpiAwarenessContext(h)), which(GetWindowDpiAwarenessContext(window())));
    printf("  the same: %d\n", SetThreadDpiAwarenessContext(CTX(-2)) == first);
}

static void contexts(void)
{
    int k, j;
    UINT d;
    DWORD e;
    for (k = 0; k >= -6; k--) {
        BOOL r;
        SetLastError(77);
        r = IsValidDpiAwarenessContext(CTX(k));
        e = GetLastError();
        printf("  context %d: valid %d (error %lu), awareness %d, dpi %u, equal to", k, r, e, GetAwarenessFromDpiAwarenessContext(CTX(k)), GetDpiFromDpiAwarenessContext(CTX(k)));
        for (j = 0; j >= -6; j--)
            printf(" %d", AreDpiAwarenessContextsEqual(CTX(k), CTX(j)));
        printf("\n");
    }
    for (k = 0; k < 2; k++) {
        SetLastError(77);
        d = GetDpiForWindow((HWND)(ULONG_PTR)(k * 0x1234));
        e = GetLastError();
        printf("  no window: dpi %u (error %lu)\n", d, e);
    }
}

static void sizes(UINT dpi)
{
    static const int metrics[] = {SM_CXVSCROLL, SM_CYCAPTION, SM_CXBORDER, SM_CXDLGFRAME, SM_CXICON, SM_CYMENU, SM_CXSIZE, SM_CYSIZE, SM_CXFRAME, SM_CYMINTRACK, SM_CXDOUBLECLK, SM_CXICONSPACING,
                                  SM_CXEDGE, SM_CXSMICON, SM_CYSMCAPTION, SM_CXSMSIZE, SM_CXMENUSIZE, SM_CXMINIMIZED, SM_CXFOCUSBORDER, SM_CXPADDEDBORDER};
    static const DWORD styles[] = {WS_POPUP, WS_BORDER, WS_DLGFRAME, WS_CAPTION, WS_OVERLAPPEDWINDOW, WS_POPUP | WS_THICKFRAME};
    int i;
    printf("dpi %u:", dpi);
    for (i = 0; i < 20; i++)
        printf(" %d", GetSystemMetricsForDpi(metrics[i], dpi));
    printf("; the screen %d\n", GetSystemMetricsForDpi(SM_CXSCREEN, dpi) == GetSystemMetrics(SM_CXSCREEN));
    for (i = 0; i < 12; i++) {
        RECT r = {0, 0, 100, 100};
        BOOL ok = AdjustWindowRectExForDpi(&r, styles[i / 2], i & 1, 0, dpi);
        printf("  style %08lx menu %d: %d, %ld %ld %ld %ld\n", styles[i / 2], i & 1, ok, r.left, r.top, r.right, r.bottom);
    }
}

static void parameters(UINT dpi)
{
    NONCLIENTMETRICSW n;
    ICONMETRICSW c;
    LOGFONTW f;
    BOOL r;
    n.cbSize = sizeof n;
    r = SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS, sizeof n, &n, 0, dpi);
    printf("dpi %u: %d, border %d, scroll %d, caption %d %d %ld, small %d %d, menu %d %d, message %ld, padding %d\n", dpi, r, n.iBorderWidth, n.iScrollWidth, n.iCaptionWidth, n.iCaptionHeight,
           n.lfCaptionFont.lfHeight, n.iSmCaptionWidth, n.iSmCaptionHeight, n.iMenuWidth, n.iMenuHeight, n.lfMessageFont.lfHeight, n.iPaddedBorderWidth);
    c.cbSize = sizeof c;
    r = SystemParametersInfoForDpi(SPI_GETICONMETRICS, sizeof c, &c, 0, dpi);
    printf("  icons: %d, %d %d, wrap %d, font %ld\n", r, c.iHorzSpacing, c.iVertSpacing, c.iTitleWrap, c.lfFont.lfHeight);
    r = SystemParametersInfoForDpi(SPI_GETICONTITLELOGFONT, sizeof f, &f, 0, dpi);
    printf("  icon titles: %d, %ld %ls\n", r, f.lfHeight, f.lfFaceName);
}

int main(int argc, char **argv)
{
    static const int ways[] = {0, -1, -2, -3, -4, -5, -6, -7, -8};
    int i;
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc > 1) {
        i = atoi(argv[1]);
        if (i == -8)
            thread();
        else
            one(i);
        return 0;
    }
    for (i = 0; i < 9; i++) {
        char line[600], self[MAX_PATH];
        STARTUPINFOA si = {sizeof si};
        PROCESS_INFORMATION pi;
        printf("-- %d\n", ways[i]);
        GetModuleFileNameA(NULL, self, sizeof self);
        sprintf(line, "\"%s\" %d", self, ways[i]);
        if (!CreateProcessA(NULL, line, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
            printf("CreateProcess: error %lu\n", GetLastError());
            return 1;
        }
        WaitForSingleObject(pi.hProcess, INFINITE);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
    printf("-- contexts\n");
    contexts();
    printf("-- sizes\n");
    sizes(0);
    sizes(48);
    sizes(96);
    sizes(120);
    sizes(144);
    sizes(192);
    parameters(96);
    parameters(120);
    parameters(144);
    parameters(192);
    {
        RECT r;
        BOOL ok;
        DWORD e;
        SetLastError(77);
        ok = SystemParametersInfoForDpi(SPI_GETWORKAREA, 0, &r, 0, 96);
        e = GetLastError();
        printf("another setting: %d (error %lu)\n", ok, e);
    }
    return 0;
}
