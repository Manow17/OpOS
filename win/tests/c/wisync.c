/* WinINet waiting for each step: what is sent, what is said of the answer,
 * bodies of all kinds, redirects, cookies, errors, the order of the steps.
 * HTTPS is not here: OpOS has no TLS and refuses it (wisafe.c). Nor is an
 * answer without a head, which Windows takes for one of HTTP/0.9 and OpOS
 * refuses. */
// libs: wininet ws2_32
#include "helpers/httpsite.h"
#include <wininet.h>

#define USUAL (INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_UI)
#define QUIET (USUAL | INTERNET_FLAG_NO_COOKIES)

static HINTERNET session, to_site;

/* What a call gave, and its error beside it. */
#define TELL(what, call)                             \
    do {                                             \
        int answer;                                  \
        DWORD error;                                 \
        SetLastError(0);                             \
        answer = (call) ? 1 : 0;                     \
        error = GetLastError();                      \
        printf("%s: %d error %lu\n", what, answer, error); \
    } while (0)

/* Line ends and NULs to be seen, and the site's port (always of five digits)
 * by its name. */
static void visible(const char *text, DWORD n)
{
    char port[8];
    DWORD i;
    sprintf(port, "%u", site_port);
    for (i = 0; i < n; i++)
        if (!strncmp(text + i, port, 5)) {
            printf("PORT");
            i += 4;
        } else if (text[i] == '\r')
            printf("\\r");
        else if (text[i] == '\n')
            printf("\\n");
        else if (!text[i])
            printf("|");
        else
            printf("%c", text[i]);
}

/* A header as bytes, and the size with it. */
static void text(HINTERNET r, const char *what, DWORD level, const char *name, DWORD *index)
{
    char out[2048];
    DWORD size = sizeof out, e;
    BOOL ok;
    memset(out, '#', sizeof out);
    if (name)
        strcpy(out, name);
    SetLastError(0);
    ok = HttpQueryInfoA(r, level, out, &size, index);
    e = GetLastError();
    if (!ok) {
        printf("  %s: error %lu, size %lu\n", what, e, e == ERROR_INSUFFICIENT_BUFFER ? size : 0);
        return;
    }
    printf("  %s, %lu bytes: ", what, size);
    visible(out, size + 1);
    printf("\n");
}

static DWORD status(HINTERNET r)
{
    DWORD code = 0, size = sizeof code;
    if (!HttpQueryInfoA(r, HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER, &code, &size, NULL))
        printf("  status: error %lu\n", GetLastError());
    return code;
}

/* Reads the body and says how long it is and how it begins. */
static void body(HINTERNET r)
{
    static char all[200000];
    DWORD have = 0, got = 0, e;
    BOOL ok;
    for (;;) {
        SetLastError(0);
        ok = InternetReadFile(r, all + have, 4096, &got);
        e = GetLastError();
        if (!ok || !got)
            break;
        have += got;
    }
    all[have] = 0;
    printf("  body %lu: %.40s", have, all);
    if (ok)
        printf("\n");
    else
        printf(", then error %lu, %lu\n", e, got);
}

static HINTERNET ask(const char *verb, const char *path, const char *headers, const void *data, DWORD len, DWORD flags)
{
    DWORD wait = 5000, e;
    BOOL ok;
    HINTERNET r = HttpOpenRequestA(to_site, verb, path, NULL, NULL, NULL, flags, 0);
    printf("%s %s\n", verb ? verb : "(none)", path ? path : "(none)");
    if (!r) {
        printf("open request: error %lu\n", GetLastError());
        return NULL;
    }
    InternetSetOptionA(r, INTERNET_OPTION_RECEIVE_TIMEOUT, &wait, sizeof wait);
    ok = HttpSendRequestA(r, headers, headers ? (DWORD)-1 : 0, (void *)data, len);
    e = GetLastError();
    if (ok)
        printf("  status %lu\n", status(r));
    else
        printf("  send: error %lu\n", e);
    return r;
}

static void simple(const char *verb, const char *path, const char *headers, const void *data, DWORD len)
{
    HINTERNET r = ask(verb, path, headers, data, len, QUIET);
    if (r)
        body(r);
    InternetCloseHandle(r);
    site_asked();
}

