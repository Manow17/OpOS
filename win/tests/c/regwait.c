/* Registered waits: RegisterWaitForSingleObject, UnregisterWait,
   UnregisterWaitEx and RegisterWaitForSingleObjectEx. Repeated waits, waits
   that run once, timeouts, what the callback is told, the flags (which
   callbacks share the one persistent thread with each other and with timer
   queues, which hold each other up), a second signal while the callback
   runs, objects that stay signaled, unregistering with a callback running
   (NULL, an event, INVALID_HANDLE_VALUE) and from the callback, semaphores,
   waitable timers, threads and processes, several waits on one object, and
   100 waits at once. A mutex or a handle that is not valid is left out:
   Windows ends the process for those. Callbacks and the main thread take
   turns through events; where a time has to pass to show that nothing
   happens, a late machine gives the same answer. */
#include <windows.h>
#include <stdio.h>

#define LONG_WAIT 10000 /* for what has to happen */
#define SHORT_WAIT 30   /* for what must not */
#define ONCE WT_EXECUTEONLYONCE
#define WAIT_THREAD WT_EXECUTEINWAITTHREAD
#define TIMER_THREAD WT_EXECUTEINTIMERTHREAD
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

static HANDLE object;  /* automatic: what most waits here wait for */
static HANDLE fired;   /* automatic: `quick` ran */
static HANDLE started; /* automatic: `block` runs */
static HANDLE hold;    /* manual: `block` waits for it */
static HANDLE gone;    /* manual: given to UnregisterWaitEx */
static const HANDLE none = NULL, wait_for_all = INVALID_HANDLE_VALUE;
static DWORD main_id, persistent_id;

/* ---------------------------------------------------------- callbacks */

static volatile LONG runs, timeouts, odd_args, not_persistent;
static volatile DWORD last_id;

static VOID CALLBACK quick(PVOID arg, BOOLEAN timed_out)
{
    last_id = GetCurrentThreadId();
    if (arg != (PVOID)0x3A17 || (timed_out != TRUE && timed_out != FALSE))
        InterlockedIncrement(&odd_args);
    if (timed_out)
        InterlockedIncrement(&timeouts);
    if (last_id != persistent_id)
        InterlockedIncrement(&not_persistent);
    InterlockedIncrement(&runs);
    SetEvent(fired);
}

/* Waits for `hold`, and takes a while longer. */
static volatile LONG blocked, running, most, finished;

static VOID CALLBACK block(PVOID arg, BOOLEAN timed_out)
{
    (void)arg;
    (void)timed_out;
    LONG now = InterlockedIncrement(&running), m;
    while ((m = most) < now)
        InterlockedCompareExchange(&most, now, m);
    InterlockedIncrement(&blocked);
    SetEvent(started);
    WaitForSingleObject(hold, INFINITE);
    Sleep(5);
    InterlockedDecrement(&running);
    InterlockedIncrement(&finished);
}

static void reset(void)
{
    runs = timeouts = odd_args = not_persistent = blocked = running = most = finished = 0;
    ResetEvent(object);
    ResetEvent(fired);
    ResetEvent(started);
    ResetEvent(hold);
    ResetEvent(gone);
}

static HANDLE watch(HANDLE h, WAITORTIMERCALLBACK f, DWORD ms, ULONG flags)
{
    HANDLE w = NULL;
    if (!RegisterWaitForSingleObject(&w, h, f, (PVOID)0x3A17, ms, flags))
        printf("  RegisterWaitForSingleObject failed, error %lu\n", GetLastError());
    return w;
}

static void end(HANDLE w)
{
    if (!UnregisterWaitEx(w, INVALID_HANDLE_VALUE))
        printf("  UnregisterWaitEx failed, error %lu\n", GetLastError());
}

/* Until a counter has reached `n`. */
static int reached(volatile LONG *counter, LONG n)
{
    for (int i = 0; i < LONG_WAIT && *counter < n; i++)
        Sleep(1);
    return *counter >= n;
}

/* Signals the object and waits for the callback. */
static int signal_once(void)
{
    SetEvent(object);
    return signaled(fired, LONG_WAIT);
}

/* The object, signaled now that nothing should wait for it, stays so. */
static void left_alone(const char *what)
{
    SetEvent(object);
    Sleep(10);
    look(what, object, 0);
}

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

typedef HANDLE(WINAPI *RegisterExFn)(HANDLE, WAITORTIMERCALLBACK, PVOID, ULONG, ULONG);

