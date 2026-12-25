/* mpr on a computer without network drives. Drive Q is taken for one that is
   not connected; nothing is connected or looked for. */
// libs: mpr
#include <windows.h>
#include <stdio.h>
#include <winnetwk.h>

static void shown(const char *what, DWORD result, DWORD e)
{
    printf("%s: %lu, the last error %s\n", what, result, result == e ? "too" : "differs");
}

int main(void)
{
    static const WCHAR *const devices[] = {L"C:", L"c:", L"Q:", L"C", L"C:\\", L"Q:\\x\\y", L"1:", L"", L"foo"};
    static const WCHAR *const paths[] = {L"C:\\x", L"C:", L"C:x", L"Q:\\x", L"x", L""};
    WCHAR b[300];
    char a[300], line[60];
    HANDLE h;
    DWORD n, r, i;
    for (i = 0; i < 9; i++) {
        n = 300;
        SetLastError(7);
        r = WNetGetConnectionW(devices[i], b, &n);
        sprintf(line, "connection %ls", devices[i]);
        shown(line, r, GetLastError());
    }
    for (i = 0; i < 6; i++) {
        n = 300;
        SetLastError(7);
        r = WNetGetUniversalNameW(paths[i], UNIVERSAL_NAME_INFO_LEVEL, b, &n);
        sprintf(line, "universal %ls", paths[i]);
        shown(line, r, GetLastError());
    }
    n = 300;
    r = WNetGetConnectionA("C:", a, &n);
    shown("narrow", r, GetLastError());
    r = WNetGetConnectionA(NULL, a, &n);
    shown("null", r, GetLastError());
    r = WNetGetUniversalNameW(NULL, 1, b, &n);
    shown("universal null", r, GetLastError());
    r = WNetGetUniversalNameW(L"C:\\x", 7, b, &n);
    shown("no such level", r, GetLastError());
    r = WNetOpenEnumW(99, RESOURCETYPE_ANY, 0, NULL, &h);
    shown("list, scope", r, GetLastError());
    r = WNetOpenEnumW(RESOURCE_GLOBALNET, 99, 0, NULL, &h);
    shown("list, type", r, GetLastError());
    r = WNetOpenEnumW(RESOURCE_GLOBALNET, RESOURCETYPE_ANY, 0, NULL, NULL);
    shown("list to null", r, GetLastError());
    i = 1;
    r = WNetEnumResourceW(NULL, &i, b, &n);
    shown("next of null", r, GetLastError());
    r = WNetCloseEnum(NULL);
    shown("close null", r, GetLastError());
    r = WNetAddConnection2W(NULL, NULL, NULL, 0);
    shown("add null", r, GetLastError());
    r = WNetCancelConnection2W(NULL, 0, TRUE);
    shown("cancel null", r, GetLastError());
    return 0;
}