static void the_answers_head(void)
{
    HINTERNET r = ask("GET", "/hello", NULL, NULL, 0, QUIET);
    DWORD index = 0, n, size, e;
    WCHAR wide[64];
    char little[8];
    SYSTEMTIME t;
    BOOL ok;
    text(r, "status text", HTTP_QUERY_STATUS_TEXT, NULL, NULL);
    text(r, "status as text", HTTP_QUERY_STATUS_CODE, NULL, NULL);
    text(r, "version", HTTP_QUERY_VERSION, NULL, NULL);
    text(r, "type", HTTP_QUERY_CONTENT_TYPE, NULL, NULL);
    text(r, "encoding", HTTP_QUERY_CONTENT_ENCODING, NULL, NULL);
    text(r, "by name", HTTP_QUERY_CUSTOM, "content-LENGTH", NULL);
    text(r, "by a wrong name", HTTP_QUERY_CUSTOM, "X-None", NULL);
    text(r, "twice, no index", HTTP_QUERY_CUSTOM, "X-Twice", NULL);
    text(r, "twice, 0", HTTP_QUERY_CUSTOM, "X-Twice", &index);
    printf("  next %lu\n", index);
    text(r, "twice, 1", HTTP_QUERY_CUSTOM, "X-Twice", &index);
    printf("  next %lu\n", index);
    text(r, "twice, 2", HTTP_QUERY_CUSTOM, "X-Twice", &index);
    text(r, "raw", HTTP_QUERY_RAW_HEADERS, NULL, NULL);
    text(r, "raw lines", HTTP_QUERY_RAW_HEADERS_CRLF, NULL, NULL);
    text(r, "request's lines", HTTP_QUERY_RAW_HEADERS_CRLF | HTTP_QUERY_FLAG_REQUEST_HEADERS, NULL, NULL);
    text(r, "request's method", HTTP_QUERY_REQUEST_METHOD, NULL, NULL);
    text(r, "an unknown number", 999, NULL, NULL);
    size = sizeof wide;
    ok = HttpQueryInfoW(r, HTTP_QUERY_CONTENT_TYPE, wide, &size, NULL);
    printf("  in UTF-16: %d %ls, %lu bytes\n", ok, wide, size);
    size = 6;
    SetLastError(0);
    ok = HttpQueryInfoW(r, HTTP_QUERY_CONTENT_TYPE, wide, &size, NULL);
    e = GetLastError();
    printf("  no room: %d error %lu size %lu\n", ok, e, size);
    size = sizeof n;
    ok = HttpQueryInfoA(r, HTTP_QUERY_CONTENT_LENGTH | HTTP_QUERY_FLAG_NUMBER, &n, &size, NULL);
    printf("  length as number: %d %lu size %lu\n", ok, n, size);
    size = 2;
    SetLastError(0);
    ok = HttpQueryInfoA(r, HTTP_QUERY_CONTENT_LENGTH | HTTP_QUERY_FLAG_NUMBER, &n, &size, NULL);
    e = GetLastError();
    printf("  in two bytes: %d error %lu size %lu\n", ok, e, size);
    size = sizeof n;
    SetLastError(0);
    ok = HttpQueryInfoA(r, HTTP_QUERY_CONTENT_TYPE | HTTP_QUERY_FLAG_NUMBER, &n, &size, NULL);
    e = GetLastError();
    printf("  type as number: %d error %lu\n", ok, e);
    size = sizeof t;
    ok = HttpQueryInfoA(r, HTTP_QUERY_LAST_MODIFIED | HTTP_QUERY_FLAG_SYSTEMTIME, &t, &size, NULL);
    printf("  modified %d: %u-%u-%u %u:%u:%u day %u, size %lu\n", ok, t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wDayOfWeek, size);
    size = 4;
    SetLastError(0);
    ok = HttpQueryInfoA(r, HTTP_QUERY_CONTENT_TYPE, little, &size, NULL);
    e = GetLastError();
    printf("  no room: %d error %lu size %lu\n", ok, e, size);
    size = 0;
    SetLastError(0);
    ok = HttpQueryInfoA(r, HTTP_QUERY_CONTENT_TYPE, NULL, &size, NULL);
    e = GetLastError();
    printf("  only the size: %d error %lu size %lu\n", ok, e, size);
    body(r);
    text(r, "still there", HTTP_QUERY_STATUS_CODE, NULL, NULL);
    InternetCloseHandle(r);
    site_asked();
}

