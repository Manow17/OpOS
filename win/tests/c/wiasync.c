/* WinINet telling a callback what it does, waiting and not waiting: the
 * order of the news, what comes with it, closing in the middle of it. */
// libs: wininet ws2_32
#include "helpers/httpsite.h"
#include <wininet.h>

#define QUIET (INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_UI | INTERNET_FLAG_NO_COOKIES)

static CRITICAL_SECTION lock;
static char told[8192], last[256];
static HANDLE complete;
static INTERNET_ASYNC_RESULT result;
static HINTERNET created;
static volatile LONG close_at;

/* Whatever comes more than once in a row is told once: how the bytes are cut
 * into pieces is the network's business. Resolving, detecting a proxy and
 * closing a connection are left out: whether they come at all depends on
 * what was asked before. */
static void note(const char *line)
{
    EnterCriticalSection(&lock);
    if (strcmp(line, last)) {
        strcpy(last, line);
        strcat(told, line);
    }
    LeaveCriticalSection(&lock);
}

static void tell(const char *what)
{
    EnterCriticalSection(&lock);
    printf("%s\n%s", what, told);
    told[0] = last[0] = 0;
    LeaveCriticalSection(&lock);
}

static const char *name(DWORD status)
{
    static char other[16];
    switch (status) {
    case INTERNET_STATUS_CONNECTING_TO_SERVER: return "connecting";
    case INTERNET_STATUS_CONNECTED_TO_SERVER: return "connected";
    case INTERNET_STATUS_SENDING_REQUEST: return "sending";
    case INTERNET_STATUS_REQUEST_SENT: return "sent";
    case INTERNET_STATUS_RECEIVING_RESPONSE: return "receiving";
    case INTERNET_STATUS_RESPONSE_RECEIVED: return "received";
    case INTERNET_STATUS_HANDLE_CREATED: return "handle created";
    case INTERNET_STATUS_HANDLE_CLOSING: return "handle closing";
    case INTERNET_STATUS_REQUEST_COMPLETE: return "complete";
    case INTERNET_STATUS_REDIRECT: return "redirect";
    case INTERNET_STATUS_INTERMEDIATE_RESPONSE: return "intermediate";
    }
    sprintf(other, "%lu", status);
    return other;
}

static void CALLBACK news(HINTERNET h, DWORD_PTR context, DWORD status, void *info, DWORD len)
{
    static const DWORD DETECTING_PROXY = 80;
    char line[256];
    int at = sprintf(line, "  %lu %s", (unsigned long)context, name(status));
    if (status == INTERNET_STATUS_RESOLVING_NAME || status == INTERNET_STATUS_NAME_RESOLVED || status == INTERNET_STATUS_CLOSING_CONNECTION ||
        status == INTERNET_STATUS_CONNECTION_CLOSED || status == DETECTING_PROXY)
        return;
    switch (status) {
    case INTERNET_STATUS_CONNECTING_TO_SERVER:
    case INTERNET_STATUS_CONNECTED_TO_SERVER:
        sprintf(line + at, " (%d) %.20s, %lu", info != NULL, info ? (char *)info : "", len);
        break;
    case INTERNET_STATUS_REDIRECT:
        sprintf(line + at, " %s, %d", strrchr((char *)info, '/'), len == strlen((char *)info) + 1);
        break;
    case INTERNET_STATUS_REQUEST_SENT:
        sprintf(line + at, " %d, %lu", *(DWORD *)info > 50, len);
        break;
    case INTERNET_STATUS_RESPONSE_RECEIVED:
        sprintf(line + at, " %lu", len);
        break;
    case INTERNET_STATUS_HANDLE_CREATED:
        created = (HINTERNET)((INTERNET_ASYNC_RESULT *)info)->dwResult;
        sprintf(line + at, " %d, %lu", created != NULL && created != h, len);
        break;
    case INTERNET_STATUS_HANDLE_CLOSING:
        sprintf(line + at, " %d, %lu", *(HINTERNET *)info == h, len);
        break;
    case INTERNET_STATUS_REQUEST_COMPLETE:
        result = *(INTERNET_ASYNC_RESULT *)info;
        sprintf(line + at, " %d error %lu, %lu", result.dwResult != 0, result.dwError, len);
        break;
    }
    strcat(line, "\n");
    note(line);
    if (close_at && close_at == (LONG)status) {
        close_at = 0;
        sprintf(line, "  closed within: %d\n", InternetCloseHandle(h));
        note(line);
    }
    if (status == INTERNET_STATUS_REQUEST_COMPLETE)
        SetEvent(complete);
}

