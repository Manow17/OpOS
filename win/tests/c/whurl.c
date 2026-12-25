/* WinHTTP without a network: taking addresses apart and putting them
 * together, options, times, and the proxies' settings. */
// libs: winhttp
#include <windows.h>
#include <winhttp.h>
#include <stdio.h>
#include <string.h>

static void part(const char *what, const WCHAR *p, DWORD len)
{
    if (p)
        printf(" %s=%lu[%.*ls]", what, len, (int)len, p);
    else
        printf(" %s=%lu", what, len);
}

static void show(const char *how, BOOL ok, const URL_COMPONENTS *u)
{
    printf("  %s: ", how);
    if (!ok) {
        printf("error %lu\n", GetLastError());
        return;
    }
    printf("scheme %d port %u", u->nScheme, u->nPort);
    part("s", u->lpszScheme, u->dwSchemeLength);
    part("h", u->lpszHostName, u->dwHostNameLength);
    part("u", u->lpszUserName, u->dwUserNameLength);
    part("p", u->lpszPassword, u->dwPasswordLength);
    part("path", u->lpszUrlPath, u->dwUrlPathLength);
    part("extra", u->lpszExtraInfo, u->dwExtraInfoLength);
    printf("\n");
}

static void crack(const WCHAR *url)
{
    static WCHAR room[6][256];
    URL_COMPONENTS u;
    printf("%ls\n", url);
    memset(&u, 0, sizeof u);
    u.dwStructSize = sizeof u;
    u.dwSchemeLength = u.dwHostNameLength = u.dwUserNameLength = u.dwPasswordLength = u.dwUrlPathLength = u.dwExtraInfoLength = (DWORD)-1;
    show("pointers", WinHttpCrackUrl(url, 0, 0, &u), &u);
    memset(&u, 0, sizeof u);
    u.dwStructSize = sizeof u;
    u.lpszScheme = room[0], u.lpszHostName = room[1], u.lpszUserName = room[2], u.lpszPassword = room[3], u.lpszUrlPath = room[4], u.lpszExtraInfo = room[5];
    u.dwSchemeLength = u.dwHostNameLength = u.dwUserNameLength = u.dwPasswordLength = u.dwUrlPathLength = u.dwExtraInfoLength = 256;
    show("decoded", WinHttpCrackUrl(url, 0, ICU_DECODE, &u), &u);
    u.dwSchemeLength = u.dwHostNameLength = u.dwUserNameLength = u.dwPasswordLength = u.dwUrlPathLength = u.dwExtraInfoLength = 256;
    show("escaped", WinHttpCrackUrl(url, 0, ICU_ESCAPE, &u), &u);
}

static void cracking(void)
{
    URL_COMPONENTS u;
    WCHAR host[4];
    crack(L"http://host.name/a/path?x=1&y=2#part");
    crack(L"HTTPS://Host.Name:8443/A b/c%20d?e%20f g");
    crack(L"http://me:secret@host");
    crack(L"http://me@host:81/");
    crack(L"http://host?x");
    crack(L"http://host#x");
    crack(L"http://[::1]:8080/x");
    crack(L"http://host:/x");
    crack(L"http://host:99999/x");
    crack(L"http://host:12ab/x");
    crack(L"http:///x");
    crack(L"http:/host/x");
    crack(L"http:host");
    crack(L"ftp://host/x");
    crack(L"ws://host/x");
    crack(L"host/x");
    crack(L"");
    crack(L" http://host/x");
    crack(L"http://host/\x00e9\x20ac");
    crack(L"http://host/\"<>{}|\\^[]`~'()*,;:@&=+$!%41%zz%?\"<>{}|\\^[]`~'()*,;:@&=+$!%41");
    crack(L"http://a:b@c:d@host/");
    crack(L"http://host\\x");
    crack(L"http://ho st/");
    memset(&u, 0, sizeof u);
    u.dwStructSize = sizeof u;
    show("nothing asked", WinHttpCrackUrl(L"http://host:81/x?y", 0, 0, &u), &u);
    u.dwHostNameLength = 1;
    show("one asked, cut", WinHttpCrackUrl(L"http://host:81/x?y", 13, 0, &u), &u);
    u.dwHostNameLength = 0;
    show("a place without room", WinHttpCrackUrl(L"http://host:81/x?y", 0, 0, &u), &u);
    u.lpszHostName = NULL;
    u.dwUrlPathLength = 1;
    show("the path asked", WinHttpCrackUrl(L"http://a:b@host/x%20?y#z", 0, 0, &u), &u);
    u.lpszUrlPath = NULL;
    u.dwUrlPathLength = 0;
    u.dwExtraInfoLength = 1;
    show("the rest asked", WinHttpCrackUrl(L"http://a:b@host/x%20?y#z", 0, 0, &u), &u);
    u.lpszExtraInfo = NULL;
    show("decoded in place", WinHttpCrackUrl(L"http://a:b@host/x%20?y#z", 0, ICU_DECODE, &u), &u);
    u.dwExtraInfoLength = 0;
    show("names not wanted", WinHttpCrackUrl(L"http://a:b@host/", 0, ICU_REJECT_USERPWD, &u), &u);
    show("nothing", WinHttpCrackUrl(NULL, 0, 0, &u), &u);
    u.lpszHostName = host;
    u.dwHostNameLength = 4;
    SetLastError(0);
    printf("no room: %d", WinHttpCrackUrl(L"http://host:81/x?y", 0, 0, &u));
    printf(" error %lu, %lu\n", GetLastError(), u.dwHostNameLength);
    u.dwStructSize = 8;
    printf("wrong size: %d", WinHttpCrackUrl(L"http://host/", 0, 0, &u));
    printf(" error %lu\n", GetLastError());
}

