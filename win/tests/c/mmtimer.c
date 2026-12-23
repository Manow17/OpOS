/* The multimedia clock and timers without their callbacks' finer points
   (those are in mmtimerev.c): timeGetDevCaps and timeGetSystemTime with
   every size; timeBeginPeriod and timeEndPeriod, which count the requests
   for each period below 16 ms; timeGetTime beside GetTickCount; the
   arguments of timeSetEvent (delays, flags, the 16 events at most), its
   ids, and timeKillEvent. At the end OPOS-METRIC mm_timer: the intervals
   of a 1 ms periodic timer over a second. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* ----------------------------------------------- structures and sizes */

/* Which bytes of a buffer filled with 0xCC a call wrote. */
static void written(const unsigned char *b, int n)
{
    int from = -1;
    for (int i = 0; i <= n; i++) {
        int changed = i < n && b[i] != 0xCC;
        if (changed && from < 0)
            from = i;
        if (!changed && from >= 0) {
            printf(" wrote %d to %d", from, i - 1);
            from = -1;
        }
    }
}

static void structures(void)
{
    printf("sizes: TIMECAPS %d, MMTIME %d, its union at %d\n", (int)sizeof(TIMECAPS), (int)sizeof(MMTIME), (int)offsetof(MMTIME, u));
    for (UINT size = 0; size <= 16; size++) {
        union {
            TIMECAPS caps;
            unsigned char bytes[32];
        } u;
        memset(&u, 0xCC, sizeof u);
        UINT r = timeGetDevCaps(&u.caps, size);
        printf("timeGetDevCaps, %2u bytes: %u", size, r);
        if (r == 0)
            printf(" (%u to %u ms)", u.caps.wPeriodMin, u.caps.wPeriodMax);
        written(u.bytes + sizeof(TIMECAPS), 32 - (int)sizeof(TIMECAPS));
        printf("\n");
    }
    printf("timeGetDevCaps(NULL): %u, %u\n", timeGetDevCaps(NULL, sizeof(TIMECAPS)), timeGetDevCaps(NULL, 0));
    for (UINT size = 0; size <= 16; size++) {
        union {
            MMTIME time;
            unsigned char bytes[32];
        } u;
        memset(&u, 0xCC, sizeof u);
        UINT r = timeGetSystemTime(&u.time, size);
        printf("timeGetSystemTime, %2u bytes: %u", size, r);
        if (r == 0)
            printf(" (type %u)", u.time.wType);
        written(u.bytes + 8, 24);
        printf("\n");
    }
    printf("timeGetSystemTime(NULL): %u, %u\n", timeGetSystemTime(NULL, sizeof(MMTIME)), timeGetSystemTime(NULL, 0));
}

/* ------------------------------------------------------------- periods */

static void periods(void)
{
    static const UINT list[] = {0, 1, 2, 7, 10, 14, 15, 16, 17, 100, 1000, 1000000, 1000001, 0xFFFFFFFF};
    for (int i = 0; i < (int)(sizeof list / sizeof list[0]); i++) {
        UINT p = list[i];
        UINT e0 = timeEndPeriod(p), b1 = timeBeginPeriod(p), b2 = timeBeginPeriod(p);
        UINT e1 = timeEndPeriod(p), e2 = timeEndPeriod(p), e3 = timeEndPeriod(p);
        printf("period %u: end %u, begin %u %u, end %u %u %u\n", p, e0, b1, b2, e1, e2, e3);
    }
    int begun = 0, ended = 0;
    while (begun < 70000 && timeBeginPeriod(5) == 0)
        begun++;
    while (ended < 70000 && timeEndPeriod(5) == 0)
        ended++;
    printf("period 5: begun %d times, ended %d times\n", begun, ended);
}

/* --------------------------------------------------------------- clock */

static void clocks(void)
{
    int back = 0, apart = 0;
    DWORD first = timeGetTime(), last = first;
    for (int i = 0; i < 200000; i++) {
        DWORD t = timeGetTime();
        if ((int)(t - last) < 0)
            back++;
        last = t;
    }
    for (int i = 0; i < 100; i++) {
        /* GetTickCount moves in steps of up to 16 ms on Windows. */
        DWORD a = GetTickCount(), t = timeGetTime(), b = GetTickCount();
        if ((int)(t - a) < -40 || (int)(t - b) > 40)
            apart++;
    }
    MMTIME m;
    DWORD a = timeGetTime();
    timeGetSystemTime(&m, sizeof m);
    DWORD b = timeGetTime();
    printf("timeGetTime went back %d times, was not GetTickCount's %d times\n", back, apart);
    printf("timeGetSystemTime is between two of timeGetTime: %d\n", (int)(m.u.ms - a) >= 0 && (int)(b - m.u.ms) >= 0);
    a = timeGetTime();
    Sleep(100);
    b = timeGetTime();
    printf("Sleep(100) took 98 ms to 1 s: %d\n", b - a >= 98 && b - a < 1000);
}

/* ----------------------------------------------------- timeSetEvent */

static volatile LONG calls;

static void CALLBACK count(UINT id, UINT m, DWORD_PTR user, DWORD_PTR r1, DWORD_PTR r2)
{
    (void)id, (void)m, (void)user, (void)r1, (void)r2;
    InterlockedIncrement(&calls);
}

