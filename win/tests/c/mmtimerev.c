/* What timeSetEvent's events do: the arguments and the one thread of the
   callbacks, their order, event objects set and pulsed, targets that are
   NULL or no handle, timers set and killed from a callback, kills while a
   callback runs with and without TIME_KILL_SYNCHRONOUS, a callback that
   holds up the others, and the periods missed during a long callback,
   which all follow after it. Times are only checked within wide bounds. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

#define PATIENCE 10000 /* for what must happen */

static HANDLE called; /* set at the end of each callback below */
static LARGE_INTEGER frequency;

static double ms_since(LARGE_INTEGER t0)
{
    LARGE_INTEGER t;
    QueryPerformanceCounter(&t);
    return (double)(t.QuadPart - t0.QuadPart) * 1e3 / (double)frequency.QuadPart;
}

/* ---------------------------------------------- arguments and thread */

static UINT got_id, got_message;
static DWORD_PTR got_user, got_1, got_2;
static DWORD thread[2];
static volatile LONG calls;

static void CALLBACK note(UINT id, UINT m, DWORD_PTR user, DWORD_PTR r1, DWORD_PTR r2)
{
    got_id = id, got_message = m, got_user = user, got_1 = r1, got_2 = r2;
    thread[calls++ % 2] = GetCurrentThreadId();
    SetEvent(called);
}

static void arguments(void)
{
    LARGE_INTEGER t0;
    for (int i = 0; i < 2; i++) {
        QueryPerformanceCounter(&t0);
        UINT id = timeSetEvent(30, 0, note, (DWORD_PTR)0x123456789ABCDEF0ULL, TIME_ONESHOT);
        DWORD r = WaitForSingleObject(called, PATIENCE);
        double ms = ms_since(t0);
        printf("one-shot: wait %lu, id %d, message %u, user %d, reserved %d, not early %d\n", r, id != 0 && got_id == id, got_message,
               got_user == (DWORD_PTR)0x123456789ABCDEF0ULL, got_1 == 0 && got_2 == 0, ms > 28);
        Sleep(20);
        printf("  after it: kill %u, calls %ld\n", timeKillEvent(id), calls);
    }
    printf("one thread for both: %d, another than this: %d\n", thread[0] == thread[1], thread[0] != GetCurrentThreadId());
}

/* -------------------------------------------------------------- order */

static char order[32];
static volatile LONG norder;

static void CALLBACK letter(UINT id, UINT m, DWORD_PTR user, DWORD_PTR r1, DWORD_PTR r2)
{
    (void)id, (void)m, (void)r1, (void)r2;
    LONG i = norder++;
    if (i < (LONG)sizeof order - 1)
        order[i] = (char)user;
    if (user == 'e')
        SetEvent(called);
}

static void by_due_time(void)
{
    memset(order, 0, sizeof order);
    timeSetEvent(400, 0, letter, 'd', TIME_ONESHOT);
    timeSetEvent(300, 0, letter, 'c', TIME_ONESHOT);
    timeSetEvent(500, 0, letter, 'e', TIME_ONESHOT);
    timeSetEvent(100, 0, letter, 'a', TIME_ONESHOT);
    timeSetEvent(200, 0, letter, 'b', TIME_ONESHOT);
    DWORD r = WaitForSingleObject(called, PATIENCE);
    printf("by due time: wait %lu, \"%s\"\n", r, order);
}

/* ------------------------------------------------------ event objects */

