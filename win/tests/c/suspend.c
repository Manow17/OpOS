/* Suspend counts: SuspendThread and ResumeThread on a thread created
   suspended (CREATE_SUSPENDED) and on a running one, the previous counts
   they return, MAXIMUM_SUSPEND_COUNT, a suspended thread really stopping
   and going on again, a thread suspending itself, a suspended thread
   still finishing a wait, TerminateThread on a suspended thread (which
   resumes it), a wait that times out while its thread is suspended, a
   suspended thread waiting at a completion port, and a child process
   created suspended and resumed by its parent ("suspend child"). Only
   results are printed. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static void last(const char *what)
{
    printf("%s: error %lu\n", what, GetLastError());
}

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

static volatile LONG ran;

static DWORD WINAPI mark(LPVOID arg)
{
    (void)arg;
    ran = 1;
    return 3;
}

static volatile LONG64 counter;
static volatile LONG stop;

static DWORD WINAPI spin(LPVOID arg)
{
    (void)arg;
    while (!stop)
        counter++;
    return 4;
}

/* Waits up to 5 s for the counter to move; true if it did. */
static int moves(void)
{
    LONG64 c = counter;
    for (int i = 0; i < 500; i++) {
        Sleep(10);
        if (counter != c)
            return 1;
    }
    return 0;
}

static HANDLE about_to_suspend;
static volatile LONG after_suspend;

static DWORD WINAPI self_suspend(LPVOID arg)
{
    (void)arg;
    SetEvent(about_to_suspend);
    DWORD r = SuspendThread(GetCurrentThread());
    after_suspend = 1;
    return r;
}

static HANDLE wake;
static volatile LONG woke;

static DWORD WINAPI wait_wake(LPVOID arg)
{
    (void)arg;
    DWORD r = WaitForSingleObject(wake, INFINITE);
    woke = 1;
    return r;
}

static HANDLE timed_event;
static volatile DWORD timed_result = 999;

static DWORD WINAPI wait_timed(LPVOID arg)
{
    (void)arg;
    timed_result = WaitForSingleObject(timed_event, 300);
    return 0;
}

static HANDLE port;
static volatile LONG port_key = -1;

static DWORD WINAPI take_packet(LPVOID arg)
{
    (void)arg;
    DWORD n;
    ULONG_PTR key;
    OVERLAPPED *o;
    BOOL ok = GetQueuedCompletionStatus(port, &n, &key, &o, INFINITE);
    port_key = ok ? (LONG)key : -2;
    return 0;
}

static int child(void)
{
    printf("child: running\n");
    return 5;
}