static void bodies(void)
{
    static char big[5000];
    memset(big, 'z', sizeof big);
    simple("GET", "/chunked", NULL, NULL, 0);
    simple("GET", "/close", NULL, NULL, 0);
    simple("GET", "/none", NULL, NULL, 0);
    simple("HEAD", "/hello", NULL, NULL, 0);
    simple("GET", "/big", NULL, NULL, 0);
    simple("GET", "/other?a=b c&d=\xe9#part", NULL, NULL, 0);
    simple("GET", "/\"<>{}|\\^[]`~'()*,;:@&=+$!%41%zz%?\"<>{}|\\^[]`~'()*,;:@&=+$!%41", NULL, NULL, 0);
    simple(NULL, NULL, NULL, NULL, 0);
    simple("get", "hello", "X-Mine: 1\r\nAccept: text/plain", NULL, 0);
    simple("POST", "/echo", "Content-Type: text/x\r\n", "some words", 10);
    simple("POST", "/echo", NULL, NULL, 0);
    simple("PUT", "/echo", NULL, big, sizeof big);
    simple("DELETE", "/echo", NULL, NULL, 0);
    simple("GET", "/auth", NULL, NULL, 0);
}

static void piece_by_piece(void)
{
    char piece[16];
    DWORD got = 77, there = 77, e;
    BOOL ok;
    HINTERNET r = ask("GET", "/hello", NULL, NULL, 0, QUIET);
    ok = InternetQueryDataAvailable(r, &there, 0, 0);
    printf("  there: %d %lu\n", ok, there);
    ok = InternetReadFile(r, piece, 5, &got);
    printf("  read: %d %lu %.5s\n", ok, got, piece);
    ok = InternetQueryDataAvailable(r, &there, 0, 0);
    printf("  there: %d %lu\n", ok, there);
    ok = InternetReadFile(r, piece, 0, &got);
    printf("  nothing read: %d %lu\n", ok, got);
    ok = InternetReadFile(r, piece, sizeof piece, &got);
    printf("  read: %d %lu\n", ok, got);
    ok = InternetReadFile(r, piece, sizeof piece, &got);
    printf("  at the end: %d %lu\n", ok, got);
    SetLastError(0);
    ok = InternetQueryDataAvailable(r, &there, 0, 0);
    e = GetLastError();
    printf("  there: %d %lu error %lu\n", ok, there, e);
    SetLastError(0);
    ok = InternetQueryDataAvailable(r, &there, 5, 0);
    e = GetLastError();
    printf("  with a flag: %d error %lu\n", ok, e);
    {
        INTERNET_BUFFERSA b;
        InternetCloseHandle(r);
        r = ask("GET", "/chunked", NULL, NULL, 0, QUIET);
        memset(&b, 0, sizeof b);
        b.dwStructSize = sizeof b;
        b.lpvBuffer = piece;
        b.dwBufferLength = sizeof piece;
        ok = InternetReadFileExA(r, &b, IRF_SYNC, 0);
        printf("  into a structure: %d %lu %.13s\n", ok, b.dwBufferLength, piece);
        b.dwStructSize = 3;
        SetLastError(0);
        ok = InternetReadFileExA(r, &b, IRF_SYNC, 0);
        e = GetLastError();
        printf("  of the wrong size: %d error %lu\n", ok, e);
    }
    InternetCloseHandle(r);
    site_asked();
}

static void address(HINTERNET r)
{
    char url[256], *path;
    DWORD size = sizeof url;
    BOOL ok = InternetQueryOptionA(r, INTERNET_OPTION_URL, url, &size);
    path = strchr(url + 7, '/');
    printf("  now at: %d %s, %d\n", ok, path ? path : url, (int)(size - strlen(url)));
}

