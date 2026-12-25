/* The screen's gamma ramp is neutral and stays it, and there is neither a
   pixel format nor a colour profile. It checks itself: a line for each thing
   that is not so, or else "ok". */
// opos only: Windows would change the screen's colours, and has OpenGL
// libs: gdi32 user32
#include <windows.h>
#include <stdio.h>

static WORD ramp[3][256];
static int failed;

/* Gives the call's answer and its error, and clears the error for the next. */
static void check(const char *what, int answer, int wanted, DWORD error)
{
    DWORD e = GetLastError();
    if (answer != wanted || e != error) {
        printf("%s: %d, %lu\n", what, answer, e);
        failed++;
    }
    SetLastError(77);
}

int main(void)
{
    PIXELFORMATDESCRIPTOR pfd = {sizeof pfd, 1, PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER, PFD_TYPE_RGBA, 32};
    HDC dc = GetDC(NULL);
    WCHAR name[260];
    DWORD n = 260;
    int i, r;

    SetLastError(77);
    r = GetDeviceGammaRamp(dc, ramp);
    check("the ramp", r, 1, 0);
    r = !ramp[0][0] && ramp[1][128] == 0x8080 && ramp[2][255] == 0xFFFF;
    check("neutral", r, 1, 77);
    r = SetDeviceGammaRamp(dc, ramp);
    check("set to the same", r, 1, 77);
    for (i = 0; i < 256; i++)
        ramp[0][i] = ramp[1][i] = ramp[2][i] = (WORD)(i << 8);
    r = SetDeviceGammaRamp(dc, ramp);
    check("set without the low bytes", r, 1, 77);
    ramp[1][100] += 0x500;
    r = SetDeviceGammaRamp(dc, ramp);
    check("set brighter", r, 0, ERROR_NOT_SUPPORTED);
    r = GetDeviceGammaRamp(dc, ramp) && ramp[1][100] == 100 * 257;
    check("still neutral", r, 1, 0);

    r = ChoosePixelFormat(dc, &pfd);
    check("a format chosen", r, 0, ERROR_INVALID_PIXEL_FORMAT);
    r = DescribePixelFormat(dc, 1, sizeof pfd, &pfd);
    check("a format described", r, 0, ERROR_INVALID_PIXEL_FORMAT);
    r = SetPixelFormat(dc, 1, &pfd);
    check("a format set", r, 0, ERROR_INVALID_PIXEL_FORMAT);
    r = GetICMProfileW(dc, &n, name);
    check("a profile", r, 0, ERROR_FILE_NOT_FOUND);
    ReleaseDC(NULL, dc);
    if (!failed)
        printf("ok\n");
    return failed;
}