/* How often it was heard from while reading is not told. */
static void forget(void)
{
    EnterCriticalSection(&lock);
    told[0] = last[0] = 0;
    LeaveCriticalSection(&lock);
}

static BOOL wait(void)
{
    BOOL ok = WaitForSingleObject(complete, 10000) == WAIT_OBJECT_0;
    ResetEvent(complete);
    return ok;
}

/* What a call says at once, and what it says when it is done. */
static BOOL later(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    if (ok) {
        printf("%s: at once\n", what);
        return TRUE;
    }
    if (e != ERROR_IO_PENDING) {
        printf("%s: error %lu\n", what, e);
        return FALSE;
    }
    if (!wait()) {
        printf("%s: never\n", what);
        return FALSE;
    }
    printf("%s: later, %d error %lu\n", what, result.dwResult != 0, result.dwError);
    return result.dwResult != 0;
}

/* The same without a word: whether it is done at once is the network's
 * business when the bytes may be there already. */
static BOOL done(BOOL ok)
{
    return ok || (GetLastError() == ERROR_IO_PENDING && wait() && result.dwResult);
}

static HINTERNET opened(DWORD flags, HINTERNET *connection)
{
    HINTERNET s = InternetOpenA("tester", INTERNET_OPEN_TYPE_DIRECT, NULL, NULL, flags);
    InternetSetStatusCallbackA(s, news);
    *connection = InternetConnectA(s, "127.0.0.1", site_port, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 1);
    return s;
}

static void waiting(void)
{
    HINTERNET c, s = opened(0, &c), r;
    char text[64];
    DWORD n;
    tell("connection");
    r = HttpOpenRequestA(c, "GET", "/moved", NULL, NULL, NULL, QUIET, 2);
    tell("request");
    printf("sent %d\n", HttpSendRequestA(r, NULL, 0, NULL, 0));
    tell("news");
    printf("read %d", InternetReadFile(r, text, sizeof text, &n));
    printf(" %lu\n", n);
    forget();
    InternetCloseHandle(r);
    tell("closed");
    r = HttpOpenRequestA(c, "GET", "/hello", NULL, NULL, NULL, QUIET, 0);
    HttpSendRequestA(r, NULL, 0, NULL, 0);
    InternetCloseHandle(r);
    tell("without a context: nothing");
    r = HttpOpenRequestA(c, "GET", "/close", NULL, NULL, NULL, QUIET, 3);
    HttpSendRequestA(r, NULL, 0, NULL, 0);
    tell("to the end");
    while (InternetReadFile(r, text, sizeof text, &n) && n)
        ;
    forget();
    InternetSetStatusCallbackA(r, NULL);
    InternetCloseHandle(r);
    tell("no callback any more");
    InternetCloseHandle(s);
    tell("all closed");
}

