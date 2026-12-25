/* What a program gives WinHTTP for one line of a request stays one line:
 * the agent, the referrer, the types it takes. Windows sends the end of a
 * line as it is, so that more fields can be hidden behind it; OpOS cuts
 * there, and drops other control characters, which Windows sends too. */
// libs: winhttp ws2_32
// opos only: Windows lets a line end there
#include "helpers/httpsite.h"
#include <winhttp.h>

static int wrong;

/* Asks once; the request must have `line` and no field that was hidden. */
static void ask(HINTERNET s, const WCHAR *referrer, const WCHAR **types, const char *line)
{
    char whole[64];
    HINTERNET c = WinHttpConnect(s, L"127.0.0.1", site_port, 0);
    HINTERNET r = WinHttpOpenRequest(c, L"GET", L"/hello", NULL, referrer, types, 0);
    BOOL ok = WinHttpSendRequest(r, NULL, 0, NULL, 0, 0, 0) && WinHttpReceiveResponse(r, NULL);
    WinHttpCloseHandle(r);
    WinHttpCloseHandle(c);
    sprintf(whole, "\r\n%s\r\n", line);
    EnterCriticalSection(&site_lock);
    ok = ok && strstr(site_heard, whole) && !strstr(site_heard, "X-More");
    LeaveCriticalSection(&site_lock);
    printf("%s: %s\n", line, ok ? "right" : "WRONG");
    wrong += !ok;
    site_asked();
}

int main(void)
{
    static const WCHAR *ends[] = {L"a\r\nX-More: 1", L"a\nX-More: 1", L"a\rX-More: 1", L"a\x01\tb\x7F"};
    static const char *const stay[] = {"a", "a", "a", "a\tb"};
    const WCHAR *types[3] = {NULL, L"c/d", NULL};
    WCHAR agent[] = L"b\r\nX-More: 2";
    char line[32];
    HINTERNET s;
    int i;
    setvbuf(stdout, NULL, _IONBF, 0);
    site_open();
    for (i = 0; i < 4; i++) {
        s = WinHttpOpen(ends[i], WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
        sprintf(line, "User-Agent: %s", stay[i]);
        ask(s, NULL, NULL, line);
        WinHttpCloseHandle(s);
    }
    s = WinHttpOpen(L"tester", WINHTTP_ACCESS_TYPE_NO_PROXY, NULL, NULL, 0);
    for (i = 0; i < 4; i++) {
        sprintf(line, "Referer: %s", stay[i]);
        ask(s, ends[i], NULL, line);
        types[0] = ends[i];
        sprintf(line, "Accept: %s, c/d", stay[i]);
        ask(s, NULL, types, line);
    }
    WinHttpSetOption(s, WINHTTP_OPTION_USER_AGENT, agent, (DWORD)wcslen(agent));
    ask(s, NULL, NULL, "User-Agent: b");
    WinHttpCloseHandle(s);
    return wrong;
}