static void event_objects(void)
{
    HANDLE hand = CreateEventA(NULL, TRUE, FALSE, NULL);
    UINT id = timeSetEvent(10, 0, (LPTIMECALLBACK)hand, 0, TIME_ONESHOT | TIME_CALLBACK_EVENT_SET);
    DWORD r = WaitForSingleObject(hand, PATIENCE), again = WaitForSingleObject(hand, 0);
    ResetEvent(hand);
    DWORD later = WaitForSingleObject(hand, 60);
    printf("set once: %d, wait %lu, still set %lu, after a reset %lu, kill %u\n", id != 0, r, again, later, timeKillEvent(id));

    id = timeSetEvent(10, 0, (LPTIMECALLBACK)hand, 0, TIME_PERIODIC | TIME_CALLBACK_EVENT_SET);
    int came = 0;
    for (int i = 0; i < 5; i++) {
        came += WaitForSingleObject(hand, PATIENCE) == WAIT_OBJECT_0;
        ResetEvent(hand);
    }
    UINT killed = timeKillEvent(id);
    printf("set each time: %d of 5, kill %u\n", came, killed);
    Sleep(20);
    ResetEvent(hand);

    id = timeSetEvent(10, 0, (LPTIMECALLBACK)hand, 0, TIME_PERIODIC | TIME_CALLBACK_EVENT_PULSE);
    r = WaitForSingleObject(hand, PATIENCE);
    again = WaitForSingleObject(hand, 0);
    killed = timeKillEvent(id);
    printf("pulsed: wait %lu, not left set %lu, kill %u\n", r, again, killed);

    /* The values of the field without a name do nothing. */
    static const UINT odd[] = {0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xF0};
    for (int i = 0; i < (int)(sizeof odd / sizeof odd[0]); i++) {
        id = timeSetEvent(5, 0, (LPTIMECALLBACK)hand, 0, odd[i] | TIME_PERIODIC);
        r = WaitForSingleObject(hand, 30);
        killed = timeKillEvent(id);
        printf("flags %x: %d, wait %lu, kill %u\n", odd[i], id != 0, r, killed);
    }
    CloseHandle(hand);

    static const UINT kinds[] = {TIME_CALLBACK_FUNCTION, TIME_CALLBACK_EVENT_SET, TIME_CALLBACK_EVENT_PULSE};
    for (int i = 0; i < 3; i++) {
        id = timeSetEvent(5, 0, NULL, 0, kinds[i] | TIME_PERIODIC);
        Sleep(20);
        killed = timeKillEvent(id);
        printf("NULL, flags %x: %d, kill %u\n", kinds[i], id != 0, killed);
    }
    id = timeSetEvent(5, 0, (LPTIMECALLBACK)(ULONG_PTR)0x7654320, 0, TIME_CALLBACK_EVENT_SET | TIME_PERIODIC);
    Sleep(20);
    killed = timeKillEvent(id);
    printf("no handle: %d, kill %u\n", id != 0, killed);
}

/* ---------------------------------------------- calls from a callback */

static UINT other;
static UINT inside[3];

static void CALLBACK kill_self(UINT id, UINT m, DWORD_PTR user, DWORD_PTR r1, DWORD_PTR r2)
{
    (void)m, (void)user, (void)r1, (void)r2;
    calls++;
    inside[0] = timeKillEvent(id);
    inside[1] = timeKillEvent(id);
    SetEvent(called);
}

static void CALLBACK kill_other(UINT id, UINT m, DWORD_PTR user, DWORD_PTR r1, DWORD_PTR r2)
{
    (void)id, (void)m, (void)user, (void)r1, (void)r2;
    inside[0] = timeKillEvent(other);
    SetEvent(called);
}

/* How many events can be set besides the one whose callback this is. */
static void CALLBACK fill(UINT id, UINT m, DWORD_PTR user, DWORD_PTR r1, DWORD_PTR r2)
{
    (void)id, (void)m, (void)user, (void)r1, (void)r2;
    UINT set[20], n = 0, killed = 0;
    while (n < 20 && (set[n] = timeSetEvent(100000, 0, note, 0, TIME_ONESHOT)) != 0)
        n++;
    for (UINT i = 0; i < n; i++)
        killed += timeKillEvent(set[i]) == 0;
    inside[0] = n;
    inside[1] = killed;
    SetEvent(called);
}

static void CALLBACK chain(UINT id, UINT m, DWORD_PTR left, DWORD_PTR r1, DWORD_PTR r2)
{
    (void)id, (void)m, (void)r1, (void)r2;
    calls++;
    if (left == 0 || timeSetEvent(5, 0, chain, left - 1, TIME_ONESHOT) == 0)
        SetEvent(called);
}

static void from_callbacks(void)
{
    static const UINT flags[] = {TIME_ONESHOT, TIME_PERIODIC, TIME_ONESHOT | TIME_KILL_SYNCHRONOUS, TIME_PERIODIC | TIME_KILL_SYNCHRONOUS};
    for (int i = 0; i < 4; i++) {
        calls = 0;
        UINT id = timeSetEvent(5, 0, kill_self, 0, flags[i]);
        DWORD r = WaitForSingleObject(called, PATIENCE);
        Sleep(40);
        printf("flags %03x, killing itself: wait %lu, %u then %u, calls %ld, kill after it %u\n", flags[i], r, inside[0], inside[1], calls,
               timeKillEvent(id));
    }
    calls = 0;
    other = timeSetEvent(400, 0, note, 0, TIME_ONESHOT | TIME_KILL_SYNCHRONOUS);
    timeSetEvent(5, 0, kill_other, 0, TIME_ONESHOT);
    DWORD r = WaitForSingleObject(called, PATIENCE);
    printf("killing another: wait %lu, %u, kill after it %u\n", r, inside[0], timeKillEvent(other));
    timeSetEvent(5, 0, fill, 0, TIME_ONESHOT);
    r = WaitForSingleObject(called, PATIENCE);
    printf("events set in a callback: wait %lu, %u, killed %u\n", r, inside[0], inside[1]);
    calls = 0;
    timeSetEvent(5, 0, chain, 9, TIME_ONESHOT);
    r = WaitForSingleObject(called, PATIENCE);
    printf("each setting the next: wait %lu, calls %ld\n", r, calls);
}