static void errors(void)
{
    puts("errors");
    static const struct {
        const char *what;
        LONG_PTR object;
        WAITORTIMERCALLBACK f;
    } bad[] = {
        {"handle NULL", 0, quick},
        {"handle -1, GetCurrentProcess()", -1, quick},
        {"handle -2, GetCurrentThread()", -2, quick},
        {"callback NULL", 1, NULL},
        {"both NULL", 0, NULL},
    };
    for (int i = 0; i < 5; i++) {
        HANDLE w = (HANDLE)0x1234, h = bad[i].object == 1 ? object : (HANDLE)bad[i].object;
        SetLastError(777);
        BOOL ok = RegisterWaitForSingleObject(&w, h, bad[i].f, NULL, INFINITE, ONCE);
        DWORD e = GetLastError();
        printf("  %s: %d, error %lu, wait handle %s\n", bad[i].what, ok, e,
               w == NULL ? "NULL" : w == (HANDLE)0x1234 ? "untouched" : "set");
    }
    TRY(UnregisterWait(none));
    TRY(UnregisterWaitEx(none, none));
    TRY(UnregisterWaitEx(none, wait_for_all));
    TRY(UnregisterWaitEx(none, gone));
    look("the event", gone, 0);
}

/* ------------------------------------------------- signals, timeouts */

static void signals(void)
{
    HANDLE w;
    puts("repeated");
    reset();
    TRY(RegisterWaitForSingleObject(&w, object, quick, (PVOID)0x3A17, INFINITE, 0));
    int n = 0;
    while (n < 3 && signal_once())
        n++;
    Sleep(SHORT_WAIT);
    printf("  3 signals: ran %ld, timeouts %ld, odd arguments %ld, on another thread %s\n", runs, timeouts, odd_args,
           yes(last_id != main_id));
    end(w);
    left_alone("signaled after it ended");
    printf("  ran %ld\n", runs);

    reset();
    SetEvent(object);
    w = watch(object, quick, INFINITE, 0);
    look("signaled before it is registered", fired, LONG_WAIT);
    printf("  timeouts %ld, the event is still set %s\n", timeouts, yes(signaled(object, 0)));
    end(w);

    puts("once");
    static const ULONG once[] = {ONCE, ONCE | WAIT_THREAD, ONCE | PERSISTENT};
    for (int i = 0; i < 3; i++) {
        reset();
        w = watch(object, quick, INFINITE, once[i]);
        int first = signal_once();
        SetEvent(object);
        int second = signaled(fired, SHORT_WAIT);
        printf("  flags %02lx: fired %s, again %s, the second signal kept %s\n", once[i], yes(first), yes(second),
               yes(signaled(object, 0)));
        end(w);
        reset();
        w = watch(object, quick, 5, once[i]);
        first = signaled(fired, LONG_WAIT);
        second = signaled(fired, SHORT_WAIT);
        printf("  flags %02lx, timeout: fired %s, again %s, timeouts %ld\n", once[i], yes(first), yes(second), timeouts);
        SetEvent(object);
        second = signaled(fired, SHORT_WAIT);
        printf("  then a signal: fired %s, kept %s\n", yes(second), yes(signaled(object, 0)));
        end(w);
    }

    puts("timeouts");
    static const ULONG flags[] = {0, WAIT_THREAD, PERSISTENT};
    for (int i = 0; i < 3; i++) {
        reset();
        w = watch(object, quick, 5, flags[i]);
        int all = reached(&runs, 3);
        end(w);
        printf("  flags %02lx, 5 ms: many %s, all of them timeouts %s\n", flags[i], yes(all), yes(runs == timeouts));
        reset();
        w = watch(object, quick, 0, flags[i]);
        all = reached(&runs, 3);
        end(w);
        printf("  flags %02lx, 0: many %s, all of them timeouts %s\n", flags[i], yes(all), yes(runs == timeouts));
        reset();
        SetEvent(object);
        w = watch(object, quick, 0, ONCE | flags[i]);
        all = signaled(fired, LONG_WAIT);
        end(w);
        printf("  flags %02lx, 0 on a signaled event: ran %s, timeouts %ld, still set %s\n", flags[i], yes(all), timeouts,
               yes(signaled(object, 0)));
    }

    /* Signals 40 ms apart keep a timeout of 120 ms from coming. A try in
       which the machine was late is made again. */
    LONG early = 0;
    int last = 0;
    for (int tries = 0; tries < 50; tries++) {
        reset();
        ULONGLONG before = GetTickCount64(), longest = 0;
        w = watch(object, quick, 120, 0);
        for (int i = 0; i < 5; i++) {
            Sleep(40);
            signal_once();
            ULONGLONG now = GetTickCount64();
            if (now - before > longest)
                longest = now - before;
            before = now;
        }
        early = timeouts;
        last = signaled(fired, LONG_WAIT) && timeouts > early;
        end(w);
        if (longest < 90)
            break;
    }
    printf("  each signal starts the timeout again: timeouts before the last %ld, after it %s\n", early, yes(last));
}

