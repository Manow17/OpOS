/* EnumDisplaySettings and its Ex and ANSI forms: which bytes of DEVMODE are
   written, what dmSize and dmDriverExtra do, the modes' order of fields, and
   how the current mode agrees with GetSystemMetrics and GetDeviceCaps.
   Queries only: nothing here sets a mode. What depends on the computer (the
   modes themselves, how much dmDriverExtra a driver has) is only compared
   with itself, or left out. */
// libs: user32 gdi32
#include <stdio.h>
#include <string.h>
#include <windows.h>

#define FILL 0xCC

static union {
    DEVMODEW w;
    DEVMODEA a;
    unsigned char bytes[512];
} u;

/* The ranges of bytes a call wrote: those that differ after both fills. */
static unsigned char first[512], second[512];

static void ranges(void)
{
    int i = 0;
    while (i < 512) {
        int from = i;
        while (i < 512 && (first[i] != FILL || second[i] != (unsigned char)~FILL)) i++;
        if (i > from) printf(" %d-%d", from, i);
        if (i == from) i++;
    }
}

typedef int (*call)(int size, int extra);

static void written(const char *what, call c, int size, int extra)
{
    int r = 0, i;
    DWORD e;
    for (i = 0; i < 2; i++) {
        memset(u.bytes, i ? ~FILL : FILL, sizeof u);
        SetLastError(77);
        r = c(size, extra);
        e = GetLastError();
        memcpy(i ? second : first, u.bytes, sizeof u);
    }
    printf("%s, %d + %d: %d, error %lu, wrote", what, size, extra, r, e);
    ranges();
    printf("\n");
}

static DWORD number;
static const WCHAR *device;

static int plain_w(int size, int extra)
{
    int r;
    u.w.dmSize = (WORD)size, u.w.dmDriverExtra = (WORD)extra;
    r = EnumDisplaySettingsW(device, number, &u.w);
    printf("  now %u + %u\n", u.w.dmSize, u.w.dmDriverExtra);
    return r;
}

static int ex_w(int size, int extra)
{
    int r;
    u.w.dmSize = (WORD)size, u.w.dmDriverExtra = (WORD)extra;
    r = EnumDisplaySettingsExW(device, number, &u.w, 0);
    printf("  now %u + %u\n", u.w.dmSize, u.w.dmDriverExtra);
    return r;
}

static int plain_a(int size, int extra)
{
    int r;
    u.a.dmSize = (WORD)size, u.a.dmDriverExtra = (WORD)extra;
    r = EnumDisplaySettingsA(NULL, number, &u.a);
    printf("  now %u + %u, \"%s\"\n", u.a.dmSize, u.a.dmDriverExtra, u.a.dmDeviceName);
    return r;
}

static void fields(const char *what, DWORD n)
{
    DEVMODEW d;
    int r;
    memset(&d, 0, sizeof d);
    d.dmSize = sizeof d;
    r = EnumDisplaySettingsW(NULL, n, &d);
    /* (A listed mode may come with a scaling, dmDisplayFixedOutput.) */
    printf("%s: %d, \"%ls\", versions %x %x, fields %lx, position %ld,%ld, turned %lu, form \"%ls\", %u per inch, %lu bits, flags %lx\n", what, r, d.dmDeviceName, d.dmSpecVersion,
           d.dmDriverVersion, d.dmFields & ~(n < 0xFFFFFFF0 ? DM_DISPLAYFIXEDOUTPUT : 0), d.dmPosition.x, d.dmPosition.y, d.dmDisplayOrientation, d.dmFormName, d.dmLogPixels, d.dmBitsPerPel,
           d.dmDisplayFlags);
}

static void named(const char *what, const WCHAR *name, DWORD n)
{
    DEVMODEW d;
    int r;
    memset(&d, 0, sizeof d);
    SetLastError(77);
    r = EnumDisplaySettingsW(name, n, &d);
    printf("%s: %d, error %lu, a size %s\n", what, r, GetLastError(), d.dmPelsWidth ? "given" : "not given");
}

int main(void)
{
    DEVMODEW now, d;
    DWORD n, i, listed = 0, other = 0;
    HDC dc = GetDC(NULL);

    number = ENUM_CURRENT_SETTINGS;
    written("the current one", plain_w, sizeof(DEVMODEW), 0);
    written("the current one", plain_w, 0, 0);
    written("the current one", plain_w, 300, 40);
    written("the current one, Ex", ex_w, sizeof(DEVMODEW), 0);
    written("the current one, Ex", ex_w, 188, 0);
    written("the current one, Ex", ex_w, sizeof(DEVMODEW), 16);
    written("the current one, ANSI", plain_a, sizeof(DEVMODEA), 0);
    written("the current one, ANSI", plain_a, 0, 0);
    number = 0;
    written("mode 0", plain_w, sizeof(DEVMODEW), 0);
    number = 1000000;
    written("mode 1000000", plain_w, sizeof(DEVMODEW), 0);
    number = 0;
    device = L"nothing";
    written("of no device", plain_w, sizeof(DEVMODEW), 0);

    fields("current", ENUM_CURRENT_SETTINGS);
    fields("registry", ENUM_REGISTRY_SETTINGS);
    fields("mode 0", 0);

    named("no name", NULL, ENUM_CURRENT_SETTINGS);
    named("\\\\.\\DISPLAY1", L"\\\\.\\DISPLAY1", ENUM_CURRENT_SETTINGS);
    named("\\\\.\\display1", L"\\\\.\\display1", ENUM_CURRENT_SETTINGS);
    named("an empty name", L"", ENUM_CURRENT_SETTINGS);
    named("DISPLAY1", L"DISPLAY1", ENUM_CURRENT_SETTINGS);
    named("\\\\.\\DISPLAY9", L"\\\\.\\DISPLAY9", ENUM_CURRENT_SETTINGS);

    memset(&now, 0, sizeof now);
    now.dmSize = sizeof now;
    EnumDisplaySettingsW(NULL, ENUM_CURRENT_SETTINGS, &now);
    for (n = 0;; n++) {
        memset(&d, 0, sizeof d);
        d.dmSize = sizeof d;
        if (!EnumDisplaySettingsW(NULL, n, &d)) break;
        if (d.dmPelsWidth == now.dmPelsWidth && d.dmPelsHeight == now.dmPelsHeight && d.dmDisplayFrequency == now.dmDisplayFrequency) listed = 1;
        if (d.dmBitsPerPel != 32) other++;
    }
    printf("there are modes: %d; the current one is listed: %lu; not of 32 bits: %lu\n", n > 0, listed, other);
    for (i = 0; EnumDisplaySettingsExW(NULL, i, &d, EDS_RAWMODE); i++) {}
    printf("raw modes: %s\n", i >= n ? "no fewer" : "fewer");

    printf("GetSystemMetrics agrees: %d\n", GetSystemMetrics(SM_CXSCREEN) == (int)now.dmPelsWidth && GetSystemMetrics(SM_CYSCREEN) == (int)now.dmPelsHeight);
    printf("GetDeviceCaps agrees: %d\n", GetDeviceCaps(dc, HORZRES) == (int)now.dmPelsWidth && GetDeviceCaps(dc, VERTRES) == (int)now.dmPelsHeight);
    printf("DESKTOPHORZRES agrees: %d\n", GetDeviceCaps(dc, DESKTOPHORZRES) == (int)now.dmPelsWidth && GetDeviceCaps(dc, DESKTOPVERTRES) == (int)now.dmPelsHeight);
    ReleaseDC(NULL, dc);
    return 0;
}