static void create(const char *what, URL_COMPONENTS *u, DWORD flags)
{
    WCHAR out[256] = L"?";
    DWORD len = 256;
    BOOL ok;
    SetLastError(0);
    ok = WinHttpCreateUrl(u, flags, out, &len);
    printf("%s: %d error %lu, %lu %ls\n", what, ok, GetLastError(), len, ok ? out : L"");
}

static void creating(void)
{
    URL_COMPONENTS u;
    WCHAR out[4];
    DWORD len;
    memset(&u, 0, sizeof u);
    u.dwStructSize = sizeof u;
    u.nScheme = INTERNET_SCHEME_HTTP;
    u.nPort = 80;
    u.lpszHostName = L"host";
    u.lpszUrlPath = L"/a b";
    create("plain", &u, 0);
    create("escaped", &u, ICU_ESCAPE);
    u.nPort = 81;
    u.lpszExtraInfo = L"?c d";
    create("port and more", &u, ICU_ESCAPE);
    u.lpszUserName = L"me";
    create("user", &u, 0);
    u.lpszPassword = L"secret";
    create("password", &u, 0);
    u.lpszUserName = NULL;
    create("password alone", &u, 0);
    u.lpszPassword = NULL;
    u.nScheme = INTERNET_SCHEME_HTTPS;
    u.nPort = 443;
    create("https", &u, 0);
    u.dwHostNameLength = 2;
    u.lpszUrlPath = L"path";
    create("lengths, no slash", &u, 0);
    u.dwHostNameLength = 0;
    len = 4;
    SetLastError(0);
    printf("no room: %d", WinHttpCreateUrl(&u, 0, out, &len));
    printf(" error %lu, %lu\n", GetLastError(), len);
}

static void number(HINTERNET h, const char *what, DWORD option)
{
    DWORD value[4] = {0xAAAAAAAA, 0, 0, 0}, size = sizeof value;
    if (WinHttpQueryOption(h, option, value, &size))
        printf("%s: %lu (%lu bytes)\n", what, value[0], size);
    else
        printf("%s: error %lu, %lu\n", what, GetLastError(), size);
}

static void set(HINTERNET h, const char *what, DWORD option, DWORD value, DWORD size)
{
    SetLastError(0);
    printf("set %s: %d", what, WinHttpSetOption(h, option, &value, size));
    printf(" error %lu\n", GetLastError());
}

