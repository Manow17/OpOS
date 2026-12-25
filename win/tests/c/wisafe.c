/* HTTPS with WinINet. OpOS has no TLS yet, and what was asked for as HTTPS
 * must never go out in the open: it is refused when it is sent, and a
 * redirect to an HTTPS address ends the request. The web site here counts
 * what it was asked. */
// libs: wininet ws2_32
// opos only: Windows has TLS
#include "helpers/httpsite.h"
#include <wininet.h>

#define QUIET (INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_UI | INTERNET_FLAG_NO_COOKIES)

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
    INTERNET_BUFFERSA b;
    char url[64];
    BOOL ok;
    setvbuf(stdout, NULL, _IONBF, 0);
    site_open();
    s = InternetOpenA("tester", INTERNET_OPEN_TYPE_DIRECT, NULL, NULL, 0);
    c = InternetConnectA(s, "127.0.0.1", site_port, "me", "secret", INTERNET_SERVICE_HTTP, 0, 0);
    before = site_connections;
    r = HttpOpenRequestA(c, "GET", "/hello", NULL, NULL, NULL, QUIET | INTERNET_FLAG_SECURE, 0);
    SetLastError(0);
    ok = HttpSendRequestA(r, NULL, 0, NULL, 0);
    check("a safe request is refused", !ok && GetLastError() == ERROR_INTERNET_SECURITY_CHANNEL_ERROR);
    memset(&b, 0, sizeof b);
    b.dwStructSize = sizeof b;
    b.dwBufferTotal = 4;
    SetLastError(0);
    ok = HttpSendRequestExA(r, &b, NULL, 0, 0);
    check("in parts as well", !ok && GetLastError() == ERROR_INTERNET_SECURITY_CHANNEL_ERROR);
    InternetCloseHandle(r);
    sprintf(url, "https://127.0.0.1:%u/hello", site_port);
    SetLastError(0);
    r = InternetOpenUrlA(s, url, NULL, 0, QUIET, 0);
    check("and a safe address", !r && GetLastError() == ERROR_INTERNET_SECURITY_CHANNEL_ERROR);
    Sleep(100);
    check("nobody was asked", site_connections == before);

    r = HttpOpenRequestA(c, "GET", "/safe", NULL, NULL, NULL, QUIET, 0);
    SetLastError(0);
    ok = HttpSendRequestA(r, NULL, 0, NULL, 0);
    check("a redirect to a safe address is not followed", !ok && GetLastError() == ERROR_INTERNET_SECURITY_CHANNEL_ERROR);
    InternetCloseHandle(r);
    Sleep(100);
    check("only the first was asked", site_connections == before + 1);
    site_asked();
    InternetCloseHandle(s);
    return wrong;
}