static void redirects(void)
{
    HINTERNET r = ask("GET", "/moved", NULL, NULL, 0, QUIET);
    address(r);
    body(r);
    text(r, "raw lines", HTTP_QUERY_RAW_HEADERS_CRLF, NULL, NULL);
    InternetCloseHandle(r);
    site_asked();
    simple("POST", "/moved", NULL, "word", 4);
    simple("POST", "/moved", "Content-Type: text/x\r\nX-Mine: 1", "word", 4);
    simple("POST", "/moved307", NULL, "word", 4);
    simple("HEAD", "/moved", NULL, NULL, 0);
    simple("GET", "/loop", NULL, NULL, 0);
    r = ask("GET", "/moved", NULL, NULL, 0, QUIET | INTERNET_FLAG_NO_AUTO_REDIRECT);
    address(r);
    text(r, "to", HTTP_QUERY_LOCATION, NULL, NULL);
    body(r);
    InternetCloseHandle(r);
    site_asked();
}

static void in_parts(void)
{
    INTERNET_BUFFERSA b;
    DWORD done = 77, e;
    BOOL ok;
    HINTERNET r = HttpOpenRequestA(to_site, "POST", "/echo", NULL, NULL, NULL, QUIET, 0);
    memset(&b, 0, sizeof b);
    b.dwStructSize = sizeof b;
    b.lpcszHeader = "X-Mine: 1\r\n";
    b.dwHeadersLength = (DWORD)-1;
    b.dwHeadersTotal = 0;
    b.lpvBuffer = (void *)"one ";
    b.dwBufferLength = 4;
    b.dwBufferTotal = 12;
    ok = HttpSendRequestExA(r, &b, NULL, 0, 0);
    printf("in parts: %d", ok);
    ok = InternetWriteFile(r, "two ", 4, &done);
    printf(" %d %lu", ok, done);
    ok = InternetWriteFile(r, "four", 4, &done);
    printf(" %d %lu", ok, done);
    ok = HttpEndRequestA(r, NULL, 0, 0);
    printf(" %d\n", ok);
    body(r);
    InternetCloseHandle(r);
    site_asked();
    r = HttpOpenRequestA(to_site, "POST", "/moved", NULL, NULL, NULL, QUIET, 0);
    b.lpcszHeader = NULL;
    b.dwHeadersLength = 0;
    ok = HttpSendRequestExA(r, &b, NULL, 0, 0);
    printf("in parts, moved: %d", ok);
    ok = InternetWriteFile(r, "two four", 8, &done);
    printf(" %d %lu", ok, done);
    SetLastError(0);
    ok = HttpEndRequestA(r, NULL, 0, 0);
    e = GetLastError();
    printf(" %d error %lu, status %lu\n", ok, e, status(r));
    InternetCloseHandle(r);
    site_asked();
    r = HttpOpenRequestA(to_site, "POST", "/echo", NULL, NULL, NULL, QUIET, 0);
    ok = HttpSendRequestExA(r, NULL, NULL, 0, 0);
    printf("in parts, of no length: %d\n", ok);
    TELL("end with something", HttpEndRequestA(r, &b, 0, 0));
    TELL("end", HttpEndRequestA(r, NULL, 0, 0));
    InternetCloseHandle(r);
    site_asked();
}

static void add(HINTERNET r, const char *lines, DWORD how)
{
    DWORD e;
    BOOL ok;
    SetLastError(0);
    ok = HttpAddRequestHeadersA(r, lines, (DWORD)-1, how);
    e = GetLastError();
    printf("add ");
    visible(lines, (DWORD)strlen(lines));
    printf(" %lx: %d error %lu\n", how, ok, e);
}

