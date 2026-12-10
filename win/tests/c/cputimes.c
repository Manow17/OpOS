/* Processor time: GetThreadTimes, GetProcessTimes and GetSystemTimes as a
   thread computes in user mode, makes system calls and sleeps; creation
   and exit times of threads and processes; the times the process list
   reports. Windows counts these times in clock ticks (15.625 ms) and
   OpOS exactly, so only relations are printed, with wide margins. The
   spinning loops look at the clock rarely (GetTickCount is a system call
   in OpOS), so that they stay in user mode. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef LONG(NTAPI *QSI)(ULONG, PVOID, ULONG, PULONG);

static volatile unsigned long long sink;

static ULONGLONG ft(FILETIME f) { return ((ULONGLONG)f.dwHighDateTime << 32) | f.dwLowDateTime; }

static void thread_times(HANDLE t, ULONGLONG *k, ULONGLONG *u)
{
    FILETIME c, x, kk, uu;
    GetThreadTimes(t, &c, &x, &kk, &uu);
    *k = ft(kk);
    *u = ft(uu);
}

/* Computes for `ms` milliseconds of wall time. */
static void spin(DWORD ms)
{
    DWORD t0 = GetTickCount();
    do {
        for (int i = 0; i < 200000; i++)
            sink += i ^ (sink >> 3);
    } while (GetTickCount() - t0 < ms);
}

static DWORD WINAPI spinner(LPVOID arg)
{
    spin((DWORD)(ULONG_PTR)arg);
    return 0;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    HANDLE me = GetCurrentThread();
    FILETIME pc, px, pk, pu, tc, tx, tk, tu;
    GetProcessTimes(GetCurrentProcess(), &pc, &px, &pk, &pu);
    GetThreadTimes(me, &tc, &tx, &tk, &tu);
    /* Read after the creation time, with a second's slack: Windows's
       GetSystemTimeAsFileTime is as of the last clock tick and can be
       behind a creation time taken from the precise clock. */
    FILETIME now_ft;
    GetSystemTimeAsFileTime(&now_ft);
    ULONGLONG now = ft(now_ft) + 10000000ULL;
    printf("process created in the last minute: %d, not in the future: %d, exit time 0: %d\n", now - ft(pc) < 600000000ULL, ft(pc) <= now, ft(px) == 0);
    printf("thread created after the process: %d, exit time 0: %d\n", ft(tc) >= ft(pc), ft(tx) == 0);

    /* Computing: user time grows by most of the wall time, kernel time
       hardly. */
    ULONGLONG k0, u0, k1, u1;
    thread_times(me, &k0, &u0);
    spin(400);
    thread_times(me, &k1, &u1);
    ULONGLONG du = u1 - u0, dk = k1 - k0;
    printf("computing 400 ms: user time grew at least 250 ms %d, at most 600 ms %d, kernel time grew less than 100 ms %d\n", du >= 2500000, du <= 6000000, dk < 1000000);

    /* System calls: kernel time grows more than user time. */
    DWORD t0 = GetTickCount();
    while (GetTickCount() - t0 < 400) {
        for (int i = 0; i < 20; i++) {
            HANDLE e = CreateEventA(NULL, FALSE, FALSE, NULL);
            SetEvent(e);
            WaitForSingleObject(e, 0);
            CloseHandle(e);
        }
    }
    ULONGLONG k2, u2;
    thread_times(me, &k2, &u2);
    printf("system calls for 400 ms: kernel time grew more than user time %d, by at least 100 ms %d\n", k2 - k1 > u2 - u1, k2 - k1 >= 1000000);

    /* Sleeping: neither grows much; the processors' idle time does. */
    FILETIME si0, sk0, su0, si1, sk1, su1;
    GetSystemTimes(&si0, &sk0, &su0);
    Sleep(300);
    ULONGLONG k3, u3;
    thread_times(me, &k3, &u3);
    GetSystemTimes(&si1, &sk1, &su1);
    printf("sleeping 300 ms: thread time grew less than 50 ms %d\n", (k3 - k2) + (u3 - u2) < 500000);
    printf("system times: kernel includes idle %d, idle grew %d, kernel grew at least as much as idle %d, user did not shrink %d\n", ft(sk1) >= ft(si1), ft(si1) > ft(si0),
           ft(sk1) - ft(sk0) >= ft(si1) - ft(si0), ft(su1) >= ft(su0));
    BOOL r = GetSystemTimes(NULL, NULL, NULL);
    printf("GetSystemTimes with no pointers: %d\n", r);

    /* Another thread computes: the process's user time is at least its
       threads'. */
    HANDLE t = CreateThread(NULL, 0, spinner, (LPVOID)(ULONG_PTR)300, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    FILETIME oc, ox, ok, ou;
    GetThreadTimes(t, &oc, &ox, &ok, &ou);
    printf("ended thread: user time at least 150 ms %d, exit time set %d, after its creation %d, created after this thread %d\n", ft(ou) >= 1500000, ft(ox) != 0, ft(ox) >= ft(oc), ft(oc) >= ft(tc));
    CloseHandle(t);
    ULONGLONG k4, u4;
    thread_times(me, &k4, &u4);
    GetProcessTimes(GetCurrentProcess(), &pc, &px, &pk, &pu);
    printf("process user time covers both threads: %d, kernel time this thread's: %d\n", ft(pu) >= u4 + ft(ou), ft(pk) >= k4);

    /* The process list says as much. */
    QSI qsi = (QSI)(void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtQuerySystemInformation");
    unsigned char *b = (unsigned char *)VirtualAlloc(NULL, 4 << 20, MEM_COMMIT, PAGE_READWRITE);
    ULONG need;
    qsi(5, b, 4 << 20, &need);
    unsigned char *e = b;
    for (;;) {
        if (*(ULONGLONG *)(e + 0x50) == GetCurrentProcessId())
            break;
        if (!*(ULONG *)e) {
            e = NULL;
            break;
        }
        e += *(ULONG *)e;
    }
    if (e) {
        ULONGLONG lu = *(ULONGLONG *)(e + 0x28), lk = *(ULONGLONG *)(e + 0x30);
        unsigned char *th = e + 0x100;
        printf("process list: user time at least GetProcessTimes' %d, kernel time too %d, creation time the same %d, thread's user time at least ours %d, cycles counted %d\n", lu >= ft(pu), lk >= ft(pk),
               *(ULONGLONG *)(e + 0x20) == ft(pc), *(ULONGLONG *)(th + 8) >= u4, *(ULONGLONG *)(e + 0x18) > 0);
    } else {
        printf("process list: this process is missing\n");
    }
    return 0;
}
