/* WinHTTP waiting for each step: what is sent, what is said of the answer,
 * bodies of all kinds, redirects, errors, the order of the steps. HTTPS is
 * not here: OpOS has no TLS and refuses it (whsafe.c). */
// libs: winhttp ws2_32
#include "helpers/httpsite.h"
#include <winhttp.h>

static HINTERNET session, to_site;

static void failed(const char *what)
{
    printf("%s: error %lu\n", what, GetLastError());
}

static void text(HINTERNET r, const char *what, DWORD level, const WCHAR *name, DWORD *index)
{
    WCHAR out[1024];
    DWORD size = sizeof out;
    out[0] = 0;
    SetLastError(0);
    if (!WinHttpQueryHeaders(r, level, name, out, &size, index))
        printf("  %s: error %lu, size %lu\n", what, GetLastError(), GetLastError() == ERROR_INSUFFICIENT_BUFFER ? size : 0);
    else
        printf("  %s: %lu bytes, %ls\n", what, size, out);
}

static void raw(HINTERNET r, const char *what, DWORD level)
{
    WCHAR out[2048];
    DWORD size = sizeof out, i;
    if (!WinHttpQueryHeaders(r, level, NULL, out, &size, NULL)) {
        failed(what);
        return;
    }
    printf("  %s, %lu bytes: ", what, size);
    for (i = 0; i <= size / 2; i++) {
        if (out[i] == '\r')
            printf("\\r");
        else if (out[i] == '\n')
            printf("\\n");
        else if (!out[i])
            printf("|");
        else
            printf("%lc", out[i]);
    }
    printf("\n");
}

static DWORD status(HINTERNET r)
{
    DWORD code = 0, size = sizeof code;
    if (!WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &code, &size, NULL))
        failed("status");
    return code;
}

/* Reads the body and says how long it is and how it begins. */
static void body(HINTERNET r)
{
    static char all[200000];
    DWORD have = 0, there, got;
    all[0] = 0;
    for (;;) {
        there = 12345;
        if (!WinHttpQueryDataAvailable(r, &there)) {
            printf("  after %lu bytes: available: error %lu\n", have, GetLastError());
            return;
        }
        if (!there)
            break;
        if (!WinHttpReadData(r, all + have, sizeof all - have - 1 < there ? sizeof all - have - 1 : there, &got)) {
            printf("  after %lu bytes: read: error %lu\n", have, GetLastError());
            return;
        }
        if (!got)
            break;
        have += got;
    }
    all[have] = 0;
    printf("  body %lu: %.40s\n", have, all);
}

static HINTERNET ask(const WCHAR *verb, const WCHAR *path, const WCHAR *headers, void *data, DWORD len)
{
    HINTERNET r = WinHttpOpenRequest(to_site, verb, path, NULL, WINHTTP_NO_REFERER, WINHTTP_DEFAULT_ACCEPT_TYPES, 0);
    printf("%ls %ls\n", verb ? verb : L"(none)", path ? path : L"(none)");
    if (!r) {
        failed("open request");
        return NULL;
    }
    WinHttpSetTimeouts(r, 5000, 5000, 5000, 5000);
    if (!WinHttpSendRequest(r, headers, headers ? (DWORD)-1 : 0, data, len, len, 0))
        failed("  send");
    else if (!WinHttpReceiveResponse(r, NULL))
        failed("  receive");
    else
        printf("  status %lu\n", status(r));
    return r;
}

static void simple(const WCHAR *verb, const WCHAR *path, const WCHAR *headers, void *data, DWORD len)
{
    HINTERNET r = ask(verb, path, headers, data, len);
    if (r)
        body(r);
    WinHttpCloseHandle(r);
    site_asked();
}

