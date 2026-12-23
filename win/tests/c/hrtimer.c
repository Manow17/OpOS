/* Waitable timers made with CreateWaitableTimerEx, above all the
   high-resolution ones: flags, names and errors, what each kind takes and
   refuses (completion routines, resume, a tolerable delay, periods), what a
   refused set leaves alone, periodic, manual-reset and automatic timers, due
   times in the past and at the ends of the range, access rights, and
   WaitForMultipleObjects on two of them in the order they are due. Then the
   1 ms figure: the times between wakes, as OPOS-METRIC lines. Nothing else
   that is printed depends on timing: a machine that is late changes no
   answer. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

#ifndef CREATE_WAITABLE_TIMER_HIGH_RESOLUTION
#define CREATE_WAITABLE_TIMER_HIGH_RESOLUTION 0x00000002
#endif

#define MANUAL CREATE_WAITABLE_TIMER_MANUAL_RESET
#define HIGH CREATE_WAITABLE_TIMER_HIGH_RESOLUTION
#define LONG_WAIT 10000 /* for what has to happen */
#define SHORT_WAIT 30   /* for what must not */

/* A call, its result and the last error it left (777: untouched). */
#define TRY(call)                                                 \
    do {                                                          \
        SetLastError(777);                                        \
        BOOL ok_ = (call);                                        \
        DWORD error_ = GetLastError();                            \
        printf("  %-62s %d, error %lu\n", #call, ok_, error_);    \
    } while (0)

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

static const char *waited(DWORD r)
{
    return r == WAIT_OBJECT_0 ? "signaled" : r == WAIT_TIMEOUT ? "not signaled" : "failed";
}

static void look(const char *what, HANDLE h, DWORD ms)
{
    DWORD r = WaitForSingleObject(h, ms);
    printf("  %s: %s\n", what, waited(r));
}

static LARGE_INTEGER in_ms(LONG ms)
{
    LARGE_INTEGER due;
    due.QuadPart = -(LONGLONG)ms * 10000;
    return due;
}

static LARGE_INTEGER at(LONGLONG t)
{
    LARGE_INTEGER due;
    due.QuadPart = t;
    return due;
}

static LONGLONG system_time(void)
{
    FILETIME f;
    GetSystemTimeAsFileTime(&f);
    return (LONGLONG)(((ULONGLONG)f.dwHighDateTime << 32) | f.dwLowDateTime);
}

static LONGLONG frequency;

static LONGLONG now_us(void)
{
    LARGE_INTEGER c;
    QueryPerformanceCounter(&c);
    return c.QuadPart / frequency * 1000000 + c.QuadPart % frequency * 1000000 / frequency;
}

/* ---------------------------------------------------------- creation */

static HANDLE make_w(const char *what, const WCHAR *name, DWORD flags, DWORD access)
{
    SetLastError(777);
    HANDLE h = CreateWaitableTimerExW(NULL, name, flags, access);
    DWORD e = GetLastError();
    printf("  W %-22s flags %08lx access %08lx: %s, error %lu\n", what, flags, access, h ? "made" : "NULL", e);
    return h;
}

static HANDLE make_a(const char *what, const char *name, DWORD flags, DWORD access)
{
    SetLastError(777);
    HANDLE h = CreateWaitableTimerExA(NULL, name, flags, access);
    DWORD e = GetLastError();
    printf("  A %-22s flags %08lx access %08lx: %s, error %lu\n", what, flags, access, h ? "made" : "NULL", e);
    return h;
}

static void drop(HANDLE h)
{
    if (h)
        CloseHandle(h);
}

static void creation(void)
{
    static const DWORD flags[] = {0, 1, 2, 3, 4, 6, 8, 0x10, 0x80000000, 0xFFFFFFFF};
    static const DWORD access[] = {0, SYNCHRONIZE, TIMER_MODIFY_STATE, TIMER_QUERY_STATE, GENERIC_READ, MAXIMUM_ALLOWED};
    puts("creation");
    for (int i = 0; i < 10; i++) {
        drop(make_w("no name", NULL, flags[i], TIMER_ALL_ACCESS));
        drop(make_a("no name", NULL, flags[i], TIMER_ALL_ACCESS));
    }
    for (int i = 0; i < 6; i++)
        drop(make_w("no name", NULL, HIGH, access[i]));

    /* Names: this process's own, so that copies can run side by side. */
    WCHAR name[64], event_name[64];
    char name_a[64];
    swprintf(name, 64, L"opos-hrtimer-%lu", GetCurrentProcessId());
    swprintf(event_name, 64, L"opos-hrtimer-event-%lu", GetCurrentProcessId());
    snprintf(name_a, sizeof name_a, "opos-hrtimer-%lu", GetCurrentProcessId());
    drop(make_w("a name", name, HIGH, TIMER_ALL_ACCESS));
    drop(make_w("a name", name, HIGH | MANUAL, TIMER_ALL_ACCESS));
    drop(make_a("a name", name_a, HIGH, TIMER_ALL_ACCESS));
    drop(make_w("an empty name", L"", HIGH, TIMER_ALL_ACCESS));
    drop(make_a("an empty name", "", HIGH, TIMER_ALL_ACCESS));
    drop(make_w("a missing directory", L"opos-none\\t", HIGH, TIMER_ALL_ACCESS));
    drop(make_w("a missing directory", L"opos-none\\t", 0, TIMER_ALL_ACCESS));
    drop(make_w("a missing directory", L"opos-none\\t", 4, TIMER_ALL_ACCESS));

    HANDLE first = make_w("a name", name, 0, TIMER_ALL_ACCESS);
    drop(make_w("the name again", name, 0, TIMER_ALL_ACCESS));
    drop(make_a("the name again", name_a, MANUAL, TIMER_ALL_ACCESS));
    drop(make_w("the name again", name, HIGH, TIMER_ALL_ACCESS));
    drop(make_w("the name again", name, 4, TIMER_ALL_ACCESS));
    HANDLE event = CreateEventW(NULL, FALSE, FALSE, event_name);
    drop(make_w("an event's name", event_name, 0, TIMER_ALL_ACCESS));
    drop(make_w("an event's name", event_name, HIGH, TIMER_ALL_ACCESS));
    drop(event);
    drop(first);

    for (int i = 0; i < 4; i++) {
        SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, i & 1};
        DWORD info = 77;
        SetLastError(777);
        HANDLE h = CreateWaitableTimerExW(&sa, NULL, i & 2 ? HIGH : 0, TIMER_ALL_ACCESS);
        DWORD e = GetLastError();
        if (h)
            GetHandleInformation(h, &info);
        printf("  security attributes, inherit %d, %s: %s, error %lu, handle flags %lu\n", i & 1,
               i & 2 ? "high resolution" : "ordinary", h ? "made" : "NULL", e, info);
        drop(h);
    }
}

