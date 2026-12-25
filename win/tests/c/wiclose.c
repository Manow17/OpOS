/* WinINet: nothing is sent and nothing told once a callback has closed the
 * request, and the referrer and the types a program takes end where their
 * line would. */
// libs: wininet ws2_32
#include "helpers/httpsite.h"
#include <wininet.h>

#define QUIET (INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_UI | INTERNET_FLAG_NO_COOKIES)

static HINTERNET doomed;
static DWORD last_wish;
static int after_the_end, ended;

static void CALLBACK hear(HINTERNET h, DWORD_PTR context, DWORD status, LPVOID info, DWORD len)
{
    (void)h;
    (void)info;
    (void)len;
    after_the_end += ended;
    if (status == INTERNET_STATUS_HANDLE_CLOSING) {
        ended = 1;
        printf("  the end, context %lu\n", (DWORD)context);
    }
    if (status == last_wish && doomed) {
        HINTERNET it = doomed;
        BOOL ok;
        doomed = NULL;
        ok = InternetCloseHandle(it);
        printf("  closed %d\n", ok);
    }
}

/* Whether anything was asked since the last time. Told only when nothing may
   have been: a connection closed right after sending can be gone before the
   server reads. */
static void nothing_asked(void)
{
    EnterCriticalSection(&site_lock);
    if (last_wish == INTERNET_STATUS_SENDING_REQUEST)
        printf("asked %d\n", site_heard[0] != 0);
    site_heard[0] = 0;
    LeaveCriticalSection(&site_lock);
}

static void close_at(DWORD status, const char *when)
{
    HINTERNET s = InternetOpenA("tester", INTERNET_OPEN_TYPE_DIRECT, NULL, NULL, 0);
    HINTERNET c = InternetConnectA(s, "127.0.0.1", site_port, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 0);
    HINTERNET r = HttpOpenRequestA(c, "GET", "/hello", NULL, NULL, NULL, QUIET, 7);
    DWORD error;
    BOOL ok;
    printf("== closed when %s\n", when);
    InternetSetStatusCallbackA(r, hear);
    doomed = r;
    last_wish = status;
    after_the_end = ended = 0;
    ok = HttpSendRequestA(r, NULL, 0, NULL, 0);
    error = GetLastError();
    printf("send: %d, error %lu\n", ok, ok ? 0 : error);
    Sleep(50);
    printf("ended %d, told after it %d\n", ended, after_the_end);
    nothing_asked();
    InternetCloseHandle(s);
}

static void ask(HINTERNET c, const char *what, const char *referrer, const char **types)
{
    HINTERNET r = HttpOpenRequestA(c, "GET", "/hello", NULL, referrer, types, QUIET, 0);
    printf("%s: %d\n", what, HttpSendRequestA(r, NULL, 0, NULL, 0));
    InternetCloseHandle(r);
    Sleep(20);
    site_asked();
}

int main(void)
{
    static const char *ends[] = {"a\r\nX-More: 1", "a\nX-More: 1", "a\rX-More: 1", "a\tb"};
    const char *types[3] = {NULL, "c/d", NULL};
    HINTERNET s, c;
    int i;
    setvbuf(stdout, NULL, _IONBF, 0);
    site_open();
    s = InternetOpenA("tester", INTERNET_OPEN_TYPE_DIRECT, NULL, NULL, 0);
    c = InternetConnectA(s, "127.0.0.1", site_port, NULL, NULL, INTERNET_SERVICE_HTTP, 0, 0);
    for (i = 0; i < 4; i++) {
        ask(c, "referrer", ends[i], NULL);
        types[0] = ends[i];
        ask(c, "types", NULL, types);
    }
    InternetCloseHandle(s);

    close_at(INTERNET_STATUS_SENDING_REQUEST, "it is about to be sent");
    close_at(INTERNET_STATUS_REQUEST_SENT, "it is sent");
    close_at(INTERNET_STATUS_RECEIVING_RESPONSE, "the answer is waited for");
    close_at(INTERNET_STATUS_RESPONSE_RECEIVED, "the answer is there");
    return 0;
}