static void the_answers_head(void)
{
    HINTERNET r = ask(L"GET", L"/hello", NULL, NULL, 0);
    DWORD index = 0, n, size;
    SYSTEMTIME t;
    text(r, "status text", WINHTTP_QUERY_STATUS_TEXT, NULL, NULL);
    text(r, "status as text", WINHTTP_QUERY_STATUS_CODE, NULL, NULL);
    text(r, "version", WINHTTP_QUERY_VERSION, NULL, NULL);
    text(r, "type", WINHTTP_QUERY_CONTENT_TYPE, NULL, NULL);
    text(r, "encoding", WINHTTP_QUERY_CONTENT_ENCODING, NULL, NULL);
    text(r, "by name", WINHTTP_QUERY_CUSTOM, L"content-LENGTH", NULL);
    text(r, "by a wrong name", WINHTTP_QUERY_CUSTOM, L"X-None", NULL);
    text(r, "twice, 0", WINHTTP_QUERY_CUSTOM, L"X-Twice", &index);
    printf("  next %lu\n", index);
    text(r, "twice, 1", WINHTTP_QUERY_CUSTOM, L"X-Twice", &index);
    printf("  next %lu\n", index);
    text(r, "twice, 2", WINHTTP_QUERY_CUSTOM, L"X-Twice", &index);
    raw(r, "raw", WINHTTP_QUERY_RAW_HEADERS);
    raw(r, "raw lines", WINHTTP_QUERY_RAW_HEADERS_CRLF);
    raw(r, "request's lines", WINHTTP_QUERY_RAW_HEADERS_CRLF | WINHTTP_QUERY_FLAG_REQUEST_HEADERS);
    size = sizeof n;
    printf("  length as number: %d", WinHttpQueryHeaders(r, WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER, NULL, &n, &size, NULL));
    printf(" %lu size %lu\n", n, size);
    size = sizeof n;
    SetLastError(0);
    printf("  type as number: %d", WinHttpQueryHeaders(r, WINHTTP_QUERY_CONTENT_TYPE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &n, &size, NULL));
    printf(" error %lu\n", GetLastError());
    size = sizeof t;
    if (WinHttpQueryHeaders(r, WINHTTP_QUERY_LAST_MODIFIED | WINHTTP_QUERY_FLAG_SYSTEMTIME, NULL, &t, &size, NULL))
        printf("  modified %u-%u-%u %u:%u:%u day %u, size %lu\n", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wDayOfWeek, size);
    else
        failed("  modified");
    size = 4;
    SetLastError(0);
    printf("  no room: %d", WinHttpQueryHeaders(r, WINHTTP_QUERY_CONTENT_TYPE, NULL, &n, &size, NULL));
    printf(" error %lu size %lu\n", GetLastError(), size);
    size = 0;
    SetLastError(0);
    printf("  only the size: %d", WinHttpQueryHeaders(r, WINHTTP_QUERY_CONTENT_TYPE, NULL, NULL, &size, NULL));
    printf(" error %lu size %lu\n", GetLastError(), size);
    body(r);
    WinHttpCloseHandle(r);
    site_asked();
}

static void bodies(void)
{
    static char big[5000];
    memset(big, 'z', sizeof big);
    simple(L"GET", L"/chunked", NULL, NULL, 0);
    simple(L"GET", L"/close", NULL, NULL, 0);
    simple(L"GET", L"/none", NULL, NULL, 0);
    simple(L"HEAD", L"/hello", NULL, NULL, 0);
    simple(L"GET", L"/big", NULL, NULL, 0);
    simple(L"GET", L"/other?a=b c&d=\x00e9#part", NULL, NULL, 0);
    simple(L"GET", L"/\"<>{}|\\^[]`~'()*,;:@&=+$!%41%zz%?\"<>{}|\\^[]`~'()*,;:@&=+$!%41", NULL, NULL, 0);
    simple(NULL, NULL, NULL, NULL, 0);
    simple(L"get", L"hello", L"X-Mine: 1\r\nAccept: text/plain", NULL, 0);
    simple(L"POST", L"/echo", L"Content-Type: text/x\r\n", "some words", 10);
    simple(L"POST", L"/echo", NULL, NULL, 0);
    simple(L"PUT", L"/echo", NULL, big, sizeof big);
    simple(L"DELETE", L"/echo", NULL, NULL, 0);
}