/* -------------------------------------------- what each kind does */

static int apc_runs;
static int apc_args_ok;

static VOID CALLBACK on_timer(LPVOID arg, DWORD low, DWORD high)
{
    LONGLONG t = (LONGLONG)(((ULONGLONG)high << 32) | low), d = system_time() - t;
    apc_runs++;
    apc_args_ok = arg == (LPVOID)0x5150 && d > -600000000 && d < 600000000;
}

/* After a set with a completion routine that was taken (or not). */
static void apc_seen(int taken)
{
    apc_runs = apc_args_ok = 0;
    DWORD r = SleepEx(taken ? LONG_WAIT : SHORT_WAIT, TRUE);
    printf("  alertable sleep %lu, completion routine ran %d, arguments right %s\n", r, apc_runs, yes(apc_args_ok));
}

static void one_kind(DWORD flags)
{
    int high = (flags & HIGH) != 0;
    printf("%s, %s\n", high ? "high resolution" : "ordinary", flags & MANUAL ? "manual reset" : "automatic");
    HANDLE t = CreateWaitableTimerExW(NULL, NULL, flags, TIMER_ALL_ACCESS);
    LARGE_INTEGER due = in_ms(3);
    LARGE_INTEGER later = in_ms(100000);
    LARGE_INTEGER at_once = at(0);

    look("a new timer", t, 0);
    TRY(SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE));
    look("due", t, LONG_WAIT);
    look("looked at again", t, 0);
    TRY(SetWaitableTimer(t, &later, 0, NULL, NULL, FALSE));
    look("set again for later", t, 0);
    TRY(SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE));
    look("set again for sooner", t, LONG_WAIT);
    TRY(SetWaitableTimer(t, &later, 0, NULL, NULL, FALSE));
    TRY(CancelWaitableTimer(t));
    look("canceled", t, 0);
    TRY(CancelWaitableTimer(t));

    puts("  -- completion routine");
    TRY(SetWaitableTimer(t, &due, 0, on_timer, (LPVOID)0x5150, FALSE));
    apc_seen(!high);
    TRY(SetWaitableTimerEx(t, &due, 0, on_timer, (LPVOID)0x5150, NULL, 0));
    apc_seen(!high);
    TRY(SetWaitableTimer(t, &due, 0, NULL, (LPVOID)0x5150, FALSE));
    look("an argument without a routine", t, high ? SHORT_WAIT : LONG_WAIT);

    puts("  -- resume, tolerable delay");
    TRY(SetWaitableTimer(t, &later, 0, NULL, NULL, TRUE));
    TRY(SetWaitableTimer(t, &later, 0, NULL, NULL, FALSE));
    TRY(SetWaitableTimerEx(t, &later, 0, NULL, NULL, NULL, 1));
    TRY(SetWaitableTimerEx(t, &later, 5, NULL, NULL, NULL, 50));
    TRY(SetWaitableTimerEx(t, &due, 0, NULL, NULL, NULL, 0));
    look("SetWaitableTimerEx", t, LONG_WAIT);

    puts("  -- refused sets");
    TRY(SetWaitableTimer(t, &later, 0, NULL, NULL, FALSE));
    TRY(SetWaitableTimer(t, &at_once, -1, NULL, NULL, FALSE));
    look("set for later, then a period of -1", t, SHORT_WAIT);
    TRY(SetWaitableTimerEx(t, &at_once, -5, NULL, NULL, NULL, 0));
    look("the same with Ex", t, SHORT_WAIT);
    due = in_ms(20);
    TRY(SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE));
    TRY(SetWaitableTimer(t, &later, -1, NULL, NULL, FALSE));
    look("the earlier set goes on", t, LONG_WAIT);
    if (high) {
        TRY(SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE));
        TRY(SetWaitableTimer(t, &later, 0, on_timer, NULL, FALSE));
        TRY(SetWaitableTimer(t, &later, 0, NULL, NULL, TRUE));
        TRY(SetWaitableTimerEx(t, &later, 0, NULL, NULL, NULL, 10));
        look("the earlier set goes on", t, LONG_WAIT);
    }
    TRY(SetWaitableTimer(t, &at_once, 0, NULL, NULL, FALSE));
    Sleep(SHORT_WAIT);
    TRY(SetWaitableTimer(t, &later, -1, NULL, NULL, FALSE));
    look("signaled before the refused set", t, 0);
    look("and again", t, 0);

    puts("  -- periodic");
    due = in_ms(2);
    TRY(SetWaitableTimer(t, &due, 4, NULL, NULL, FALSE));
    look("first", t, LONG_WAIT);
    look("second", t, LONG_WAIT);
    look("third", t, LONG_WAIT);
    Sleep(SHORT_WAIT);
    TRY(CancelWaitableTimer(t));
    look("canceled after more periods", t, 0);
    look("and again", t, 0);
    look("and later", t, SHORT_WAIT);
    TRY(SetWaitableTimer(t, &due, 4, NULL, NULL, FALSE));
    look("periodic", t, LONG_WAIT);
    TRY(SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE));
    look("made one-shot", t, LONG_WAIT);
    look("then", t, SHORT_WAIT);
    TRY(SetWaitableTimer(t, &due, 0x7FFFFFFF, NULL, NULL, FALSE));
    look("the longest period, first", t, LONG_WAIT);
    look("then", t, SHORT_WAIT);

    puts("  -- due times");
    static const struct {
        const char *what;
        LONGLONG t;
        int fires;
    } times[] = {
        {"0", 0, 1},
        {"1", 1, 1},
        {"-1", -1, 1},
        {"the year 2000", 125911584000000000, 1},
        {"the least", (LONGLONG)0x8000000000000000ull, 0},
        {"the greatest", 0x7FFFFFFFFFFFFFFF, 0},
    };
    for (int i = 0; i < 6; i++) {
        due = at(times[i].t);
        SetLastError(777);
        BOOL ok = SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE);
        DWORD e = GetLastError();
        DWORD r = WaitForSingleObject(t, times[i].fires ? LONG_WAIT : SHORT_WAIT);
        printf("  due %s: %d, error %lu, %s\n", times[i].what, ok, e, waited(r));
    }
    due = at(system_time() + 200000);
    TRY(SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE));
    look("20 ms from now as a date", t, LONG_WAIT);
    due = at(system_time() + 36000000000);
    TRY(SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE));
    look("an hour from now as a date", t, SHORT_WAIT);
    drop(t);
}

