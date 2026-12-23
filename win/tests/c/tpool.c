/* The Windows thread pool. Work objects (several submissions, waiting for
   their callbacks with and without cancelling the ones not started yet,
   closing one with callbacks queued), TrySubmitThreadpoolCallback,
   QueueUserWorkItem, timers (one-shot, periodic, stopped, IsThreadpoolTimerSet,
   SetThreadpoolTimerEx, a due time in the past), waits (signaled, timed
   out, one-shot, SetThreadpoolWaitEx, more than 64 at once), a private pool
   with one thread (callbacks in order, priorities, CallbackMayRunLong),
   callbacks blocking each other in the default pool, cleanup groups
   (closing the members with and without cancelling, the cancel callback),
   and what a callback can leave to the pool (SetEventWhenCallbackReturns,
   ReleaseSemaphoreWhenCallbackReturns, ReleaseMutexWhenCallbackReturns,
   LeaveCriticalSectionWhenCallbackReturns, FreeLibraryWhenCallbackReturns,
   DisassociateCurrentThreadFromCallback). Only results and orders that do
   not depend on timing are printed. */
#include <windows.h>
#include <stdio.h>

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

static DWORD main_id;
static volatile LONG on_main;

static char order[128];
static volatile LONG norder;

static void note(char c)
{
    LONG i = InterlockedIncrement(&norder) - 1;
    if (i < (LONG)sizeof order - 1)
        order[i] = c;
}

static const char *take_order(void)
{
    order[norder < (LONG)sizeof order ? norder : (LONG)sizeof order - 1] = 0;
    norder = 0;
    return order;
}

/* ------------------------------------------------------------- work */

static PTP_WORK expected_work;
static volatile LONG work_args_ok = 1;

static VOID CALLBACK count_work(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WORK w)
{
    (void)inst;
    if (w != expected_work)
        work_args_ok = 0;
    if (GetCurrentThreadId() == main_id)
        on_main = 1;
    InterlockedIncrement((LONG *)ctx);
}

static VOID CALLBACK note_work(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WORK w)
{
    (void)inst;
    (void)w;
    note((char)(ULONG_PTR)ctx);
}

/* A callback that blocks its pool's thread until `release` is set. */
static HANDLE blocker_started, release;

static VOID CALLBACK blocker(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WORK w)
{
    (void)inst;
    (void)ctx;
    (void)w;
    SetEvent(blocker_started);
    WaitForSingleObject(release, INFINITE);
}

static HANDLE simple_done;
static volatile LONG simple_ctx_ok;

static VOID CALLBACK simple(PTP_CALLBACK_INSTANCE inst, PVOID ctx)
{
    (void)inst;
    simple_ctx_ok = ctx == (PVOID)0x5150;
    SetEvent(simple_done);
}

static DWORD WINAPI user_work_item(LPVOID ctx)
{
    simple_ctx_ok = ctx == (PVOID)0x5151;
    SetEvent(simple_done);
    return 0;
}

/* ------------------------------------------------------------ timers */

static volatile LONG timer_count;
static HANDLE timer_event;
static LONG timer_target;
static PTP_TIMER expected_timer;
static volatile LONG timer_args_ok = 1;

static VOID CALLBACK on_timer(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_TIMER t)
{
    (void)inst;
    if (t != expected_timer || ctx != (PVOID)0x7177)
        timer_args_ok = 0;
    if (InterlockedIncrement(&timer_count) == timer_target)
        SetEvent(timer_event);
}

/* A periodic timer: when it was set, and whether its second callback came
   too soon. */
#define BEAT 200

struct beat {
    ULONGLONG set;
    volatile LONG n, soon;
    HANDLE second;
};

static VOID CALLBACK on_beat(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_TIMER t)
{
    struct beat *b = ctx;
    (void)inst;
    (void)t;
    if (InterlockedIncrement(&b->n) == 2) {
        b->soon = GetTickCount64() - b->set < BEAT * 3 / 4;
        SetEvent(b->second);
    }
}

static FILETIME relative_ms(LONG ms)
{
    ULARGE_INTEGER u;
    u.QuadPart = (ULONGLONG)(-(LONGLONG)ms * 10000);
    FILETIME f;
    f.dwLowDateTime = u.LowPart;
    f.dwHighDateTime = u.HighPart;
    return f;
}

/* ------------------------------------------------------------- waits */

static volatile LONG wait_count;
static volatile TP_WAIT_RESULT last_result = 77;
static HANDLE wait_event;
static PTP_WAIT expected_wait;
static volatile LONG wait_args_ok = 1;

static VOID CALLBACK on_wait(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WAIT w, TP_WAIT_RESULT r)
{
    (void)inst;
    if (w != expected_wait || ctx != (PVOID)0x3A17)
        wait_args_ok = 0;
    last_result = r;
    InterlockedIncrement(&wait_count);
    SetEvent(wait_event);
}

static volatile LONG many_count;
static HANDLE many_done;

static VOID CALLBACK on_many(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WAIT w, TP_WAIT_RESULT r)
{
    (void)inst;
    (void)ctx;
    (void)w;
    if (r == WAIT_OBJECT_0 && InterlockedIncrement(&many_count) == 70)
        SetEvent(many_done);
}

/* ---------------------------------------------------- a callback's asks */

static HANDLE sem, mtx, done_event;
static CRITICAL_SECTION cs;
static volatile LONG may_run_long = -1;
static volatile DWORD may_run_long_error;
static HMODULE dll;

static VOID CALLBACK asks(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WORK w)
{
    (void)w;
    switch ((ULONG_PTR)ctx) {
    case 'e':
        SetEventWhenCallbackReturns(inst, done_event);
        break;
    case 's':
        ReleaseSemaphoreWhenCallbackReturns(inst, sem, 3);
        break;
    case 'm':
        WaitForSingleObject(mtx, INFINITE);
        ReleaseMutexWhenCallbackReturns(inst, mtx);
        break;
    case 'c':
        EnterCriticalSection(&cs);
        LeaveCriticalSectionWhenCallbackReturns(inst, &cs);
        break;
    case 'l':
        SetLastError(0);
        may_run_long = CallbackMayRunLong(inst);
        may_run_long_error = GetLastError();
        break;
    case 'f':
        FreeLibraryWhenCallbackReturns(inst, dll);
        SetEventWhenCallbackReturns(inst, done_event);
        break;
    }
}