static void redirects(void)
{
    DWORD never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER, off = WINHTTP_DISABLE_REDIRECTS;
    WCHAR url[256];
    DWORD size = sizeof url;
    HINTERNET r = ask(L"GET", L"/moved", NULL, NULL, 0);
    if (WinHttpQueryOption(r, WINHTTP_OPTION_URL, url, &size))
        printf("  now at %ls, %d\n", wcsrchr(url, L'/'), size == (wcslen(url) + 1) * 2);
    body(r);
    WinHttpCloseHandle(r);
    site_asked();
    simple(L"POST", L"/moved", NULL, "word", 4);
    simple(L"POST", L"/moved307", NULL, "word", 4);
    simple(L"GET", L"/loop", NULL, NULL, 0);

    r = WinHttpOpenRequest(to_site, L"GET", L"/moved", NULL, NULL, NULL, 0);
    printf("off: %d", WinHttpSetOption(r, WINHTTP_OPTION_DISABLE_FEATURE, &off, sizeof off));
    printf(" %d", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0));
    printf(" %d", WinHttpReceiveResponse(r, NULL));
    printf(" status %lu\n", status(r));
    text(r, "to", WINHTTP_QUERY_LOCATION, NULL, NULL);
    body(r);
    WinHttpCloseHandle(r);
    r = WinHttpOpenRequest(to_site, L"GET", L"/moved", NULL, NULL, NULL, 0);
    printf("never: %d", WinHttpSetOption(r, WINHTTP_OPTION_REDIRECT_POLICY, &never, sizeof never));
    printf(" %d", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0));
    printf(" %d", WinHttpReceiveResponse(r, NULL));
    printf(" status %lu\n", status(r));
    WinHttpCloseHandle(r);
    site_asked();
}

static void in_parts(void)
{
    DWORD done;
    HINTERNET r = WinHttpOpenRequest(to_site, L"POST", L"/echo", NULL, NULL, NULL, 0);
    printf("in parts: %d", WinHttpSendRequest(r, NULL, 0, "one ", 4, 12, 0));
    printf(" %d", WinHttpWriteData(r, "two ", 4, &done));
    printf(" %lu", done);
    printf(" %d", WinHttpWriteData(r, "four", 4, &done));
    printf(" %lu", done);
    printf(" %d\n", WinHttpReceiveResponse(r, NULL));
    body(r);
    WinHttpCloseHandle(r);
    site_asked();
}

