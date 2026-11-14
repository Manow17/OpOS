/* Threads and synchronisation objects: events, mutexes (with abandonment),
   semaphores, waitable timers, waits for several objects, signal-and-wait,
   named objects and their errors, handle information and duplication.
   Only results are printed (no handles, ids or times). */
#include <windows.h>
#include <stdio.h>

static void last(const char *what)
{
    printf("%s: error %lu\n", what, GetLastError());
}

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

/* ------------------------------------------------------------ mutex */

static HANDLE counter_mutex;
static volatile LONG counter;

static DWORD WINAPI count_up(LPVOID arg)
{
    int n = (int)(INT_PTR)arg;
    for (int i = 0; i < n; i++) {
        if (WaitForSingleObject(counter_mutex, INFINITE) != WAIT_OBJECT_0)
            return 1;
        LONG v = counter;
        if ((i & 63) == 0)
            Sleep(0);
        counter = v + 1;
        ReleaseMutex(counter_mutex);
    }
    return 0;
}

static HANDLE abandon_mutex;
static HANDLE abandon_taken;

static DWORD WINAPI abandon(LPVOID arg)
{
    (void)arg;
    WaitForSingleObject(abandon_mutex, INFINITE);
    SetEvent(abandon_taken);
    return 7; /* ends without ReleaseMutex */
}

static DWORD WINAPI try_release(LPVOID arg)
{
    SetLastError(0);
    BOOL ok = ReleaseMutex((HANDLE)arg);
    return ok ? 0 : GetLastError();
}

/* ------------------------------------------------------- semaphores */

#define SLOTS 4
static int ring[SLOTS];
static HANDLE empty_slots, full_slots;

static DWORD WINAPI producer(LPVOID arg)
{
    (void)arg;
    for (int i = 1; i <= 200; i++) {
        WaitForSingleObject(empty_slots, INFINITE);
        ring[i % SLOTS] = i;
        ReleaseSemaphore(full_slots, 1, NULL);
    }
    return 0;
}

/* ---------------------------------------------------------- threads */

static HANDLE go;

static HANDLE started;

static DWORD WINAPI wait_go(LPVOID arg)
{
    (void)arg;
    SetEvent(started);
    WaitForSingleObject(go, INFINITE);
    return 1;
}

static DWORD WINAPI exit_with(LPVOID arg)
{
    WaitForSingleObject(go, INFINITE);
    return (DWORD)(INT_PTR)arg;
}

static volatile LONG ran;

static DWORD WINAPI mark(LPVOID arg)
{
    (void)arg;
    InterlockedIncrement(&ran);
    return 3;
}

static DWORD WINAPI exit_thread(LPVOID arg)
{
    (void)arg;
    ExitThread(99);
}

/* -------------------------------------------------- signal and wait */

static HANDLE ping, pong;
static volatile LONG pongs;

static DWORD WINAPI ponger(LPVOID arg)
{
    (void)arg;
    WaitForSingleObject(ping, INFINITE);
    for (int i = 0; i < 100; i++) {
        pongs++;
        if (i == 99)
            SetEvent(pong);
        else
            SignalObjectAndWait(pong, ping, INFINITE, FALSE);
    }
    return 0;
}

static double now_ms(void)
{
    LARGE_INTEGER c, f;
    QueryPerformanceCounter(&c);
    QueryPerformanceFrequency(&f);
    return (double)c.QuadPart * 1000.0 / (double)f.QuadPart;
}

