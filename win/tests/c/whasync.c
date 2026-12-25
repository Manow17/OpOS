/* WinHTTP telling by callback: which news come in which order, what an
 * asynchronous request answers at once, and what closing does. */
// libs: winhttp ws2_32
#include "helpers/httpsite.h"
#include <winhttp.h>

static HANDLE turn;
static CRITICAL_SECTION news_lock;
static char news[16384];
static DWORD main_thread;
static volatile LONG on_main, reading;

static void tell(const char *text)
{
    EnterCriticalSection(&news_lock);
    if (strlen(news) + strlen(text) < sizeof news)
        strcat(news, text);
    LeaveCriticalSection(&news_lock);
}

static void told(void)
{
    EnterCriticalSection(&news_lock);
    printf("%s", news);
    news[0] = 0;
    LeaveCriticalSection(&news_lock);
}

static const char *name(DWORD status)
{
    switch (status) {
#define N(x) case WINHTTP_CALLBACK_STATUS_##x: return #x;
        N(RESOLVING_NAME) N(NAME_RESOLVED) N(CONNECTING_TO_SERVER) N(CONNECTED_TO_SERVER) N(SENDING_REQUEST) N(REQUEST_SENT)
        N(RECEIVING_RESPONSE) N(RESPONSE_RECEIVED) N(CLOSING_CONNECTION) N(CONNECTION_CLOSED) N(HANDLE_CREATED) N(HANDLE_CLOSING)
        N(DETECTING_PROXY) N(REDIRECT) N(INTERMEDIATE_RESPONSE) N(SECURE_FAILURE) N(HEADERS_AVAILABLE) N(DATA_AVAILABLE)
        N(READ_COMPLETE) N(WRITE_COMPLETE) N(REQUEST_ERROR) N(SENDREQUEST_COMPLETE)
#undef N
    }
    return "another";
}

static void CALLBACK hear(HINTERNET h, DWORD_PTR context, DWORD status, LPVOID info, DWORD len)
{
    char line[512];
    (void)h;
    if (GetCurrentThreadId() == main_thread)
        InterlockedIncrement(&on_main);
    switch (status) {
    case WINHTTP_CALLBACK_STATUS_RESOLVING_NAME:
    case WINHTTP_CALLBACK_STATUS_NAME_RESOLVED:
    case WINHTTP_CALLBACK_STATUS_CONNECTING_TO_SERVER:
    case WINHTTP_CALLBACK_STATUS_CONNECTED_TO_SERVER:
        sprintf(line, "  [%lu] %s %ls, %lu\n", (DWORD)context, name(status), (WCHAR *)info, len);
        break;
    case WINHTTP_CALLBACK_STATUS_RECEIVING_RESPONSE:
        if (reading) /* how often it looks for more is Windows's own affair */
            return;
        sprintf(line, "  [%lu] %s, %s %lu\n", (DWORD)context, name(status), info ? "with" : "nothing", len);
        break;
    case WINHTTP_CALLBACK_STATUS_REQUEST_SENT:
        sprintf(line, "  [%lu] %s, %lu, any %d\n", (DWORD)context, name(status), len, *(DWORD *)info > 0);
        break;
    case WINHTTP_CALLBACK_STATUS_RESPONSE_RECEIVED:
        if (reading)
            return;
        sprintf(line, "  [%lu] %s, %lu, any %d\n", (DWORD)context, name(status), len, *(DWORD *)info > 0);
        break;
    case WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE:
    case WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE:
        sprintf(line, "  [%lu] %s %lu, %lu\n", (DWORD)context, name(status), *(DWORD *)info, len);
        break;
    case WINHTTP_CALLBACK_STATUS_READ_COMPLETE:
        sprintf(line, "  [%lu] %s %lu: %.*s\n", (DWORD)context, name(status), len, (int)min(len, 11), len ? (char *)info : "");
        break;
    case WINHTTP_CALLBACK_STATUS_REDIRECT:
        sprintf(line, "  [%lu] %s to %ls, %d\n", (DWORD)context, name(status), wcsrchr((WCHAR *)info, L'/'), len == wcslen((WCHAR *)info) + 1);
        break;
    case WINHTTP_CALLBACK_STATUS_REQUEST_ERROR: {
        WINHTTP_ASYNC_RESULT *r = (WINHTTP_ASYNC_RESULT *)info;
        sprintf(line, "  [%lu] %s of %lu: %lu, %lu\n", (DWORD)context, name(status), (DWORD)r->dwResult, r->dwError, len);
        break;
    }
    default:
        sprintf(line, "  [%lu] %s, %s %lu\n", (DWORD)context, name(status), info ? "with" : "nothing", len);
    }
    tell(line);
    switch (status) {
    case WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE:
    case WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE:
    case WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE:
    case WINHTTP_CALLBACK_STATUS_READ_COMPLETE:
    case WINHTTP_CALLBACK_STATUS_WRITE_COMPLETE:
    case WINHTTP_CALLBACK_STATUS_REQUEST_ERROR:
        SetEvent(turn);
    }
}