static void headers(void)
{
    static const WCHAR *const accept[] = {L"text/html", L"image/*", NULL};
    HINTERNET r = WinHttpOpenRequest(to_site, L"GET", L"/hello", L"HTTP/1.0", L"http://from.here/", (LPCWSTR *)accept, WINHTTP_FLAG_REFRESH);
#define ADD(h, how) printf("add %s: %d", #h, WinHttpAddRequestHeaders(r, L##h, (DWORD)-1, how)), printf(" error %lu\n", (SetLastError(0), WinHttpAddRequestHeaders(r, L##h, (DWORD)-1, how) ? 0 : GetLastError()))
    ADD("A: 1", WINHTTP_ADDREQ_FLAG_ADD);
    ADD("B: 1", WINHTTP_ADDREQ_FLAG_ADD_IF_NEW);
    ADD("C: 1", WINHTTP_ADDREQ_FLAG_REPLACE);
    ADD("D: 1", WINHTTP_ADDREQ_FLAG_REPLACE | WINHTTP_ADDREQ_FLAG_ADD);
    ADD("E: 1", WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_COALESCE_WITH_COMMA);
    ADD("F: 1\r\nG:2\r\n", WINHTTP_ADDREQ_FLAG_ADD_IF_NEW);
    ADD("A:", WINHTTP_ADDREQ_FLAG_REPLACE);
    ADD("nothing", WINHTTP_ADDREQ_FLAG_ADD);
    ADD("Host: elsewhere", WINHTTP_ADDREQ_FLAG_ADD);
    ADD("User-Agent: other", WINHTTP_ADDREQ_FLAG_REPLACE);
    ADD("P: 1", WINHTTP_ADDREQ_FLAG_ADD);
    WinHttpAddRequestHeaders(r, L"P: 3", (DWORD)-1, WINHTTP_ADDREQ_FLAG_ADD);
    WinHttpAddRequestHeaders(r, L"P: 9", (DWORD)-1, WINHTTP_ADDREQ_FLAG_REPLACE);
    WinHttpAddRequestHeaders(r, L"Q: 1\r\nQ: 2\r\nQ: 3", (DWORD)-1, WINHTTP_ADDREQ_FLAG_ADD);
    WinHttpAddRequestHeaders(r, L"Q:", (DWORD)-1, WINHTTP_ADDREQ_FLAG_REPLACE);
    WinHttpAddRequestHeaders(r, L"E: 2", (DWORD)-1, WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_COALESCE_WITH_SEMICOLON);
    raw(r, "so far", WINHTTP_QUERY_RAW_HEADERS_CRLF | WINHTTP_QUERY_FLAG_REQUEST_HEADERS);
    text(r, "own", WINHTTP_QUERY_CUSTOM | WINHTTP_QUERY_FLAG_REQUEST_HEADERS, L"p", NULL);
    text(r, "method", WINHTTP_QUERY_REQUEST_METHOD | WINHTTP_QUERY_FLAG_REQUEST_HEADERS, NULL, NULL);
    printf("sent %d", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0));
    printf(" %d\n", WinHttpReceiveResponse(r, NULL));
    site_asked();
    WinHttpCloseHandle(r);
}

static void failures(void)
{
    HINTERNET r, c;
    char b[8];
    DWORD n = 0;
    r = WinHttpOpenRequest(to_site, L"GET", L"/silent", NULL, NULL, NULL, 0);
    WinHttpSetTimeouts(r, 0, 1000, 1000, 300);
    printf("silent: %d", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0));
    printf(" %d", WinHttpReceiveResponse(r, NULL));
    printf(" error %lu\n", GetLastError());
    WinHttpCloseHandle(r);
    simple(L"GET", L"/drop", NULL, NULL, 0);
    simple(L"GET", L"/garbage", NULL, NULL, 0);
    simple(L"GET", L"/cut", NULL, NULL, 0);

    r = WinHttpOpenRequest(to_site, L"GET", L"/hello", NULL, NULL, NULL, 0);