static void headers(void)
{
    static const char *accept[] = {"text/html", "image/*", NULL};
    BOOL ok;
    HINTERNET r = HttpOpenRequestA(to_site, "GET", "/hello", "HTTP/1.0", "http://from.here/", accept,
                                   QUIET | INTERNET_FLAG_PRAGMA_NOCACHE | INTERNET_FLAG_KEEP_CONNECTION, 0);
    text(r, "at first", HTTP_QUERY_RAW_HEADERS_CRLF | HTTP_QUERY_FLAG_REQUEST_HEADERS, NULL, NULL);
    add(r, "A: 1", HTTP_ADDREQ_FLAG_ADD);
    add(r, "B: 1", HTTP_ADDREQ_FLAG_ADD_IF_NEW);
    add(r, "B: 2", HTTP_ADDREQ_FLAG_ADD_IF_NEW);
    add(r, "C: 1", HTTP_ADDREQ_FLAG_REPLACE);
    add(r, "D: 1", HTTP_ADDREQ_FLAG_REPLACE | HTTP_ADDREQ_FLAG_ADD);
    add(r, "E: 1", HTTP_ADDREQ_FLAG_ADD | HTTP_ADDREQ_FLAG_COALESCE_WITH_COMMA);
    add(r, "E: 2", HTTP_ADDREQ_FLAG_ADD | HTTP_ADDREQ_FLAG_COALESCE_WITH_SEMICOLON);
    add(r, "F: 1\r\nG:2\r\n", HTTP_ADDREQ_FLAG_ADD_IF_NEW);
    add(r, "A:", HTTP_ADDREQ_FLAG_REPLACE);
    add(r, "H:", HTTP_ADDREQ_FLAG_ADD);
    add(r, "nothing", HTTP_ADDREQ_FLAG_ADD);
    add(r, "", HTTP_ADDREQ_FLAG_ADD);
    add(r, "I: 1", 0);
    add(r, "I: 2", 0);
    add(r, "Host: elsewhere", HTTP_ADDREQ_FLAG_ADD);
    add(r, "User-Agent: other", HTTP_ADDREQ_FLAG_REPLACE | HTTP_ADDREQ_FLAG_ADD);
    add(r, "P: 1", HTTP_ADDREQ_FLAG_ADD);
    add(r, "P: 3", HTTP_ADDREQ_FLAG_ADD);
    add(r, "P: 9", HTTP_ADDREQ_FLAG_REPLACE);
    text(r, "so far", HTTP_QUERY_RAW_HEADERS_CRLF | HTTP_QUERY_FLAG_REQUEST_HEADERS, NULL, NULL);
    text(r, "raw", HTTP_QUERY_RAW_HEADERS | HTTP_QUERY_FLAG_REQUEST_HEADERS, NULL, NULL);
    text(r, "own", HTTP_QUERY_CUSTOM | HTTP_QUERY_FLAG_REQUEST_HEADERS, "p", NULL);
    text(r, "own accept", HTTP_QUERY_ACCEPT | HTTP_QUERY_FLAG_REQUEST_HEADERS, NULL, NULL);
    text(r, "method", HTTP_QUERY_REQUEST_METHOD | HTTP_QUERY_FLAG_REQUEST_HEADERS, NULL, NULL);
    ok = HttpSendRequestA(r, "Z: 1\r\nB: 5", (DWORD)-1, NULL, 0);
    printf("sent %d\n", ok);
    text(r, "in the end", HTTP_QUERY_RAW_HEADERS_CRLF | HTTP_QUERY_FLAG_REQUEST_HEADERS, NULL, NULL);
    site_asked();
    InternetCloseHandle(r);
}

static void cookies(void)
{
    HINTERNET r = ask("GET", "/cookie", NULL, NULL, 0, USUAL);
    text(r, "cookie", HTTP_QUERY_SET_COOKIE, NULL, NULL);
    InternetCloseHandle(r);
    InternetCloseHandle(ask("GET", "/hello", "Cookie: my=own", NULL, 0, USUAL));
    InternetCloseHandle(ask("GET", "/hello", NULL, NULL, 0, USUAL));
    InternetCloseHandle(ask("GET", "/hello", NULL, NULL, 0, QUIET));
    site_asked();
}

static void whole_address(void)
{
    char url[128];
    HINTERNET r;
    sprintf(url, "http://127.0.0.1:%u/hello", site_port);
    r = InternetOpenUrlA(session, url, "X-Mine: 1\r\n", (DWORD)-1, QUIET, 0);
    printf("by address: %d\n", r != NULL);
    address(r);
    body(r);
    InternetCloseHandle(r);
    sprintf(url, "http://127.0.0.1:%u", site_port);
    r = InternetOpenUrlA(session, url, NULL, 0, QUIET, 0);
    printf("no path: %d status %lu\n", r != NULL, status(r));
    InternetCloseHandle(r);
    site_asked();
    TELL("no scheme", InternetOpenUrlA(session, "host/x", NULL, 0, QUIET, 0));
    TELL("another scheme", InternetOpenUrlA(session, "mailto:x@y", NULL, 0, QUIET, 0));
    TELL("no address", InternetOpenUrlA(session, NULL, NULL, 0, QUIET, 0));
    TELL("no session", InternetOpenUrlA(NULL, "http://127.0.0.1/", NULL, 0, QUIET, 0));
}