/* --------------------------------------------------- handles, rights */

static void rights(void)
{
    puts("handles and rights");
    LARGE_INTEGER due = in_ms(2);
    HANDLE event = CreateEventW(NULL, FALSE, FALSE, NULL);
    HANDLE none = NULL;
    TRY(SetWaitableTimer(none, &due, 0, NULL, NULL, FALSE));
    TRY(SetWaitableTimer(event, &due, 0, NULL, NULL, FALSE));
    TRY(SetWaitableTimer(event, &due, -1, NULL, NULL, FALSE));
    TRY(SetWaitableTimerEx(none, &due, 0, NULL, NULL, NULL, 0));
    TRY(SetWaitableTimerEx(event, &due, 0, NULL, NULL, NULL, 0));
    TRY(CancelWaitableTimer(none));
    TRY(CancelWaitableTimer(event));

    HANDLE only_wait = CreateWaitableTimerExW(NULL, NULL, HIGH, SYNCHRONIZE);
    TRY(SetWaitableTimer(only_wait, &due, 0, NULL, NULL, FALSE));
    TRY(CancelWaitableTimer(only_wait));
    look("only SYNCHRONIZE", only_wait, 0);
    HANDLE only_set = CreateWaitableTimerExW(NULL, NULL, HIGH, TIMER_MODIFY_STATE);
    TRY(SetWaitableTimer(only_set, &due, 0, NULL, NULL, FALSE));
    look("only TIMER_MODIFY_STATE", only_set, 0);
    TRY(CancelWaitableTimer(only_set));
    HANDLE old_way = CreateWaitableTimerExW(NULL, NULL, 0, SYNCHRONIZE);
    TRY(SetWaitableTimer(old_way, &due, 0, NULL, NULL, FALSE));

    HANDLE t = CreateWaitableTimerExW(NULL, NULL, HIGH, TIMER_ALL_ACCESS), copy = NULL;
    DuplicateHandle(GetCurrentProcess(), t, GetCurrentProcess(), &copy, 0, FALSE, DUPLICATE_SAME_ACCESS);
    TRY(SetWaitableTimer(copy, &due, 0, NULL, NULL, FALSE));
    look("set through another handle", t, LONG_WAIT);
    TRY(SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE));
    drop(t);
    look("the first handle closed", copy, LONG_WAIT);

    drop(copy);
    drop(old_way);
    drop(only_set);
    drop(only_wait);
    drop(event);
}

