/* ChangeDisplaySettings where it changes nothing: what it refuses, CDS_TEST,
   the mode in use set again, and the mode the registry keeps. It checks
   itself: a line for each answer that is not the one its documentation
   gives, or else "ok". (What a change does to windows is in
   desktop/tests/programs/winsizes.c, on a screen that has other sizes.) */
// opos only: on Windows it would set the screen's mode
// libs: user32
#include <stdio.h>
#include <string.h>
#include <windows.h>

static int failed;

static void expect(const char *what, LONG got, LONG want)
{
    if (got != want) {
        printf("%s: %ld, not %ld\n", what, got, want);
        failed = 1;
    }
}

#define EXPECT(call, want) expect(#call, (LONG)(call), (want))

int main(void)
{
    static const WCHAR screen[] = L"\\\\.\\DISPLAY1";
    DEVMODEW now, d;
    DEVMODEA a;
    memset(&now, 0, sizeof now);
    now.dmSize = sizeof now;
    EXPECT(EnumDisplaySettingsW(NULL, ENUM_CURRENT_SETTINGS, &now), 1);

    EXPECT(ChangeDisplaySettingsW(&now, CDS_TEST), DISP_CHANGE_SUCCESSFUL);
    EXPECT(ChangeDisplaySettingsW(&now, 0), DISP_CHANGE_SUCCESSFUL);
    EXPECT(ChangeDisplaySettingsExW(screen, &now, NULL, 0, NULL), DISP_CHANGE_SUCCESSFUL);
    EXPECT(ChangeDisplaySettingsExW(L"nothing", &now, NULL, CDS_TEST, NULL), DISP_CHANGE_BADPARAM);
    EXPECT(ChangeDisplaySettingsExW(NULL, &now, GetDesktopWindow(), CDS_TEST, NULL), DISP_CHANGE_BADPARAM);
    EXPECT(ChangeDisplaySettingsW(&now, 0x80000000), DISP_CHANGE_BADFLAGS);

    d = now;
    d.dmPelsWidth = 12345;
    EXPECT(ChangeDisplaySettingsW(&d, CDS_TEST), DISP_CHANGE_BADMODE);
    EXPECT(ChangeDisplaySettingsW(&d, 0), DISP_CHANGE_BADMODE);
    /* a field that is not given is as it is now */
    d.dmFields &= ~DM_PELSWIDTH;
    EXPECT(ChangeDisplaySettingsW(&d, CDS_TEST), DISP_CHANGE_SUCCESSFUL);
    d = now;
    d.dmBitsPerPel = 16;
    EXPECT(ChangeDisplaySettingsW(&d, CDS_TEST), DISP_CHANGE_BADMODE);
    d = now;
    d.dmFields |= DM_DISPLAYFREQUENCY;
    d.dmDisplayFrequency = 999;
    EXPECT(ChangeDisplaySettingsW(&d, CDS_TEST), DISP_CHANGE_BADMODE);
    d.dmDisplayFrequency = 1;
    EXPECT(ChangeDisplaySettingsW(&d, CDS_TEST), DISP_CHANGE_SUCCESSFUL);
    d = now;
    d.dmSize = 20;
    EXPECT(ChangeDisplaySettingsW(&d, CDS_TEST), DISP_CHANGE_BADPARAM);

    memset(&a, 0, sizeof a);
    a.dmSize = sizeof a;
    EXPECT(EnumDisplaySettingsA(NULL, ENUM_CURRENT_SETTINGS, &a), 1);
    EXPECT(ChangeDisplaySettingsA(&a, CDS_TEST), DISP_CHANGE_SUCCESSFUL);
    EXPECT(ChangeDisplaySettingsExA("\\\\.\\display1", &a, NULL, CDS_TEST, NULL), DISP_CHANGE_SUCCESSFUL);
    a.dmPelsHeight = 5;
    EXPECT(ChangeDisplaySettingsA(&a, CDS_TEST), DISP_CHANGE_BADMODE);

    EXPECT(ChangeDisplaySettingsW(&now, CDS_UPDATEREGISTRY | CDS_NORESET), DISP_CHANGE_SUCCESSFUL);
    memset(&d, 0, sizeof d);
    EXPECT(EnumDisplaySettingsW(NULL, ENUM_REGISTRY_SETTINGS, &d), 1);
    EXPECT(d.dmPelsWidth, now.dmPelsWidth);
    EXPECT(d.dmPelsHeight, now.dmPelsHeight);
    EXPECT(ChangeDisplaySettingsW(NULL, 0), DISP_CHANGE_SUCCESSFUL);
    if (!failed) printf("ok\n");
    return failed;
}
