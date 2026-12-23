/* User APCs: QueueUserAPC to this thread and to another thread of the
   process, run by alertable waits (SleepEx, WaitForSingleObjectEx,
   WaitForMultipleObjectsEx, SignalObjectAndWait) in the order they were
   queued, which then return WAIT_IO_COMPLETION, even when the objects are
   signaled; waits that are not alertable leaving them queued; an
   APC that queues another; an APC queued to a thread created suspended,
   which runs before the thread's start routine; NtTestAlert; waitable
   timer completion routines (a thread waiting alertably for the timer
   takes the timer, and the routine runs at its next alertable wait; a
   timer closed while its routine is queued, then another; timers whose
   thread ends before they are due); and the errors. Only results and the
   order of the calls are printed. */
#include <windows.h>
#include <stdio.h>

static char order[256];
static volatile LONG norder;

static void note(char c)
{
    LONG i = InterlockedIncrement(&norder) - 1;
    if (i < (LONG)sizeof order - 1)
        order[i] = c;
}

static void CALLBACK apc_note(ULONG_PTR c)
{
    note((char)c);
}

static const char *name(DWORD r)
{
    switch (r) {
    case WAIT_OBJECT_0: return "WAIT_OBJECT_0 (or 0)";
    case WAIT_OBJECT_0 + 1: return "WAIT_OBJECT_0+1";
    case WAIT_IO_COMPLETION: return "WAIT_IO_COMPLETION";
    case WAIT_TIMEOUT: return "WAIT_TIMEOUT";
    case WAIT_FAILED: return "WAIT_FAILED";
    }
    return "other";
}

/* Prints a result and the APCs that ran since the last call. */
static void show(const char *what, DWORD r)
{
    order[norder < (LONG)sizeof order ? norder : (LONG)sizeof order - 1] = 0;
    printf("%-44s %-22s ran \"%s\"\n", what, name(r), order);
    norder = 0;
}

static void queue(const char *letters)
{
    for (const char *p = letters; *p; p++)
        if (!QueueUserAPC(apc_note, GetCurrentThread(), (ULONG_PTR)*p))
            printf("QueueUserAPC: error %lu\n", GetLastError());
}

/* ------------------------------------------------- APCs that queue more */

static void CALLBACK apc_chain(ULONG_PTR n)
{
    note((char)('0' + n));
    if (n < 4)
        QueueUserAPC(apc_chain, GetCurrentThread(), n + 1);
}

/* -------------------------------------------------- another thread */

static HANDLE never;
static volatile LONG stop;
static DWORD worker_id;
static volatile LONG wrong_thread;

static void CALLBACK apc_in_worker(ULONG_PTR c)
{
    if (GetCurrentThreadId() != worker_id)
        wrong_thread = 1;
    note((char)c);
    if (c == 's')
        stop = 1;
}

static DWORD WINAPI waiter(LPVOID arg)
{
    (void)arg;
    while (!stop)
        if (WaitForSingleObjectEx(never, INFINITE, TRUE) != WAIT_IO_COMPLETION)
            return 1;
    return 0;
}

/* -------------------------------------------- a thread not started yet */

static DWORD WINAPI starts(LPVOID arg)
{
    (void)arg;
    note('T');
    return 0;
}

/* -------------------------------------------------- timer routines */

static volatile LONG timer_calls;
static volatile LONG timer_arg_ok = 1;

static void CALLBACK on_timer(LPVOID arg, DWORD low, DWORD high)
{
    (void)low;
    (void)high;
    if (arg != (LPVOID)0x1234)
        timer_arg_ok = 0;
    InterlockedIncrement(&timer_calls);
    note('t');
}

static volatile LONG ran_a, ran_b;

static void CALLBACK routine_a(LPVOID arg, DWORD low, DWORD high)
{
    (void)arg;
    (void)low;
    (void)high;
    InterlockedIncrement(&ran_a);
}

static void CALLBACK routine_b(LPVOID arg, DWORD low, DWORD high)
{
    (void)arg;
    (void)low;
    (void)high;
    InterlockedIncrement(&ran_b);
}

/* Runs the APCs still queued to this thread. */
static void drain(void)
{
    while (SleepEx(0, TRUE) == WAIT_IO_COMPLETION)
        ;
}

/* Sets a one-shot and a periodic timer with a routine, then one without,
   all due at the same time, and waits for one that is due at once. */
static DWORD WINAPI sets_and_ends(LPVOID arg)
{
    HANDLE *t = arg;
    LARGE_INTEGER later, now;
    later.QuadPart = -500 * 10000;
    now.QuadPart = -1;
    SetWaitableTimer(t[0], &later, 0, routine_a, NULL, FALSE);
    SetWaitableTimer(t[1], &later, 100, routine_a, NULL, FALSE);
    SetWaitableTimer(t[2], &later, 0, NULL, NULL, FALSE);
    SetWaitableTimer(t[3], &now, 0, routine_a, NULL, FALSE);
    WaitForSingleObject(t[3], INFINITE);
    return 0;
}