static void options(void)
{
    HINTERNET s = WinHttpOpen(NULL, WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0), c = WinHttpConnect(s, L"host", 0, 0);
    HINTERNET r = WinHttpOpenRequest(c, NULL, L"/x", NULL, NULL, NULL, 0), safe = WinHttpOpenRequest(c, NULL, L"x", NULL, NULL, NULL, WINHTTP_FLAG_SECURE);
    HINTERNET all[3], parent;
    static const char *const names[] = {"session", "connection", "request"};
    WCHAR text[128];
    DWORD size, i;
    all[0] = s, all[1] = c, all[2] = r;
    for (i = 0; i < 3; i++) {
        printf("%s\n", names[i]);
        number(all[i], "  type", WINHTTP_OPTION_HANDLE_TYPE);
        number(all[i], "  resolve", WINHTTP_OPTION_RESOLVE_TIMEOUT);
        number(all[i], "  connect", WINHTTP_OPTION_CONNECT_TIMEOUT);
        number(all[i], "  send", WINHTTP_OPTION_SEND_TIMEOUT);
        number(all[i], "  receive", WINHTTP_OPTION_RECEIVE_TIMEOUT);
        number(all[i], "  receive the answer", WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT);
        number(all[i], "  retries", WINHTTP_OPTION_CONNECT_RETRIES);
        number(all[i], "  redirects", WINHTTP_OPTION_REDIRECT_POLICY);
        number(all[i], "  most redirects", WINHTTP_OPTION_MAX_HTTP_AUTOMATIC_REDIRECTS);
        number(all[i], "  connections", WINHTTP_OPTION_MAX_CONNS_PER_SERVER);
        number(all[i], "  security", WINHTTP_OPTION_SECURITY_FLAGS);
        number(all[i], "  read buffer", WINHTTP_OPTION_READ_BUFFER_SIZE);
        number(all[i], "  write buffer", WINHTTP_OPTION_WRITE_BUFFER_SIZE);
        number(all[i], "  most header bytes", WINHTTP_OPTION_MAX_RESPONSE_HEADER_SIZE);
        number(all[i], "  most drained", WINHTTP_OPTION_MAX_RESPONSE_DRAIN_SIZE);
        number(all[i], "  logon", WINHTTP_OPTION_AUTOLOGON_POLICY);
        number(all[i], "  unknown", 9999);
        size = sizeof parent;
        printf("  parent %d\n", WinHttpQueryOption(all[i], WINHTTP_OPTION_PARENT_HANDLE, &parent, &size) && (i ? parent == all[i - 1] : !parent));
    }
    number(safe, "security of a safe one", WINHTTP_OPTION_SECURITY_FLAGS);
    size = sizeof text;
    if (WinHttpQueryOption(safe, WINHTTP_OPTION_URL, text, &size))
        printf("its address %ls, %lu\n", text, size);
    size = sizeof text;
    if (WinHttpQueryOption(r, WINHTTP_OPTION_URL, text, &size))
        printf("address %ls, %lu\n", text, size);
    size = 6;
    printf("no room %d", WinHttpQueryOption(r, WINHTTP_OPTION_URL, text, &size));
    printf(" error %lu size %lu\n", GetLastError(), size);
    size = sizeof text;
    printf("agent %d", WinHttpQueryOption(s, WINHTTP_OPTION_USER_AGENT, text, &size));
    printf(" error %lu size %lu\n", GetLastError(), size);
    printf("new agent %d\n", WinHttpSetOption(s, WINHTTP_OPTION_USER_AGENT, L"me/1", 4));
    size = sizeof text;
    if (WinHttpQueryOption(s, WINHTTP_OPTION_USER_AGENT, text, &size))
        printf("agent %ls, %lu\n", text, size);
    set(s, "receive", WINHTTP_OPTION_RECEIVE_TIMEOUT, 77, 4);
    set(s, "receive, 2 bytes", WINHTTP_OPTION_RECEIVE_TIMEOUT, 77, 2);
    set(s, "protocols", WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, 4);
    set(s, "wrong protocols", WINHTTP_OPTION_SECURE_PROTOCOLS, 0x10000000, 4);
    set(r, "protocols of a request", WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2, 4);
    set(r, "security of a plain one", WINHTTP_OPTION_SECURITY_FLAGS, SECURITY_FLAG_IGNORE_UNKNOWN_CA, 4);
    set(safe, "security of a safe one", WINHTTP_OPTION_SECURITY_FLAGS, SECURITY_FLAG_IGNORE_UNKNOWN_CA, 4);
    number(safe, "security now", WINHTTP_OPTION_SECURITY_FLAGS);
    set(r, "policy", WINHTTP_OPTION_REDIRECT_POLICY, 7, 4);
    set(s, "decompression", WINHTTP_OPTION_DECOMPRESSION, WINHTTP_DECOMPRESSION_FLAG_GZIP, 4);
    set(r, "disable on a session", WINHTTP_OPTION_DISABLE_FEATURE, 0x100, 4);
    set(s, "unknown", 9999, 1, 4);
    set(s, "the type", WINHTTP_OPTION_HANDLE_TYPE, 1, 4);
    set(NULL, "nothing's", WINHTTP_OPTION_RECEIVE_TIMEOUT, 1, 4);
    printf("timeouts %d", WinHttpSetTimeouts(s, 1, 2, 3, 4));
    printf(" %d", WinHttpSetTimeouts(s, -1, 0, -1, 0));
    printf(" %d", WinHttpSetTimeouts(s, -2, 0, 0, 0));
    printf(" error %lu\n", GetLastError());
    number(s, "resolve", WINHTTP_OPTION_RESOLVE_TIMEOUT);
    number(r, "an older request's receive", WINHTTP_OPTION_RECEIVE_TIMEOUT);
    printf("closed %d %d %d %d\n", WinHttpCloseHandle(s), WinHttpCloseHandle(c), WinHttpCloseHandle(r), WinHttpCloseHandle(safe));
}