/* -------------------------------------------------- flags, threads */

static VOID CALLBACK pass(PVOID arg, BOOLEAN timer)
{
    (void)timer;
    persistent_id = GetCurrentThreadId();
    SetEvent((HANDLE)arg);
}

static void find_persistent_thread(void)
{
    HANDLE t, done = event(FALSE);
    CreateTimerQueueTimer(&t, NULL, pass, done, 0, 0, TIMER_THREAD);
    WaitForSingleObject(done, LONG_WAIT);
    DeleteTimerQueueTimer(NULL, t, INVALID_HANDLE_VALUE);
    CloseHandle(done);
}

/* A wait on an event of its own, signaled, or a timer due at once. */
struct source {
    int is_timer;
    ULONG flags;
    HANDLE event, handle;
};

static void source_start(struct source *s, WAITORTIMERCALLBACK f)
{
    if (s->is_timer) {
        CreateTimerQueueTimer(&s->handle, NULL, f, (PVOID)0x3A17, 0, 0, s->flags);
        return;
    }
    s->event = event(FALSE);
    s->handle = watch(s->event, f, INFINITE, s->flags);
    SetEvent(s->event);
}

static void source_end(struct source *s)
{
    if (s->is_timer) {
        DeleteTimerQueueTimer(NULL, s->handle, INVALID_HANDLE_VALUE);
        return;
    }
    end(s->handle);
    CloseHandle(s->event);
}

static void flags_and_threads(void)
{
    static const ULONG flags[] = {0,    1,    2,    4,    8,     0xC,   0x10,  0x14,       0x20,
                                  0x24, 0x40, 0x80, 0x84, 0x100, 0x200, 0x400, 0x80000000, 0x50000};
    puts("flags: the callbacks of three signals");
    for (int i = 0; i < 18; i++) {
        reset();
        HANDLE w = NULL;
        SetLastError(777);
        BOOL ok = RegisterWaitForSingleObject(&w, object, quick, (PVOID)0x3A17, INFINITE, flags[i]);
        DWORD e = GetLastError();
        for (int k = 0; k < (flags[i] & ONCE ? 1 : 3); k++)
            signal_once();
        end(w);
        printf("  %08lx: %d, error %lu, ran %ld, on the persistent thread: %s\n", flags[i], ok, e, runs,
               not_persistent == 0 ? "all" : not_persistent == runs ? "none" : "some");
    }

    puts("held up by a running callback");
    static const struct source first[] = {
        {0, 0}, {0, WAIT_THREAD}, {0, PERSISTENT}, {1, TIMER_THREAD}, {1, PERSISTENT},
    };
    static const struct source second[] = {
        {0, 0}, {0, TIMER_THREAD}, {0, WAIT_THREAD}, {0, 0x40}, {0, PERSISTENT}, {1, 0}, {1, TIMER_THREAD}, {1, PERSISTENT},
    };
    for (int i = 0; i < 5; i++) {
        for (int j = 0; j < 8; j++) {
            if (first[i].is_timer && second[j].is_timer)
                continue; /* timerq.c has those */
            int shared = i > 0 && (second[j].is_timer ? second[j].flags != 0 : (second[j].flags & 0xC4) != 0);
            struct source a = first[i], b = second[j];
            reset();
            source_start(&a, block);
            WaitForSingleObject(started, LONG_WAIT);
            source_start(&b, quick);
            int free = signaled(fired, shared ? SHORT_WAIT : LONG_WAIT);
            SetEvent(hold);
            int after = free || signaled(fired, LONG_WAIT);
            source_end(&b);
            source_end(&a);
            printf("  running %s %02lx, %s %02lx: %s, ran %s, on the persistent thread %s\n", a.is_timer ? "timer" : "wait",
                   a.flags, b.is_timer ? "timer" : "wait", b.flags, free ? "free" : "held up", yes(after),
                   yes(not_persistent == 0));
        }
    }
}