static void not_waiting(void)
{
    HINTERNET c, s = opened(INTERNET_FLAG_ASYNC, &c), r;
    static char text[200000];
    char url[64];
    DWORD n, have = 0;
    BOOL ok;
    INTERNET_BUFFERSA b;
    tell("connection");
    r = HttpOpenRequestA(c, "GET", "/hello", NULL, NULL, NULL, QUIET, 4);
    tell("request");
    ok = later("send", HttpSendRequestA(r, NULL, 0, NULL, 0));
    tell("news");
    n = sizeof text;
    printf("status %d", HttpQueryInfoA(r, HTTP_QUERY_STATUS_CODE, text, &n, NULL));
    printf(" %s\n", text);
    InternetCloseHandle(r);
    Sleep(100);
    tell("closed");

    r = HttpOpenRequestA(c, "GET", "/big", NULL, NULL, NULL, QUIET, 5);
    ok = later("send for much", HttpSendRequestA(r, NULL, 0, NULL, 0));
    while (ok) {
        n = 0;
        ok = done(InternetReadFile(r, text + have, 4096, &n));
        if (!ok || !n)
            break;
        have += n;
    }
    printf("much: %d %lu\n", ok, have);
    InternetCloseHandle(r);
    Sleep(100);
    forget();

    r = HttpOpenRequestA(c, "POST", "/echo", NULL, NULL, NULL, QUIET, 6);
    memset(&b, 0, sizeof b);
    b.dwStructSize = sizeof b;
    b.dwBufferTotal = 5;
    later("send in parts", HttpSendRequestExA(r, &b, NULL, 0, 0));
    later("write", InternetWriteFile(r, "words", 5, &n));
    later("end", HttpEndRequestA(r, NULL, 0, 0));
    tell("news");
    ok = done(InternetReadFile(r, text, sizeof text, &n));
    printf("the same words: %d\n", ok && n == 5 && !memcmp(text, "words", 5));
    forget();
    InternetCloseHandle(r);
    Sleep(100);
    tell("closed");

    sprintf(url, "http://127.0.0.1:%u/hello", site_port);
    created = NULL;
    r = InternetOpenUrlA(s, url, NULL, 0, QUIET, 7);
    ok = later("an address", r != NULL);
    printf("its handle came before %d, and is the result %d\n", created != NULL, created == (HINTERNET)result.dwResult);
    InternetCloseHandle(created);
    Sleep(100);
    tell("news");
    later("not an address", InternetOpenUrlA(s, "nonsense", NULL, 0, QUIET, 8) != NULL);
    tell("news");

    r = HttpOpenRequestA(c, "GET", "/drop", NULL, NULL, NULL, QUIET, 9);
    later("dropped", HttpSendRequestA(r, NULL, 0, NULL, 0));
    InternetCloseHandle(r);
    Sleep(100);
    forget();
    r = HttpOpenRequestA(c, "GET", "/hello", NULL, NULL, NULL, QUIET, 0);
    ok = HttpSendRequestA(r, NULL, 0, NULL, 0);
    printf("without a context: %d error %lu\n", ok, ok ? 0 : GetLastError());
    InternetCloseHandle(r);

    r = HttpOpenRequestA(c, "GET", "/silent", NULL, NULL, NULL, QUIET, 10);
    ok = HttpSendRequestA(r, NULL, 0, NULL, 0);
    printf("silent: %d %lu\n", ok, GetLastError());
    Sleep(300);
    printf("closed in the middle: %d\n", InternetCloseHandle(r));
    printf("it ends: %d", wait());
    printf(" with %d error %lu\n", result.dwResult != 0, result.dwError);
    Sleep(300);
    tell("news");
    close_at = INTERNET_STATUS_REQUEST_SENT;
    r = HttpOpenRequestA(c, "GET", "/hello", NULL, NULL, NULL, QUIET, 11);
    ok = HttpSendRequestA(r, NULL, 0, NULL, 0);
    printf("closed by the callback: %d %lu\n", ok, GetLastError());
    printf("it ends: %d", wait());
    printf(" with %d error %lu\n", result.dwResult != 0, result.dwError);
    Sleep(300);
    tell("news");
    InternetCloseHandle(s);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    InitializeCriticalSection(&lock);
    complete = CreateEventA(NULL, TRUE, FALSE, NULL);
    site_open();
    waiting();
    not_waiting();
    (void)site_asked; /* Not needed here. */
    return 0;
}