int main(void)
{
    /* Events. */
    SetLastError(1234);
    HANDLE e = CreateEventW(NULL, FALSE, FALSE, NULL);
    last("unnamed event created");
    printf("auto event: wait %lu", WaitForSingleObject(e, 0));
    SetEvent(e);
    DWORD w1 = WaitForSingleObject(e, 0);
    DWORD w2 = WaitForSingleObject(e, 0);
    printf(", set, wait %lu, wait %lu\n", w1, w2);
    HANDLE m = CreateEventA(NULL, TRUE, TRUE, NULL);
    w1 = WaitForSingleObject(m, 0);
    w2 = WaitForSingleObject(m, 0);
    printf("manual event: wait %lu %lu", w1, w2);
    ResetEvent(m);
    printf(", reset, wait %lu", WaitForSingleObject(m, 0));
    PulseEvent(m);
    printf(", pulse with no waiter, wait %lu\n", WaitForSingleObject(m, 0));
    HANDLE ex = CreateEventExW(NULL, NULL, CREATE_EVENT_MANUAL_RESET | CREATE_EVENT_INITIAL_SET, EVENT_ALL_ACCESS);
    w1 = WaitForSingleObject(ex, 0);
    w2 = WaitForSingleObject(ex, 0);
    printf("CreateEventEx manual+set: wait %lu %lu\n", w1, w2);
    CloseHandle(ex);

    /* Named objects. */
    HANDLE n1 = CreateEventA(NULL, TRUE, FALSE, "OpOS-sync-test-event");
    last("named event created");
    HANDLE n2 = CreateEventA(NULL, TRUE, FALSE, "OpOS-sync-test-event");
    last("same name again");
    SetEvent(n2);
    printf("set through the second handle, first sees it: %s\n", yes(WaitForSingleObject(n1, 0) == WAIT_OBJECT_0));
    HANDLE o = OpenEventA(EVENT_ALL_ACCESS, FALSE, "OpOS-sync-test-event");
    printf("OpenEvent: %s\n", yes(o != NULL));
    ResetEvent(o);
    printf("reset through the opened handle: wait %lu\n", WaitForSingleObject(n1, 0));
    HANDLE wrong = CreateMutexA(NULL, FALSE, "OpOS-sync-test-event");
    printf("CreateMutex with an event's name: %s, ", yes(wrong != NULL));
    last("");
    wrong = OpenSemaphoreA(SEMAPHORE_ALL_ACCESS, FALSE, "OpOS-sync-test-event");
    printf("OpenSemaphore with an event's name: %s, ", yes(wrong != NULL));
    last("");
    HANDLE missing = OpenEventW(EVENT_ALL_ACCESS, FALSE, L"OpOS-sync-test-missing");
    printf("OpenEvent of a missing name: %s, ", yes(missing != NULL));
    last("");
    HANDLE lower = OpenEventA(EVENT_ALL_ACCESS, FALSE, "opos-sync-test-event");
    printf("names are case-sensitive: %s\n", yes(lower == NULL));
    HANDLE path = CreateEventA(NULL, TRUE, FALSE, "OpOS\\sync-test");
    printf("a name with a backslash: %s, ", yes(path != NULL));
    last("");
    HANDLE local = OpenEventA(EVENT_ALL_ACCESS, FALSE, "Local\\OpOS-sync-test-event");
    printf("Local\\ prefix opens the same event: %s\n", yes(local != NULL));
    HANDLE global = OpenEventA(EVENT_ALL_ACCESS, FALSE, "Global\\OpOS-sync-test-event");
    printf("Global\\ prefix is another namespace: %s\n", yes(global == NULL));
    SetLastError(0);
    printf("OpenEvent with no name: %s, ", yes(OpenEventA(EVENT_ALL_ACCESS, FALSE, NULL) != NULL));
    last("");
    CloseHandle(o);
    CloseHandle(n2);
    CloseHandle(n1);
    if (local)
        CloseHandle(local);
    printf("the name is gone with its last handle: %s\n", yes(OpenEventA(EVENT_ALL_ACCESS, FALSE, "OpOS-sync-test-event") == NULL));
    HANDLE nm = CreateMutexW(NULL, TRUE, L"OpOS-sync-test-mutex");
    last("named mutex created owned");
    HANDLE nm2 = OpenMutexW(SYNCHRONIZE | MUTEX_MODIFY_STATE, FALSE, L"OpOS-sync-test-mutex");
    printf("OpenMutex: %s, owner takes it again: %lu\n", yes(nm2 != NULL), WaitForSingleObject(nm2, 0));
    BOOL r1 = ReleaseMutex(nm);
    BOOL r2 = ReleaseMutex(nm2);
    BOOL r3 = ReleaseMutex(nm);
    printf("release twice: %d %d, third: %d, ", r1, r2, r3);
    last("");
    CloseHandle(nm2);
    CloseHandle(nm);

    /* Mutexes and threads. */
    counter_mutex = CreateMutexA(NULL, FALSE, NULL);
    HANDLE t[4];
    for (int i = 0; i < 4; i++)
        t[i] = CreateThread(NULL, 0, count_up, (LPVOID)(INT_PTR)2000, 0, NULL);
    DWORD w = WaitForMultipleObjects(4, t, TRUE, 60000);
    printf("4 threads x 2000 under a mutex: wait %lu, counter %ld\n", w, counter);
    for (int i = 0; i < 4; i++) {
        DWORD code = 99;
        GetExitCodeThread(t[i], &code);
        printf("  thread %d exit %lu\n", i, code);
        CloseHandle(t[i]);
    }
    WaitForSingleObject(counter_mutex, 0);
    HANDLE other = CreateThread(NULL, 0, try_release, counter_mutex, 0, NULL);
    WaitForSingleObject(other, INFINITE);
    DWORD code = 0;
    GetExitCodeThread(other, &code);
    printf("ReleaseMutex in a thread that does not own it: error %lu\n", code);
    CloseHandle(other);
    printf("the owner releases it: %d\n", ReleaseMutex(counter_mutex));
    SetLastError(0);
    printf("released once more: %d, ", ReleaseMutex(counter_mutex));
    last("");

    /* Abandonment. */
    abandon_mutex = CreateMutexA(NULL, FALSE, NULL);
    abandon_taken = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE a = CreateThread(NULL, 0, abandon, NULL, 0, NULL);
    WaitForSingleObject(abandon_taken, INFINITE);
    WaitForSingleObject(a, INFINITE);
    GetExitCodeThread(a, &code);
    printf("abandoning thread exit %lu\n", code);
    printf("wait for the abandoned mutex: %#lx\n", WaitForSingleObject(abandon_mutex, 1000));
    printf("again (now owned, no longer abandoned): %#lx\n", WaitForSingleObject(abandon_mutex, 0));
    ReleaseMutex(abandon_mutex);
    ReleaseMutex(abandon_mutex);
    CloseHandle(a);
    ResetEvent(abandon_taken);
    a = CreateThread(NULL, 0, abandon, NULL, 0, NULL);
    WaitForSingleObject(a, INFINITE);
    HANDLE unset = CreateEventA(NULL, FALSE, FALSE, NULL);
    HANDLE pair[2] = {unset, abandon_mutex};
    printf("wait-any for {event, abandoned mutex}: %#lx\n", WaitForMultipleObjects(2, pair, FALSE, 1000));
    ReleaseMutex(abandon_mutex);
    CloseHandle(a);
    a = CreateThread(NULL, 0, abandon, NULL, 0, NULL);
    WaitForSingleObject(a, INFINITE);
    SetEvent(unset);
    printf("wait-all for {set event, abandoned mutex}: %#lx\n", WaitForMultipleObjects(2, pair, TRUE, 1000));
    ReleaseMutex(abandon_mutex);
    CloseHandle(a);

    /* Semaphores. */
    HANDLE s = CreateSemaphoreA(NULL, 2, 3, NULL);
    LONG prev = -5;
    r1 = ReleaseSemaphore(s, 2, &prev);
    printf("semaphore 2 of 3: release 2 gives %d, prev %ld, ", r1, prev);
    last("");
    w1 = WaitForSingleObject(s, 0);
    w2 = WaitForSingleObject(s, 0);
    DWORD w3 = WaitForSingleObject(s, 0);
    printf("waits: %lu %lu %lu\n", w1, w2, w3);
    r1 = ReleaseSemaphore(s, 3, &prev);
    printf("release 3: %d prev %ld; ", r1, prev);
    r2 = ReleaseSemaphore(s, 0, NULL);
    printf("release 0: %d, ", r2);
    last("");
    SetLastError(0);
    HANDLE bad = CreateSemaphoreA(NULL, 4, 3, NULL);
    printf("initial above maximum: %s, ", yes(bad != NULL));
    last("");
    bad = CreateSemaphoreW(NULL, 0, 0, NULL);
    printf("maximum 0: %s, ", yes(bad != NULL));
    last("");
    CloseHandle(s);
    empty_slots = CreateSemaphoreA(NULL, SLOTS, SLOTS, NULL);
    full_slots = CreateSemaphoreA(NULL, 0, SLOTS, NULL);
    HANDLE p = CreateThread(NULL, 0, producer, NULL, 0, NULL);
    long sum = 0;
    for (int i = 1; i <= 200; i++) {
        WaitForSingleObject(full_slots, INFINITE);
        sum += ring[i % SLOTS];
        ReleaseSemaphore(empty_slots, 1, NULL);
    }
    WaitForSingleObject(p, INFINITE);
    printf("producer and consumer through a 4-slot ring: sum %ld\n", sum);
    CloseHandle(p);

    /* Waits for several objects. */
    HANDLE ev[3];
    for (int i = 0; i < 3; i++)
        ev[i] = CreateEventA(NULL, TRUE, FALSE, NULL);
    SetEvent(ev[2]);
    SetEvent(ev[1]);
    printf("wait-any with 1 and 2 set: %lu\n", WaitForMultipleObjects(3, ev, FALSE, 0));
    printf("wait-all with 0 unset: %lu\n", WaitForMultipleObjects(3, ev, TRUE, 10));
    SetEvent(ev[0]);
    printf("wait-all with all set: %lu\n", WaitForMultipleObjects(3, ev, TRUE, 0));
    printf("count 0: %#lx, ", WaitForMultipleObjects(0, ev, FALSE, 0));
    last("");
    HANDLE many[65];
    for (int i = 0; i < 65; i++)
        many[i] = ev[0];
    printf("count 65: %#lx, ", WaitForMultipleObjects(65, many, FALSE, 0));
    last("");
    printf("count 64, same handle, wait-any: %lu\n", WaitForMultipleObjects(64, many, FALSE, 0));
    HANDLE dup2[2] = {ev[0], ev[0]};
    printf("the same handle twice, wait-all: %#lx, ", WaitForMultipleObjects(2, dup2, TRUE, 0));
    last("");
    HANDLE badh[2] = {ev[0], (HANDLE)(INT_PTR)0x5554};
    printf("an invalid handle: %#lx, ", WaitForMultipleObjects(2, badh, FALSE, 0));
    last("");
    printf("wait for the own process: %lu\n", WaitForSingleObject(GetCurrentProcess(), 0));

    /* Thread handles. */
    go = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE th[3];
    DWORD tid = 0;
    for (int i = 0; i < 3; i++)
        th[i] = CreateThread(NULL, 0, exit_with, (LPVOID)(INT_PTR)(10 + i), 0, i == 0 ? &tid : NULL);
    printf("GetThreadId matches CreateThread's id: %s\n", yes(GetThreadId(th[0]) == tid && tid != 0));
    printf("GetProcessIdOfThread is ours: %s\n", yes(GetProcessIdOfThread(th[0]) == GetCurrentProcessId()));
    GetExitCodeThread(th[1], &code);
    printf("running thread: exit code %lu, wait-any %lu\n", code, WaitForMultipleObjects(3, th, FALSE, 0));
    SetEvent(go);
    printf("after go: wait-all %lu\n", WaitForMultipleObjects(3, th, TRUE, 10000));
    for (int i = 0; i < 3; i++) {
        GetExitCodeThread(th[i], &code);
        printf("  thread %d exit %lu\n", i, code);
        CloseHandle(th[i]);
    }
    HANDLE sus = CreateThread(NULL, 0, mark, NULL, CREATE_SUSPENDED, NULL);
    Sleep(30);
    printf("suspended thread ran: %s, ", yes(ran != 0));
    printf("ResumeThread %lu, ", ResumeThread(sus));
    WaitForSingleObject(sus, INFINITE);
    GetExitCodeThread(sus, &code);
    printf("then ran: %s, exit %lu\n", yes(ran != 0), code);
    CloseHandle(sus);
    HANDLE et = CreateThread(NULL, 0, exit_thread, NULL, 0, NULL);
    WaitForSingleObject(et, INFINITE);
    GetExitCodeThread(et, &code);
    printf("ExitThread(99): exit %lu\n", code);
    CloseHandle(et);
    ResetEvent(go);
    /* Terminated only once it waits in its own code: a thread killed while
       its DLLs are told about it would leave the loader lock held. */
    started = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE term = CreateThread(NULL, 0, wait_go, NULL, 0, NULL);
    WaitForSingleObject(started, INFINITE);
    Sleep(10);
    TerminateThread(term, 55);
    WaitForSingleObject(term, INFINITE);
    GetExitCodeThread(term, &code);
    printf("TerminateThread(55): exit %lu\n", code);
    CloseHandle(term);

    /* Signal and wait. */
    ping = CreateEventA(NULL, FALSE, FALSE, NULL);
    pong = CreateEventA(NULL, FALSE, FALSE, NULL);
    HANDLE pt = CreateThread(NULL, 0, ponger, NULL, 0, NULL);
    DWORD sw = 0;
    for (int i = 0; i < 100; i++)
        sw |= SignalObjectAndWait(ping, pong, 10000, FALSE);
    WaitForSingleObject(pt, INFINITE);
    printf("100 rounds of SignalObjectAndWait: results %lu, pongs %ld\n", sw, pongs);
    CloseHandle(pt);
    HANDLE free_mutex = CreateMutexA(NULL, FALSE, NULL);
    printf("signal a mutex not owned: %#lx, ", SignalObjectAndWait(free_mutex, ping, 0, FALSE));
    last("");
    HANDLE full = CreateSemaphoreA(NULL, 1, 1, NULL);
    printf("signal a full semaphore: %#lx, ", SignalObjectAndWait(full, ping, 0, FALSE));
    last("");
    printf("signal a semaphore, wait for it: %lu\n", (WaitForSingleObject(full, 0), SignalObjectAndWait(full, full, 0, FALSE)));
    SetLastError(0);
    printf("signal a thread handle: %#lx, ", SignalObjectAndWait(GetCurrentThread(), ping, 0, FALSE));
    last("");

    /* Waitable timers. */
    HANDLE tm = CreateWaitableTimerW(NULL, TRUE, NULL);
    last("timer created");
    LARGE_INTEGER due;
    due.QuadPart = -200 * 10000LL;
    double t0 = now_ms();
    printf("SetWaitableTimer: %d, ", SetWaitableTimer(tm, &due, 0, NULL, NULL, FALSE));
    printf("at once: %lu, ", WaitForSingleObject(tm, 0));
    printf("later: %lu, ", WaitForSingleObject(tm, 10000));
    printf("after at least 150 ms: %s, ", yes(now_ms() - t0 >= 150.0));
    printf("stays signaled: %lu\n", WaitForSingleObject(tm, 0));
    due.QuadPart = -30 * 10000LL;
    SetWaitableTimer(tm, &due, 0, NULL, NULL, FALSE);
    printf("set again: %lu, ", WaitForSingleObject(tm, 0));
    CancelWaitableTimer(tm);
    printf("cancelled: %lu\n", WaitForSingleObject(tm, 100));
    due.QuadPart = 0;
    SetWaitableTimer(tm, &due, 0, NULL, NULL, FALSE);
    printf("due at an absolute time in the past: %lu\n", WaitForSingleObject(tm, 1000));
    CloseHandle(tm);
    HANDLE pt2 = CreateWaitableTimerExW(NULL, NULL, 0, TIMER_ALL_ACCESS);
    due.QuadPart = -10 * 10000LL;
    SetWaitableTimer(pt2, &due, 10, NULL, NULL, FALSE);
    t0 = now_ms();
    DWORD r = 0;
    for (int i = 0; i < 5; i++)
        r |= WaitForSingleObject(pt2, 5000);
    printf("periodic synchronization timer: 5 waits %lu, at least 30 ms: %s\n", r, yes(now_ms() - t0 >= 30.0));
    CancelWaitableTimer(pt2);
    CloseHandle(pt2);
    HANDLE nt1 = CreateWaitableTimerA(NULL, FALSE, "OpOS-sync-test-timer");
    HANDLE nt2 = OpenWaitableTimerA(TIMER_ALL_ACCESS, FALSE, "OpOS-sync-test-timer");
    printf("named timer opened: %s\n", yes(nt2 != NULL));
    CloseHandle(nt2);
    CloseHandle(nt1);

    /* Handle information and duplication. */
    DWORD flags = 77;
    BOOL got = GetHandleInformation(e, &flags);
    printf("GetHandleInformation: %d flags %lu\n", got, flags);
    SetHandleInformation(e, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
    GetHandleInformation(e, &flags);
    printf("after setting inherit: %lu\n", flags);
    SetHandleInformation(e, HANDLE_FLAG_INHERIT | HANDLE_FLAG_PROTECT_FROM_CLOSE, HANDLE_FLAG_PROTECT_FROM_CLOSE);
    GetHandleInformation(e, &flags);
    printf("inherit off, protected: %lu, ", flags);
    SetLastError(0);
    printf("CloseHandle %d, ", CloseHandle(e));
    last("");
    SetHandleInformation(e, HANDLE_FLAG_PROTECT_FROM_CLOSE, 0);
    HANDLE d = NULL;
    printf("DuplicateHandle: %d, ", DuplicateHandle(GetCurrentProcess(), e, GetCurrentProcess(), &d, 0, FALSE, DUPLICATE_SAME_ACCESS));
    SetEvent(d);
    printf("set through the duplicate, seen: %lu\n", WaitForSingleObject(e, 0));
    HANDLE d2 = NULL;
    DuplicateHandle(GetCurrentProcess(), d, GetCurrentProcess(), &d2, 0, TRUE, DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE);
    GetHandleInformation(d2, &flags);
    ResetEvent(d2);
    printf("duplicate with inherit: %lu, works: %lu\n", flags, WaitForSingleObject(e, 0));
    HANDLE dt = NULL;
    DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &dt, 0, FALSE, DUPLICATE_SAME_ACCESS);
    printf("duplicated pseudo handle is our thread: %s\n", yes(GetThreadId(dt) == GetCurrentThreadId()));
    CloseHandle(dt);
    CloseHandle(d2);
    SetLastError(0);
    printf("CloseHandle of an invalid handle: %d, ", CloseHandle((HANDLE)(INT_PTR)0x5554));
    last("");
    CloseHandle(e);
    return 0;
}