/* ------------------------------------- while the callback is running */

static void while_running(void)
{
    static const ULONG flags[] = {0, WAIT_THREAD, PERSISTENT};
    puts("a second signal while the callback runs");
    for (int i = 0; i < 3; i++) {
        reset();
        HANDLE w = watch(object, block, INFINITE, flags[i]);
        SetEvent(object);
        WaitForSingleObject(started, LONG_WAIT);
        SetEvent(object);
        int beside = signaled(started, i ? SHORT_WAIT : LONG_WAIT);
        int kept = signaled(object, 0);
        if (kept)
            SetEvent(object);
        SetEvent(hold);
        int after = beside || signaled(started, LONG_WAIT);
        end(w);
        printf("  flags %02lx: runs beside the first %s, signal kept in the event %s, ran in the end %s, in all %ld\n",
               flags[i], yes(beside), yes(kept), yes(after), blocked);
    }

    puts("an event that stays signaled, a timeout shorter than the callback");
    HANDLE stays = event(TRUE);
    SetEvent(stays);
    for (int i = 0; i < 6; i++) {
        reset();
        HANDLE w = watch(i < 3 ? stays : object, block, i < 3 ? INFINITE : 5, flags[i % 3]);
        if (i % 3 == 0)
            reached(&blocked, 3);
        else {
            reached(&blocked, 1);
            Sleep(SHORT_WAIT);
        }
        LONG at_once = most;
        SetEvent(hold);
        int more = reached(&blocked, 3);
        end(w);
        printf("  %s, flags %02lx: at the same time %s, goes on %s\n", i < 3 ? "event" : "timeout", flags[i % 3],
               at_once >= 3 ? "many" : at_once == 1 ? "1" : "2", yes(more));
    }
    CloseHandle(stays);
}

/* ----------------------------------------------------- unregistering */

static void unregistering(void)
{
    HANDLE w, bad = (HANDLE)0x7770;
    puts("unregistering a wait that waits");
    reset();
    w = watch(object, quick, INFINITE, 0);
    TRY(UnregisterWait(w));
    left_alone("signaled then");
    w = watch(object, quick, INFINITE, 0);
    TRY(UnregisterWaitEx(w, none));
    left_alone("signaled then");
    w = watch(object, quick, INFINITE, WAIT_THREAD);
    TRY(UnregisterWaitEx(w, gone));
    look("the event", gone, 0);
    left_alone("signaled then");
    w = watch(object, quick, 100000, PERSISTENT);
    TRY(UnregisterWaitEx(w, wait_for_all));
    left_alone("signaled then");
    w = watch(object, quick, INFINITE, 0);
    TRY(UnregisterWaitEx(w, bad));
    left_alone("signaled then");
    printf("  ran %ld\n", runs);

    static const ULONG flags[] = {0, ONCE, WAIT_THREAD, PERSISTENT};
    for (int i = 0; i < 4; i++) {
        printf("unregistering while the callback runs, flags %02lx\n", flags[i]);
        for (int how = 0; how < 5; how++) {
            reset();
            w = watch(object, block, INFINITE, flags[i]);
            SetEvent(object);
            WaitForSingleObject(started, LONG_WAIT);
            if (how == 0)
                TRY(UnregisterWait(w));
            else if (how == 1)
                TRY(UnregisterWaitEx(w, none));
            else if (how == 2)
                TRY(UnregisterWaitEx(w, bad));
            else if (how == 3) {
                TRY(UnregisterWaitEx(w, gone));
                look("the event while it runs", gone, SHORT_WAIT);
            } else {
                HANDLE r = releaser();
                TRY(UnregisterWaitEx(w, wait_for_all));
                printf("  the callback had finished: %s\n", yes(finished == 1));
                WaitForSingleObject(r, INFINITE);
                CloseHandle(r);
            }
            if (how == 0)
                left_alone("a signal meanwhile");
            SetEvent(hold);
            if (how == 3) {
                look("the event then", gone, LONG_WAIT);
                printf("  the callback had finished: %s\n", yes(finished == 1));
            }
            reached(&finished, 1);
        }
    }

    /* Its signal is taken, its callback never runs. */
    puts("unregistering one whose callback waits for the persistent thread");
    static const ULONG held[] = {WAIT_THREAD, PERSISTENT};
    for (int i = 0; i < 2; i++) {
        struct source blocker = {0, WAIT_THREAD};
        reset();
        source_start(&blocker, block);
        WaitForSingleObject(started, LONG_WAIT);
        w = watch(object, quick, INFINITE, held[i]);
        SetEvent(object);
        Sleep(SHORT_WAIT);
        printf("  flags %02lx: the signal is kept %s\n", held[i], yes(signaled(object, 0)));
        TRY(UnregisterWaitEx(w, gone));
        look("the event", gone, 0);
        SetEvent(hold);
        source_end(&blocker);
        find_persistent_thread(); /* and so is behind it */
        printf("  ran %ld\n", runs);
    }
}