#define TRY(what, call) SetLastError(0), n = (call) ? 1 : 0, printf("%s: %lu error %lu\n", what, n, GetLastError())
    TRY("receive before sending", WinHttpReceiveResponse(r, NULL));
    TRY("read before sending", WinHttpReadData(r, b, 4, &n));
    TRY("available before sending", WinHttpQueryDataAvailable(r, &n));
    TRY("write before sending", WinHttpWriteData(r, b, 4, &n));
    n = sizeof b;
    TRY("headers before sending", WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_CODE, NULL, b, &n, NULL));
    TRY("send", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0));
    TRY("read before receiving", WinHttpReadData(r, b, 4, &n));
    TRY("write too much", WinHttpWriteData(r, b, 4, &n));
    TRY("receive", WinHttpReceiveResponse(r, NULL));
    TRY("receive again", WinHttpReceiveResponse(r, NULL));
    TRY("send again", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0));
    TRY("receive again", WinHttpReceiveResponse(r, NULL));
    WinHttpCloseHandle(r);

    TRY("close nothing", WinHttpCloseHandle(NULL));
    TRY("close the closed", WinHttpCloseHandle(r));
    TRY("send with a session", WinHttpSendRequest(session, NULL, 0, NULL, 0, 0, 0));
    TRY("connect without a session", WinHttpConnect(NULL, L"127.0.0.1", 80, 0));
    TRY("connect to nothing", WinHttpConnect(session, NULL, 80, 0));
    TRY("connect to an empty name", WinHttpConnect(session, L"", 80, 0));
    TRY("request without a connection", WinHttpOpenRequest(session, NULL, NULL, NULL, NULL, NULL, 0));
    TRY("open with an unknown access", WinHttpOpen(L"x", 77, NULL, NULL, 0));
    TRY("open with a wrong flag", WinHttpOpen(L"x", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0x40));
    TRY("open with a name of a proxy too many", WinHttpOpen(L"x", WINHTTP_ACCESS_TYPE_NO_PROXY, L"proxy", NULL, 0));

    c = WinHttpConnect(session, L"127.0.0.1", 1, 0);
    r = WinHttpOpenRequest(c, NULL, NULL, NULL, NULL, NULL, 0);
    TRY("nobody listens", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0));
    WinHttpCloseHandle(r);
    WinHttpCloseHandle(c);
    c = WinHttpConnect(session, L"no.such.name.invalid", 80, 0);
    r = WinHttpOpenRequest(c, NULL, NULL, NULL, NULL, NULL, 0);
    TRY("no such name", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0));
    WinHttpCloseHandle(r);
    WinHttpCloseHandle(c);
}

static void cookies_and_names(void)
{
    DWORD off = WINHTTP_DISABLE_COOKIES, schemes = 9, first = 9, target = 9;
    HINTERNET r;
    simple(L"GET", L"/cookie", NULL, NULL, 0);
    simple(L"GET", L"/echo", L"Cookie: my=own", NULL, 0);
    simple(L"GET", L"/echo", NULL, NULL, 0);
    r = WinHttpOpenRequest(to_site, L"GET", L"/echo", NULL, NULL, NULL, 0);
    WinHttpSetOption(r, WINHTTP_OPTION_DISABLE_FEATURE, &off, sizeof off);
    WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0);
    WinHttpReceiveResponse(r, NULL);
    WinHttpCloseHandle(r);
    site_asked();
    r = ask(L"GET", L"/auth", NULL, NULL, 0);
    printf("  schemes %d", WinHttpQueryAuthSchemes(r, &schemes, &first, &target));
    printf(" %lu %lu %lu\n", schemes, first, target);
    printf("  credentials %d\n", WinHttpSetCredentials(r, WINHTTP_AUTH_TARGET_SERVER, WINHTTP_AUTH_SCHEME_BASIC, L"me", L"open", NULL));
    printf("  again %d", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0));
    printf(" %d", WinHttpReceiveResponse(r, NULL));
    printf(" status %lu\n", status(r));
    WinHttpCloseHandle(r);
    site_asked();
}

int main(void)
{
    LONG before;
    setvbuf(stdout, NULL, _IONBF, 0);
    site_open();
    session = WinHttpOpen(L"tester/1", WINHTTP_ACCESS_TYPE_NO_PROXY, WINHTTP_NO_PROXY_NAME, WINHTTP_NO_PROXY_BYPASS, 0);
    to_site = WinHttpConnect(session, L"127.0.0.1", site_port, 0);
    printf("session %d, connection %d\n", session != NULL, to_site != NULL);
    the_answers_head();
    before = site_connections;
    simple(L"GET", L"/hello", NULL, NULL, 0);
    simple(L"GET", L"/hello", NULL, NULL, 0);
    printf("new connections: %ld\n", site_connections - before);
    bodies();
    redirects();
    in_parts();
    headers();
    cookies_and_names();
    failures();
    printf("closed: %d %d\n", WinHttpCloseHandle(to_site), WinHttpCloseHandle(session));
    return 0;
}