int main(int argc, char **argv)
{
    if (argc > 1 && strcmp(argv[1], "child") == 0)
        return child();

    /* Created suspended: the count is 1. */
    HANDLE t = CreateThread(NULL, 0, mark, NULL, CREATE_SUSPENDED, NULL);
    Sleep(50);
    printf("created suspended, ran: %s\n", yes(ran));
    printf("SuspendThread: %lu\n", SuspendThread(t));
    printf("ResumeThread: %lu\n", ResumeThread(t));
    Sleep(50);
    printf("still suspended, ran: %s\n", yes(ran));
    printf("ResumeThread: %lu\n", ResumeThread(t));
    DWORD code = 0;
    printf("wait: %lu\n", WaitForSingleObject(t, 10000));
    GetExitCodeThread(t, &code);
    printf("ran: %s, exit code %lu\n", yes(ran), code);
    printf("ResumeThread after the end: %lu\n", ResumeThread(t));
    DWORD r = SuspendThread(t);
    if (r == (DWORD)-1)
        last("SuspendThread after the end");
    else
        printf("SuspendThread after the end: %lu\n", r);
    CloseHandle(t);

    /* MAXIMUM_SUSPEND_COUNT. */
    t = CreateThread(NULL, 0, mark, NULL, CREATE_SUSPENDED, NULL);
    ran = 0;
    DWORD highest = 0;
    for (int i = 0; i < 126; i++)
        highest = SuspendThread(t);
    printf("126 more suspensions, the last returned %lu\n", highest);
    SetLastError(0);
    r = SuspendThread(t);
    printf("one more: %ld, error %lu\n", (long)r, GetLastError());
    DWORD lowest = 0;
    for (int i = 0; i < 126; i++)
        lowest = ResumeThread(t);
    printf("126 resumes, the last returned %lu, ran: %s\n", lowest, yes(ran));
    printf("ResumeThread: %lu\n", ResumeThread(t));
    WaitForSingleObject(t, 10000);
    printf("ran: %s\n", yes(ran));
    CloseHandle(t);

    /* A running thread stops while suspended and goes on afterwards. */
    t = CreateThread(NULL, 0, spin, NULL, 0, NULL);
    printf("spinning: %s\n", yes(moves()));
    printf("SuspendThread: %lu\n", SuspendThread(t));
    printf("SuspendThread: %lu\n", SuspendThread(t));
    Sleep(100);
    LONG64 c1 = counter;
    Sleep(100);
    printf("stopped while suspended: %s\n", yes(counter == c1));
    printf("ResumeThread: %lu\n", ResumeThread(t));
    Sleep(50);
    printf("still stopped at count 1: %s\n", yes(counter == c1));
    printf("ResumeThread: %lu\n", ResumeThread(t));
    printf("goes on: %s\n", yes(moves()));
    printf("ResumeThread when not suspended: %lu\n", ResumeThread(t));
    /* TerminateThread on a suspended thread. */
    SuspendThread(t);
    printf("TerminateThread: %d\n", TerminateThread(t, 7));
    printf("wait: %lu\n", WaitForSingleObject(t, 10000));
    GetExitCodeThread(t, &code);
    printf("exit code %lu\n", code);
    printf("ResumeThread after it ended: %lu\n", ResumeThread(t));
    CloseHandle(t);

    /* A thread that suspends itself. */
    about_to_suspend = CreateEventA(NULL, FALSE, FALSE, NULL);
    t = CreateThread(NULL, 0, self_suspend, NULL, 0, NULL);
    WaitForSingleObject(about_to_suspend, INFINITE);
    Sleep(100);
    printf("suspended itself, went on: %s\n", yes(after_suspend));
    printf("ResumeThread: %lu\n", ResumeThread(t));
    WaitForSingleObject(t, 10000);
    GetExitCodeThread(t, &code);
    printf("went on: %s, its SuspendThread returned %lu\n", yes(after_suspend), code);
    CloseHandle(t);

    /* A suspended thread's wait is satisfied, but it runs on only once
       resumed. */
    wake = CreateEventA(NULL, FALSE, FALSE, NULL);
    t = CreateThread(NULL, 0, wait_wake, NULL, 0, NULL);
    Sleep(50);
    SuspendThread(t);
    SetEvent(wake);
    Sleep(100);
    int taken = WaitForSingleObject(wake, 0) == WAIT_TIMEOUT;
    printf("event taken by the suspended thread: %s\n", yes(taken));
    printf("it ran on: %s\n", yes(woke));
    /* The check took it: give it back. */
    if (!taken)
        SetEvent(wake);
    ResumeThread(t);
    WaitForSingleObject(t, 10000);
    printf("after ResumeThread it ran on: %s\n", yes(woke));
    CloseHandle(t);

    /* A wait whose timeout passes while its thread is suspended, with the
       event set meanwhile: once resumed, the thread takes the event. */
    timed_event = CreateEventA(NULL, FALSE, FALSE, NULL);
    t = CreateThread(NULL, 0, wait_timed, NULL, 0, NULL);
    Sleep(100);
    SuspendThread(t);
    SetEvent(timed_event);
    Sleep(700);
    ResumeThread(t);
    WaitForSingleObject(t, 10000);
    taken = WaitForSingleObject(timed_event, 0) == WAIT_TIMEOUT;
    printf("suspended past its timeout: the wait returned %lu, took the event: %s\n", timed_result, yes(taken));
    CloseHandle(t);
    CloseHandle(timed_event);

    /* A suspended thread waiting at a completion port takes no packet:
       another thread gets it; the suspended one gets the next once
       resumed. */
    port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 0);
    t = CreateThread(NULL, 0, take_packet, NULL, 0, NULL);
    Sleep(100);
    SuspendThread(t);
    Sleep(50);
    PostQueuedCompletionStatus(port, 1, 7, NULL);
    Sleep(100);
    DWORD n;
    ULONG_PTR key = 0;
    OVERLAPPED *o;
    BOOL mine = GetQueuedCompletionStatus(port, &n, &key, &o, 0);
    printf("a packet posted while the waiter is suspended: this thread took it: %s (key %lu), the waiter got %ld\n", yes(mine), (unsigned long)key, port_key);
    PostQueuedCompletionStatus(port, 1, 8, NULL);
    ResumeThread(t);
    WaitForSingleObject(t, 10000);
    printf("after ResumeThread the waiter got %ld\n", port_key);
    CloseHandle(t);
    CloseHandle(port);

    /* Bad handles. */
    SetLastError(0);
    r = SuspendThread((HANDLE)(ULONG_PTR)0x1230);
    printf("SuspendThread(bad handle): %ld, error %lu\n", (long)r, GetLastError());
    SetLastError(0);
    r = ResumeThread(wake);
    printf("ResumeThread(an event): %ld, error %lu\n", (long)r, GetLastError());

    /* A child process created suspended. */
    char path[MAX_PATH], cmd[MAX_PATH + 16];
    GetModuleFileNameA(NULL, path, MAX_PATH);
    snprintf(cmd, sizeof cmd, "\"%s\" child", path);
    STARTUPINFOA si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    PROCESS_INFORMATION pi;
    fflush(stdout);
    if (!CreateProcessA(path, cmd, NULL, NULL, FALSE, CREATE_SUSPENDED, NULL, NULL, &si, &pi)) {
        last("CreateProcess");
        return 1;
    }
    Sleep(100);
    printf("child created suspended, still running: %s\n", yes(WaitForSingleObject(pi.hProcess, 0) == WAIT_TIMEOUT));
    printf("ResumeThread(child's thread): %lu\n", ResumeThread(pi.hThread));
    fflush(stdout);
    printf("child wait: %lu\n", WaitForSingleObject(pi.hProcess, 10000));
    GetExitCodeProcess(pi.hProcess, &code);
    printf("child exit code %lu\n", code);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return 0;
}
