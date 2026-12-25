/* A proxy that is not well-formed is refused, when the session is opened and
 * when it is set: never may a program that names one be made to go around
 * it. */
// libs: winhttp ws2_32
#include <windows.h>
#include <stdio.h>
#include <winhttp.h>

int main(void)
{
    static const WCHAR *names[] = {
        L"127.0.0.1", L"127.0.0.1:81", L"http://127.0.0.1:81", L"http=127.0.0.1:81;https=127.0.0.1:82", L"https=127.0.0.1:82", L"127.0.0.1:81 127.0.0.1:82",
        L"127.0.0.1:", L"127.0.0.1:x", L"127.0.0.1:-1", L"127.0.0.1:1x", L"http://127.0.0.1:81/", L"http://127.0.0.1:81/x", L"127.0.0.1:81#x", L"127.0.0.1:81?x",
        L"=127.0.0.1:81", L"https=127.0.0.1:x", L"http=127.0.0.1:81;https=127.0.0.1:x",
    };
    int i;
    for (i = 0; i < (int)(sizeof names / sizeof *names); i++) {
        WINHTTP_PROXY_INFO info = {WINHTTP_ACCESS_TYPE_NAMED_PROXY, (LPWSTR)names[i], NULL};
        HINTERNET s;
        DWORD error;
        BOOL ok;
        SetLastError(0);
        s = WinHttpOpen(L"tester", WINHTTP_ACCESS_TYPE_NAMED_PROXY, names[i], NULL, 0);
        error = GetLastError();
        printf("%ls: open %d, %lu", names[i], s != NULL, error);
        WinHttpCloseHandle(s);
        s = WinHttpOpen(L"tester", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
        SetLastError(0);
        ok = WinHttpSetOption(s, WINHTTP_OPTION_PROXY, &info, sizeof info);
        error = GetLastError();
        printf("; set %d, %lu\n", ok, error);
        WinHttpCloseHandle(s);
    }
    return 0;
}