/* ------------------------------------------------- several at once */

static void several(void)
{
    puts("two high-resolution timers");
    HANDLE t[2];
    LARGE_INTEGER soon = in_ms(3), later = in_ms(100000);
    for (int i = 0; i < 2; i++)
        t[i] = CreateWaitableTimerExW(NULL, NULL, HIGH, TIMER_ALL_ACCESS);
    for (int i = 0; i < 2; i++) {
        SetWaitableTimer(t[i], &later, 0, NULL, NULL, FALSE);
        SetWaitableTimer(t[!i], &soon, 0, NULL, NULL, FALSE);
        DWORD r = WaitForMultipleObjects(2, t, FALSE, LONG_WAIT);
        printf("  timer %d due first: wait returned %lu\n", !i, r);
    }

    /* The second is due first. Waking after both are due would give the
       first: such a try, on a machine that is late, is made again. */
    DWORD first = 0, second = 0;
    for (int tries = 0; tries < 50; tries++) {
        LARGE_INTEGER d0 = in_ms(40), d1 = in_ms(5);
        LONGLONG start = now_us();
        SetWaitableTimer(t[0], &d0, 0, NULL, NULL, FALSE);
        SetWaitableTimer(t[1], &d1, 0, NULL, NULL, FALSE);
        first = WaitForMultipleObjects(2, t, FALSE, LONG_WAIT);
        LONGLONG took = now_us() - start;
        second = WaitForMultipleObjects(2, t, FALSE, LONG_WAIT);
        if (took < 35000)
            break;
    }
    printf("  due in 40 and 5 ms: %lu, then %lu\n", first, second);

    SetWaitableTimer(t[0], &soon, 0, NULL, NULL, FALSE);
    SetWaitableTimer(t[1], &later, 0, NULL, NULL, FALSE);
    DWORD r = WaitForMultipleObjects(2, t, TRUE, SHORT_WAIT);
    printf("  waiting for both, one due: %s\n", waited(r));
    SetWaitableTimer(t[1], &soon, 0, NULL, NULL, FALSE);
    r = WaitForMultipleObjects(2, t, TRUE, LONG_WAIT);
    printf("  both due: %s\n", waited(r));
    look("the first, taken by that wait", t[0], 0);

    /* Never early. */
    LARGE_INTEGER d = in_ms(20);
    LONGLONG start = now_us();
    SetWaitableTimer(t[0], &d, 0, NULL, NULL, FALSE);
    WaitForSingleObject(t[0], LONG_WAIT);
    LONGLONG took = now_us() - start;
    printf("  due in 20 ms, at least 19 passed: %s\n", yes(took >= 19000));
    drop(t[0]);
    drop(t[1]);
}

