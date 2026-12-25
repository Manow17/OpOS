/* The window station and the desktop a program runs on, by name as games and
   crash reporters ask (services have others): GetProcessWindowStation,
   GetThreadDesktop, OpenInputDesktop, GetUserObjectInformation. */
// libs: user32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define SAY(what, call) do { long long v_; DWORD e_; SetLastError(77); v_ = (long long)(call); e_ = GetLastError(); printf("%s: %lld (error %lu)\n", what, v_, e_); } while (0)

static void about(const char *what, HANDLE h)
{
    static const char *const names[] = {"flags", "name", "type", "sid", "heap", "io"};
    DWORD n, got;
    BYTE b[256];
    int k;
    BOOL ok;
    printf("-- %s: %d\n", what, h != NULL);
    for (k = 1; k <= 7; k++) {
        const char *name = k <= 6 ? names[k - 1] : "7";
        /* (The heap's size, who the user is and who has the screen differ.) */
        if (k == UOI_USER_SID || k == 5)
            continue;
        memset(b, 0x55, sizeof b);
        got = 99;
        SetLastError(77);
        ok = GetUserObjectInformationW(h, k, NULL, 0, &got);
        printf("  %s, no room: %d, needs %lu (error %lu)\n", name, ok, got, GetLastError());
        got = 99;
        SetLastError(77);
        ok = GetUserObjectInformationW(h, k, b, sizeof b, &got);
        printf("  %s: %d, %lu (error %lu)", name, ok, got, GetLastError());
        if (ok && (k == UOI_NAME || k == UOI_TYPE))
            printf(" [%ls]", (WCHAR *)b);
        if (ok && k == UOI_FLAGS)
            printf(" inherit %d, flags %lx", ((USEROBJECTFLAGS *)b)->fInherit, ((USEROBJECTFLAGS *)b)->dwFlags);
        if (ok && k == UOI_IO)
            printf(" %d", *(BOOL *)b);
        printf("\n");
    }
    n = 0;
    SetLastError(77);
    ok = GetUserObjectInformationA(h, UOI_NAME, b, 3, &n);
    printf("  A, too small: %d, %lu (error %lu)\n", ok, n, GetLastError());
    ok = GetUserObjectInformationA(h, UOI_NAME, b, sizeof b, &n);
    printf("  A: %d, %lu [%s]\n", ok, n, (char *)b);
    SAY("  no length asked for", GetUserObjectInformationA(h, UOI_NAME, b, sizeof b, NULL));
}

static DWORD WINAPI other(void *main_desk)
{
    printf("another thread's: %d\n", GetThreadDesktop(GetCurrentThreadId()) == (HDESK)main_desk);
    return 0;
}

int main(void)
{
    HWINSTA s = GetProcessWindowStation();
    HDESK d = GetThreadDesktop(GetCurrentThreadId()), i;
    HANDLE t;
    DWORD n = 0;
    char b[8];

    setvbuf(stdout, NULL, _IONBF, 0);
    about("the station", s);
    about("the desktop", d);
    printf("the same again: %d %d\n", GetProcessWindowStation() == s, GetThreadDesktop(GetCurrentThreadId()) == d);
    t = CreateThread(NULL, 0, other, d, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    i = OpenInputDesktop(0, FALSE, DESKTOP_READOBJECTS);
    about("the one with the input", i);
    printf("another handle: %d\n", i != d);
    SAY("closed", CloseDesktop(i));
    SAY("closed twice", CloseDesktop(i));
    SAY("the thread's own", CloseDesktop(d));
    SAY("the process's station", CloseWindowStation(s));
    SAY("a thread that is not there", GetThreadDesktop(3) != NULL);
    SAY("not an object", GetUserObjectInformationA((HANDLE)0x1234, UOI_NAME, b, 8, &n));
    SAY("no object", GetUserObjectInformationA(NULL, UOI_NAME, b, 8, &n));
    SAY("SetThreadDesktop, the same", SetThreadDesktop(d));
    SAY("SetProcessWindowStation, the same", SetProcessWindowStation(s));
    SAY("SetThreadDesktop, none", SetThreadDesktop(NULL));
    SAY("OpenDesktop Default", (t = OpenDesktopA("Default", 0, FALSE, DESKTOP_READOBJECTS)) != NULL);
    SAY("  closed", CloseDesktop(t));
    SAY("OpenDesktop, none such", OpenDesktopA("opos-none", 0, FALSE, DESKTOP_READOBJECTS) != NULL);
    SAY("OpenWindowStation WinSta0", (t = OpenWindowStationA("winsta0", FALSE, WINSTA_READATTRIBUTES)) != NULL);
    SAY("  closed", CloseWindowStation(t));
    SAY("OpenWindowStation, none such", OpenWindowStationA("opos-none", FALSE, WINSTA_READATTRIBUTES) != NULL);
    return 0;
}