static HANDLE disassociated, go_on;
static volatile LONG finished;

static VOID CALLBACK leaves_early(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WORK w)
{
    (void)ctx;
    (void)w;
    DisassociateCurrentThreadFromCallback(inst);
    SetEvent(disassociated);
    WaitForSingleObject(go_on, INFINITE);
    finished = 1;
    SetEvent(done_event);
}

/* Callbacks that all have to run at once to finish. */
static volatile LONG gathered;

static VOID CALLBACK gather(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WORK w)
{
    (void)inst;
    (void)w;
    InterlockedIncrement(&gathered);
    for (int i = 0; i < 2000 && gathered < 8; i++)
        Sleep(5);
    if (gathered >= 8)
        InterlockedIncrement((LONG *)ctx);
}

/* ---------------------------------------------------- cleanup groups */

static volatile LONG cancel_calls;
static volatile LONG cancel_cleanup_ok = 1;
static char cancelled[16];
static volatile LONG ncancelled;

static VOID CALLBACK on_cancel(PVOID object_ctx, PVOID cleanup_ctx)
{
    /* Windows calls it for the callback made with TrySubmitThreadpoolCallback
       in about one run of fifty and not in the others: not counted. */
    if (object_ctx == (PVOID)'S')
        return;
    if (cleanup_ctx != (PVOID)0xC1EA)
        cancel_cleanup_ok = 0;
    InterlockedIncrement(&cancel_calls);
    LONG i = InterlockedIncrement(&ncancelled) - 1;
    if (i < 15)
        cancelled[i] = (char)(ULONG_PTR)object_ctx;
}

static DWORD WINAPI release_later(LPVOID arg)
{
    (void)arg;
    Sleep(300);
    SetEvent(release);
    return 0;
}

/* --------------------------------------------- closing and cancelling */

static volatile LONG xruns;

static VOID CALLBACK count_x(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WORK w)
{
    (void)inst;
    (void)ctx;
    (void)w;
    InterlockedIncrement(&xruns);
}

static HANDLE let_go;
static volatile LONG let_go_done;

static VOID CALLBACK lets_go_then_sleeps(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WORK w)
{
    (void)ctx;
    (void)w;
    DisassociateCurrentThreadFromCallback(inst);
    SetEvent(let_go);
    Sleep(400);
    let_go_done = 1;
}

static volatile LONG tcount;

static VOID CALLBACK count_timer(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_TIMER t)
{
    (void)inst;
    (void)ctx;
    (void)t;
    InterlockedIncrement(&tcount);
}

static volatile LONG wcount;

static VOID CALLBACK count_wait(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WAIT w, TP_WAIT_RESULT r)
{
    (void)inst;
    (void)ctx;
    (void)w;
    (void)r;
    InterlockedIncrement(&wcount);
}

/* The first callback waits for `rearm_go`, sets its timer or wait again
   twice (keeping what that returned) and runs on a while. */
/* Keeps every processor busy above the pool's own threads: one that a signal
   woke has not run yet when the program goes on. */
static volatile LONG spinning, spin_stop;

static DWORD WINAPI spin(LPVOID arg)
{
    (void)arg;
    InterlockedIncrement(&spinning);
    while (!spin_stop)
        ;
    return 0;
}

/* A wait is signaled, stopped and set on a new event, whose handle has the
   value of the first one's. With `cancel` the program waits for the first
   callback, taking it back if it has not started: none comes after that.
   `fresh` sets another wait. What ran for the first event, and what runs for
   the second once that is set. */
static void set_on_a_new_event(int cancel, int fresh)
{
    HANDLE threads[MAXIMUM_WAIT_OBJECTS];
    SYSTEM_INFO info;
    GetSystemInfo(&info);
    int n = info.dwNumberOfProcessors < MAXIMUM_WAIT_OBJECTS ? (int)info.dwNumberOfProcessors : MAXIMUM_WAIT_OBJECTS;
    int same = 0;
    LONG first = 0, second = 0;
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    for (int tries = 0; tries < 20 && same < 3; tries++) {
        HANDLE old = CreateEventA(NULL, FALSE, FALSE, NULL);
        PTP_WAIT w = CreateThreadpoolWait(count_wait, NULL, NULL);
        SetThreadpoolWait(w, old, NULL);
        Sleep(20);
        wcount = spinning = spin_stop = 0;
        for (int i = 0; i < n; i++) {
            threads[i] = CreateThread(NULL, 0, spin, NULL, CREATE_SUSPENDED, NULL);
            SetThreadPriority(threads[i], THREAD_PRIORITY_HIGHEST);
            ResumeThread(threads[i]);
        }
        while (spinning < n)
            Sleep(1);
        SetEvent(old);
        SetThreadpoolWait(w, NULL, NULL);
        if (cancel) {
            WaitForThreadpoolWaitCallbacks(w, TRUE);
            wcount = 0;
        }
        if (fresh) {
            CloseThreadpoolWait(w);
            w = CreateThreadpoolWait(count_wait, NULL, NULL);
        }
        CloseHandle(old);
        HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL);
        SetThreadpoolWait(w, ev, NULL);
        spin_stop = 1;
        WaitForMultipleObjects(n, threads, TRUE, INFINITE);
        for (int i = 0; i < n; i++)
            CloseHandle(threads[i]);
        Sleep(50);
        LONG before = wcount;
        SetEvent(ev);
        for (int i = 0; i < 2000 && wcount == before; i++)
            Sleep(1);
        if (ev == old) {
            same++;
            first += before;
            second += wcount - before;
        }
        SetThreadpoolWait(w, NULL, NULL);
        WaitForThreadpoolWaitCallbacks(w, TRUE);
        CloseThreadpoolWait(w);
        CloseHandle(ev);
    }
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
    printf("signaled, stopped%s, %s set on a new event: %d times, callbacks for the first event %ld, for the second %ld\n",
           cancel ? " and cancelled" : "", fresh ? "another wait" : "then", same, first, second);
}

