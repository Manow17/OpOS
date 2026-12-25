/* Fibers: switching, what each has of its own (parameter, stack, fiber-local
 * storage, floating-point control) and what is the thread's, and how they
 * end. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <float.h>
#include <stdio.h>
#include <string.h>
#include <xmmintrin.h>

static void *home;
static DWORD slot;

static void say(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    if (ok)
        printf("%s: ok\n", what);
    else
        printf("%s: error %lu\n", what, (unsigned long)e);
}

static void CALLBACK freed(void *value)
{
    printf("  callback: %d, a fiber %d\n", (int)(ULONG_PTR)value, IsThreadAFiber());
}

/* ------------------------------------------------------- ping-pong ---- */

struct player {
    void *fiber;
    int number;
    double sum;
};

static struct player players[3];

static void CALLBACK play(void *parameter)
{
    struct player *me = parameter;
    double step = me->number + 0.5, a = 1, b = 2, c = 3, d = 4;
    int i;

    for (i = 0; i < 1000; i++) {
        a += step;
        b += a * 0.25;
        c += b * 0.125;
        d += c - b;
        SwitchToFiber(players[(me->number + 1) % 3].fiber);
    }
    me->sum = a + b + c + d;
    SwitchToFiber(me->number == 2 ? home : players[me->number + 1].fiber);
}

static void ping_pong(void)
{
    double keep = 1.0, x = 0.1;
    int i;

    for (i = 0; i < 3; i++) {
        players[i].number = i;
        players[i].fiber = CreateFiber(0, play, &players[i]);
    }
    SwitchToFiber(players[0].fiber);
    keep += x;
    printf("sums: %.6g %.6g %.6g, own %.2f\n", players[0].sum, players[1].sum, players[2].sum, keep);
    for (i = 0; i < 3; i++)
        DeleteFiber(players[i].fiber);
}

/* ------------------------------------------------- what is its own ---- */

static int deep(int n)
{
    volatile char block[4000];
    memset((void *)block, n, sizeof block);
    return n == 0 ? block[7] : deep(n - 1) + (block[3999] == (char)n);
}

static void CALLBACK looks(void *parameter)
{
    DWORD error = GetLastError();
    ULONG_PTR low, high;
    char here;

    GetCurrentThreadStackLimits(&low, &high);
    printf("in: parameter %d %d, own stack %d\n", (int)(ULONG_PTR)parameter, GetFiberData() == parameter, (ULONG_PTR)&here > low && (ULONG_PTR)&here < high);
    printf("in: storage %d, last error %lu\n", (int)(ULONG_PTR)FlsGetValue(slot), (unsigned long)error);
    printf("in: mxcsr %x\n", _mm_getcsr() & 0xFFC0);
    printf("in: deep %d\n", deep(150));
    FlsSetValue(slot, (void *)22);
    _mm_setcsr(_mm_getcsr() | _MM_FLUSH_ZERO_ON);
    SetLastError(77);
    SwitchToFiber(home);
    printf("in: storage %d, mxcsr %x\n", (int)(ULONG_PTR)FlsGetValue(slot), _mm_getcsr() & 0xFFC0);
    SwitchToFiber(home);
    printf("not reached\n");
}

static void own(void)
{
    void *fiber = CreateFiber(0, looks, (void *)5);
    DWORD e;

    say("create", fiber != NULL);
    SetLastError(55);
    SwitchToFiber(fiber);
    e = GetLastError();
    printf("out: last error %lu, storage %d, mxcsr %x\n", (unsigned long)e, (int)(ULONG_PTR)FlsGetValue(slot), _mm_getcsr() & 0xFFC0);
    SwitchToFiber(fiber);
    printf("delete\n");
    DeleteFiber(fiber);

    fiber = CreateFiberEx(0x1000, 0x200000, FIBER_FLAG_FLOAT_SWITCH, looks, (void *)6);
    say("create, ex", fiber != NULL);
    SetLastError(56);
    SwitchToFiber(fiber);
    printf("out: mxcsr %x\n", _mm_getcsr() & 0xFFC0);
    DeleteFiber(fiber);
    SetLastError(1);
    fiber = CreateFiberEx(0, 0, 8, looks, NULL);
    say("flags 8", fiber != NULL);
}

/* -------------------------------------------------------- the ends ---- */

static void CALLBACK returns(void *parameter)
{
    FlsSetValue(slot, parameter);
    printf("returns\n");
}

static DWORD WINAPI runs_out(void *unused)
{
    void *fiber;
    (void)unused;
    ConvertThreadToFiber(NULL);
    fiber = CreateFiber(0, returns, (void *)33);
    SwitchToFiber(fiber);
    printf("not reached\n");
    return 9;
}

static DWORD WINAPI deletes_itself(void *unused)
{
    void *me = ConvertThreadToFiber(NULL);
    (void)unused;
    FlsSetValue(slot, (void *)44);
    DeleteFiber(me);
    printf("not reached\n");
    return 9;
}

/* A fiber made by one thread and run by another. */
static void CALLBACK wanders(void *parameter)
{
    void **back = parameter;
    printf("on another thread\n");
    SwitchToFiber(*back);
}

static void *wanderer, *other_home;

static DWORD WINAPI borrows(void *unused)
{
    (void)unused;
    other_home = ConvertThreadToFiber(NULL);
    SwitchToFiber(wanderer);
    say("back on it", ConvertFiberToThread());
    return 8;
}

static void in_thread(const char *what, LPTHREAD_START_ROUTINE start)
{
    HANDLE t = CreateThread(NULL, 0, start, NULL, 0, NULL);
    DWORD code = 99;

    printf("%s\n", what);
    fflush(stdout);
    WaitForSingleObject(t, INFINITE);
    GetExitCodeThread(t, &code);
    printf("code %lu\n", (unsigned long)code);
    CloseHandle(t);
}

int main(void)
{
    BOOL ok;
    void *again;

    slot = FlsAlloc(freed);
    FlsSetValue(slot, (void *)11);
    printf("a fiber: %d\n", IsThreadAFiber());
    ok = ConvertFiberToThread();
    say("to a thread", ok);
    home = ConvertThreadToFiber((void *)7);
    printf("a fiber: %d, itself %d, parameter %d\n", IsThreadAFiber(), GetCurrentFiber() == home, (int)(ULONG_PTR)GetFiberData());
    SetLastError(1);
    again = ConvertThreadToFiber((void *)8);
    say("once more", again != NULL);
    SetLastError(1);

    ping_pong();
    own();
    ok = ConvertFiberToThread();
    say("to a thread", ok);
    printf("a fiber: %d, storage %d\n", IsThreadAFiber(), (int)(ULONG_PTR)FlsGetValue(slot));
    SetLastError(1);
    again = ConvertThreadToFiberEx(NULL, 8);
    say("flags 8", again != NULL);

    in_thread("a fiber that returns", runs_out);
    in_thread("a fiber that deletes itself", deletes_itself);
    wanderer = CreateFiber(0, wanders, &other_home);
    in_thread("a fiber that wanders", borrows);
    DeleteFiber(wanderer);
    FlsSetValue(slot, NULL);
    return 0;
}