static HANDLE self, self_event;
static volatile LONG self_runs;
static volatile BOOL self_ok;
static volatile DWORD self_error;

static VOID CALLBACK unregister_self(PVOID arg, BOOLEAN timed_out)
{
    (void)timed_out;
    InterlockedIncrement(&self_runs);
    SetLastError(777);
    self_ok = arg ? UnregisterWaitEx(self, self_event) : UnregisterWait(self);
    self_error = GetLastError();
    SetEvent(fired);
    WaitForSingleObject(hold, INFINITE);
    Sleep(5);
    InterlockedIncrement(&finished);
}

static HANDLE other_wait;

static VOID CALLBACK unregister_other(PVOID arg, BOOLEAN timed_out)
{
    (void)arg;
    (void)timed_out;
    SetLastError(777);
    self_ok = UnregisterWaitEx(other_wait, INVALID_HANDLE_VALUE);
    self_error = GetLastError();
    SetEvent(fired);
}

static VOID CALLBACK registers_another(PVOID arg, BOOLEAN timed_out)
{
    (void)arg;
    (void)timed_out;
    self_ok = RegisterWaitForSingleObject(&other_wait, (HANDLE)self_event, quick, (PVOID)0x3A17, INFINITE, ONCE);
    self_error = 0;
    SetEvent(started);
}

static void from_the_callback(void)
{
    static const ULONG flags[] = {0, ONCE, PERSISTENT, WAIT_THREAD, WAIT_THREAD | ONCE};
    static const char *const how[] = {"UnregisterWait", "Ex, NULL", "Ex, an event", "Ex, INVALID_HANDLE_VALUE"};
    puts("unregistering from the callback");
    for (int i = 0; i < 5; i++) {
        for (int j = 0; j < 4; j++) {
            if (j == 3 && !(flags[i] & WAIT_THREAD))
                continue; /* waits for itself for ever */
            reset();
            self_runs = 0;
            self_event = j == 2 ? gone : j == 3 ? INVALID_HANDLE_VALUE : NULL;
            RegisterWaitForSingleObject(&self, object, unregister_self, (PVOID)(ULONG_PTR)j, INFINITE, flags[i]);
            signal_once();
            printf("  flags %02lx, %s: %d, error %lu", flags[i], how[j], self_ok, self_error);
            if (j == 2) {
                int early = signaled(gone, SHORT_WAIT);
                SetEvent(hold);
                int then = signaled(gone, LONG_WAIT);
                printf(", set while it runs %s, then %s", yes(early), yes(then));
                if (!early)
                    printf(", had finished %s", yes(finished == 1));
            }
            SetEvent(hold);
            reached(&finished, 1);
            SetEvent(object);
            Sleep(10);
            printf(", a signal after it kept %s, ran %ld\n", yes(signaled(object, 0)), self_runs);
        }
    }

    puts("other waits, from a callback");
    reset();
    HANDLE second = event(FALSE);
    other_wait = watch(second, quick, INFINITE, 0);
    HANDLE w = watch(object, unregister_other, INFINITE, ONCE);
    signal_once();
    printf("  another one, waiting for its callbacks: %d, error %lu\n", self_ok, self_error);
    end(w);
    reset();
    self_event = second;
    w = watch(object, registers_another, INFINITE, ONCE);
    SetEvent(object);
    WaitForSingleObject(started, LONG_WAIT);
    end(w);
    SetEvent(second);
    look("one registered in a callback", fired, LONG_WAIT);
    end(other_wait);
    CloseHandle(second);
}

/* ------------------------------------------------------------ objects */

static DWORD WINAPI until_hold(LPVOID arg)
{
    WaitForSingleObject(hold, INFINITE);
    return (DWORD)(ULONG_PTR)arg;
}

