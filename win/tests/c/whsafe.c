/* HTTPS with WinHTTP. OpOS has no TLS yet, and what was asked for as HTTPS
 * must never go out in the open: it is refused when it is sent, and a
 * redirect to an HTTPS address ends the request. The web site here counts
 * what it was asked. */
// libs: winhttp ws2_32
// opos only: Windows has TLS
#include "helpers/httpsite.h"
#include <winhttp.h>

static int wrong;

static void check(const char *what, BOOL right)
{
    wrong += !right;
    printf("%s: %s\n", what, right ? "right" : "WRONG");
}

int main(void)
{
    LONG before;
    HINTERNET s, c, r;
    BOOL ok;
    setvbuf(stdout, NULL, _IONBF, 0);
    site_open();
    s = WinHttpOpen(L"tester/3", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    c = WinHttpConnect(s, L"127.0.0.1", site_port, 0);
    before = site_connections;
    r = WinHttpOpenRequest(c, L"GET", L"/hello", NULL, NULL, NULL, WINHTTP_FLAG_SECURE);
    SetLastError(0);
    ok = WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0);
    check("a safe request is refused", !ok && GetLastError() == ERROR_WINHTTP_SECURE_CHANNEL_ERROR);
    SetLastError(0);
    ok = WinHttpReceiveResponse(r, NULL);
    check("and has no answer", !ok && GetLastError() == ERROR_WINHTTP_INCORRECT_HANDLE_STATE);
    WinHttpCloseHandle(r);
    Sleep(100);
    check("nobody was asked", site_connections == before);

    r = WinHttpOpenRequest(c, L"GET", L"/safe", NULL, NULL, NULL, 0);
    ok = WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0);
    check("a redirect to a safe address", ok);
    before = site_connections;
    SetLastError(0);
    ok = WinHttpReceiveResponse(r, NULL);
    check("is not followed", !ok && GetLastError() == ERROR_WINHTTP_SECURE_CHANNEL_ERROR);
    WinHttpCloseHandle(r);
    Sleep(100);
    check("nobody else was asked", site_connections == before);
    site_asked();
    WinHttpCloseHandle(c);
    WinHttpCloseHandle(s);
    return wrong;
}