static void failures(void)
{
    HINTERNET r, c;
    char b[8];
    DWORD n = 0, wait = 300;
    r = HttpOpenRequestA(to_site, "GET", "/silent", NULL, NULL, NULL, QUIET, 0);
    InternetSetOptionA(r, INTERNET_OPTION_RECEIVE_TIMEOUT, &wait, sizeof wait);
    TELL("silent", HttpSendRequestA(r, NULL, 0, NULL, 0));
    InternetCloseHandle(r);
    simple("GET", "/drop", NULL, NULL, 0);
    simple("GET", "/cut", NULL, NULL, 0);

    r = HttpOpenRequestA(to_site, "GET", "/hello", NULL, NULL, NULL, QUIET, 0);
    TELL("read before sending", InternetReadFile(r, b, 4, &n));
    TELL("available before sending", InternetQueryDataAvailable(r, &n, 0, 0));
    TELL("write before sending", InternetWriteFile(r, b, 4, &n));
    TELL("end before sending", HttpEndRequestA(r, NULL, 0, 0));
    n = sizeof b;
    TELL("status before sending", HttpQueryInfoA(r, HTTP_QUERY_STATUS_CODE, b, &n, NULL));
    text(r, "raw before sending", HTTP_QUERY_RAW_HEADERS_CRLF, NULL, NULL);
    TELL("send", HttpSendRequestA(r, NULL, 0, NULL, 0));
    TELL("send again", HttpSendRequestA(r, NULL, 0, NULL, 0));
    TELL("write after sending", InternetWriteFile(r, b, 4, &n));
    TELL("read nowhere", InternetReadFile(r, NULL, 4, &n));
    TELL("read without a count", InternetReadFile(r, b, 4, NULL));
    InternetCloseHandle(r);
    site_asked();

    TELL("close nothing", InternetCloseHandle(NULL));
    TELL("close the closed", InternetCloseHandle(r));
    TELL("send with a session", HttpSendRequestA(session, NULL, 0, NULL, 0));
    TELL("send with nothing", HttpSendRequestA(NULL, NULL, 0, NULL, 0));
    TELL("read from a session", InternetReadFile(session, b, 4, &n));
    TELL("connect without a session", InternetConnectA(NULL, "127.0.0.1", 80, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 0));
    TELL("connect to nothing", InternetConnectA(session, NULL, 80, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 0));
    TELL("connect to an empty name", InternetConnectA(session, "", 80, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 0));
    TELL("connect for an unknown service", InternetConnectA(session, "127.0.0.1", 80, NULL, NULL, 9, 0, 0));
    TELL("connect with a connection", InternetConnectA(to_site, "127.0.0.1", 80, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 0));
    TELL("request without a connection", HttpOpenRequestA(session, NULL, NULL, NULL, NULL, NULL, 0, 0));
    TELL("open with an unknown access", InternetOpenA("x", 77, NULL, NULL, 0));

    c = InternetConnectA(session, "127.0.0.1", 1, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 0);
    r = HttpOpenRequestA(c, NULL, NULL, NULL, NULL, NULL, QUIET, 0);
    TELL("nobody listens", HttpSendRequestA(r, NULL, 0, NULL, 0));
    InternetCloseHandle(r);
    TELL("the connection closes", InternetCloseHandle(c));
}

int main(void)
{
    LONG before;
    setvbuf(stdout, NULL, _IONBF, 0);
    site_open();
    session = InternetOpenA("tester/1", INTERNET_OPEN_TYPE_DIRECT, NULL, NULL, 0);
    to_site = InternetConnectA(session, "127.0.0.1", site_port, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 0);
    printf("session %d, connection %d\n", session != NULL, to_site != NULL);
    the_answers_head();
    before = site_connections;
    simple("GET", "/hello", NULL, NULL, 0);
    simple("GET", "/hello", NULL, NULL, 0);
    printf("new connections: %ld\n", site_connections - before);
    bodies();
    piece_by_piece();
    redirects();
    in_parts();
    headers();
    cookies();
    whole_address();
    failures();
    TELL("the session closes", InternetCloseHandle(session));
    TELL("its connection too", InternetCloseHandle(to_site));
    return 0;
}