static void targets(void)
{
    static const DWORD flags[] = {0, WINHTTP_FLAG_ESCAPE_DISABLE, WINHTTP_FLAG_ESCAPE_DISABLE_QUERY, WINHTTP_FLAG_ESCAPE_PERCENT};
    HINTERNET s = WinHttpOpen(NULL, WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0), c = WinHttpConnect(s, L"host", 81, 0), r;
    WCHAR text[128];
    DWORD size, i;
    for (i = 0; i < 4; i++) {
        r = WinHttpOpenRequest(c, L"GET", L"/a%b c<?d e%>", NULL, NULL, NULL, flags[i]);
        size = sizeof text;
        WinHttpQueryOption(r, WINHTTP_OPTION_URL, text, &size);
        printf("target %lu: %ls\n", i, text);
        WinHttpCloseHandle(r);
    }
    SetLastError(0);
    printf("a verb of two words: %d", WinHttpOpenRequest(c, L"a b", L"/", NULL, NULL, NULL, 0) != NULL);
    printf(" error %lu\n", GetLastError());
    r = WinHttpOpenRequest(c, NULL, NULL, NULL, NULL, NULL, 0);
    SetLastError(0);
    printf("a web socket at once: %d", WinHttpWebSocketCompleteUpgrade(r, 0) != NULL);
    printf(" error %lu\n", GetLastError());
    WinHttpCloseHandle(r);
    WinHttpCloseHandle(c);
    WinHttpCloseHandle(s);
}

static void times(void)
{
    WCHAR text[WINHTTP_TIME_FORMAT_BUFSIZE];
    static const WCHAR *const all[] = {L"Sun, 06 Nov 1994 08:49:37 GMT", L"Sunday, 06-Nov-94 08:49:37 GMT", L"Sun Nov  6 08:49:37 1994", L"06 Nov 1994", L"Mon, 1 Jan 2024 00:00:00", L"no time at all"};
    SYSTEMTIME t = {1994, 11, 0, 6, 8, 49, 37, 5};
    int i;
    BOOL ok = WinHttpTimeFromSystemTime(&t, text);
    printf("time %d %ls\n", ok, text);
    for (i = 0; i < 6; i++) {
        memset(&t, 0, sizeof t);
        ok = WinHttpTimeToSystemTime(all[i], &t);
        printf("%ls: %d", all[i], ok);
        if (ok)
            printf(" %u-%u-%u %u:%u:%u.%u day %u", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds, t.wDayOfWeek);
        printf("\n");
    }
}

static void proxies(void)
{
    WINHTTP_PROXY_INFO info;
    DWORD size = sizeof info;
    HINTERNET s = WinHttpOpen(L"x", WINHTTP_ACCESS_TYPE_NAMED_PROXY, L"proxy:81", L"<local>", 0);
    memset(&info, 0xAA, sizeof info);
    printf("proxy %d", WinHttpQueryOption(s, WINHTTP_OPTION_PROXY, &info, &size));
    printf(" type %lu %ls but %ls, %lu\n", info.dwAccessType, info.lpszProxy, info.lpszProxyBypass, size);
    info.dwAccessType = WINHTTP_ACCESS_TYPE_NO_PROXY;
    info.lpszProxy = info.lpszProxyBypass = NULL;
    printf("none %d", WinHttpSetOption(s, WINHTTP_OPTION_PROXY, &info, sizeof info));
    info.dwAccessType = 55;
    SetLastError(0);
    printf(" wrong %d", WinHttpSetOption(s, WINHTTP_OPTION_PROXY, &info, sizeof info));
    printf(" error %lu\n", GetLastError());
    size = sizeof info;
    printf("proxy %d", WinHttpQueryOption(s, WINHTTP_OPTION_PROXY, &info, &size));
    printf(" type %lu %d %d\n", info.dwAccessType, info.lpszProxy == NULL, info.lpszProxyBypass == NULL);
    WinHttpCloseHandle(s);
    printf("named without a name %d", WinHttpOpen(L"x", WINHTTP_ACCESS_TYPE_NAMED_PROXY, NULL, NULL, 0) != NULL);
    printf(" error %lu\n", GetLastError());
    printf("no place for the settings: %d", WinHttpGetIEProxyConfigForCurrentUser(NULL));
    printf(" error %lu\n", GetLastError());
    printf("platform %d\n", WinHttpCheckPlatform());
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    cracking();
    creating();
    options();
    targets();
    times();
    proxies();
    return 0;
}
