/* What a program is told of the system's version, which depends on its
 * manifest. For k32man10.c and k32man81.c, which have one each. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef LONG(WINAPI *RTL_GET_VERSION)(OSVERSIONINFOW *);

static void at_least(DWORD major, DWORD minor)
{
    OSVERSIONINFOEXW v;
    DWORDLONG mask = VerSetConditionMask(0, VER_MAJORVERSION, VER_GREATER_EQUAL);
    BOOL ok;
    memset(&v, 0, sizeof v);
    v.dwOSVersionInfoSize = sizeof v;
    v.dwMajorVersion = major;
    v.dwMinorVersion = minor;
    ok = VerifyVersionInfoW(&v, VER_MAJORVERSION | VER_MINORVERSION, VerSetConditionMask(mask, VER_MINORVERSION, VER_GREATER_EQUAL));
    printf("at least %lu.%lu: %d\n", major, minor, ok);
}

static void file_version(const char *what, const char *name)
{
    static char data[10000];
    VS_FIXEDFILEINFO *info;
    UINT n;
    if (GetFileVersionInfoA(name, 0, sizeof data, data) && VerQueryValueA(data, "\\", (void **)&info, &n))
        printf("%s: file %d.%d, product %d.%d\n", what, HIWORD(info->dwFileVersionMS), LOWORD(info->dwFileVersionMS), HIWORD(info->dwProductVersionMS), LOWORD(info->dwProductVersionMS));
    else
        printf("%s: none\n", what);
}

static void tell(void)
{
    RTL_GET_VERSION truth = (RTL_GET_VERSION)(void *)GetProcAddress(GetModuleHandleA("ntdll"), "RtlGetVersion");
    OSVERSIONINFOW v = {sizeof v}, t = {sizeof t};
    char path[MAX_PATH + 20];
    DWORD version, e;
    SetLastError(77);
    version = GetVersion();
    e = GetLastError();
    GetVersionExW(&v);
    truth(&t);
    printf("GetVersion %d.%d, last error %lu\n", LOBYTE(version), HIBYTE(version), e);
    printf("GetVersionEx %lu.%lu, the same build: %d\n", v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber == HIWORD(version));
    printf("RtlGetVersion %lu.%lu, that build: %d\n", t.dwMajorVersion, t.dwMinorVersion, v.dwBuildNumber == t.dwBuildNumber);
    at_least(6, 2);
    at_least(6, 3);
    at_least(6, 4);
    at_least(10, 0);
    at_least(10, 1);
    GetSystemDirectoryA(path, MAX_PATH);
    strcat(path, "\\kernel32.dll");
    file_version("by its path", path);
    file_version("by its name", "kernel32.dll");
}