static void wait_turn(const char *what, BOOL started)
{
    DWORD error = GetLastError();
    if (!started) {
        printf("%s: refused, error %lu\n", what, error);
        return;
    }
    if (WaitForSingleObject(turn, 10000))
        printf("%s: nothing came\n", what);
    else
        printf("%s:\n", what);
    told();
}

static void get(HINTERNET connection, const WCHAR *path, DWORD context)
{
    static char buf[200000];
    DWORD_PTR number = context;
    DWORD code = 0, size = sizeof code;
    HINTERNET r = WinHttpOpenRequest(connection, L"GET", path, NULL, NULL, NULL, 0);
    printf("== %ls\n", path);
    WinHttpSetOption(r, WINHTTP_OPTION_CONTEXT_VALUE, &number, sizeof number);
    wait_turn("send", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, context));
    wait_turn("receive", WinHttpReceiveResponse(r, NULL));
    if (WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, NULL, &code, &size, NULL)) {
        printf("status %lu\n", code);
        reading = 1;
        wait_turn("available", WinHttpQueryDataAvailable(r, NULL));
        wait_turn("read", WinHttpReadData(r, buf, sizeof buf, NULL));
        wait_turn("read on", WinHttpReadData(r, buf, sizeof buf, NULL));
    } else {
        printf("no status: %lu\n", GetLastError());
    }
    printf("close %d\n", WinHttpCloseHandle(r));
    Sleep(50);
    told();
    reading = 0;
}

int main(void)
{
    HINTERNET s, c, r;
    unsigned short port = site_open();
    WINHTTP_STATUS_CALLBACK before;
    setvbuf(stdout, NULL, _IONBF, 0);
    main_thread = GetCurrentThreadId();
    turn = CreateEventW(NULL, FALSE, FALSE, NULL);
    InitializeCriticalSection(&news_lock);
    s = WinHttpOpen(L"tester/2", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, WINHTTP_FLAG_ASYNC);
    before = WinHttpSetStatusCallback(s, hear, WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
    printf("no callback before: %d\n", before == NULL);
    before = WinHttpSetStatusCallback(s, hear, WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
    printf("this before: %d\n", before == hear);
    c = WinHttpConnect(s, L"127.0.0.1", port, 0);
    Sleep(20);
    told();

    get(c, L"/hello", 1);
    get(c, L"/chunked", 2);
    get(c, L"/moved", 3);
    get(c, L"/none", 4);
    get(c, L"/drop", 5);

    printf("== a body in parts\n");
    r = WinHttpOpenRequest(c, L"POST", L"/echo", NULL, NULL, NULL, 0);
    wait_turn("send", WinHttpSendRequest(r, NULL, 0, NULL, 0, 9, 6));
    wait_turn("write", WinHttpWriteData(r, "four", 4, NULL));
    wait_turn("write", WinHttpWriteData(r, "five!", 5, NULL));
    wait_turn("receive", WinHttpReceiveResponse(r, NULL));
    reading = 1;
    wait_turn("available", WinHttpQueryDataAvailable(r, NULL));
    reading = 0;
    WinHttpCloseHandle(r);
    Sleep(50);
    told();

    /* Windows ends the sending late here, so that receiving is refused at
       times: neither that nor the errors are told. */
    printf("== closed while it waits\n");
    r = WinHttpOpenRequest(c, L"GET", L"/silent", NULL, NULL, NULL, 0);
    WinHttpSetStatusCallback(r, hear, WINHTTP_CALLBACK_FLAG_HANDLES | WINHTTP_CALLBACK_FLAG_REQUEST_ERROR, 0);
    printf("send %d\n", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 7));
    Sleep(200);
    WinHttpReceiveResponse(r, NULL);
    Sleep(200);
    printf("close %d\n", WinHttpCloseHandle(r));
    Sleep(200);
    EnterCriticalSection(&news_lock);
    printf("closed at the end: %d\n", strlen(news) > 11 && !strcmp(strrchr(news, ']'), "] HANDLE_CLOSING, with 8\n"));
    news[0] = 0;
    LeaveCriticalSection(&news_lock);
    ResetEvent(turn);

    printf("== only the ends\n");
    r = WinHttpOpenRequest(c, L"GET", L"/hello", NULL, NULL, NULL, 0);
    WinHttpSetStatusCallback(r, hear, WINHTTP_CALLBACK_FLAG_ALL_COMPLETIONS, 0);
    wait_turn("send", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 8));
    wait_turn("receive", WinHttpReceiveResponse(r, NULL));
    WinHttpCloseHandle(r);
    Sleep(50);
    told();

    printf("== nobody listens\n");
    WinHttpCloseHandle(c);
    c = WinHttpConnect(s, L"localhost", 1, 0);
    WinHttpSetTimeouts(s, 5000, 5000, 5000, 5000);
    r = WinHttpOpenRequest(c, L"GET", L"/", NULL, NULL, NULL, 0);
    Sleep(20);
    told();
    WinHttpSetStatusCallback(r, hear, WINHTTP_CALLBACK_FLAG_ALL_COMPLETIONS, 0);
    wait_turn("send", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 9));
    WinHttpCloseHandle(r);
    WinHttpCloseHandle(c);
    WinHttpCloseHandle(s);
    Sleep(50);
    told();
    printf("news on the asking thread: %d\n", on_main > 0);
    return 0;
}
