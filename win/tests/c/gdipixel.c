/* Pixel formats, gamma ramps and colour profiles of what has none: no DC, a
   DC in memory, a DC of the screen nobody has given a format. */
// libs: gdi32 user32
#include <windows.h>
#include <stdio.h>

static void ask(const char *what, HDC dc)
{
    PIXELFORMATDESCRIPTOR pfd = {sizeof pfd, 1, PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER, PFD_TYPE_RGBA, 32};
    WORD ramp[3][256];
    WCHAR name[4];
    DWORD e;
    int r;

    SetLastError(77);
    r = GetPixelFormat(dc);
    e = GetLastError();
    printf("%s: GetPixelFormat %d, %lu\n", what, r, e);
    SetLastError(77);
    r = SetPixelFormat(dc, 0, &pfd);
    e = GetLastError();
    printf("  SetPixelFormat 0: %d, %lu\n", r, e);
    SetLastError(77);
    r = SwapBuffers(dc);
    e = GetLastError();
    printf("  SwapBuffers: %d, %lu\n", r, e);
    SetLastError(77);
    r = GetDeviceGammaRamp(dc, NULL);
    e = GetLastError();
    printf("  GetDeviceGammaRamp to nothing: %d, %lu\n", r, e);
    SetLastError(77);
    r = SetDeviceGammaRamp(dc, NULL);
    e = GetLastError();
    printf("  SetDeviceGammaRamp of nothing: %d, %lu\n", r, e);
    SetLastError(77);
    r = GetICMProfileW(dc, NULL, name);
    e = GetLastError();
    printf("  GetICMProfile without a size: %d, %lu\n", r, e);
    if (dc && GetObjectType(dc) == OBJ_DC)
        return;
    printf("  GetDeviceGammaRamp: %d\n", GetDeviceGammaRamp(dc, ramp));
}

int main(void)
{
    HDC mem = CreateCompatibleDC(NULL), screen = GetDC(NULL);
    HDC made = CreateDCW(L"DISPLAY", NULL, NULL, NULL);
    HWND w = CreateWindowW(L"STATIC", L"", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    HDC window = GetDC(w);
    WORD ramp[3][256];
    int i, up = 1, r;

    ask("no DC", NULL);
    ask("not a DC", (HDC)(ULONG_PTR)0x1234);
    ask("memory", mem);
    ask("screen", screen);
    ask("window", window);
    r = GetDeviceGammaRamp(screen, ramp);
    for (i = 1; i < 256; i++)
        up &= ramp[0][i] >= ramp[0][i - 1] && ramp[1][i] >= ramp[1][i - 1] && ramp[2][i] >= ramp[2][i - 1];
    printf("the screen's ramp: %d, rising %d, of a DC of its own %d\n", r, up, GetDeviceGammaRamp(made, ramp));
    ReleaseDC(w, window);
    ReleaseDC(NULL, screen);
    DeleteDC(made);
    DeleteDC(mem);
    return 0;
}