static HANDLE rearm_started, rearm_go, rearm_event;
static volatile LONG rearm_count, rearm_first, rearm_second;

static VOID CALLBACK rearm_timer(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_TIMER t)
{
    (void)inst;
    (void)ctx;
    if (InterlockedIncrement(&rearm_count) == 1) {
        SetEvent(rearm_started);
        WaitForSingleObject(rearm_go, INFINITE);
        FILETIME due = relative_ms(20);
        rearm_first = SetThreadpoolTimerEx(t, &due, 0, 0);
        rearm_second = SetThreadpoolTimerEx(t, &due, 0, 0);
        Sleep(100);
    }
}

static VOID CALLBACK rearm_wait(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WAIT w, TP_WAIT_RESULT r)
{
    (void)inst;
    (void)ctx;
    (void)r;
    if (InterlockedIncrement(&rearm_count) == 1) {
        SetEvent(rearm_started);
        WaitForSingleObject(rearm_go, INFINITE);
        rearm_first = SetThreadpoolWaitEx(w, rearm_event, NULL, NULL);
        rearm_second = SetThreadpoolWaitEx(w, rearm_event, NULL, NULL);
        Sleep(100);
    }
}

/* Lets the first callback go on once the main thread waits for it. */
static DWORD WINAPI rearm_later(LPVOID arg)
{
    (void)arg;
    Sleep(100);
    SetEvent(rearm_go);
    return 0;
}

/* tpfree.dll (a helper) sets `detached` at the end of its process detach. */
static HMODULE tpfree;
static volatile LONG detached;

static VOID CALLBACK frees_tpfree(PTP_CALLBACK_INSTANCE inst, PVOID ctx, PTP_WORK w)
{
    (void)ctx;
    (void)w;
    FreeLibraryWhenCallbackReturns(inst, tpfree);
}

/* Sorts `s` (a few letters) so that the order of calls does not matter. */
static const char *sorted(char *s, LONG n)
{
    s[n] = 0;
    for (LONG i = 0; i < n; i++)
        for (LONG j = i + 1; j < n; j++)
            if (s[j] < s[i]) {
                char c = s[i];
                s[i] = s[j];
                s[j] = c;
            }
    return s;
}