/* ------------------------------------------- kills during a callback */

static HANDLE begun, go;
static volatile LONG done;

/* Says that it runs; ends when told to, or after 100 ms if `user`. */
static void CALLBACK slow(UINT id, UINT m, DWORD_PTR user, DWORD_PTR r1, DWORD_PTR r2)
{
    (void)id, (void)m, (void)r1, (void)r2;
    calls++;
    SetEvent(begun);
    if (user)
        Sleep(100);
    else
        WaitForSingleObject(go, PATIENCE);
    done = 1;
    SetEvent(called);
}

static void kills(void)
{
    for (UINT flags = TIME_ONESHOT; flags <= TIME_PERIODIC; flags++) {
        calls = 0, done = 0;
        UINT id = timeSetEvent(20, 0, slow, 0, flags);
        WaitForSingleObject(begun, PATIENCE);
        UINT k1 = timeKillEvent(id);
        LONG d = done;
        UINT k2 = timeKillEvent(id);
        /* Another event is not held up by the kill, but by the callback. */
        other = timeSetEvent(5, 0, letter, 'x', TIME_ONESHOT | TIME_KILL_SYNCHRONOUS);
        norder = 0;
        Sleep(50);
        LONG held = norder;
        UINT k3 = timeKillEvent(other);
        LONG d3 = done;
        SetEvent(go);
        DWORD r = WaitForSingleObject(called, PATIENCE);
        Sleep(60);
        printf("flags %03x: kill %u, callback done %ld, kill again %u; another ran %ld, kill %u, callback done %ld; end %lu, calls %ld\n", flags, k1, d,
               k2, held, k3, d3, r, calls);
    }
    for (UINT flags = TIME_ONESHOT; flags <= TIME_PERIODIC; flags++) {
        calls = 0, done = 0;
        UINT id = timeSetEvent(20, 0, slow, 1, flags | TIME_KILL_SYNCHRONOUS);
        WaitForSingleObject(begun, PATIENCE);
        UINT k1 = timeKillEvent(id);
        LONG d = done;
        UINT k2 = timeKillEvent(id);
        DWORD r = WaitForSingleObject(called, PATIENCE);
        Sleep(60);
        printf("flags %03x: kill %u, callback done %ld, kill again %u; end %lu, calls %ld\n", flags | TIME_KILL_SYNCHRONOUS, k1, d, k2, r, calls);
    }
}

/* ----------------------------------------------------- missed periods */

#define PERIOD 20
#define BEATS 40

static double at[BEATS];
static LARGE_INTEGER start;

/* The third call takes 25 periods. */
static void CALLBACK beat(UINT id, UINT m, DWORD_PTR user, DWORD_PTR r1, DWORD_PTR r2)
{
    (void)id, (void)m, (void)user, (void)r1, (void)r2;
    LONG i = calls++;
    if (i < BEATS)
        at[i] = ms_since(start);
    if (i == 2)
        Sleep(25 * PERIOD);
    if (i == BEATS - 1)
        SetEvent(called);
}

static void missed(void)
{
    calls = 0;
    QueryPerformanceCounter(&start);
    UINT id = timeSetEvent(PERIOD, 0, beat, 0, TIME_PERIODIC | TIME_KILL_SYNCHRONOUS);
    DWORD r = WaitForSingleObject(called, PATIENCE);
    UINT killed = timeKillEvent(id);
    int early = 0;
    for (int i = 0; i < BEATS; i++)
        early += at[i] < (i + 1) * PERIOD - 2;
    /* Without the missed ones the last would come 480 ms late. */
    printf("a long callback: wait %lu, kill %u, early calls %d, none lost %d\n", r, killed, early, at[BEATS - 1] < BEATS * PERIOD + 400);
}

int main(void)
{
    QueryPerformanceFrequency(&frequency);
    called = CreateEventA(NULL, FALSE, FALSE, NULL);
    begun = CreateEventA(NULL, FALSE, FALSE, NULL);
    go = CreateEventA(NULL, FALSE, FALSE, NULL);
    arguments();
    by_due_time();
    event_objects();
    from_callbacks();
    kills();
    missed();
    return 0;
}
