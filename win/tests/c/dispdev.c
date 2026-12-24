/* EnumDisplayDevices: how much of the structure is written for each cb, the
   adapter and its monitor, what a wrong device or number gives, and that
   the names it gives open the screen's device context. Queries only. What
   the devices are called is the computer's: only its form is printed. */
// libs: user32 gdi32
#include <stdio.h>
#include <string.h>
#include <windows.h>

static union {
    DISPLAY_DEVICEW w;
    DISPLAY_DEVICEA a;
    unsigned char bytes[1024];
} u;

/* Which fields hold something, and where the call stopped writing. */
static void sized(int ansi, DWORD cb)
{
    int r, end = 1024;
    memset(&u, 0xCC, sizeof u);
    u.w.cb = cb;
    SetLastError(77);
    r = ansi ? EnumDisplayDevicesA(NULL, 0, &u.a, 0) : EnumDisplayDevicesW(NULL, 0, &u.w, 0);
    while (end > 0 && u.bytes[end - 1] == 0xCC) end--;
    printf("%s, cb %lu: %d, error %lu, cb now %lu, written to %d:", ansi ? "ANSI" : "wide", cb, r, GetLastError(), u.w.cb, end);
    if (ansi) {
        if (cb >= 36) printf(" name \"%s\"", u.a.DeviceName);
        if (cb >= 164) printf(" string %d", u.a.DeviceString[0] != 0);
        if (cb >= 168) printf(" flags %lx", u.a.StateFlags);
        if (cb >= 296) printf(" id %d", u.a.DeviceID[0] != 0);
        if (cb >= 424) printf(" key %d", u.a.DeviceKey[0] != 0);
    } else {
        if (cb >= 68) printf(" name \"%ls\"", u.w.DeviceName);
        if (cb >= 324) printf(" string %d", u.w.DeviceString[0] != 0);
        if (cb >= 328) printf(" flags %lx", u.w.StateFlags);
        if (cb >= 584) printf(" id %d", u.w.DeviceID[0] != 0);
        if (cb >= 840) printf(" key %d", u.w.DeviceKey[0] != 0);
    }
    printf("\n");
}

static int starts(const WCHAR *s, const WCHAR *with)
{
    return _wcsnicmp(s, with, wcslen(with)) == 0;
}

static void of(const char *what, const WCHAR *device, DWORD n, DWORD flags)
{
    DISPLAY_DEVICEW d;
    int r, zero = 1, i;
    memset(&d, 0xCC, sizeof d);
    d.cb = sizeof d;
    SetLastError(77);
    r = EnumDisplayDevicesW(device, n, &d, flags);
    for (i = 4; i < (int)sizeof d; i++) zero &= ((unsigned char *)&d)[i] == 0;
    printf("%s, %lu, flags %lu: %d, error %lu, cb %lu", what, n, flags, r, GetLastError(), d.cb);
    if (!r) printf(", the rest %s\n", zero ? "cleared" : "not cleared");
    else
        printf(", \"%ls\", state %lx, id %s, key %s\n", d.DeviceName, d.StateFlags,
               starts(d.DeviceID, L"MONITOR\\") ? "MONITOR\\" : starts(d.DeviceID, L"\\\\?\\DISPLAY#") ? "\\\\?\\DISPLAY#" : "another",
               starts(d.DeviceKey, L"\\Registry\\Machine\\System\\CurrentControlSet\\Control\\Video\\") ? "Video"
               : starts(d.DeviceKey, L"\\Registry\\Machine\\System\\CurrentControlSet\\Control\\Class\\") ? "Class" : "another");
}

int main(void)
{
    static const DWORD wide[] = {0, 4, 68, 324, 328, 584, 840}, ansi[] = {0, 4, 36, 164, 168, 296, 424};
    const WCHAR *screen = L"\\\\.\\DISPLAY1";
    HDC dc;
    int i;
    for (i = 0; i < 7; i++) sized(0, wide[i]);
    for (i = 0; i < 7; i++) sized(1, ansi[i]);
    of("adapter", NULL, 0, 0);
    of("adapter", NULL, 1000, 0);
    of("its monitor", screen, 0, 0);
    of("its monitor", screen, 0, EDD_GET_DEVICE_INTERFACE_NAME);
    of("its monitor", screen, 1000, 0);
    of("in lower case", L"\\\\.\\display1", 0, 0);
    of("of no device", L"nothing", 0, 0);
    of("of an empty name", L"", 0, 0);
    of("of a monitor", L"\\\\.\\DISPLAY1\\Monitor0", 0, 0);

    dc = CreateDCW(L"DISPLAY", NULL, NULL, NULL);
    printf("CreateDC(DISPLAY): %d, as wide as the screen: %d\n", dc != NULL, GetDeviceCaps(dc, HORZRES) == GetSystemMetrics(SM_CXSCREEN));
    DeleteDC(dc);
    dc = CreateICW(screen, NULL, NULL, NULL);
    printf("CreateIC(its name): %d, as high as the screen: %d\n", dc != NULL, GetDeviceCaps(dc, VERTRES) == GetSystemMetrics(SM_CYSCREEN));
    DeleteDC(dc);
    return 0;
}