int main(void)
{
    main_id = GetCurrentThreadId();
    blocker_started = CreateEventA(NULL, FALSE, FALSE, NULL);
    release = CreateEventA(NULL, TRUE, FALSE, NULL);
    simple_done = CreateEventA(NULL, FALSE, FALSE, NULL);
    done_event = CreateEventA(NULL, FALSE, FALSE, NULL);

    /* Work in the default pool. */
    LONG n = 0;
    PTP_WORK w = CreateThreadpoolWork(count_work, &n, NULL);
    expected_work = w;
    printf("CreateThreadpoolWork: %s\n", yes(w != NULL));
    for (int i = 0; i < 10; i++)
        SubmitThreadpoolWork(w);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    printf("10 submissions ran %ld times, not on the main thread: %s, arguments right: %s\n", n, yes(!on_main), yes(work_args_ok));
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    printf("waiting again with nothing queued returns: yes\n");
    CloseThreadpoolWork(w);

    printf("TrySubmitThreadpoolCallback: %d\n", TrySubmitThreadpoolCallback(simple, (PVOID)0x5150, NULL));
    WaitForSingleObject(simple_done, INFINITE);
    printf("simple callback ran, context right: %s\n", yes(simple_ctx_ok));
    printf("QueueUserWorkItem: %d\n", QueueUserWorkItem(user_work_item, (PVOID)0x5151, WT_EXECUTEDEFAULT));
    WaitForSingleObject(simple_done, INFINITE);
    printf("work item ran, context right: %s\n", yes(simple_ctx_ok));

    /* Callbacks of the default pool that wait for each other. */
    LONG all = 0;
    w = CreateThreadpoolWork(gather, &all, NULL);
    for (int i = 0; i < 8; i++)
        SubmitThreadpoolWork(w);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    printf("8 callbacks that wait for each other all finished: %s\n", yes(all == 8));
    CloseThreadpoolWork(w);

    /* A private pool with one thread. */
    PTP_POOL pool = CreateThreadpool(NULL);
    printf("CreateThreadpool: %s\n", yes(pool != NULL));
    SetThreadpoolThreadMaximum(pool, 1);
    printf("SetThreadpoolThreadMinimum: %d\n", SetThreadpoolThreadMinimum(pool, 1));
    TP_CALLBACK_ENVIRON env;
    InitializeThreadpoolEnvironment(&env);
    SetThreadpoolCallbackPool(&env, pool);
    PTP_WORK b = CreateThreadpoolWork(blocker, NULL, &env);
    PTP_WORK wa = CreateThreadpoolWork(note_work, (PVOID)'A', &env);
    PTP_WORK wb = CreateThreadpoolWork(note_work, (PVOID)'B', &env);
    PTP_WORK wc = CreateThreadpoolWork(note_work, (PVOID)'C', &env);
    ResetEvent(release);
    SubmitThreadpoolWork(b);
    WaitForSingleObject(blocker_started, INFINITE);
    SubmitThreadpoolWork(wa);
    SubmitThreadpoolWork(wb);
    SubmitThreadpoolWork(wc);
    SubmitThreadpoolWork(wa);
    SetEvent(release);
    WaitForThreadpoolWorkCallbacks(wa, FALSE);
    WaitForThreadpoolWorkCallbacks(wb, FALSE);
    WaitForThreadpoolWorkCallbacks(wc, FALSE);
    printf("one thread runs them in order: %s\n", take_order());

    /* Priorities. */
    TP_CALLBACK_ENVIRON low, high;
    InitializeThreadpoolEnvironment(&low);
    SetThreadpoolCallbackPool(&low, pool);
    SetThreadpoolCallbackPriority(&low, TP_CALLBACK_PRIORITY_LOW);
    InitializeThreadpoolEnvironment(&high);
    SetThreadpoolCallbackPool(&high, pool);
    SetThreadpoolCallbackPriority(&high, TP_CALLBACK_PRIORITY_HIGH);
    PTP_WORK pl = CreateThreadpoolWork(note_work, (PVOID)'l', &low);
    PTP_WORK pn = CreateThreadpoolWork(note_work, (PVOID)'n', &env);
    PTP_WORK ph = CreateThreadpoolWork(note_work, (PVOID)'h', &high);
    ResetEvent(release);
    SubmitThreadpoolWork(b);
    WaitForSingleObject(blocker_started, INFINITE);
    SubmitThreadpoolWork(pl);
    SubmitThreadpoolWork(pn);
    SubmitThreadpoolWork(ph);
    SubmitThreadpoolWork(pl);
    SubmitThreadpoolWork(ph);
    SetEvent(release);
    WaitForThreadpoolWorkCallbacks(pl, FALSE);
    WaitForThreadpoolWorkCallbacks(pn, FALSE);
    WaitForThreadpoolWorkCallbacks(ph, FALSE);
    printf("priorities (low, normal, high, low, high submitted): %s\n", take_order());

    /* Cancelling callbacks not started yet. */
    ResetEvent(release);
    SubmitThreadpoolWork(b);
    WaitForSingleObject(blocker_started, INFINITE);
    SubmitThreadpoolWork(wa);
    SubmitThreadpoolWork(wa);
    SubmitThreadpoolWork(wb);
    WaitForThreadpoolWorkCallbacks(wa, TRUE);
    printf("cancelled while the thread was busy: wait returned: yes\n");
    SetEvent(release);
    WaitForThreadpoolWorkCallbacks(wb, FALSE);
    WaitForThreadpoolWorkCallbacks(b, FALSE);
    printf("ran after the cancel: %s\n", take_order());

    /* Closing a work object with callbacks queued: they still run. */
    ResetEvent(release);
    SubmitThreadpoolWork(b);
    WaitForSingleObject(blocker_started, INFINITE);
    SubmitThreadpoolWork(wc);
    SubmitThreadpoolWork(wc);
    CloseThreadpoolWork(wc);
    SubmitThreadpoolWork(wb);
    SetEvent(release);
    WaitForThreadpoolWorkCallbacks(wb, FALSE);
    /* The closed object's second callback comes after B: wait for it. */
    for (int i = 0; i < 10000 && norder < 3; i++)
        Sleep(1);
    printf("closed with two queued: %s\n", take_order());

    /* CallbackMayRunLong in a pool whose one thread is busy with it. */
    PTP_WORK ml = CreateThreadpoolWork(asks, (PVOID)'l', &env);
    SubmitThreadpoolWork(ml);
    WaitForThreadpoolWorkCallbacks(ml, FALSE);
    printf("CallbackMayRunLong, one-thread pool: %ld, error %lu\n", may_run_long, may_run_long ? 0 : may_run_long_error);
    CloseThreadpoolWork(ml);
    ml = CreateThreadpoolWork(asks, (PVOID)'l', NULL);
    SubmitThreadpoolWork(ml);
    WaitForThreadpoolWorkCallbacks(ml, FALSE);
    printf("CallbackMayRunLong, default pool: %ld\n", may_run_long);
    CloseThreadpoolWork(ml);

    CloseThreadpoolWork(wa);
    CloseThreadpoolWork(wb);
    CloseThreadpoolWork(pl);
    CloseThreadpoolWork(pn);
    CloseThreadpoolWork(ph);
    WaitForThreadpoolWorkCallbacks(b, FALSE);
    CloseThreadpoolWork(b);
    DestroyThreadpoolEnvironment(&low);
    DestroyThreadpoolEnvironment(&high);

    /* Timers. */
    timer_event = CreateEventA(NULL, FALSE, FALSE, NULL);
    PTP_TIMER t = CreateThreadpoolTimer(on_timer, (PVOID)0x7177, NULL);
    expected_timer = t;
    printf("CreateThreadpoolTimer: %s, set: %d\n", yes(t != NULL), IsThreadpoolTimerSet(t));
    FILETIME due = relative_ms(20);
    timer_target = 1;
    SetThreadpoolTimer(t, &due, 0, 0);
    printf("set: %d\n", IsThreadpoolTimerSet(t));
    WaitForSingleObject(timer_event, INFINITE);
    WaitForThreadpoolTimerCallbacks(t, FALSE);
    Sleep(50);
    printf("one-shot fired %ld time(s), still set: %d\n", timer_count, IsThreadpoolTimerSet(t));
    timer_count = 0;
    timer_target = 5;
    due = relative_ms(10);
    SetThreadpoolTimer(t, &due, 10, 0);
    WaitForSingleObject(timer_event, INFINITE);
    printf("periodic set: %d\n", IsThreadpoolTimerSet(t));
    SetThreadpoolTimer(t, NULL, 0, 0);
    WaitForThreadpoolTimerCallbacks(t, TRUE);
    LONG c1 = timer_count;
    Sleep(60);
    printf("periodic fired 5 times or more: %s, stopped: %s, set: %d\n", yes(c1 >= 5), yes(timer_count == c1), IsThreadpoolTimerSet(t));
    due = relative_ms(100000);
    printf("SetThreadpoolTimerEx on a stopped timer: %d\n", SetThreadpoolTimerEx(t, &due, 0, 0));
    printf("SetThreadpoolTimerEx on a set timer: %d\n", SetThreadpoolTimerEx(t, &due, 0, 0));
    BOOL was = SetThreadpoolTimerEx(t, NULL, 0, 0);
    printf("SetThreadpoolTimerEx(NULL) on a set timer: %d, set: %d\n", was, IsThreadpoolTimerSet(t));
    timer_count = 0;
    timer_target = 1;
    due.dwLowDateTime = 1;
    due.dwHighDateTime = 0;
    SetThreadpoolTimer(t, &due, 0, 0);
    WaitForSingleObject(timer_event, INFINITE);
    printf("a due time in the past fired: %ld\n", timer_count);
    WaitForThreadpoolTimerCallbacks(t, FALSE);
    printf("timer arguments right: %s\n", yes(timer_args_ok));
    CloseThreadpoolTimer(t);
    /* A date in the past counts as now, so the first period starts when the
       timer is set: four timers set a quarter of a period apart. */
    for (int k = 0; k < 2; k++) {
        struct beat b[4] = {{0}};
        PTP_TIMER beats[4];
        int twice = 0, soon = 0;
        if (k == 0)
            due.dwLowDateTime = due.dwHighDateTime = 0;
        else
            GetSystemTimeAsFileTime(&due);
        for (int i = 0; i < 4; i++) {
            b[i].second = CreateEventA(NULL, FALSE, FALSE, NULL);
            beats[i] = CreateThreadpoolTimer(on_beat, &b[i], NULL);
            b[i].set = GetTickCount64();
            SetThreadpoolTimer(beats[i], &due, BEAT, 0);
            Sleep(BEAT / 4);
        }
        for (int i = 0; i < 4; i++) {
            twice += WaitForSingleObject(b[i].second, 10000) == WAIT_OBJECT_0;
            SetThreadpoolTimer(beats[i], NULL, 0, 0);
            WaitForThreadpoolTimerCallbacks(beats[i], TRUE);
            CloseThreadpoolTimer(beats[i]);
            soon += b[i].soon;
            CloseHandle(b[i].second);
        }
        printf("due %s, periodic: %d called twice, %d of them too soon\n", k == 0 ? "0" : "at a date that has passed", twice, soon);
    }

    /* Waits. */
    wait_event = CreateEventA(NULL, FALSE, FALSE, NULL);
    HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL);
    PTP_WAIT pw = CreateThreadpoolWait(on_wait, (PVOID)0x3A17, NULL);
    expected_wait = pw;
    printf("CreateThreadpoolWait: %s\n", yes(pw != NULL));
    SetThreadpoolWait(pw, ev, NULL);
    SetEvent(ev);
    WaitForSingleObject(wait_event, INFINITE);
    WaitForThreadpoolWaitCallbacks(pw, FALSE);
    printf("signaled: result %lu, the auto-reset event was taken: %s\n", last_result, yes(WaitForSingleObject(ev, 0) == WAIT_TIMEOUT));
    SetEvent(ev);
    Sleep(50);
    printf("one-shot: callbacks %ld\n", wait_count);
    ResetEvent(ev);
    due = relative_ms(30);
    SetThreadpoolWait(pw, ev, &due);
    WaitForSingleObject(wait_event, INFINITE);
    WaitForThreadpoolWaitCallbacks(pw, FALSE);
    printf("timed out: result %lu, callbacks %ld\n", last_result, wait_count);
    printf("SetThreadpoolWaitEx when not waiting: %d\n", SetThreadpoolWaitEx(pw, ev, NULL, NULL));
    printf("SetThreadpoolWaitEx when waiting: %d\n", SetThreadpoolWaitEx(pw, ev, NULL, NULL));
    printf("SetThreadpoolWaitEx(NULL) when waiting: %d\n", SetThreadpoolWaitEx(pw, NULL, NULL, NULL));
    SetEvent(ev);
    Sleep(50);
    printf("after the cancel: callbacks %ld\n", wait_count);
    HANDLE manual = CreateEventA(NULL, TRUE, TRUE, NULL);
    SetThreadpoolWait(pw, manual, NULL);
    WaitForSingleObject(wait_event, INFINITE);
    WaitForThreadpoolWaitCallbacks(pw, FALSE);
    printf("an event already set: result %lu, callbacks %ld, arguments right: %s\n", last_result, wait_count, yes(wait_args_ok));
    CloseThreadpoolWait(pw);

    /* More waits than one wait call can take. */
    many_done = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE evs[70];
    PTP_WAIT waits[70];
    for (int i = 0; i < 70; i++) {
        evs[i] = CreateEventA(NULL, FALSE, FALSE, NULL);
        waits[i] = CreateThreadpoolWait(on_many, NULL, NULL);
        SetThreadpoolWait(waits[i], evs[i], NULL);
    }
    for (int i = 69; i >= 0; i--)
        SetEvent(evs[i]);
    printf("70 waits all called back: %s\n", yes(WaitForSingleObject(many_done, 10000) == WAIT_OBJECT_0));
    for (int i = 0; i < 70; i++) {
        WaitForThreadpoolWaitCallbacks(waits[i], FALSE);
        CloseThreadpoolWait(waits[i]);
        CloseHandle(evs[i]);
    }

    /* What a callback leaves to the pool. */
    sem = CreateSemaphoreA(NULL, 0, 10, NULL);
    mtx = CreateMutexA(NULL, FALSE, NULL);
    InitializeCriticalSection(&cs);
    w = CreateThreadpoolWork(asks, (PVOID)'e', NULL);
    SubmitThreadpoolWork(w);
    printf("SetEventWhenCallbackReturns: %s\n", yes(WaitForSingleObject(done_event, 10000) == WAIT_OBJECT_0));
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    CloseThreadpoolWork(w);
    w = CreateThreadpoolWork(asks, (PVOID)'s', NULL);
    SubmitThreadpoolWork(w);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    /* The three counts are released at once; the first wait may be early. */
    int got = 0;
    if (WaitForSingleObject(sem, 10000) == WAIT_OBJECT_0)
        got = 1;
    while (WaitForSingleObject(sem, 0) == WAIT_OBJECT_0)
        got++;
    printf("ReleaseSemaphoreWhenCallbackReturns(3): %d\n", got);
    CloseThreadpoolWork(w);
    w = CreateThreadpoolWork(asks, (PVOID)'m', NULL);
    SubmitThreadpoolWork(w);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    DWORD r = WaitForSingleObject(mtx, 10000);
    printf("ReleaseMutexWhenCallbackReturns: wait %lu\n", r);
    ReleaseMutex(mtx);
    CloseThreadpoolWork(w);
    w = CreateThreadpoolWork(asks, (PVOID)'c', NULL);
    SubmitThreadpoolWork(w);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    int entered = 0;
    for (int i = 0; i < 10000 && !(entered = TryEnterCriticalSection(&cs)); i++)
        Sleep(1);
    printf("LeaveCriticalSectionWhenCallbackReturns: entered: %s\n", yes(entered));
    if (entered)
        LeaveCriticalSection(&cs);
    CloseThreadpoolWork(w);
    dll = LoadLibraryA("kernel32.dll");
    w = CreateThreadpoolWork(asks, (PVOID)'f', NULL);
    SubmitThreadpoolWork(w);
    printf("FreeLibraryWhenCallbackReturns: callback returned: %s\n", yes(WaitForSingleObject(done_event, 10000) == WAIT_OBJECT_0));
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    CloseThreadpoolWork(w);
    disassociated = CreateEventA(NULL, FALSE, FALSE, NULL);
    go_on = CreateEventA(NULL, FALSE, FALSE, NULL);
    w = CreateThreadpoolWork(leaves_early, NULL, NULL);
    SubmitThreadpoolWork(w);
    WaitForSingleObject(disassociated, INFINITE);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    printf("DisassociateCurrentThreadFromCallback: the wait returned while it ran: %s\n", yes(!finished));
    SetEvent(go_on);
    WaitForSingleObject(done_event, INFINITE);
    CloseThreadpoolWork(w);

    /* Cleanup groups. */
    PTP_CLEANUP_GROUP g = CreateThreadpoolCleanupGroup();
    printf("CreateThreadpoolCleanupGroup: %s\n", yes(g != NULL));
    TP_CALLBACK_ENVIRON genv;
    InitializeThreadpoolEnvironment(&genv);
    SetThreadpoolCallbackPool(&genv, pool);
    SetThreadpoolCallbackCleanupGroup(&genv, g, on_cancel);
    b = CreateThreadpoolWork(blocker, (PVOID)'b', &genv);
    wa = CreateThreadpoolWork(note_work, (PVOID)'A', &genv);
    wb = CreateThreadpoolWork(note_work, (PVOID)'B', &genv);
    wc = CreateThreadpoolWork(note_work, (PVOID)'C', &genv);
    t = CreateThreadpoolTimer(on_timer, (PVOID)'T', &genv);
    pw = CreateThreadpoolWait(on_wait, (PVOID)'W', &genv);
    ResetEvent(release);
    SubmitThreadpoolWork(b);
    WaitForSingleObject(blocker_started, INFINITE);
    SubmitThreadpoolWork(wa);
    SubmitThreadpoolWork(wa);
    SubmitThreadpoolWork(wb);
    TrySubmitThreadpoolCallback(simple, (PVOID)'S', &genv);
    due = relative_ms(100000);
    SetThreadpoolTimer(t, &due, 0, 0);
    SetThreadpoolWait(pw, ev, NULL);
    CloseHandle(CreateThread(NULL, 0, release_later, NULL, 0, NULL));
    CloseThreadpoolCleanupGroupMembers(g, TRUE, (PVOID)0xC1EA);
    printf("members closed, cancelling: ran %s, cancel callback %ld time(s) for \"%s\", context right: %s\n", take_order(), cancel_calls, sorted(cancelled, ncancelled), yes(cancel_cleanup_ok));
    /* Without cancelling, every queued callback runs first. */
    cancel_calls = 0;
    ncancelled = 0;
    b = CreateThreadpoolWork(blocker, NULL, &genv);
    wa = CreateThreadpoolWork(note_work, (PVOID)'A', &genv);
    wb = CreateThreadpoolWork(note_work, (PVOID)'B', &genv);
    ResetEvent(release);
    SubmitThreadpoolWork(b);
    WaitForSingleObject(blocker_started, INFINITE);
    SubmitThreadpoolWork(wa);
    SubmitThreadpoolWork(wb);
    SubmitThreadpoolWork(wa);
    CloseHandle(CreateThread(NULL, 0, release_later, NULL, 0, NULL));
    CloseThreadpoolCleanupGroupMembers(g, FALSE, NULL);
    printf("members closed, not cancelling: ran %s, cancel callback %ld time(s)\n", take_order(), cancel_calls);
    CloseThreadpoolCleanupGroup(g);
    DestroyThreadpoolEnvironment(&genv);
    DestroyThreadpoolEnvironment(&env);
    CloseThreadpool(pool);

    /* Pools made, used and closed again: their threads are told to leave. */
    LONG pools_ok = 1;
    for (int i = 0; i < 20; i++) {
        PTP_POOL p = CreateThreadpool(NULL);
        SetThreadpoolThreadMinimum(p, 2);
        TP_CALLBACK_ENVIRON e;
        InitializeThreadpoolEnvironment(&e);
        SetThreadpoolCallbackPool(&e, p);
        LONG c = 0;
        PTP_WORK k = CreateThreadpoolWork(count_work, &c, &e);
        expected_work = k;
        for (int j = 0; j < 5; j++)
            SubmitThreadpoolWork(k);
        WaitForThreadpoolWorkCallbacks(k, FALSE);
        if (c != 5)
            pools_ok = 0;
        CloseThreadpoolWork(k);
        DestroyThreadpoolEnvironment(&e);
        CloseThreadpool(p);
    }
    Sleep(100);
    printf("20 pools made, used and closed again: %s\n", yes(pools_ok && work_args_ok));

    /* An object the program closed stays in its cleanup group until its
       callbacks are over: closing the members cancels the ones not started
       or waits for them (it gets no cancel callback). */
    pool = CreateThreadpool(NULL);
    SetThreadpoolThreadMaximum(pool, 1);
    SetThreadpoolThreadMinimum(pool, 1);
    g = CreateThreadpoolCleanupGroup();
    InitializeThreadpoolEnvironment(&genv);
    SetThreadpoolCallbackPool(&genv, pool);
    SetThreadpoolCallbackCleanupGroup(&genv, g, on_cancel);
    for (int cancel = 1; cancel >= 0; cancel--) {
        cancel_calls = 0;
        ncancelled = 0;
        xruns = 0;
        b = CreateThreadpoolWork(blocker, (PVOID)'b', &genv);
        PTP_WORK x = CreateThreadpoolWork(count_x, (PVOID)'X', &genv);
        ResetEvent(release);
        SubmitThreadpoolWork(b);
        WaitForSingleObject(blocker_started, INFINITE);
        SubmitThreadpoolWork(x);
        SubmitThreadpoolWork(x);
        CloseThreadpoolWork(x);
        CloseHandle(CreateThread(NULL, 0, release_later, NULL, 0, NULL));
        CloseThreadpoolCleanupGroupMembers(g, cancel, (PVOID)0xC1EA);
        LONG at = xruns;
        Sleep(200);
        printf("closed with two queued, members closed %s: ran %ld time(s) by the return, %ld in all; cancel callback for \"%s\"\n", cancel ? "cancelling" : "not cancelling", at, xruns, sorted(cancelled, ncancelled));
    }

    /* A callback that let go of its object still holds up closing the
       group's members (not WaitForThreadpoolWorkCallbacks). */
    TP_CALLBACK_ENVIRON denv;
    InitializeThreadpoolEnvironment(&denv);
    SetThreadpoolCallbackCleanupGroup(&denv, g, on_cancel);
    let_go = CreateEventA(NULL, FALSE, FALSE, NULL);
    cancel_calls = 0;
    ncancelled = 0;
    w = CreateThreadpoolWork(lets_go_then_sleeps, (PVOID)'D', &denv);
    SubmitThreadpoolWork(w);
    WaitForSingleObject(let_go, INFINITE);
    WaitForThreadpoolWorkCallbacks(w, FALSE);
    LONG over = let_go_done;
    CloseThreadpoolCleanupGroupMembers(g, FALSE, (PVOID)0xC1EA);
    LONG over_now = let_go_done;
    printf("a callback that let go of its object: over when the wait returned: %s, when the members were closed: %s; cancel callback for \"%s\"\n", yes(over), yes(over_now), sorted(cancelled, ncancelled));
    DestroyThreadpoolEnvironment(&denv);
    CloseThreadpoolCleanupGroup(g);
    DestroyThreadpoolEnvironment(&genv);
    CloseThreadpool(pool);

    /* SetThreadpoolTimerEx says whether the timer was due to fire: a
       one-shot timer that fired is not, though it still counts as set. */
    t = CreateThreadpoolTimer(count_timer, NULL, NULL);
    due = relative_ms(10);
    SetThreadpoolTimer(t, &due, 0, 0);
    for (int i = 0; i < 10000 && tcount == 0; i++)
        Sleep(1);
    WaitForThreadpoolTimerCallbacks(t, FALSE);
    BOOL set = IsThreadpoolTimerSet(t);
    due = relative_ms(100000);
    BOOL was_due = SetThreadpoolTimerEx(t, &due, 0, 0);
    BOOL was_due2 = SetThreadpoolTimerEx(t, &due, 0, 0);
    printf("a one-shot timer that fired %ld time(s): set %d, SetThreadpoolTimerEx says %d, then %d\n", tcount, set, was_due, was_due2);
    SetThreadpoolTimer(t, NULL, 0, 0);
    WaitForThreadpoolTimerCallbacks(t, TRUE);
    CloseThreadpoolTimer(t);
    tcount = 0;

    /* Waiting for a timer's or a wait's callbacks and cancelling the ones
       not started also stops the timer or the wait. */
    t = CreateThreadpoolTimer(count_timer, NULL, NULL);
    due = relative_ms(200);
    SetThreadpoolTimer(t, &due, 0, 0);
    WaitForThreadpoolTimerCallbacks(t, TRUE);
    set = IsThreadpoolTimerSet(t);
    Sleep(400);
    BOOL set_later = IsThreadpoolTimerSet(t);
    printf("a one-shot timer, waited for cancelling: set %d; then fired %ld time(s), set %d\n", set, tcount, set_later);
    due = relative_ms(200);
    SetThreadpoolTimer(t, &due, 50, 0);
    WaitForThreadpoolTimerCallbacks(t, TRUE);
    set = IsThreadpoolTimerSet(t);
    Sleep(400);
    printf("a periodic timer, waited for cancelling: set %d; then fired %ld time(s)\n", set, tcount);
    due = relative_ms(200);
    SetThreadpoolTimer(t, &due, 0, 0);
    WaitForThreadpoolTimerCallbacks(t, FALSE);
    set = IsThreadpoolTimerSet(t);
    LONG fired = tcount;
    Sleep(400);
    printf("a one-shot timer, waited for not cancelling: set %d, fired %ld; then fired %ld time(s)\n", set, fired, tcount);
    WaitForThreadpoolTimerCallbacks(t, FALSE);
    CloseThreadpoolTimer(t);
    HANDLE wev = CreateEventA(NULL, FALSE, FALSE, NULL);
    pw = CreateThreadpoolWait(count_wait, NULL, NULL);
    SetThreadpoolWait(pw, wev, NULL);
    WaitForThreadpoolWaitCallbacks(pw, TRUE);
    SetEvent(wev);
    Sleep(200);
    int still_set = WaitForSingleObject(wev, 0) == WAIT_OBJECT_0;
    printf("a wait, waited for cancelling: callbacks after a signal %ld, the event still set: %s\n", wcount, yes(still_set));
    WaitForThreadpoolWaitCallbacks(pw, TRUE);
    CloseThreadpoolWait(pw);

    /* Meanwhile the timer or the wait cannot be set again (by its own
       callback here); without cancelling it can. */
    rearm_started = CreateEventA(NULL, FALSE, FALSE, NULL);
    rearm_go = CreateEventA(NULL, TRUE, FALSE, NULL);
    rearm_event = CreateEventA(NULL, FALSE, FALSE, NULL);
    for (int cancel = 1; cancel >= 0; cancel--) {
        rearm_count = 0;
        rearm_first = rearm_second = -1;
        ResetEvent(rearm_go);
        t = CreateThreadpoolTimer(rearm_timer, NULL, NULL);
        due = relative_ms(10);
        SetThreadpoolTimer(t, &due, 0, 0);
        WaitForSingleObject(rearm_started, INFINITE);
        CloseHandle(CreateThread(NULL, 0, rearm_later, NULL, 0, NULL));
        WaitForThreadpoolTimerCallbacks(t, cancel);
        LONG at = rearm_count;
        set = IsThreadpoolTimerSet(t);
        Sleep(200);
        printf("a timer set again by its callback, waited for %s: SetThreadpoolTimerEx said %ld then %ld; %ld callback(s) by the return, set %d; %ld in all\n", cancel ? "cancelling" : "not cancelling", rearm_first, rearm_second, at, set, rearm_count);
        SetThreadpoolTimer(t, NULL, 0, 0);
        WaitForThreadpoolTimerCallbacks(t, TRUE);
        CloseThreadpoolTimer(t);
    }
    for (int cancel = 1; cancel >= 0; cancel--) {
        rearm_count = 0;
        rearm_first = rearm_second = -1;
        ResetEvent(rearm_go);
        ResetEvent(rearm_event);
        pw = CreateThreadpoolWait(rearm_wait, NULL, NULL);
        SetThreadpoolWait(pw, rearm_event, NULL);
        SetEvent(rearm_event);
        WaitForSingleObject(rearm_started, INFINITE);
        CloseHandle(CreateThread(NULL, 0, rearm_later, NULL, 0, NULL));
        WaitForThreadpoolWaitCallbacks(pw, cancel);
        LONG at = rearm_count;
        Sleep(100);
        SetEvent(rearm_event);
        Sleep(100);
        printf("a wait set again by its callback, waited for %s: SetThreadpoolWaitEx said %ld then %ld; %ld callback(s) by the return, %ld after a signal\n", cancel ? "cancelling" : "not cancelling", rearm_first, rearm_second, at, rearm_count);
        SetThreadpoolWait(pw, NULL, NULL);
        WaitForThreadpoolWaitCallbacks(pw, TRUE);
        CloseThreadpoolWait(pw);
    }

    /* A wait whose handle is closed while it waits (undefined; Windows goes
       on waiting for the object, which nothing can signal any more) takes
       nothing from the other waits: an auto-reset event or a semaphore that
       another wait is set on afterwards still ends that wait. */
    for (int k = 0; k < 2; k++) {
        HANDLE closed = CreateEventA(NULL, FALSE, FALSE, NULL);
        HANDLE other = k == 0 ? CreateEventA(NULL, FALSE, TRUE, NULL) : CreateSemaphoreA(NULL, 1, 5, NULL);
        PTP_WAIT w1 = CreateThreadpoolWait(count_wait, NULL, NULL);
        PTP_WAIT w2 = CreateThreadpoolWait(on_wait, (PVOID)0x3A17, NULL);
        expected_wait = w2;
        wcount = 0;
        wait_count = 0;
        last_result = 77;
        ResetEvent(wait_event);
        SetThreadpoolWait(w1, closed, NULL);
        Sleep(50);
        CloseHandle(closed);
        SetThreadpoolWait(w2, other, NULL);
        DWORD r = WaitForSingleObject(wait_event, 5000);
        WaitForThreadpoolWaitCallbacks(w2, FALSE);
        LONG left = -1;
        if (k == 1)
            ReleaseSemaphore(other, 1, &left);
        printf("a wait whose handle was closed, then another set on %s: it ended: %s, result %lu, callbacks %ld; the closed one's %ld", k == 0 ? "an event already set" : "a semaphore with one count", yes(r == WAIT_OBJECT_0), last_result, wait_count, wcount);
        if (k == 1)
            printf("; count left %ld", left);
        printf("\n");
        CloseThreadpoolWait(w2);
        CloseThreadpoolWait(w1);
        CloseHandle(other);
    }

    /* Handle values and the pool's objects are used again soon: a signal of
       the first event is not taken for one of the second. */
    set_on_a_new_event(0, 0);
    set_on_a_new_event(1, 0);
    set_on_a_new_event(1, 1);

    /* FreeLibraryWhenCallbackReturns: the callback counts as over before the
       library is unloaded (Windows wakes the wait first, then the pool
       thread unloads the library; GetModuleHandle meanwhile waits for the
       loader). The process detach takes 100 ms; 8 runs of 10 are asked
       for, a thread being late now and then. */
    int early = 0, runs = 0;
    for (; runs < 10; runs++) {
        tpfree = LoadLibraryA("tpfree.dll");
        if (!tpfree)
            break;
        void (*watch)(volatile LONG *) = (void (*)(volatile LONG *))GetProcAddress(tpfree, "tpfree_watch");
        detached = 0;
        watch(&detached);
        w = CreateThreadpoolWork(frees_tpfree, NULL, NULL);
        SubmitThreadpoolWork(w);
        WaitForThreadpoolWorkCallbacks(w, FALSE);
        if (!detached)
            early++;
        CloseThreadpoolWork(w);
        for (int i = 0; i < 2000 && !detached; i++)
            Sleep(1);
    }
    if (runs == 10)
        printf("FreeLibraryWhenCallbackReturns: the wait returned before the library's process detach was over in 8 runs of 10 or more: %s\n", yes(early >= 8));
    else
        printf("FreeLibraryWhenCallbackReturns: tpfree.dll not loaded\n");
    printf("done\n");
    return 0;
}