static void objects(void)
{
    puts("semaphore");
    reset();
    HANDLE s = CreateSemaphoreW(NULL, 3, 10, NULL);
    HANDLE w = watch(s, quick, INFINITE, 0);
    reached(&runs, 3);
    Sleep(SHORT_WAIT);
    printf("  count 3: ran %ld, count left %s\n", runs, yes(signaled(s, 0)));
    ReleaseSemaphore(s, 2, NULL);
    reached(&runs, 5);
    Sleep(SHORT_WAIT);
    printf("  2 more: ran %ld, timeouts %ld\n", runs, timeouts);
    end(w);
    CloseHandle(s);

    puts("waitable timers");
    for (int i = 0; i < 2; i++) {
        LARGE_INTEGER due;
        due.QuadPart = -20000;
        reset();
        HANDLE t = CreateWaitableTimerExW(NULL, NULL, i ? 2 : 0, TIMER_ALL_ACCESS);
        w = watch(t, quick, INFINITE, 0);
        SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE);
        int ok = signaled(fired, LONG_WAIT);
        Sleep(SHORT_WAIT);
        printf("  %s, one-shot: fired %s, ran %ld\n", i ? "high resolution" : "ordinary", yes(ok), runs);
        SetWaitableTimer(t, &due, 3, NULL, NULL, FALSE);
        ok = reached(&runs, 4);
        end(w);
        printf("  periodic: many %s, timeouts %ld\n", yes(ok), timeouts);
        CloseHandle(t);
    }

    puts("threads and processes");
    reset();
    HANDLE thread = CreateThread(NULL, 0, until_hold, NULL, 0, NULL);
    w = watch(thread, quick, INFINITE, ONCE);
    look("a thread that runs", fired, SHORT_WAIT);
    SetEvent(hold);
    look("ended", fired, LONG_WAIT);
    printf("  ran %ld, timeouts %ld\n", runs, timeouts);
    end(w);
    reset();
    w = watch(thread, quick, INFINITE, 0);
    printf("  an ended thread, repeated: many %s\n", yes(reached(&runs, 3)));
    end(w);
    CloseHandle(thread);
    reset();
    HANDLE process = NULL;
    DuplicateHandle(GetCurrentProcess(), GetCurrentProcess(), GetCurrentProcess(), &process, 0, FALSE, DUPLICATE_SAME_ACCESS);
    w = watch(process, quick, 10, ONCE);
    look("this process, timed out", fired, LONG_WAIT);
    printf("  ran %ld, timeouts %ld\n", runs, timeouts);
    end(w);
    CloseHandle(process);

    puts("a handle closed while a wait uses it");
    reset();
    HANDLE copy = NULL;
    DuplicateHandle(GetCurrentProcess(), object, GetCurrentProcess(), &copy, 0, FALSE, DUPLICATE_SAME_ACCESS);
    w = watch(copy, quick, INFINITE, ONCE);
    CloseHandle(copy);
    SetEvent(object);
    look("the object signaled: fired", fired, LONG_WAIT);
    end(w);

    puts("two waits on one event");
    reset();
    HANDLE w2 = watch(object, quick, INFINITE, 0);
    w = watch(object, quick, INFINITE, 0);
    signal_once();
    signal_once();
    Sleep(SHORT_WAIT);
    printf("  automatic, 2 signals: ran %ld\n", runs);
    end(w);
    end(w2);
    reset();
    HANDLE stays = event(TRUE);
    w = watch(stays, quick, INFINITE, ONCE);
    w2 = watch(stays, quick, INFINITE, ONCE);
    SetEvent(stays);
    reached(&runs, 2);
    Sleep(SHORT_WAIT);
    printf("  manual, once each: ran %ld\n", runs);
    end(w);
    end(w2);
    CloseHandle(stays);
}

/* --------------------------------------------- ------ many, APC, Ex */

#define MANY 100
static volatile LONG each[MANY], elsewhere, many_runs;

static VOID CALLBACK one_of_many(PVOID arg, BOOLEAN timed_out)
{
    if (GetCurrentThreadId() != persistent_id)
        InterlockedIncrement(&elsewhere);
    if (!timed_out)
        InterlockedIncrement(&each[(ULONG_PTR)arg]);
    InterlockedIncrement(&many_runs);
}

static volatile DWORD apc_id;

