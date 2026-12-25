/* What WinHTTP must not send: a login to another server than its own, and
 * anything at all once a callback has closed the request. */
// libs: winhttp ws2_32
#include "helpers/httpsite.h"
#include <winhttp.h>

static HINTERNET doomed;
static DWORD last_wish;
static int after_the_end, ended;

static void CALLBACK hear(HINTERNET h, DWORD_PTR context, DWORD status, LPVOID info, DWORD len)
{
    (void)h;
    (void)info;
    (void)len;
    after_the_end += ended;
    if (status == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING) {
        ended = 1;
        printf("  the end, context %lu\n", (DWORD)context);
    }
    if (status == last_wish && doomed) {
        HINTERNET it = doomed;
        BOOL ok;
        doomed = NULL;
        ok = WinHttpCloseHandle(it);
        printf("  closed %d\n", ok);
    }
}

static void say(const char *what, BOOL ok)
{
    DWORD error = GetLastError();
    printf("%s: %d, error %lu\n", what, ok, ok ? 0 : error);
}

/* Whether anything was asked since the last time. Told only when nothing may
   have been: a connection closed right after sending can be gone before the
   server reads. */
static void nothing_asked(void)
{
    EnterCriticalSection(&site_lock);
    if (last_wish == WINHTTP_CALLBACK_STATUS_SENDING_REQUEST)
        printf("asked %d\n", site_heard[0] != 0);
    site_heard[0] = 0;
    LeaveCriticalSection(&site_lock);
}

static void close_at(DWORD status, const char *when)
{
    HINTERNET s = WinHttpOpen(L"tester", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    HINTERNET c = WinHttpConnect(s, L"127.0.0.1", site_port, 0);
    HINTERNET r = WinHttpOpenRequest(c, L"GET", L"/hello", NULL, NULL, NULL, 0);
    BOOL ok;
    printf("== closed when %s\n", when);
    WinHttpSetStatusCallback(r, hear, WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
    doomed = r;
    last_wish = status;
    after_the_end = ended = 0;
    ok = WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 7);
    say("send", ok);
    if (ok)
        say("receive", WinHttpReceiveResponse(r, NULL));
    Sleep(50);
    printf("ended %d, told after it %d\n", ended, after_the_end);
    nothing_asked();
    WinHttpCloseHandle(c);
    WinHttpCloseHandle(s);
}

int main(void)
{
    HINTERNET s, c, r;
    DWORD n;
    int i;
    setvbuf(stdout, NULL, _IONBF, 0);
    site_open();
    site_start(&site_other_port);
    s = WinHttpOpen(L"tester", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    c = WinHttpConnect(s, L"127.0.0.1", site_port, 0);

    /* The body cannot be sent again by itself; the program does it, and it
       goes to the new server, without the old one's login. */
    printf("== a body in parts, sent elsewhere\n");
    r = WinHttpOpenRequest(c, L"POST", L"/away307", NULL, NULL, NULL, 0);
    say("login", WinHttpSetCredentials(r, WINHTTP_AUTH_TARGET_SERVER, WINHTTP_AUTH_SCHEME_BASIC, L"me", L"secret", NULL));
    for (i = 0; i < 2; i++) {
        say("send", WinHttpSendRequest(r, NULL, 0, NULL, 0, 4, 0));
        say("write", WinHttpWriteData(r, "body", 4, &n));
        say("receive", WinHttpReceiveResponse(r, NULL));
        site_asked();
    }
    WinHttpCloseHandle(r);

    printf("== a redirect with letters beyond ASCII\n");
    r = WinHttpOpenRequest(c, L"GET", L"/accent", NULL, NULL, NULL, 0);
    say("send", WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0));
    say("receive", WinHttpReceiveResponse(r, NULL));
    site_asked();
    WinHttpCloseHandle(r);
    WinHttpCloseHandle(c);
    WinHttpCloseHandle(s);

    close_at(WINHTTP_CALLBACK_STATUS_SENDING_REQUEST, "it is about to be sent");
    close_at(WINHTTP_CALLBACK_STATUS_REQUEST_SENT, "it is sent");
    close_at(WINHTTP_CALLBACK_STATUS_RECEIVING_RESPONSE, "the answer is waited for");
    close_at(WINHTTP_CALLBACK_STATUS_RESPONSE_RECEIVED, "the answer is there");
    return 0;
}
