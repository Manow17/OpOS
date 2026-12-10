/* Console control events: GenerateConsoleCtrlEvent, the handlers of
   SetConsoleCtrlHandler (newest first, until one returns TRUE), ignoring
   Ctrl+C, process groups, and the default handler.

   Everything happens on a console of its own: the program starts itself
   again ("child") with CREATE_NO_WINDOW, so the events reach only that
   copy (and its own child, "grand", started in a new process group), not
   the runner or whatever else shares the runner's console. The child
   writes to the same standard output; the parent waits for it. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static char log_text[256];
static volatile LONG log_len;
static HANDLE answered;
static volatile LONG h2_true;

static void note(char who, DWORD e)
{
    LONG i = InterlockedExchangeAdd(&log_len, 4);
    if (i + 4 < (LONG)sizeof log_text) {
        log_text[i] = who;
        log_text[i + 1] = ':';
        log_text[i + 2] = (char)('0' + e);
        log_text[i + 3] = ' ';
    }
}

static BOOL WINAPI h1(DWORD e)
{
    note('1', e);
    SetEvent(answered);
    return TRUE;
}

static BOOL WINAPI h2(DWORD e)
{
    note('2', e);
    if (h2_true) {
        SetEvent(answered);
        return TRUE;
    }
    return FALSE;
}

/* Sends event `e` to group `g` and shows which handlers ran. */
static void raise_event(const char *what, DWORD e, DWORD g, DWORD wait_ms)
{
    BOOL ok;
    DWORD w;
    log_len = 0;
    memset(log_text, 0, sizeof log_text);
    ResetEvent(answered);
    ok = GenerateConsoleCtrlEvent(e, g);
    w = WaitForSingleObject(answered, wait_ms);
    /* A handler that returned FALSE may still be writing its note. */
    Sleep(50);
    printf("%s: sent %d, %s, handlers [%s]\n", what, ok, w == WAIT_OBJECT_0 ? "answered" : "no answer", log_text);
}

static HANDLE start(const char *arg, DWORD flags, DWORD *pid)
{
    char path[MAX_PATH], cmd[MAX_PATH + 16];
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    HANDLE out;
    GetModuleFileNameA(NULL, path, MAX_PATH);
    sprintf(cmd, "\"%s\" %s", path, arg);
    DuplicateHandle(GetCurrentProcess(), GetStdHandle(STD_OUTPUT_HANDLE), GetCurrentProcess(), &out, 0, TRUE, DUPLICATE_SAME_ACCESS);
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdOutput = out;
    si.hStdError = out;
    if (!CreateProcessA(NULL, cmd, NULL, NULL, TRUE, flags, NULL, NULL, &si, &pi)) {
        printf("cannot start %s: %lu\n", arg, GetLastError());
        CloseHandle(out);
        return NULL;
    }
    CloseHandle(out);
    CloseHandle(pi.hThread);
    if (pid)
        *pid = pi.dwProcessId;
    return pi.hProcess;
}

static BOOL WINAPI grand_handler(DWORD e)
{
    HANDLE got = OpenEventA(EVENT_MODIFY_STATE, FALSE, "OpCtestConctrlGot");
    printf("grand: handler got %lu\n", e);
    SetEvent(got);
    CloseHandle(got);
    return TRUE;
}

/* In a new process group of the child's console: says when its handler
   is in, then waits for an event to reach it. */
static int grand(void)
{
    HANDLE ready = OpenEventA(EVENT_MODIFY_STATE, FALSE, "OpCtestConctrlReady");
    HANDLE got = OpenEventA(SYNCHRONIZE, FALSE, "OpCtestConctrlGot");
    setvbuf(stdout, NULL, _IONBF, 0);
    SetConsoleCtrlHandler(grand_handler, TRUE);
    SetEvent(ready);
    return WaitForSingleObject(got, 5000) == WAIT_OBJECT_0 ? 7 : 9;
}

static int child(void)
{
    HANDLE ready, got, g;
    DWORD pid = 0, code = 0;
    BOOL ok;
    setvbuf(stdout, NULL, _IONBF, 0);
    answered = CreateEventA(NULL, TRUE, FALSE, NULL);

    printf("child: console window %s\n", GetConsoleWindow() ? "yes" : "none");
    ok = SetConsoleCtrlHandler(h1, TRUE);
    printf("add h1: %d\n", ok);
    raise_event("ctrl-c to all (ignored: inherited)", CTRL_C_EVENT, 0, 500);
    raise_event("ctrl-break to all", CTRL_BREAK_EVENT, 0, 3000);

    SetConsoleCtrlHandler(h2, TRUE);
    raise_event("ctrl-c, still ignored", CTRL_C_EVENT, 0, 500);
    h2_true = 1;
    raise_event("ctrl-break, h2 says yes", CTRL_BREAK_EVENT, 0, 3000);
    h2_true = 0;

    ok = SetConsoleCtrlHandler(NULL, TRUE);
    printf("ignore ctrl-c: %d\n", ok);
    raise_event("ctrl-c ignored", CTRL_C_EVENT, 0, 500);
    raise_event("ctrl-break while ignoring", CTRL_BREAK_EVENT, 0, 3000);
    SetConsoleCtrlHandler(NULL, FALSE);
    raise_event("ctrl-c again", CTRL_C_EVENT, 0, 3000);

    ok = SetConsoleCtrlHandler(h2, FALSE);
    printf("remove h2: %d\n", ok);
    SetLastError(0);
    ok = SetConsoleCtrlHandler(h2, FALSE);
    printf("remove h2 again: %d err %lu\n", ok, GetLastError());
    SetLastError(0);
    ok = GenerateConsoleCtrlEvent(7, 0);
    printf("event 7: %d err %lu\n", ok, GetLastError());

    /* A process group of its own. */
    ready = CreateEventA(NULL, TRUE, FALSE, "OpCtestConctrlReady");
    got = CreateEventA(NULL, TRUE, FALSE, "OpCtestConctrlGot");
    g = start("grand", CREATE_NEW_PROCESS_GROUP, &pid);
    if (!g)
        return 1;
    if (WaitForSingleObject(ready, 5000) != WAIT_OBJECT_0)
        printf("grand did not start\n");
    raise_event("ctrl-break to the group", CTRL_BREAK_EVENT, pid, 300);
    printf("grand answered: %s\n", WaitForSingleObject(got, 3000) == WAIT_OBJECT_0 ? "yes" : "no");
    WaitForSingleObject(g, 5000);
    GetExitCodeProcess(g, &code);
    printf("grand exit: %lu\n", code);
    CloseHandle(g);

    /* No handler left: the default one ends the process. */
    SetConsoleCtrlHandler(h1, FALSE);
    printf("default handler next\n");
    GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, 0);
    Sleep(3000);
    printf("still running\n");
    return 0;
}

int main(int argc, char **argv)
{
    HANDLE c;
    DWORD code = 0;
    if (argc > 1 && strcmp(argv[1], "child") == 0)
        return child();
    if (argc > 1 && strcmp(argv[1], "grand") == 0)
        return grand();
    setvbuf(stdout, NULL, _IONBF, 0);
    /* The child inherits whether Ctrl+C is ignored: ignored, whatever the
       runner's own setting is. */
    SetConsoleCtrlHandler(NULL, TRUE);
    printf("parent: starting the child on a console of its own\n");
    c = start("child", CREATE_NO_WINDOW, NULL);
    if (!c)
        return 1;
    WaitForSingleObject(c, 30000);
    GetExitCodeProcess(c, &code);
    printf("child exit: %08lx\n", code);
    CloseHandle(c);
    return 0;
}