static VOID CALLBACK apc(ULONG_PTR arg)
{
    (void)arg;
    apc_id = GetCurrentThreadId();
    SetEvent(fired);
}

static VOID CALLBACK queues_apc(PVOID arg, BOOLEAN timed_out)
{
    (void)arg;
    (void)timed_out;
    QueueUserAPC(apc, GetCurrentThread(), 0);
}

static void many_and_apc(void)
{
    static HANDLE events[MANY], waits[MANY];
    static const ULONG flags[] = {0, WAIT_THREAD, PERSISTENT};
    puts("100 waits");
    for (int i = 0; i < MANY; i++)
        events[i] = event(FALSE);
    for (int f = 0; f < 3; f++) {
        int made = 0, twice = 0, ended = 0;
        elsewhere = many_runs = 0;
        for (int i = 0; i < MANY; i++) {
            each[i] = 0;
            made += RegisterWaitForSingleObject(&waits[i], events[i], one_of_many, (PVOID)(ULONG_PTR)i, INFINITE, flags[f]);
        }
        for (int round = 1; round <= 2; round++) {
            for (int i = 0; i < MANY; i++)
                SetEvent(events[MANY - 1 - i]);
            reached(&many_runs, round * MANY);
        }
        Sleep(SHORT_WAIT);
        for (int i = 0; i < MANY; i++)
            ended += UnregisterWaitEx(waits[i], INVALID_HANDLE_VALUE);
        for (int i = 0; i < MANY; i++)
            twice += each[i] == 2;
        printf("  flags %02lx: made %d, ran twice %d, runs %ld, ended %d, on the persistent thread %s\n", flags[f], made,
               twice, many_runs, ended, elsewhere == 0 ? "all" : elsewhere == many_runs ? "none" : "some");
    }

    for (int i = 0; i < MANY; i++)
        CloseHandle(events[i]);

    puts("an APC a callback queues to its thread");
    reset();
    HANDLE w = watch(object, queues_apc, INFINITE, WAIT_THREAD | ONCE);
    int ok = signal_once();
    end(w);
    printf("  ran %s, on the persistent thread %s\n", yes(ok), yes(apc_id == persistent_id));
}

/* No header declares it. */
static void the_other_register(void)
{
    puts("RegisterWaitForSingleObjectEx");
    RegisterExFn RegisterEx =
        (RegisterExFn)(void *)GetProcAddress(GetModuleHandleW(L"kernel32.dll"), "RegisterWaitForSingleObjectEx");
    printf("  there: %s\n", yes(RegisterEx != NULL));
    if (!RegisterEx)
        return;
    static const ULONG flags[] = {0, ONCE, WAIT_THREAD, ONCE};
    for (int i = 0; i < 4; i++) {
        reset();
        SetLastError(777);
        HANDLE w = RegisterEx(object, quick, (PVOID)0x3A17, i == 3 ? 5 : INFINITE, flags[i]);
        DWORD e = GetLastError();
        int first = i == 3 ? signaled(fired, LONG_WAIT) : signal_once();
        SetEvent(object);
        int second = signaled(fired, flags[i] & ONCE ? SHORT_WAIT : LONG_WAIT);
        end(w);
        printf("  flags %02lx: %s, error %lu, fired %s, again %s, timeouts %ld, odd arguments %ld, persistent thread %s\n",
               flags[i], w ? "a wait" : "NULL", e, yes(first), yes(second), timeouts, odd_args, yes(not_persistent == 0));
    }
    static const LONG_PTR bad[] = {0, -1, -2};
    for (int i = 0; i < 4; i++) {
        SetLastError(777);
        HANDLE w = i < 3 ? RegisterEx((HANDLE)bad[i], quick, NULL, INFINITE, 0) : RegisterEx(object, NULL, NULL, INFINITE, 0);
        DWORD e = GetLastError();
        printf("  %s: %s, error %lu\n", i < 3 ? "a handle of 0, -1, -2" : "no callback", w ? "a wait" : "NULL", e);
    }
}

int main(void)
{
    main_id = GetCurrentThreadId();
    object = event(FALSE);
    fired = event(FALSE);
    started = event(FALSE);
    hold = event(TRUE);
    gone = event(TRUE);
    find_persistent_thread();
    errors();
    signals();
    flags_and_threads();
    while_running();
    unregistering();
    from_the_callback();
    objects();
    many_and_apc();
    the_other_register();
    puts("done");
    return 0;
}