static void arguments(void)
{
    static const UINT delays[] = {0, 1000, 999999, 1000000, 1000001, 0x7FFFFFFF, 0xFFFFFFFF};
    for (int i = 0; i < (int)(sizeof delays / sizeof delays[0]); i++)
        for (UINT flags = TIME_ONESHOT; flags <= TIME_PERIODIC; flags++) {
            UINT id = timeSetEvent(delays[i], 0, count, 0, flags);
            UINT k1 = timeKillEvent(id), k2 = timeKillEvent(id);
            printf("delay %u, flags %u: set %d, killed %u, again %u\n", delays[i], flags, id != 0, k1, k2);
        }
    static const UINT resolutions[] = {0, 1, 1000, 1000000, 1000001, 0xFFFFFFFF};
    for (int i = 0; i < (int)(sizeof resolutions / sizeof resolutions[0]); i++) {
        UINT id = timeSetEvent(1000, resolutions[i], count, 0, TIME_ONESHOT);
        UINT k = timeKillEvent(id);
        printf("resolution %u: set %d, killed %u\n", resolutions[i], id != 0, k);
    }
    printf("flags accepted:");
    for (UINT flags = 0; flags < 0x400; flags++) {
        UINT id = timeSetEvent(100000, 0, NULL, 0, flags);
        if (id)
            printf(" %x", flags);
        timeKillEvent(id);
    }
    printf("\nof the higher bits:");
    for (int bit = 10; bit < 32; bit++) {
        UINT id = timeSetEvent(100000, 0, NULL, 0, 1u << bit);
        if (id)
            printf(" %d", bit);
        timeKillEvent(id);
    }
    printf("\nkill of no event:");
    static const UINT none[] = {1, 15, 16, 12345678, 0x80000000, 0xFFFFFFFF};
    for (int i = 0; i < (int)(sizeof none / sizeof none[0]); i++)
        printf(" %u", timeKillEvent(none[i]));
    printf("\ncalls: %ld\n", calls);
}

static void ids(void)
{
    UINT set[20], n = 0, same = 0, reused = 0;
    while (n < 20 && (set[n] = timeSetEvent(100000, 0, count, 0, n % 2)) != 0)
        n++;
    for (UINT i = 0; i < n; i++)
        for (UINT j = 0; j < i; j++)
            same += set[i] == set[j];
    printf("events at a time: %u, equal ids: %u\n", n, same);
    if (n == 0)
        return;
    UINT killed = timeKillEvent(set[3]);
    UINT id = timeSetEvent(100000, 0, count, 0, TIME_ONESHOT), more = timeSetEvent(100000, 0, count, 0, TIME_ONESHOT);
    printf("one killed: %u, another set: %d, one more: %d, the same id: %d\n", killed, id != 0, more != 0, id == set[3]);
    set[3] = id;
    int failed = 0;
    for (UINT i = 0; i < n; i++)
        failed += timeKillEvent(set[i]) != 0;
    printf("kills that failed: %d\n", failed);
    UINT last = 0;
    for (int i = 0; i < 1000; i++) {
        id = timeSetEvent(100000, 0, count, 0, TIME_ONESHOT);
        reused += id == 0 || id == last;
        last = id;
        timeKillEvent(id);
    }
    printf("ids used twice running or 0: %u\n", reused);
}

/* -------------------------------------------------------------- metric */

#define BEATS 1001

static LARGE_INTEGER beat[BEATS];
static volatile LONG beats;
static HANDLE enough;

static void CALLBACK on_beat(UINT id, UINT m, DWORD_PTR user, DWORD_PTR r1, DWORD_PTR r2)
{
    (void)id, (void)m, (void)user, (void)r1, (void)r2;
    LONG i = beats;
    if (i < BEATS)
        QueryPerformanceCounter(&beat[i]);
    beats = i + 1;
    if (i == BEATS - 1)
        SetEvent(enough);
}

static int by_size(const void *a, const void *b)
{
    double x = *(const double *)a, y = *(const double *)b;
    return (x > y) - (x < y);
}

static void intervals(void)
{
    static double us[BEATS - 1];
    LARGE_INTEGER f, start;
    QueryPerformanceFrequency(&f);
    enough = CreateEventA(NULL, TRUE, FALSE, NULL);
    timeBeginPeriod(1);
    QueryPerformanceCounter(&start);
    UINT id = timeSetEvent(1, 0, on_beat, 0, TIME_PERIODIC | TIME_KILL_SYNCHRONOUS);
    DWORD r = WaitForSingleObject(enough, 5000);
    UINT killed = timeKillEvent(id);
    timeEndPeriod(1);
    LONG at_kill = beats;
    Sleep(20);
    printf("1 ms timer: %d beats came %d, killed %u, silent after it %d\n", BEATS, r == WAIT_OBJECT_0, killed, beats == at_kill);
    CloseHandle(enough);
    if (r != WAIT_OBJECT_0)
        return;
    double sum = 0, total = (double)(beat[BEATS - 1].QuadPart - start.QuadPart) * 1e3 / (double)f.QuadPart;
    for (int i = 0; i < BEATS - 1; i++) {
        us[i] = (double)(beat[i + 1].QuadPart - beat[i].QuadPart) * 1e6 / (double)f.QuadPart;
        sum += us[i];
    }
    printf("they took a second: %d\n", total > BEATS - 5 && total < 2.0 * BEATS);
    qsort(us, BEATS - 1, sizeof us[0], by_size);
    printf("OPOS-METRIC mm_timer count=%d mean_us=%.1f p50_us=%.1f p99_us=%.1f max_us=%.1f\n", BEATS - 1, sum / (BEATS - 1),
           us[(BEATS - 1) / 2], us[(BEATS - 1) * 99 / 100], us[BEATS - 2]);
}

int main(void)
{
    structures();
    periods();
    clocks();
    arguments();
    ids();
    intervals();
    return 0;
}
