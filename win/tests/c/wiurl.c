/* WinINet without a network: taking addresses apart, putting them together,
 * making them whole, options, times, and what there is no cache of. */
// libs: wininet
#include <windows.h>
#include <wininet.h>
#include <stdio.h>
#include <string.h>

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

static void part(const char *what, const char *p, DWORD len)
{
    if (p)
        printf(" %s=%lu[%.*s]", what, len, (int)len, p);
    else
        printf(" %s=%lu", what, len);
}

static void show(const char *how, BOOL ok, const URL_COMPONENTSA *u)
{
    DWORD e = GetLastError();
    printf("  %s: ", how);
    if (!ok) {
        printf("error %lu\n", e);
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

static char room[6][256];

static void rooms(URL_COMPONENTSA *u, DWORD n)
{
    memset(u, 0, sizeof *u);
    u->dwStructSize = sizeof *u;
    if (n > 1) {
        u->lpszScheme = room[0], u->lpszHostName = room[1], u->lpszUserName = room[2];
        u->lpszPassword = room[3], u->lpszUrlPath = room[4], u->lpszExtraInfo = room[5];
    }
    u->dwSchemeLength = u->dwHostNameLength = u->dwUserNameLength = u->dwPasswordLength = u->dwUrlPathLength = u->dwExtraInfoLength = n;
}

static void crack(const char *url)
{
    URL_COMPONENTSA u;
    BOOL ok;
    printf("%s\n", url);
    rooms(&u, 1);
    ok = InternetCrackUrlA(url, 0, 0, &u);
    show("pointers", ok, &u);
    rooms(&u, 256);
    ok = InternetCrackUrlA(url, 0, 0, &u);
    show("copies", ok, &u);
    rooms(&u, 256);
    ok = InternetCrackUrlA(url, 0, ICU_DECODE, &u);
    show("decoded", ok, &u);
    rooms(&u, 256);
    ok = InternetCrackUrlA(url, 0, ICU_ESCAPE, &u);
    show("escaped", ok, &u);
}

static void cracking(void)
{
    URL_COMPONENTSA u;
    URL_COMPONENTSW w;
    char host[4];
    BOOL ok;
    DWORD e;
    crack("http://host.name/a/path?x=1&y=2#part");
    crack("HTTPS://Host.Name:8443/A b/c%20d?e%20f g");
    crack("http://me:secret@host");
    crack("http://me@host:81/");
    crack("http://host?x");
    crack("http://host#x");
    crack("http://[::1]:8080/x");
    crack("http://host:/x");
    crack("http://host:99999/x");
    crack("http://host:12ab/x");
    crack("http:///x");
    crack("http:/host/x");
    crack("http:host");
    crack("ftp://host/x");
    crack("gopher://host/x");
    crack("file:///C:/a/b");
    crack("mailto:me@host");
    crack("javascript:x");
    crack("ws://host/x");
    crack("host/x");
    crack("");
    crack(" http://host/x");
    crack("http://a:b@c:d@host/");
    crack("http://host\\x");
    crack("http://ho st/");
    memset(&u, 0, sizeof u);
    u.dwStructSize = sizeof u;
    ok = InternetCrackUrlA("http://host:81/x?y", 0, 0, &u);
    show("nothing asked", ok, &u);
    u.dwHostNameLength = 1;
    ok = InternetCrackUrlA("http://host:81/x?y", 13, 0, &u);
    show("one asked, cut", ok, &u);
    u.lpszHostName = NULL;
    u.dwHostNameLength = 0;
    u.dwUrlPathLength = 1;
    ok = InternetCrackUrlA("http://a:b@host/x%20?y#z", 0, 0, &u);
    show("the path asked", ok, &u);
    u.lpszUrlPath = NULL;
    u.dwUrlPathLength = 1;
    u.dwExtraInfoLength = 1;
    ok = InternetCrackUrlA("http://a:b@host/x%20?y#z", 0, 0, &u);
    show("the rest asked", ok, &u);
    TELL("nothing", InternetCrackUrlA(NULL, 0, 0, &u));
    TELL("nowhere", InternetCrackUrlA("http://host/", 0, 0, NULL));
    memset(&u, 0, sizeof u);
    u.dwStructSize = sizeof u;
    u.lpszHostName = host;
    u.dwHostNameLength = 4;
    SetLastError(0);
    ok = InternetCrackUrlA("http://host:81/x?y", 0, 0, &u);
    e = GetLastError();
    printf("no room: %d error %lu, %lu\n", ok, e, u.dwHostNameLength);
    u.dwStructSize = 8;
    TELL("wrong size", InternetCrackUrlA("http://host/", 0, 0, &u));
    memset(&w, 0, sizeof w);
    w.dwStructSize = sizeof w;
    w.dwHostNameLength = 1;
    ok = InternetCrackUrlW(L"http://h\x00f6st:81/x?y", 0, 0, &w);
    printf("in UTF-16: %d scheme %d port %u host %lu %x\n", ok, w.nScheme, w.nPort, w.dwHostNameLength, ok ? w.lpszHostName[1] : 0);
}

static void create(const char *what, URL_COMPONENTSA *u, DWORD flags)
{
    char out[256];
    DWORD len = 256, e;
    BOOL ok;
    SetLastError(0);
    ok = InternetCreateUrlA(u, flags, out, &len);
    e = GetLastError();
    printf("%s: %d error %lu, %lu %s\n", what, ok, e, ok ? len : 0, ok ? out : "");
}

static void creating(void)
{
    URL_COMPONENTSA u;
    char out[4];
    WCHAR wide[100];
    DWORD len, e;
    BOOL ok;
    URL_COMPONENTSW w;
    memset(&u, 0, sizeof u);
    u.dwStructSize = sizeof u;
    u.nScheme = INTERNET_SCHEME_HTTP;
    u.nPort = 80;
    u.lpszHostName = (char *)"host";
    u.lpszUrlPath = (char *)"/a b";
    create("plain", &u, 0);
    create("escaped", &u, ICU_ESCAPE);
    u.nPort = 81;
    u.lpszExtraInfo = (char *)"?c d";
    create("port and more", &u, 0);
    create("port and more, escaped", &u, ICU_ESCAPE);
    u.lpszUserName = (char *)"me";
    create("user", &u, 0);
    u.lpszPassword = (char *)"secret";
    create("password", &u, 0);
    u.lpszUserName = NULL;
    create("password alone", &u, 0);
    u.lpszPassword = NULL;
    u.nScheme = INTERNET_SCHEME_HTTPS;
    u.nPort = 443;
    create("https", &u, 0);
    u.nScheme = INTERNET_SCHEME_DEFAULT;
    u.nPort = 0;
    create("no scheme, no port", &u, 0);
    u.lpszScheme = (char *)"http";
    create("scheme by name", &u, 0);
    u.nScheme = INTERNET_SCHEME_HTTP;
    u.dwHostNameLength = 2;
    u.lpszUrlPath = (char *)"path";
    create("lengths, no slash", &u, 0);
    u.dwHostNameLength = 0;
    len = 4;
    SetLastError(0);
    ok = InternetCreateUrlA(&u, 0, out, &len);
    e = GetLastError();
    printf("no room: %d error %lu, %lu\n", ok, e, len);
    TELL("nothing", InternetCreateUrlA(NULL, 0, out, &len));
    memset(&w, 0, sizeof w);
    w.dwStructSize = sizeof w;
    w.nScheme = INTERNET_SCHEME_HTTP;
    w.lpszHostName = (WCHAR *)L"host";
    len = 100;
    ok = InternetCreateUrlW(&w, 0, wide, &len);
    printf("in UTF-16: %d %lu %ls\n", ok, len, wide);
    len = 2;
    SetLastError(0);
    ok = InternetCreateUrlW(&w, 0, wide, &len);
    e = GetLastError();
    printf("no room: %d error %lu, %lu\n", ok, e, len);
}

static void whole(const char *url, DWORD flags)
{
    char out[256];
    DWORD len = 256, e;
    BOOL ok;
    SetLastError(0);
    ok = InternetCanonicalizeUrlA(url, out, &len, flags);
    e = GetLastError();
    printf("whole %lx %s: ", flags, url);
    if (ok)
        printf("%s, %lu\n", out, len);
    else
        printf("error %lu\n", e);
}

static void combine(const char *base, const char *more)
{
    char out[256];
    DWORD len = 256, e;
    BOOL ok;
    SetLastError(0);
    ok = InternetCombineUrlA(base, more, out, &len, 0);
    e = GetLastError();
    printf("%s + %s: ", base, more);
    if (ok)
        printf("%s, %lu\n", out, len);
    else
        printf("error %lu\n", e);
}

static void making_whole(void)
{
    static const char *const MORE[] = {"x",         "/x",             "../x",    "./x", "../../../x", "?q", "#f", "",
                                       "//other/y", "http://other/z", "https:z", "x y", "mailto:me",  "..", ".",  "a/./b/../c", "x?a/../b"};
    char out[8];
    DWORD len, e;
    BOOL ok;
    int i;
    whole("http://host", 0);
    whole("HTTP://Host:80/A b/../c?d e#f g", 0);
    whole("http://host/a%20b<>\"{}|\\^~[]`?<>", 0);
    whole("http://host/a b", ICU_NO_ENCODE);
    whole("http://host/a b?c d", ICU_BROWSER_MODE);
    whole("http://host/a b?c d", ICU_ENCODE_SPACES_ONLY);
    whole("http://host/a%20b", ICU_DECODE);
    whole("http://host/a/./b/../c", ICU_NO_META);
    whole("http://host/50%", ICU_ENCODE_PERCENT);
    whole("  http://host/x  ", 0);
    whole("x/../y", 0);
    whole("", 0);
    whole("mailto:me@host", 0);
    len = 8;
    SetLastError(0);
    ok = InternetCanonicalizeUrlA("http://host/", out, &len, 0);
    e = GetLastError();
    printf("no room: %d error %lu, %lu\n", ok, e, len);
    TELL("no address", InternetCanonicalizeUrlA(NULL, out, &len, 0));
    for (i = 0; i < (int)(sizeof MORE / sizeof *MORE); i++)
        combine("http://host/a/b/c?d#e", MORE[i]);
    combine("http://host", "x");
    combine("nonsense", "x");
    combine("http://host/", "file.txt");
}

static void number(HINTERNET h, const char *what, DWORD option)
{
    DWORD value[4] = {0xAAAAAAAA, 0, 0, 0}, size = sizeof value, e;
    BOOL ok;
    SetLastError(0);
    ok = InternetQueryOptionA(h, option, value, &size);
    e = GetLastError();
    if (ok)
        printf("%s: %lu (%lu bytes)\n", what, value[0], size);
    else
        printf("%s: error %lu, %lu\n", what, e, size);
}

static void set(HINTERNET h, const char *what, DWORD option, DWORD_PTR value, DWORD size)
{
    DWORD e;
    BOOL ok;
    SetLastError(0);
    ok = InternetSetOptionA(h, option, &value, size);
    e = GetLastError();
    printf("set %s: %d error %lu\n", what, ok, e);
}

static void string(HINTERNET h, const char *what, DWORD option)
{
    char text[128];
    WCHAR wide[128];
    DWORD size = sizeof text, e;
    BOOL ok;
    SetLastError(0);
    ok = InternetQueryOptionA(h, option, text, &size);
    e = GetLastError();
    if (ok)
        printf("%s: %s, %lu bytes", what, text, size);
    else
        printf("%s: error %lu", what, e);
    size = sizeof wide;
    if (InternetQueryOptionW(h, option, wide, &size))
        printf("; %ls, %lu", wide, size);
    size = 3;
    SetLastError(0);
    ok = InternetQueryOptionA(h, option, text, &size);
    e = GetLastError();
    printf("; no room %d %lu, %lu\n", ok, e, size);
}

static void options(void)
{
    HINTERNET all[3], parent, s = InternetOpenA("one/1", INTERNET_OPEN_TYPE_DIRECT, NULL, NULL, 0);
    HINTERNET c = InternetConnectA(s, "host", 0, "me", "secret", INTERNET_SERVICE_HTTP, 0, 7);
    HINTERNET r = HttpOpenRequestA(c, NULL, "/x y", NULL, NULL, NULL, INTERNET_FLAG_NO_UI, 9);
    HINTERNET safe = HttpOpenRequestA(c, NULL, "x", NULL, NULL, NULL, INTERNET_FLAG_SECURE, 0), old;
    static const char *const names[] = {"session", "connection", "request"};
    DWORD size, i;
    DWORD_PTR context;
    BOOL ok;
    all[0] = s, all[1] = c, all[2] = r;
    for (i = 0; i < 3; i++) {
        printf("%s\n", names[i]);
        number(all[i], "  type", INTERNET_OPTION_HANDLE_TYPE);
        number(all[i], "  connect", INTERNET_OPTION_CONNECT_TIMEOUT);
        number(all[i], "  send", INTERNET_OPTION_SEND_TIMEOUT);
        number(all[i], "  receive", INTERNET_OPTION_RECEIVE_TIMEOUT);
        number(all[i], "  retries", INTERNET_OPTION_CONNECT_RETRIES);
        number(all[i], "  read buffer", INTERNET_OPTION_READ_BUFFER_SIZE);
        number(all[i], "  write buffer", INTERNET_OPTION_WRITE_BUFFER_SIZE);
        number(all[i], "  unknown", 9999);
        string(all[i], "  agent", INTERNET_OPTION_USER_AGENT);
        string(all[i], "  address", INTERNET_OPTION_URL);
        string(all[i], "  user", INTERNET_OPTION_USERNAME);
        string(all[i], "  password", INTERNET_OPTION_PASSWORD);
        size = sizeof parent;
        parent = NULL;
        ok = InternetQueryOptionA(all[i], INTERNET_OPTION_PARENT_HANDLE, &parent, &size);
        printf("  parent %d %d\n", ok, i ? parent == all[i - 1] : parent == NULL);
        size = sizeof context;
        context = 77;
        ok = InternetQueryOptionA(all[i], INTERNET_OPTION_CONTEXT_VALUE, &context, &size);
        printf("  context %d %lu, %lu bytes\n", ok, (unsigned long)context, size);
    }
    number(r, "security", INTERNET_OPTION_SECURITY_FLAGS);
    number(safe, "security of a safe one", INTERNET_OPTION_SECURITY_FLAGS);
    number(r, "request flags", INTERNET_OPTION_REQUEST_FLAGS);
    string(safe, "address of a safe one", INTERNET_OPTION_URL);
    number(NULL, "nothing's receive", INTERNET_OPTION_RECEIVE_TIMEOUT);
    TELL("new agent", InternetSetOptionA(s, INTERNET_OPTION_USER_AGENT, (void *)"two/2", 5));
    string(s, "agent", INTERNET_OPTION_USER_AGENT);
    TELL("new agent in UTF-16", InternetSetOptionW(s, INTERNET_OPTION_USER_AGENT, (void *)L"three", 5));
    string(s, "agent", INTERNET_OPTION_USER_AGENT);
    set(s, "receive", INTERNET_OPTION_RECEIVE_TIMEOUT, 77000, 4);
    set(s, "receive, 2 bytes", INTERNET_OPTION_RECEIVE_TIMEOUT, 77, 2);
    set(r, "receive of a request", INTERNET_OPTION_RECEIVE_TIMEOUT, 5000, 4);
    number(s, "receive of the session", INTERNET_OPTION_RECEIVE_TIMEOUT);
    number(c, "receive of the connection", INTERNET_OPTION_RECEIVE_TIMEOUT);
    number(r, "receive of the request", INTERNET_OPTION_RECEIVE_TIMEOUT);
    set(safe, "security of a safe one", INTERNET_OPTION_SECURITY_FLAGS, SECURITY_FLAG_IGNORE_UNKNOWN_CA, 4);
    set(r, "context", INTERNET_OPTION_CONTEXT_VALUE, 5, sizeof(DWORD_PTR));
    set(s, "unknown", 9999, 1, 4);
    set(s, "the type", INTERNET_OPTION_HANDLE_TYPE, 1, 4);
    set(r, "a request's address", INTERNET_OPTION_URL, 1, 4);
    TELL("nothing set", InternetSetOptionA(s, INTERNET_OPTION_RECEIVE_TIMEOUT, NULL, 4));
    old = (HINTERNET)InternetSetStatusCallbackA(s, NULL);
    printf("no callback before %d\n", old == NULL);
    old = (HINTERNET)InternetSetStatusCallbackA(NULL, NULL);
    printf("for nothing %d\n", old == (HINTERNET)INTERNET_INVALID_STATUS_CALLBACK);
    TELL("session closed", InternetCloseHandle(s));
    TELL("request closed", InternetCloseHandle(r));
}

static void times(void)
{
    char text[INTERNET_RFC1123_BUFSIZE + 1];
    WCHAR wide[INTERNET_RFC1123_BUFSIZE + 1];
    static const char *const all[] = {"Sun, 06 Nov 1994 08:49:37 GMT", "Sunday, 06-Nov-94 08:49:37 GMT", "Sun Nov  6 08:49:37 1994",
                                      "Mon, 1 Jan 2024 00:00:00"};
    SYSTEMTIME t = {1994, 11, 0, 6, 8, 49, 37, 5};
    int i;
    BOOL ok = InternetTimeFromSystemTimeA(&t, INTERNET_RFC1123_FORMAT, text, sizeof text);
    printf("time %d %s\n", ok, text);
    ok = InternetTimeFromSystemTimeW(&t, INTERNET_RFC1123_FORMAT, wide, sizeof wide);
    printf("time %d %ls\n", ok, wide);
    TELL("no room", InternetTimeFromSystemTimeA(&t, INTERNET_RFC1123_FORMAT, text, 10));
    TELL("another form", InternetTimeFromSystemTimeA(&t, 5, text, sizeof text));
    t.wMonth = 13;
    TELL("no such month", InternetTimeFromSystemTimeA(&t, INTERNET_RFC1123_FORMAT, text, sizeof text));
    for (i = 0; i < 4; i++) {
        memset(&t, 0, sizeof t);
        ok = InternetTimeToSystemTimeA(all[i], &t, 0);
        printf("%s: %d", all[i], ok);
        if (ok)
            printf(" %u-%u-%u %u:%u:%u.%u day %u", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds, t.wDayOfWeek);
        printf("\n");
    }
    TELL("no time", InternetTimeToSystemTimeA(NULL, &t, 0));
}

static void cache_and_state(void)
{
    static BYTE entry[4096];
    DWORD size = sizeof entry, e, flags = 0;
    char text[100];
    WCHAR wide[100];
    BOOL ok = GetUrlCacheEntryInfoA("http://opos.invalid/nothing", (INTERNET_CACHE_ENTRY_INFOA *)entry, &size);
    e = GetLastError();
    printf("cached: %d error %lu\n", ok, e);
    size = sizeof entry;
    TELL("cached", GetUrlCacheEntryInfoW(L"http://opos.invalid/nothing", (INTERNET_CACHE_ENTRY_INFOW *)entry, &size));
    size = sizeof entry;
    TELL("cached", GetUrlCacheEntryInfoExW(L"http://opos.invalid/nothing", (INTERNET_CACHE_ENTRY_INFOW *)entry, &size, NULL, NULL, NULL, 0));
    TELL("no address", GetUrlCacheEntryInfoA(NULL, NULL, NULL));
    printf("attempt %d\n", (InternetAttemptConnect(0) == 0) == InternetGetConnectedState(&flags, 0));
    printf("attempt with a number %lu\n", InternetAttemptConnect(5));
    ok = InternetGetConnectedState(&flags, 0);
    printf("connected like its other form %d\n", ok == InternetGetConnectedStateExA(&flags, text, sizeof text, 0));
    size = sizeof text;
    e = 7;
    TELL("the server's last words", InternetGetLastResponseInfoA(&e, text, &size));
    printf("%lu, %lu\n", e, size);
    size = 100;
    TELL("in UTF-16", InternetGetLastResponseInfoW(&e, wide, &size));
    printf("%lu, %lu\n", e, size);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    cracking();
    creating();
    making_whole();
    options();
    times();
    cache_and_state();
    return 0;
}
