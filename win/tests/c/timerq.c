/* Timer queues: CreateTimerQueue, CreateTimerQueueTimer, changing and
   deleting timers and queues, the default queue, and the older
   SetTimerQueueTimer and CancelTimerQueueTimer. What the callbacks get, the
   flags (which timers share the one persistent thread, which of them hold
   each other up), long callbacks at the same time, the order of due times,
   one-shot, periodic and INFINITE timers changed before and after they
   fired and from their callback, when the periods of a timer due at once
   start, deleting with a callback running (NULL, an
   event, INVALID_HANDLE_VALUE) and from the callback, events set only after
   the callback returned, deleting queues with timers waiting, running and
   deleted already, and 200 timers at once. Callbacks and the main thread
   take turns through events; where a time has to pass to show that nothing
   happens, a late machine gives the same answer. */
#include <windows.h>
#include <stdio.h>

#define LONG_WAIT 10000 /* for what has to happen */
#define SHORT_WAIT 30   /* for what must not */
#define PERSISTENT 0x80 /* WT_EXECUTEINPERSISTENTTHREAD */

/* A call, its result and the last error it left (777: untouched). */
#define TRY(call)                                                 \
    do {                                                          \
        SetLastError(777);                                        \
        BOOL ok_ = (call);                                        \
        DWORD error_ = GetLastError();                            \
        printf("  %-66s %d, error %lu\n", #call, ok_, error_);    \
    } while (0)

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

static int signaled(HANDLE h, DWORD ms)
{
    return WaitForSingleObject(h, ms) == WAIT_OBJECT_0;
}

static void look(const char *what, HANDLE h, DWORD ms)
{
    int s = signaled(h, ms);
    printf("  %s: %s\n", what, s ? "signaled" : "not signaled");
}

static HANDLE event(BOOL manual)
{
    return CreateEventW(NULL, manual, FALSE, NULL);
}

static HANDLE queue;
static HANDLE fired;   /* automatic: `quick` ran */
static HANDLE started; /* automatic: `block` runs */
static HANDLE hold;    /* manual: `block` waits for it */
static HANDLE gone;    /* manual: given to the deleting calls */
static DWORD main_id, persistent_id;

/* ---------------------------------------------------------- callbacks */

static volatile LONG runs, odd_args, not_persistent;
static volatile DWORD last_id;

static VOID CALLBACK quick(PVOID arg, BOOLEAN timer)
{
    last_id = GetCurrentThreadId();
    if (arg != (PVOID)0x7177 || timer != TRUE)
        InterlockedIncrement(&odd_args);
    if (last_id != persistent_id)
        InterlockedIncrement(&not_persistent);
    InterlockedIncrement(&runs);
    SetEvent(fired);
}

/* Waits for `hold`, and takes a while longer. */
static volatile LONG blocked, running, most, finished;

static VOID CALLBACK block(PVOID arg, BOOLEAN timer)
{
    (void)arg;
    (void)timer;
    LONG now = InterlockedIncrement(&running), m;
    while ((m = most) < now)
        InterlockedCompareExchange(&most, now, m);
    InterlockedIncrement(&blocked);
    SetEvent(started);
    WaitForSingleObject(hold, INFINITE);
    Sleep(15);
    InterlockedDecrement(&running);
    InterlockedIncrement(&finished);
}

static void reset(void)
{
    runs = odd_args = not_persistent = blocked = running = most = finished = 0;
    ResetEvent(fired);
    ResetEvent(started);
    ResetEvent(hold);
    ResetEvent(gone);
}

static HANDLE timer(HANDLE q, WAITORTIMERCALLBACK f, DWORD due, DWORD period, ULONG flags)
{
    HANDLE t = NULL;
    if (!CreateTimerQueueTimer(&t, q, f, (PVOID)0x7177, due, period, flags))
        printf("  CreateTimerQueueTimer failed, error %lu\n", GetLastError());
    return t;
}

static void end(HANDLE t)
{
    if (!DeleteTimerQueueTimer(queue, t, INVALID_HANDLE_VALUE))
        printf("  DeleteTimerQueueTimer failed, error %lu\n", GetLastError());
}

/* Returns once the persistent thread is done with all that came before. */
static HANDLE passed;

static VOID CALLBACK pass(PVOID arg, BOOLEAN timer)
{
    (void)arg;
    (void)timer;
    persistent_id = GetCurrentThreadId();
    SetEvent(passed);
}

static void fence(void)
{
    HANDLE t = timer(queue, pass, 0, 0, WT_EXECUTEINTIMERTHREAD);
    WaitForSingleObject(passed, LONG_WAIT);
    end(t);
}

static void ran(const char *what)
{
    printf("  %s: ran %ld\n", what, runs);
}

/* Lets `block` go on after a while. */
static DWORD WINAPI release_later(LPVOID arg)
{
    (void)arg;
    Sleep(SHORT_WAIT);
    SetEvent(hold);
    return 0;
}

static HANDLE releaser(void)
{
    return CreateThread(NULL, 0, release_later, NULL, 0, NULL);
}

/* ------------------------------------------------------------- errors */

static void errors(void)
{
    puts("errors");
    HANDLE none = NULL, wait = INVALID_HANDLE_VALUE, bad = (HANDLE)0x7770, t;
    TRY(ChangeTimerQueueTimer(queue, none, 1, 0));
    TRY(DeleteTimerQueueTimer(queue, none, none));
    TRY(DeleteTimerQueueTimer(queue, none, wait));
    TRY(DeleteTimerQueueTimer(queue, none, gone));
    look("the event", gone, 0);
    TRY(DeleteTimerQueue(none));
    TRY(DeleteTimerQueueEx(none, none));
    TRY(DeleteTimerQueueEx(none, wait));
    TRY(DeleteTimerQueueEx(none, gone));
    look("the event", gone, 0);

    /* The event is not checked, nor is the queue compared with the timer's. */
    HANDLE other = CreateTimerQueue();
    t = timer(queue, quick, 100000, 0, 0);
    TRY(DeleteTimerQueueTimer(queue, t, bad));
    t = timer(queue, quick, 100000, 0, 0);
    TRY(ChangeTimerQueueTimer(other, t, 100000, 0));
    TRY(DeleteTimerQueueTimer(other, t, none));

    /* NULL is the default queue, which nothing has used yet. */
    t = timer(queue, quick, 100000, 0, 0);
    TRY(ChangeTimerQueueTimer(none, t, 100000, 0));
    TRY(DeleteTimerQueueTimer(none, t, wait));
    TRY(DeleteTimerQueueTimer(queue, t, wait));
    TRY(DeleteTimerQueueEx(other, bad));
}

/* ------------------------------------------------ one-shot, changes */

static HANDLE self; /* the timer the callbacks below work on */
static volatile LONG self_runs;
static volatile BOOL self_ok;
static volatile DWORD self_error;

/* From its third run on a periodic timer becomes one-shot. */
static VOID CALLBACK to_one_shot(PVOID arg, BOOLEAN timer)
{
    (void)arg;
    (void)timer;
    LONG n = InterlockedIncrement(&self_runs);
    if (n == 3) {
        SetLastError(777);
        self_ok = ChangeTimerQueueTimer(queue, self, 1, 0);
        self_error = GetLastError();
    }
    if (n == 4)
        SetEvent(fired);
}

/* Changes itself at every run. */
static VOID CALLBACK again(PVOID arg, BOOLEAN timer)
{
    (void)timer;
    InterlockedIncrement(&self_runs);
    SetLastError(777);
    self_ok = ChangeTimerQueueTimer(queue, self, 1, (DWORD)(ULONG_PTR)arg);
    self_error = GetLastError();
    SetEvent(fired);
}

/* Periodic timers due at once: when each was set, and whether its second
   callback came too soon. */
#define BEAT 200

struct beat {
    ULONGLONG set;
    volatile LONG n, soon;
    HANDLE second;
};

static VOID CALLBACK beat(PVOID arg, BOOLEAN timer)
{
    struct beat *b = arg;
    (void)timer;
    if (InterlockedIncrement(&b->n) == 2) {
        b->soon = GetTickCount64() - b->set < BEAT * 3 / 4;
        SetEvent(b->second);
    }
}

/* The first period starts when the timer is set, whenever that is: four
   timers set a quarter of a period apart. */
static void beats(void)
{
    puts("due 0, period 200, set at four moments");
    for (int changed = 0; changed < 2; changed++) {
        struct beat b[4] = {{0}};
        HANDLE t[4];
        int in_time = 0, soon = 0;
        for (int i = 0; i < 4; i++) {
            b[i].second = event(FALSE);
            if (changed)
                CreateTimerQueueTimer(&t[i], queue, beat, &b[i], 100000, 0, 0);
            b[i].set = GetTickCount64();
            if (changed)
                ChangeTimerQueueTimer(queue, t[i], 0, BEAT);
            else
                CreateTimerQueueTimer(&t[i], queue, beat, &b[i], 0, BEAT, 0);
            Sleep(BEAT / 4);
        }
        for (int i = 0; i < 4; i++) {
            in_time += signaled(b[i].second, LONG_WAIT);
            end(t[i]);
            soon += b[i].soon;
            CloseHandle(b[i].second);
        }
        printf("  %s: %d called twice, %d of them too soon\n", changed ? "changed" : "made", in_time, soon);
    }
}

static void changes(void)
{
    HANDLE t;
    puts("one-shot");
    reset();
    TRY(CreateTimerQueueTimer(&t, queue, quick, (PVOID)0x7177, 1, 0, 0));
    look("fired", fired, LONG_WAIT);
    Sleep(SHORT_WAIT);
    ran("later");
    printf("  on another thread %s, odd arguments %ld\n", yes(last_id != main_id), odd_args);
    TRY(ChangeTimerQueueTimer(queue, t, 1, 0));
    TRY(ChangeTimerQueueTimer(queue, t, 1, 5));
    Sleep(SHORT_WAIT);
    ran("changed after it fired");
    TRY(DeleteTimerQueueTimer(queue, t, INVALID_HANDLE_VALUE));

    puts("changed before it is due");
    reset();
    t = timer(queue, quick, 100000, 0, 0);
    TRY(ChangeTimerQueueTimer(queue, t, 200000, 0));
    TRY(ChangeTimerQueueTimer(queue, t, INFINITE, 0));
    TRY(ChangeTimerQueueTimer(queue, t, 1, 0));
    look("fired", fired, LONG_WAIT);
    Sleep(SHORT_WAIT);
    ran("later");
    end(t);
    t = timer(queue, quick, 100000, 0, 0);
    TRY(ChangeTimerQueueTimer(queue, t, 1, 2));
    look("made periodic", fired, LONG_WAIT);
    look("again", fired, LONG_WAIT);
    look("again", fired, LONG_WAIT);
    end(t);

    puts("INFINITE");
    static const DWORD periods[] = {0, 5, INFINITE};
    for (int i = 0; i < 3; i++) {
        reset();
        t = timer(queue, quick, INFINITE, periods[i], 0);
        Sleep(SHORT_WAIT);
        printf("  due INFINITE, period %ld: ran %ld\n", (LONG)periods[i], runs);
        TRY(ChangeTimerQueueTimer(queue, t, 0, 0));
        look("changed", fired, LONG_WAIT);
        end(t);
    }
    reset();
    t = timer(queue, quick, 1, INFINITE, 0);
    look("period INFINITE", fired, LONG_WAIT);
    Sleep(SHORT_WAIT);
    ran("later");
    TRY(ChangeTimerQueueTimer(queue, t, 1, INFINITE));
    look("changed", fired, LONG_WAIT);
    TRY(ChangeTimerQueueTimer(queue, t, 1, 0));
    look("changed to one-shot", fired, LONG_WAIT);
    TRY(ChangeTimerQueueTimer(queue, t, 1, 0));
    Sleep(SHORT_WAIT);
    ran("and once more");
    end(t);

    /* On the persistent thread, so that a fence tells when it stopped. */
    puts("periodic");
    reset();
    t = timer(queue, quick, 1, 2, WT_EXECUTEINTIMERTHREAD);
    for (int i = 0; i < 3; i++)
        WaitForSingleObject(fired, LONG_WAIT);
    TRY(ChangeTimerQueueTimer(queue, t, INFINITE, 0));
    fence();
    LONG n = runs;
    Sleep(SHORT_WAIT);
    printf("  stopped by INFINITE: %s\n", yes(n >= 3 && runs == n));
    ResetEvent(fired);
    TRY(ChangeTimerQueueTimer(queue, t, 1, 0));
    look("set going again", fired, LONG_WAIT);
    end(t);

    static const ULONG flags[] = {0, WT_EXECUTEINTIMERTHREAD};
    for (int i = 0; i < 2; i++) {
        printf("changed from the callback, flags %02lx\n", flags[i]);
        if (flags[i]) {
            reset();
            self_runs = 0;
            self = timer(queue, to_one_shot, 100000, 0, flags[i]);
            ChangeTimerQueueTimer(queue, self, 1, 5);
            look("periodic, one-shot from its third run: a fourth", fired, LONG_WAIT);
            Sleep(SHORT_WAIT);
            printf("  the change %d, error %lu; ran %ld\n", self_ok, self_error, self_runs);
            TRY(ChangeTimerQueueTimer(queue, self, 1, 5));
            Sleep(SHORT_WAIT);
            printf("  changed after that: ran %ld\n", self_runs);
            end(self);
        }
        reset();
        self_runs = 0;
        CreateTimerQueueTimer(&self, queue, again, (PVOID)0, 100000, 0, flags[i]);
        ChangeTimerQueueTimer(queue, self, 1, 0);
        look("one-shot, changing itself", fired, LONG_WAIT);
        Sleep(SHORT_WAIT);
        printf("  the change %d, error %lu; ran %ld\n", self_ok, self_error, self_runs);
        end(self);
        reset();
        CreateTimerQueueTimer(&self, queue, again, (PVOID)(ULONG_PTR)INFINITE, 100000, 0, flags[i]);
        ChangeTimerQueueTimer(queue, self, 1, INFINITE);
        look("period INFINITE, changing itself", fired, LONG_WAIT);
        look("again", fired, LONG_WAIT);
        look("again", fired, LONG_WAIT);
        end(self);

        reset();
        t = timer(queue, block, 1, 0, flags[i]);
        WaitForSingleObject(started, LONG_WAIT);
        TRY(ChangeTimerQueueTimer(queue, t, 1, 0));
        TRY(ChangeTimerQueueTimer(queue, t, 1, 5));
        look("one-shot, changed while its callback runs", started, SHORT_WAIT);
        SetEvent(hold);
        look("after it returned", started, SHORT_WAIT);
        end(t);
    }
}

/* -------------------------------------------------- flags, threads */

static void flags_and_threads(void)
{
    static const ULONG flags[] = {0,    1,    2,    4,    8,     0x10,  0x18,    0x20,       0x28,
                                  0x30, 0x40, 0x80, 0xA0, 0x100, 0x200, 0x10000, 0x80000000, 0xA0000};
    puts("flags: a periodic timer's callbacks");
    for (int i = 0; i < 18; i++) {
        reset();
        HANDLE t = NULL;
        SetLastError(777);
        BOOL ok = CreateTimerQueueTimer(&t, queue, quick, (PVOID)0x7177, 1, 2, flags[i]);
        DWORD e = GetLastError();
        int n = 0;
        while (n < 3 && signaled(fired, LONG_WAIT))
            n++;
        end(t);
        printf("  %08lx: %d, error %lu, %s, on the persistent thread: %s\n", flags[i], ok, e, n == 3 ? "many" : "few",
               not_persistent == 0 ? "all" : not_persistent == runs ? "none" : "some");
    }

    /* A callback that runs holds up those on its thread, over all queues. */
    puts("held up by a running callback");
    static const ULONG first[] = {0, WT_EXECUTEINTIMERTHREAD, PERSISTENT};
    static const ULONG second[] = {0, WT_EXECUTELONGFUNCTION, WT_EXECUTEINTIMERTHREAD, PERSISTENT, 0x40};
    HANDLE other = CreateTimerQueue(), queues[] = {queue, other, NULL};
    for (int i = 0; i < 3; i++) {
        for (int j = 0; j < 5; j++) {
            for (int k = 0; k < 3; k++) {
                int shared = i > 0 && j > 1;
                if (k != 1 && (i != 1 || j != 2))
                    continue;
                reset();
                HANDLE t = timer(queue, block, 1, 0, first[i]);
                WaitForSingleObject(started, LONG_WAIT);
                HANDLE t2 = timer(queues[k], quick, 1, 0, second[j]);
                int free = signaled(fired, shared ? SHORT_WAIT : LONG_WAIT);
                SetEvent(hold);
                int after = free || signaled(fired, LONG_WAIT);
                end(t2);
                end(t);
                printf("  running %02lx, %s %02lx: %s, ran %s, on the persistent thread %s\n", first[i],
                       k == 0 ? "same queue" : k == 1 ? "other queue" : "default queue", second[j], free ? "free" : "held up",
                       yes(after), yes(not_persistent == 0));
            }
        }
    }
    DeleteTimerQueueEx(other, INVALID_HANDLE_VALUE);

    puts("a period shorter than the callback");
    static const ULONG long_flags[] = {0, WT_EXECUTELONGFUNCTION, WT_EXECUTEINTIMERTHREAD, PERSISTENT};
    for (int i = 0; i < 4; i++) {
        reset();
        HANDLE t = timer(queue, block, 1, 5, long_flags[i]);
        int n = 0;
        while (n < 3 && signaled(started, n && i > 1 ? SHORT_WAIT : LONG_WAIT))
            n = blocked;
        SetEvent(hold);
        look("it goes on", started, LONG_WAIT);
        look("and on", started, LONG_WAIT);
        end(t);
        printf("  flags %02lx: at the same time %s\n", long_flags[i], most >= 3 ? "many" : most == 1 ? "1" : "2");
    }
}

/* -------------------------------------------------------------- order */

static char order[32];
static volatile LONG norder;

static VOID CALLBACK note(PVOID arg, BOOLEAN timer)
{
    (void)timer;
    LONG i = InterlockedIncrement(&norder) - 1;
    if (i < 31)
        order[i] = (char)(ULONG_PTR)arg;
    if (i == 5)
        SetEvent(fired);
}

/* Six timers whose due times are 20 ms apart, made in another order. A try
   in which making them took too long to keep that distance is made again. */
static void in_order(ULONG flags, int held)
{
    static const DWORD due[] = {80, 20, 120, 40, 100, 60};
    HANDLE blocker = NULL, t[6];
    for (int tries = 0; tries < 50; tries++) {
        reset();
        norder = 0;
        memset(order, 0, sizeof order);
        if (held) {
            blocker = timer(queue, block, 0, 0, flags);
            WaitForSingleObject(started, LONG_WAIT);
        }
        ULONGLONG start = GetTickCount64();
        for (int i = 0; i < 6; i++)
            CreateTimerQueueTimer(&t[i], queue, note, (PVOID)(ULONG_PTR)('A' + i), due[i], 0, flags);
        int in_time = GetTickCount64() - start < 16;
        if (held) {
            Sleep(150);
            SetEvent(hold);
        }
        WaitForSingleObject(fired, LONG_WAIT);
        for (int i = 0; i < 6; i++)
            end(t[i]);
        if (held)
            end(blocker);
        if (in_time)
            break;
    }
    printf("  flags %02lx, %s: %s\n", flags, held ? "all due while the thread was held" : "one after the other", order);
}

static void orders(void)
{
    puts("order of due times 80 20 120 40 100 60");
    in_order(WT_EXECUTEINTIMERTHREAD, 0);
    in_order(PERSISTENT, 0);
    in_order(WT_EXECUTEINTIMERTHREAD, 1);

    /* On pool threads only which one fires is sure. */
    reset();
    HANDLE late = timer(queue, block, 100000, 0, 0), soon = timer(queue, quick, 5, 0, 0);
    look("due in 5 ms", fired, LONG_WAIT);
    printf("  due in 100 s, made before it: ran %ld\n", blocked);
    end(soon);
    end(late);
}

/* ---------------------------------------------------------- deleting */

static HANDLE self_queue;

static VOID CALLBACK delete_self(PVOID arg, BOOLEAN timer)
{
    (void)timer;
    InterlockedIncrement(&self_runs);
    SetLastError(777);
    self_ok = DeleteTimerQueueTimer(self_queue, self, (HANDLE)arg);
    self_error = GetLastError();
    SetEvent(fired);
    WaitForSingleObject(hold, INFINITE);
    Sleep(15);
    InterlockedIncrement(&finished);
}

static VOID CALLBACK delete_own_queue(PVOID arg, BOOLEAN timer)
{
    (void)timer;
    InterlockedIncrement(&self_runs);
    SetLastError(777);
    self_ok = DeleteTimerQueueEx(self_queue, (HANDLE)arg);
    self_error = GetLastError();
    SetEvent(fired);
    WaitForSingleObject(hold, INFINITE);
    Sleep(15);
    InterlockedIncrement(&finished);
}

static void deleting(void)
{
    HANDLE t, none = NULL, wait = INVALID_HANDLE_VALUE, bad = (HANDLE)0x7770;
    puts("deleting a timer that waits");
    reset();
    t = timer(queue, quick, 100000, 0, 0);
    TRY(DeleteTimerQueueTimer(queue, t, none));
    t = timer(queue, quick, 100000, 0, 0);
    TRY(DeleteTimerQueueTimer(queue, t, gone));
    look("the event", gone, 0);
    t = timer(queue, quick, 100000, 5, PERSISTENT);
    TRY(DeleteTimerQueueTimer(queue, t, wait));

    static const ULONG flags[] = {0, WT_EXECUTEINTIMERTHREAD, PERSISTENT};
    for (int i = 0; i < 3; i++) {
        printf("deleting while the callback runs, flags %02lx\n", flags[i]);
        reset();
        t = timer(queue, block, 1, 0, flags[i]);
        WaitForSingleObject(started, LONG_WAIT);
        TRY(DeleteTimerQueueTimer(queue, t, none));
        SetEvent(hold);
        while (!finished)
            Sleep(1);

        reset();
        t = timer(queue, block, 1, 0, flags[i]);
        WaitForSingleObject(started, LONG_WAIT);
        TRY(DeleteTimerQueueTimer(queue, t, gone));
        look("the event while it runs", gone, SHORT_WAIT);
        SetEvent(hold);
        look("the event then", gone, LONG_WAIT);
        printf("  the callback had finished: %s\n", yes(finished == 1));

        reset();
        t = timer(queue, block, 1, 0, flags[i]);
        WaitForSingleObject(started, LONG_WAIT);
        HANDLE r = releaser();
        TRY(DeleteTimerQueueTimer(queue, t, wait));
        printf("  the callback had finished: %s\n", yes(finished == 1));
        WaitForSingleObject(r, INFINITE);
        CloseHandle(r);

        reset();
        t = timer(queue, block, 1, 0, flags[i]);
        WaitForSingleObject(started, LONG_WAIT);
        TRY(DeleteTimerQueueTimer(queue, t, bad));
        SetEvent(hold);
        while (!finished)
            Sleep(1);

        /* Several callbacks of one timer. */
        reset();
        t = timer(queue, block, 1, 5, flags[i]);
        while (blocked < (i ? 1 : 3))
            WaitForSingleObject(started, LONG_WAIT);
        TRY(DeleteTimerQueueTimer(queue, t, gone));
        LONG n = blocked;
        look("periodic: the event while it runs", gone, SHORT_WAIT);
        SetEvent(hold);
        look("the event then", gone, LONG_WAIT);
        LONG all = finished;
        Sleep(SHORT_WAIT);
        printf("  all had finished %s, none started later %s\n", yes(all >= n && all == blocked), yes(blocked == all));
    }

    puts("deleting one that waits for the persistent thread");
    reset();
    HANDLE blocker = timer(queue, block, 0, 0, WT_EXECUTEINTIMERTHREAD);
    WaitForSingleObject(started, LONG_WAIT);
    t = timer(queue, quick, 1, 0, WT_EXECUTEINTIMERTHREAD);
    HANDLE t2 = timer(queue, quick, 1, 0, WT_EXECUTEINTIMERTHREAD);
    HANDLE t3 = timer(queue, quick, 1, 0, WT_EXECUTEINTIMERTHREAD);
    Sleep(SHORT_WAIT);
    TRY(DeleteTimerQueueTimer(queue, t, gone));
    look("the event", gone, 0);
    TRY(DeleteTimerQueueTimer(queue, t2, wait));
    TRY(ChangeTimerQueueTimer(queue, t3, 100000, 0));
    SetEvent(hold);
    end(blocker);
    fence();
    ran("two deleted, one changed to later");
    end(t3);

    puts("changing one that waits for the persistent thread");
    static const DWORD change[][3] = {
        {0, 1, 0}, {0, 1, INFINITE}, {0, 100000, 0}, {5, 1, INFINITE}, {5, 100000, 0}, {5, INFINITE, 0}, {10000, 1, INFINITE}, {10000, 100000, 0},
    };
    for (int i = 0; i < 8; i++) {
        reset();
        blocker = timer(queue, block, 0, 0, WT_EXECUTEINTIMERTHREAD);
        WaitForSingleObject(started, LONG_WAIT);
        t = timer(queue, quick, 1, change[i][0], WT_EXECUTEINTIMERTHREAD);
        Sleep(SHORT_WAIT);
        BOOL ok = ChangeTimerQueueTimer(queue, t, change[i][1], change[i][2]);
        Sleep(SHORT_WAIT);
        SetEvent(hold);
        if (change[i][1] == 1)
            WaitForSingleObject(fired, LONG_WAIT);
        end(blocker);
        fence();
        printf("  due 1, period %lu, to due %ld, period %ld: %d, ran %ld\n", change[i][0], (LONG)change[i][1], (LONG)change[i][2], ok, runs);
        end(t);
    }

    puts("deleting from the callback");
    for (int i = 0; i < 3; i++) {
        for (int with_event = 0; with_event < 2; with_event++) {
            for (int period = 0; period < 10; period += 5) {
                if (period && i == 0)
                    continue; /* on pool threads several would run */
                reset();
                self_runs = 0;
                self_queue = queue;
                CreateTimerQueueTimer(&self, queue, delete_self, with_event ? gone : NULL, 100000, 0, flags[i]);
                ChangeTimerQueueTimer(queue, self, 1, period);
                WaitForSingleObject(fired, LONG_WAIT);
                printf("  flags %02lx, period %d, %s: %d, error %lu", flags[i], period, with_event ? "an event" : "NULL",
                       self_ok, self_error);
                if (with_event)
                    printf(", set while it runs %s", yes(signaled(gone, SHORT_WAIT)));
                SetEvent(hold);
                if (with_event) {
                    int set = signaled(gone, LONG_WAIT);
                    printf(", then %s, had finished %s", yes(set), yes(finished == 1));
                }
                while (!finished)
                    Sleep(1);
                Sleep(period * 4);
                printf(", ran %ld\n", self_runs);
            }
        }
    }
}

/* ------------------------------------------------------------- queues */

static void queues(void)
{
    HANDLE q, t, none = NULL, wait = INVALID_HANDLE_VALUE;
    puts("deleting a queue");
    q = CreateTimerQueue();
    TRY(DeleteTimerQueue(q));
    q = CreateTimerQueue();
    TRY(DeleteTimerQueueEx(q, none));
    q = CreateTimerQueue();
    TRY(DeleteTimerQueueEx(q, wait));
    q = CreateTimerQueue();
    reset();
    TRY(DeleteTimerQueueEx(q, gone));
    look("the event", gone, LONG_WAIT);

    puts("with timers waiting");
    for (int i = 0; i < 4; i++) {
        reset();
        q = CreateTimerQueue();
        for (int j = 0; j < 3; j++)
            timer(q, quick, 100000, j, j == 2 ? PERSISTENT : 0);
        if (i == 0)
            TRY(DeleteTimerQueue(q));
        else if (i == 1)
            TRY(DeleteTimerQueueEx(q, none));
        else if (i == 2)
            TRY(DeleteTimerQueueEx(q, wait));
        else {
            TRY(DeleteTimerQueueEx(q, gone));
            look("the event", gone, LONG_WAIT);
        }
    }

    puts("with a callback running");
    for (int i = 0; i < 4; i++) {
        reset();
        q = CreateTimerQueue();
        timer(q, block, 1, 0, i & 1 ? WT_EXECUTEINTIMERTHREAD : 0);
        timer(q, quick, 100000, 0, 0);
        WaitForSingleObject(started, LONG_WAIT);
        if (i == 0)
            TRY(DeleteTimerQueue(q));
        else if (i == 1)
            TRY(DeleteTimerQueueEx(q, none));
        else if (i == 2) {
            TRY(DeleteTimerQueueEx(q, gone));
            look("the event while it runs", gone, SHORT_WAIT);
        }
        HANDLE r = i == 3 ? releaser() : NULL;
        if (r) {
            TRY(DeleteTimerQueueEx(q, wait));
            WaitForSingleObject(r, INFINITE);
            CloseHandle(r);
        } else
            SetEvent(hold);
        if (i == 2)
            look("the event then", gone, LONG_WAIT);
        if (i >= 2)
            printf("  the callback had finished: %s\n", yes(finished == 1));
        while (!finished)
            Sleep(1);
    }

    puts("with a deleted timer's callback running");
    for (int i = 0; i < 2; i++) {
        reset();
        q = CreateTimerQueue();
        t = timer(q, block, 1, 0, 0);
        WaitForSingleObject(started, LONG_WAIT);
        TRY(DeleteTimerQueueTimer(q, t, none));
        if (i == 0) {
            TRY(DeleteTimerQueueEx(q, gone));
            look("the event while it runs", gone, SHORT_WAIT);
            SetEvent(hold);
            look("the event then", gone, LONG_WAIT);
        } else {
            HANDLE r = releaser();
            TRY(DeleteTimerQueueEx(q, wait));
            WaitForSingleObject(r, INFINITE);
            CloseHandle(r);
        }
        printf("  the callback had finished: %s\n", yes(finished == 1));
    }

    puts("periodic timers end with their queue");
    reset();
    q = CreateTimerQueue();
    timer(q, quick, 1, 2, 0);
    timer(q, quick, 1, 2, PERSISTENT);
    for (int i = 0; i < 4; i++)
        WaitForSingleObject(fired, LONG_WAIT);
    TRY(DeleteTimerQueueEx(q, wait));
    LONG n = runs;
    Sleep(SHORT_WAIT);
    printf("  none ran later: %s\n", yes(runs == n));

    puts("a queue deleted from its timer's callback");
    for (int i = 0; i < 4; i++) {
        reset();
        self_runs = 0;
        self_queue = CreateTimerQueue();
        CreateTimerQueueTimer(&t, self_queue, delete_own_queue, i & 1 ? gone : NULL, 1, 0, i & 2 ? PERSISTENT : 0);
        WaitForSingleObject(fired, LONG_WAIT);
        printf("  flags %02x, %s: %d, error %lu", i & 2 ? PERSISTENT : 0, i & 1 ? "an event" : "NULL", self_ok, self_error);
        if (i & 1)
            printf(", set while it runs %s", yes(signaled(gone, SHORT_WAIT)));
        SetEvent(hold);
        if (i & 1) {
            int set = signaled(gone, LONG_WAIT);
            printf(", then %s, had finished %s", yes(set), yes(finished == 1));
        }
        puts("");
        while (!finished)
            Sleep(1);
    }

    puts("the default queue");
    reset();
    TRY(CreateTimerQueueTimer(&t, NULL, quick, (PVOID)0x7177, 1, 2, 0));
    look("fired", fired, LONG_WAIT);
    look("again", fired, LONG_WAIT);
    TRY(ChangeTimerQueueTimer(NULL, t, 1, INFINITE));
    look("changed", fired, LONG_WAIT);
    TRY(DeleteTimerQueueTimer(NULL, t, wait));
    t = timer(queue, quick, 100000, 0, 0);
    TRY(ChangeTimerQueueTimer(none, t, 100000, 0));
    TRY(DeleteTimerQueueTimer(none, t, wait));
    reset();
    TRY(CreateTimerQueueTimer(&t, NULL, block, NULL, 1, 0, 0));
    WaitForSingleObject(started, LONG_WAIT);
    TRY(DeleteTimerQueueTimer(NULL, t, gone));
    SetEvent(hold);
    look("the event", gone, LONG_WAIT);
    printf("  the callback had finished: %s\n", yes(finished == 1));
}

/* ------------------------------------- from callbacks, many, the old */

static HANDLE nested;

static VOID CALLBACK makes_another(PVOID arg, BOOLEAN timer)
{
    (void)timer;
    self_ok = CreateTimerQueueTimer(&nested, queue, quick, (PVOID)0x7177, 1, 0, (ULONG)(ULONG_PTR)arg);
}

static volatile DWORD apc_id;

static VOID CALLBACK apc(ULONG_PTR arg)
{
    (void)arg;
    apc_id = GetCurrentThreadId();
    SetEvent(fired);
}

static VOID CALLBACK queues_apc(PVOID arg, BOOLEAN timer)
{
    (void)arg;
    (void)timer;
    last_id = GetCurrentThreadId();
    QueueUserAPC(apc, GetCurrentThread(), 0);
}

#define MANY 200
static volatile LONG each[MANY], many_runs;

static VOID CALLBACK one_of_many(PVOID arg, BOOLEAN timer)
{
    (void)timer;
    InterlockedIncrement(&each[(ULONG_PTR)arg]);
    if (InterlockedIncrement(&many_runs) == MANY)
        SetEvent(fired);
}

static void from_callbacks_and_many(void)
{
    puts("made in a callback");
    for (int i = 0; i < 2; i++) {
        HANDLE t;
        ULONG flags = i ? WT_EXECUTEINTIMERTHREAD : 0;
        reset();
        CreateTimerQueueTimer(&t, queue, makes_another, (PVOID)(ULONG_PTR)flags, 1, 0, flags);
        int ok = signaled(fired, LONG_WAIT);
        end(t);
        printf("  flags %02lx: %d, fired %s\n", flags, self_ok, yes(ok));
        end(nested);
    }

    puts("an APC a callback queues to its thread");
    reset();
    HANDLE t = timer(queue, queues_apc, 1, 0, WT_EXECUTEINTIMERTHREAD);
    int ok = signaled(fired, LONG_WAIT);
    end(t);
    printf("  ran %s, on that thread %s\n", yes(ok), yes(apc_id == last_id && apc_id == persistent_id));

    puts("200 timers");
    static HANDLE many[MANY];
    reset();
    int made = 0, once = 0, deleted = 0;
    for (int i = 0; i < MANY; i++)
        made += CreateTimerQueueTimer(&many[i], queue, one_of_many, (PVOID)(ULONG_PTR)i, 1 + i % 20, 0,
                                      i % 4 == 3 ? WT_EXECUTEINTIMERTHREAD : 0);
    look("all fired", fired, LONG_WAIT);
    for (int i = 0; i < MANY; i++)
        deleted += DeleteTimerQueueTimer(queue, many[i], INVALID_HANDLE_VALUE);
    for (int i = 0; i < MANY; i++)
        once += each[i] == 1;
    printf("  made %d, ran once %d, deleted %d\n", made, once, deleted);
}

typedef HANDLE(WINAPI *SetTimerFn)(HANDLE, WAITORTIMERCALLBACK, PVOID, DWORD, DWORD, BOOL);
typedef BOOL(WINAPI *CancelTimerFn)(HANDLE, HANDLE);

static CancelTimerFn CancelTimer;

static VOID CALLBACK cancel_self(PVOID arg, BOOLEAN timer)
{
    (void)arg;
    (void)timer;
    SetLastError(777);
    self_ok = CancelTimer(queue, self);
    self_error = GetLastError();
    SetEvent(fired);
}

/* No header declares these two. */
static void old_ones(void)
{
    puts("SetTimerQueueTimer, CancelTimerQueueTimer");
    HMODULE k = GetModuleHandleW(L"kernel32.dll");
    SetTimerFn SetTimerOld = (SetTimerFn)(void *)GetProcAddress(k, "SetTimerQueueTimer");
    CancelTimer = (CancelTimerFn)(void *)GetProcAddress(k, "CancelTimerQueueTimer");
    printf("  there: %s %s\n", yes(SetTimerOld != NULL), yes(CancelTimer != NULL));
    if (!SetTimerOld || !CancelTimer)
        return;
    HANDLE t, none = NULL;
    for (int i = 0; i < 4; i++) {
        reset();
        SetLastError(777);
        t = SetTimerOld(i == 3 ? NULL : queue, quick, (PVOID)0x7177, 1, i == 1 ? 2 : 0, i == 2);
        DWORD e = GetLastError();
        int first = signaled(fired, LONG_WAIT), second = signaled(fired, i == 1 ? LONG_WAIT : SHORT_WAIT);
        printf("  %s: %s, error %lu, fired %s, again %s, odd arguments %ld, persistent thread %s\n",
               i == 0 ? "one-shot" : i == 1 ? "periodic" : i == 2 ? "PreferIo" : "default queue", t ? "a timer" : "NULL", e,
               yes(first), yes(second), odd_args, yes(not_persistent == 0));
        end(t);
    }
    reset();
    t = SetTimerOld(queue, quick, (PVOID)0x7177, 100000, 0, FALSE);
    TRY(CancelTimer(queue, t));
    t = SetTimerOld(NULL, quick, (PVOID)0x7177, INFINITE, 0, FALSE);
    TRY(CancelTimer(NULL, t));
    TRY(CancelTimer(queue, none));
    TRY(CancelTimer(none, none));
    t = SetTimerOld(queue, quick, (PVOID)0x7177, 100000, 0, FALSE);
    TRY(ChangeTimerQueueTimer(queue, t, 1, 0));
    look("changed", fired, LONG_WAIT);
    end(t);
    t = timer(queue, quick, 100000, 0, 0);
    TRY(CancelTimer(queue, t));
    t = SetTimerOld(queue, block, NULL, 1, 0, FALSE);
    WaitForSingleObject(started, LONG_WAIT);
    TRY(CancelTimer(queue, t));
    SetEvent(hold);
    while (!finished)
        Sleep(1);
    reset();
    self = SetTimerOld(queue, cancel_self, NULL, 100000, 0, FALSE);
    ChangeTimerQueueTimer(queue, self, 1, 0);
    look("canceled from its callback", fired, LONG_WAIT);
    printf("  %d, error %lu\n", self_ok, self_error);
}

int main(void)
{
    main_id = GetCurrentThreadId();
    fired = event(FALSE);
    started = event(FALSE);
    passed = event(FALSE);
    hold = event(TRUE);
    gone = event(TRUE);
    TRY((queue = CreateTimerQueue()) != NULL);
    fence();
    errors();
    changes();
    beats();
    flags_and_threads();
    orders();
    deleting();
    queues();
    from_callbacks_and_many();
    old_ones();
    HANDLE wait = INVALID_HANDLE_VALUE;
    TRY(DeleteTimerQueueEx(queue, wait));
    puts("done");
    return 0;
}
