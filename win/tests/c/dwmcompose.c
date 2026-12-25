/* The desktop's composition: that there is one, its clock, transparent
   windows, thumbnails' errors. The windows are never shown. */
// libs: dwmapi user32
#include <windows.h>
#include <dwmapi.h>
#include <stdio.h>
#include <string.h>

static HWND make(DWORD style, HWND parent)
{
    return CreateWindowExW(0, L"dwmcompose", L"", style, 100, 100, 300, 200, parent, NULL, NULL, NULL);
}

static void timing(HWND w)
{
    DWM_TIMING_INFO a, b;
    LARGE_INTEGER frequency, now;
    HRESULT h;
    double hz;
    int i;
    memset(&a, 0, sizeof a);
    a.cbSize = sizeof a;
    b = a;
    QueryPerformanceFrequency(&frequency);
    h = DwmGetCompositionTimingInfo(NULL, &a);
    QueryPerformanceCounter(&now);
    hz = (double)a.rateRefresh.uiNumerator / a.rateRefresh.uiDenominator;
    printf("timing: %lx, a rate: %d", h, hz > 20 && hz < 1000);
    hz *= (double)a.qpcRefreshPeriod / (double)frequency.QuadPart;
    printf(", its period: %d", hz > 0.95 && hz < 1.05);
    printf(", the last frame: %d", a.qpcVBlank < (ULONGLONG)now.QuadPart + 4 * a.qpcRefreshPeriod && a.qpcVBlank + frequency.QuadPart > (ULONGLONG)now.QuadPart);
    h = S_OK;
    for (i = 0; i < 10; i++)
        h |= DwmFlush();
    DwmGetCompositionTimingInfo(NULL, &b);
    printf(", ten frames on: %lx %d\n", h, b.qpcVBlank > a.qpcVBlank);
    printf("of a window: %lx, no pointer: %lx", DwmGetCompositionTimingInfo(w, &a), DwmGetCompositionTimingInfo(NULL, NULL));
    a.cbSize = 5;
    printf(", a wrong size: %lx\n", DwmGetCompositionTimingInfo(NULL, &a));
}

static void glass(HWND framed, HWND child, HWND popup)
{
    MARGINS none = {0, 0, 0, 0}, all = {-1, -1, -1, -1}, one = {1, 1, 1, 1};
    DWM_BLURBEHIND blur = {DWM_BB_ENABLE, TRUE, NULL, FALSE};
    printf("extend: %lx %lx, popup: %lx %lx", DwmExtendFrameIntoClientArea(framed, &all), DwmExtendFrameIntoClientArea(framed, &none), DwmExtendFrameIntoClientArea(popup, &one), DwmExtendFrameIntoClientArea(popup, &none));
    printf(", none: %lx, bad: %lx, child: %lx\n", DwmExtendFrameIntoClientArea(NULL, &all), DwmExtendFrameIntoClientArea((HWND)(ULONG_PTR)0x1234, &all), DwmExtendFrameIntoClientArea(child, &all));
    printf("blur: %lx", DwmEnableBlurBehindWindow(popup, &blur));
    blur.fEnable = FALSE;
    printf(" %lx, child: %lx, none: %lx, no pointer: %lx", DwmEnableBlurBehindWindow(popup, &blur), DwmEnableBlurBehindWindow(child, &blur), DwmEnableBlurBehindWindow(NULL, &blur), DwmEnableBlurBehindWindow(popup, NULL));
    blur.dwFlags = 0;
    printf(", no flags: %lx", DwmEnableBlurBehindWindow(popup, &blur));
    blur.dwFlags = 0x10;
    printf(", unknown ones: %lx\n", DwmEnableBlurBehindWindow(popup, &blur));
}

static void messages(HWND w)
{
    static const UINT M[] = {0, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCPAINT, WM_NCACTIVATE, WM_NCMOUSEMOVE, WM_PAINT};
    LRESULT r = 77;
    int i;
    printf("handled:");
    for (i = 0; i < 7; i++)
        printf(" %d", DwmDefWindowProc(w, M[i], 0, MAKELPARAM(250, 110), &r));
    printf(", result: %d, no pointer: %d\n", (int)r, DwmDefWindowProc(w, WM_NCHITTEST, 0, 0, NULL));
}

int main(void)
{
    WNDCLASSW c = {0};
    HWND framed, child, popup;
    HTHUMBNAIL t = NULL;
    BOOL on = 5, opaque;
    DWORD color;
    HRESULT h;
    c.lpfnWndProc = DefWindowProcW;
    c.lpszClassName = L"dwmcompose";
    RegisterClassW(&c);
    framed = make(WS_OVERLAPPEDWINDOW, NULL);
    child = make(WS_CHILD, framed);
    popup = make(WS_POPUP, NULL);
    h = DwmIsCompositionEnabled(&on);
    printf("on: %lx %d, no pointer: %lx\n", h, on, DwmIsCompositionEnabled(NULL));
    timing(framed);
    glass(framed, child, popup);
    messages(framed);
    printf("colour: %lx %lx\n", DwmGetColorizationColor(&color, &opaque), DwmGetColorizationColor(NULL, NULL));
    printf("thumbnail of itself: %lx, on none: %lx, of none: %lx", DwmRegisterThumbnail(framed, framed, &t), DwmRegisterThumbnail(NULL, popup, &t), DwmRegisterThumbnail(framed, (HWND)(ULONG_PTR)0x1234, &t));
    printf(", none's end: %lx, size: %lx\n", DwmUnregisterThumbnail((HTHUMBNAIL)(ULONG_PTR)0x1234), DwmQueryThumbnailSourceSize(NULL, NULL));
    printf("no bitmap: %lx %lx, stale ones: %lx\n", DwmSetIconicThumbnail(framed, NULL, 0), DwmSetIconicLivePreviewBitmap(framed, NULL, NULL, 0), DwmInvalidateIconicBitmaps(framed));
    printf("gone: %lx %lx %lx\n", DwmSetDxFrameDuration(framed, 1), DwmModifyPreviousDxFrameDuration(framed, 1, FALSE), DwmAttachMilContent(framed));
    return 0;
}