/* ------------------------------------------------------- the figure */

#define SAMPLES 500

static int by_value(const void *a, const void *b)
{
    LONG x = *(const LONG *)a, y = *(const LONG *)b;
    return (x > y) - (x < y);
}

/* The times between wakes from a 1 ms timer: up to 500 of them, or as many
   as 0.8 s give (an ordinary timer may tick every 15.6 ms only). */
static void figure(DWORD flags, int periodic)
{
    static LONG us[SAMPLES];
    HANDLE t = CreateWaitableTimerExW(NULL, NULL, flags, TIMER_ALL_ACCESS);
    LARGE_INTEGER due = in_ms(1);
    if (!t)
        return;
    SetWaitableTimer(t, &due, periodic, NULL, NULL, FALSE);
    WaitForSingleObject(t, LONG_WAIT);
    int n = 0;
    LONGLONG start = now_us(), last = start, sum = 0, squares = 0;
    while (n < SAMPLES && last - start < 800000) {
        if (!periodic)
            SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE);
        WaitForSingleObject(t, LONG_WAIT);
        LONGLONG now = now_us();
        us[n++] = (LONG)(now - last);
        last = now;
    }
    drop(t);
    for (int i = 0; i < n; i++)
        sum += us[i];
    LONG avg = (LONG)(sum / n);
    for (int i = 0; i < n; i++)
        squares += (LONGLONG)(us[i] - avg) * (us[i] - avg);
    LONG deviation = 0;
    while ((LONGLONG)(deviation + 1) * (deviation + 1) <= squares / n)
        deviation++;
    qsort(us, n, sizeof us[0], by_value);
    printf("OPOS-METRIC waitable_timer kind=%s mode=%s period_us=1000 n=%d avg_us=%ld min_us=%ld p50_us=%ld p99_us=%ld "
           "max_us=%ld stddev_us=%ld\n",
           flags & HIGH ? "high_resolution" : "ordinary", periodic ? "periodic" : "oneshot", n, avg, us[0], us[n / 2],
           us[n * 99 / 100], us[n - 1], deviation);
}

int main(void)
{
    LARGE_INTEGER f;
    QueryPerformanceFrequency(&f);
    frequency = f.QuadPart;
    creation();
    one_kind(0);
    one_kind(MANUAL);
    one_kind(HIGH);
    one_kind(HIGH | MANUAL);
    rights();
    several();
    figure(HIGH, 1);
    figure(HIGH, 0);
    figure(0, 1);
    puts("done");
    return 0;
}