int main(void)
{
    HANDLE ev = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE ev2 = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE set = CreateEventA(NULL, TRUE, TRUE, NULL);
    DWORD r;

    /* The calling thread. */
    queue("abc");
    Sleep(10);
    show("Sleep(10), not alertable", 0);
    r = SleepEx(INFINITE, TRUE);
    show("SleepEx(INFINITE, TRUE)", r);
    r = SleepEx(0, TRUE);
    show("SleepEx(0, TRUE), nothing queued", r);
    r = SleepEx(20, TRUE);
    show("SleepEx(20, TRUE), nothing queued", r);
    queue("d");
    r = SleepEx(0, TRUE);
    show("SleepEx(0, TRUE)", r);
    queue("e");
    r = WaitForSingleObject(ev, 0);
    show("WaitForSingleObject(unset, 0)", r);
    r = WaitForSingleObjectEx(ev, 0, FALSE);
    show("WaitForSingleObjectEx(unset, 0, FALSE)", r);
    r = WaitForSingleObjectEx(ev, 0, TRUE);
    show("WaitForSingleObjectEx(unset, 0, TRUE)", r);
    queue("fg");
    r = WaitForSingleObjectEx(set, INFINITE, TRUE);
    show("WaitForSingleObjectEx(set, INFINITE, TRUE)", r);
    r = WaitForSingleObjectEx(set, INFINITE, TRUE);
    show("again, nothing queued", r);
    queue("x");
    r = WaitForSingleObjectEx(ev, INFINITE, TRUE);
    show("WaitForSingleObjectEx(unset, INFINITE, TRUE)", r);
    r = WaitForSingleObjectEx(ev, 30, TRUE);
    show("WaitForSingleObjectEx(unset, 30, TRUE)", r);
    HANDLE two[2] = { ev, ev2 };
    queue("h");
    r = WaitForMultipleObjectsEx(2, two, FALSE, INFINITE, TRUE);
    show("WaitForMultipleObjectsEx(any, TRUE)", r);
    queue("i");
    r = WaitForMultipleObjectsEx(2, two, TRUE, INFINITE, TRUE);
    show("WaitForMultipleObjectsEx(all, TRUE)", r);
    HANDLE mixed[2] = { ev, set };
    queue("j");
    r = WaitForMultipleObjectsEx(2, mixed, FALSE, INFINITE, TRUE);
    show("WaitForMultipleObjectsEx(any, one set, TRUE)", r);
    r = WaitForMultipleObjectsEx(2, mixed, TRUE, 0, TRUE);
    show("WaitForMultipleObjectsEx(all, one set, TRUE)", r);
    queue("k");
    r = SignalObjectAndWait(ev2, ev, INFINITE, TRUE);
    show("SignalObjectAndWait(ev2, unset, TRUE)", r);
    printf("ev2 signaled by SignalObjectAndWait: %s\n", WaitForSingleObject(ev2, 0) == WAIT_OBJECT_0 ? "yes" : "no");
    ResetEvent(ev2);
    QueueUserAPC(apc_chain, GetCurrentThread(), 1);
    r = SleepEx(INFINITE, TRUE);
    show("APCs queued by APCs", r);
    queue("lmn");
    LONG (NTAPI *test_alert)(void) = (LONG (NTAPI *)(void))(void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtTestAlert");
    LONG s = test_alert();
    printf("NtTestAlert: %ld\n", s);
    show("after NtTestAlert", 0);

    /* Another thread, waiting alertably over and over. */
    never = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE w = CreateThread(NULL, 0, waiter, NULL, 0, &worker_id);
    for (const char *p = "123s"; *p; p++)
        if (!QueueUserAPC(apc_in_worker, w, (ULONG_PTR)*p))
            printf("QueueUserAPC to the worker: error %lu\n", GetLastError());
    r = WaitForSingleObject(w, 10000);
    DWORD code = 99;
    GetExitCodeThread(w, &code);
    show("worker", r);
    printf("worker exit code %lu, APCs ran in the worker: %s\n", code, wrong_thread ? "no" : "yes");
    SetLastError(0);
    BOOL ok = QueueUserAPC(apc_note, w, 'z');
    printf("QueueUserAPC to an ended thread: %d, error %lu\n", ok, ok ? 0 : GetLastError());
    CloseHandle(w);
    SetLastError(0);
    ok = QueueUserAPC(apc_note, (HANDLE)(ULONG_PTR)0x1230, 'z');
    printf("QueueUserAPC to a bad handle: %d, error %lu\n", ok, ok ? 0 : GetLastError());
    SetLastError(0);
    ok = QueueUserAPC(apc_note, ev, 'z');
    printf("QueueUserAPC to an event: %d, error %lu\n", ok, ok ? 0 : GetLastError());
    show("nothing ran", 0);

    /* A thread created suspended runs its APCs before its start routine. */
    HANDLE t = CreateThread(NULL, 0, starts, NULL, CREATE_SUSPENDED, NULL);
    QueueUserAPC(apc_note, t, 'A');
    QueueUserAPC(apc_note, t, 'B');
    ResumeThread(t);
    r = WaitForSingleObject(t, 10000);
    show("thread created suspended", r);
    CloseHandle(t);

    /* A waitable timer's completion routine. */
    HANDLE tm = CreateWaitableTimerA(NULL, FALSE, NULL);
    LARGE_INTEGER due;
    due.QuadPart = -10 * 10000; /* 10 ms */
    ok = SetWaitableTimer(tm, &due, 0, on_timer, (LPVOID)0x1234, FALSE);
    printf("SetWaitableTimer with a routine: %d\n", ok);
    r = SleepEx(INFINITE, TRUE);
    show("one-shot timer", r);
    printf("timer signaled too: %s\n", WaitForSingleObject(tm, 0) == WAIT_OBJECT_0 ? "yes" : "no");
    /* Periodic: at most one of its APCs waits at a time (a second expiry
       may queue one while the first runs, hence "fewer than 3"). */
    due.QuadPart = -20 * 10000;
    SetWaitableTimer(tm, &due, 20, on_timer, (LPVOID)0x1234, FALSE);
    Sleep(200);
    timer_calls = 0;
    r = SleepEx(0, TRUE);
    norder = 0;
    printf("periodic timer after Sleep(200): %s, fewer than 3 calls: %s\n", name(r), timer_calls < 3 ? "yes" : "no");
    int each = 1;
    for (int i = 0; i < 3; i++)
        if (SleepEx(INFINITE, TRUE) != WAIT_IO_COMPLETION)
            each = 0;
    norder = 0;
    printf("three alertable sleeps, each ended by the routine: %s\n", each ? "yes" : "no");
    Sleep(50);
    CancelWaitableTimer(tm);
    r = SleepEx(50, TRUE);
    show("cancelled: its APC was taken back", r);
    /* Setting it again without a routine takes the queued APC back too. */
    SetWaitableTimer(tm, &due, 20, on_timer, (LPVOID)0x1234, FALSE);
    Sleep(100);
    due.QuadPart = -10000 * 10000;
    SetWaitableTimer(tm, &due, 0, NULL, NULL, FALSE);
    r = SleepEx(30, TRUE);
    show("set again without a routine", r);
    CancelWaitableTimer(tm);
    printf("routine argument right: %s\n", timer_arg_ok ? "yes" : "no");
    CloseHandle(tm);

    /* The thread that set a timer with a routine waits alertably for it:
       the wait takes the timer (WAIT_OBJECT_0), and the routine runs at
       the next alertable wait. */
    for (int manual = 0; manual < 2; manual++) {
        drain();
        HANDLE t = CreateWaitableTimerA(NULL, manual, NULL);
        due.QuadPart = -30 * 10000;
        ran_a = 0;
        SetWaitableTimer(t, &due, 0, routine_a, NULL, FALSE);
        DWORD w = WaitForSingleObjectEx(t, INFINITE, TRUE);
        LONG during = ran_a;
        DWORD s = SleepEx(2000, TRUE);
        DWORD after = WaitForSingleObject(t, 0);
        printf("%s timer, alertable wait for it: %s, routine ran during it: %ld; SleepEx: %s, ran: %ld; still signaled: %s\n",
               manual ? "manual-reset" : "auto-reset", name(w), during, name(s), ran_a, after == WAIT_OBJECT_0 ? "yes" : "no");
        CancelWaitableTimer(t);
        CloseHandle(t);
    }

    /* A timer closed while its routine is queued, then another timer:
       both routines run. */
    drain();
    ran_a = ran_b = 0;
    HANDLE a = CreateWaitableTimerA(NULL, FALSE, NULL);
    due.QuadPart = -10 * 10000;
    SetWaitableTimer(a, &due, 0, routine_a, NULL, FALSE);
    Sleep(60);
    CloseHandle(a);
    HANDLE b = CreateWaitableTimerA(NULL, FALSE, NULL);
    SetWaitableTimer(b, &due, 0, routine_b, NULL, FALSE);
    Sleep(60);
    r = SleepEx(0, TRUE);
    printf("a timer closed with its routine queued, then another: SleepEx %s, routines ran %ld and %ld\n", name(r), ran_a, ran_b);
    CloseHandle(b);

    /* The thread that set timers with a routine ends: they stop, and one
       that is signaled stays so. */
    static const char *const kinds[] = {"one-shot, with a routine", "periodic, with a routine", "without a routine", "due before the thread ended"};
    HANDLE four[4];
    for (int i = 0; i < 4; i++)
        four[i] = CreateWaitableTimerA(NULL, i == 3, NULL);
    HANDLE setter = CreateThread(NULL, 0, sets_and_ends, four, 0, NULL);
    WaitForSingleObject(setter, INFINITE);
    CloseHandle(setter);
    DWORD last = WaitForSingleObject(four[2], 10000);
    Sleep(150);
    for (int i = 0; i < 4; i++) {
        r = i == 2 ? last : WaitForSingleObject(four[i], 0);
        printf("a timer whose thread has ended, %s: %s\n", kinds[i], name(r));
        CloseHandle(four[i]);
    }
    return 0;
}
