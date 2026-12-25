/* wtsapi32: the session at the machine's own screen. The names of the user
   and the computer are compared, not printed. */
// libs: wtsapi32 advapi32 user32
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <wtsapi32.h>

static BOOL ask(DWORD session, int class, LPWSTR *p, DWORD *n, DWORD *e)
{
    BOOL ok;
    *p = NULL;
    *n = 77;
    SetLastError(0);
    ok = WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, session, (WTS_INFO_CLASS)class, p, n);
    *e = ok ? 0 : GetLastError();
    return ok;
}

static void classes(void)
{
    static const int sizes[] = {0, 1, 2, 3, 4, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 22, 29};
    LPWSTR p;
    LPSTR a;
    DWORD n, e, i, j, sum, m;
    for (i = 0; i < 18; i++) {
        BOOL ok = ask(WTS_CURRENT_SESSION, sizes[i], &p, &n, &e);
        printf("class %d: %d %lu, size %lu", sizes[i], ok, e, n);
        for (j = sum = 0; ok && j < n; j++)
            sum += ((BYTE *)p)[j];
        if (sizes[i] < 9 && sizes[i] != 4)
            printf(", sum %lu", sum);
        WTSFreeMemory(p);
        a = NULL;
        ok = WTSQuerySessionInformationA(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, (WTS_INFO_CLASS)sizes[i], &a, &m);
        if (ok)
            printf(", narrow %lu", m);
        printf("\n");
        WTSFreeMemory(a);
    }
}

static void names(void)
{
    WCHAR user[300], computer[300];
    LPWSTR p;
    LPSTR a;
    DWORD n, e, size = 300, id = 0;
    BOOL ok;
    GetUserNameW(user, &size);
    ok = ask(WTS_CURRENT_SESSION, WTSUserName, &p, &n, &e);
    printf("user: %d, the same %d, whole %d\n", ok, ok && !wcscmp(p, user), ok && n == 2 * wcslen(p) + 2);
    WTSFreeMemory(p);
    size = 300;
    GetComputerNameW(computer, &size);
    ok = ask(WTS_CURRENT_SESSION, WTSDomainName, &p, &n, &e);
    printf("domain: %d, some %d\n", ok, ok && p[0] != 0);
    WTSFreeMemory(p);
    ProcessIdToSessionId(GetCurrentProcessId(), &id);
    ok = ask(WTS_CURRENT_SESSION, WTSSessionId, &p, &n, &e);
    printf("session: %d, this one %d\n", ok, ok && *(DWORD *)p == id);
    WTSFreeMemory(p);
    ok = WTSQuerySessionInformationA(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSWinStationName, &a, &n);
    printf("station: %d %s %lu\n", ok, a, n);
    WTSFreeMemory(a);
}

static void state(void)
{
    LPWSTR p;
    LPSTR a;
    DWORD n, e;
    BOOL ok = ask(WTS_CURRENT_SESSION, WTSSessionInfoEx, &p, &n, &e);
    if (ok) {
        const WTSINFOEXW *x = (const WTSINFOEXW *)p;
        printf("state: size %lu, level %lu, active %d, unlocked %d, at %ls\n", n, x->Level, x->Data.WTSInfoExLevel1.SessionState == WTSActive,
               x->Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_UNLOCK, x->Data.WTSInfoExLevel1.WinStationName);
        WTSFreeMemory(p);
    }
    ok = WTSQuerySessionInformationA(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &a, &n);
    if (ok) {
        const WTSINFOEXA *x = (const WTSINFOEXA *)a;
        printf("narrow: size %lu, level %lu, at %s\n", n, x->Level, x->Data.WTSInfoExLevel1.WinStationName);
        WTSFreeMemory(a);
    }
}

static void wrong(void)
{
    static const int some[] = {0, 4, 5, 8, 9, 16, 25, 29, 99};
    LPWSTR p;
    WTS_SESSION_INFOW *s;
    DWORD n, e, i;
    BOOL ok;
    for (i = 0; i < 9; i++) {
        ok = ask(77777, some[i], &p, &n, &e);
        printf("no such session, class %d: %d %lu\n", some[i], ok, e);
        WTSFreeMemory(p);
    }
    ok = WTSQuerySessionInformationW(NULL, WTS_CURRENT_SESSION, WTSSessionId, NULL, &n);
    e = GetLastError();
    printf("to null: %d %lu\n", ok, e);
    ok = WTSEnumerateSessionsW(NULL, 1, 1, &s, &n);
    e = GetLastError();
    printf("list, reserved: %d %lu\n", ok, e);
    ok = WTSEnumerateSessionsW(NULL, 0, 2, &s, &n);
    e = GetLastError();
    printf("list, version: %d %lu\n", ok, e);
}

static void list(void)
{
    WTS_SESSION_INFOW *s = NULL;
    WTS_SESSION_INFOA *a = NULL;
    DWORD n = 0, i, id = 0;
    BOOL ok = WTSEnumerateSessionsW(NULL, 0, 1, &s, &n);
    ProcessIdToSessionId(GetCurrentProcessId(), &id);
    for (i = 0; ok && i < n; i++)
        if (s[i].SessionId == id)
            printf("listed: %ls, state %d\n", s[i].pWinStationName, s[i].State);
    WTSFreeMemory(s);
    ok = WTSEnumerateSessionsA(NULL, 0, 1, &a, &n);
    for (i = 0; ok && i < n; i++)
        if (a[i].SessionId == id)
            printf("narrow: %s, state %d\n", a[i].pWinStationName, a[i].State);
    WTSFreeMemory(a);
}

static void change(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    printf("%s: %d", what, ok);
    if (!ok)
        printf(" %lu", e);
    printf("\n");
}

static void notifications(void)
{
    HWND w = CreateWindowW(L"STATIC", L"", 0, 0, 0, 1, 1, HWND_MESSAGE, NULL, NULL, NULL);
    change("register", WTSRegisterSessionNotification(w, NOTIFY_FOR_THIS_SESSION));
    change("again", WTSRegisterSessionNotification(w, NOTIFY_FOR_ALL_SESSIONS));
    change("wrong flag", WTSRegisterSessionNotification(w, 7));
    change("forget", WTSUnRegisterSessionNotification(w));
    change("again", WTSUnRegisterSessionNotification(w));
    change("too often", WTSUnRegisterSessionNotification(w));
    DestroyWindow(w);
    change("null", WTSRegisterSessionNotification(NULL, 0));
    change("no window", WTSRegisterSessionNotification((HWND)(ULONG_PTR)0x7777770, 0));
    change("forget null", WTSUnRegisterSessionNotification(NULL));
}

int main(void)
{
    classes();
    names();
    state();
    wrong();
    list();
    notifications();
    return 0;
}
