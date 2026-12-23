/* What the priority programs (threadprio.c, prioclass.c, avrt.c) share:
   the absolute base priorities from the process list, the native calls and
   rows of results. The priority a thread runs at is never printed: it moves
   with boosts. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef LONG(NTAPI *QUERY)(HANDLE, ULONG, PVOID, ULONG, PULONG);
typedef LONG(NTAPI *SET)(HANDLE, ULONG, PVOID, ULONG);
typedef LONG(NTAPI *LIST)(ULONG, PVOID, ULONG, PULONG);

static QUERY query_thread, query_process;
static SET set_thread, set_process;
static LIST query_system;
static unsigned char *list;
#define LIST_SIZE (8 << 20)

/* The parent's class must not matter: NORMAL to start with. */
static void start(void)
{
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    query_thread = (QUERY)(void *)GetProcAddress(ntdll, "NtQueryInformationThread");
    query_process = (QUERY)(void *)GetProcAddress(ntdll, "NtQueryInformationProcess");
    set_thread = (SET)(void *)GetProcAddress(ntdll, "NtSetInformationThread");
    set_process = (SET)(void *)GetProcAddress(ntdll, "NtSetInformationProcess");
    query_system = (LIST)(void *)GetProcAddress(ntdll, "NtQuerySystemInformation");
    list = malloc(LIST_SIZE);
    SetPriorityClass(GetCurrentProcess(), NORMAL_PRIORITY_CLASS);
}

static ULONG u32(const unsigned char *p, int at) { return *(const ULONG *)(p + at); }
static ULONGLONG u64(const unsigned char *p, int at) { return *(const ULONGLONG *)(p + at); }

/* The process's base priority and thread tid's, -1 if it is not there. */
static void bases(DWORD tid, int *process, int *thread)
{
    ULONG need;
    *process = *thread = -1;
    if (query_system(5, list, LIST_SIZE, &need) != 0)
        return;
    for (unsigned char *e = list;; e += u32(e, 0)) {
        if (u64(e, 0x50) == GetCurrentProcessId()) {
            *process = (int)u32(e, 0x48);
            for (ULONG i = 0; i < u32(e, 4); i++) {
                unsigned char *t = e + 0x100 + 0x50 * i;
                if (u64(t, 0x30) == tid)
                    *thread = (int)u32(t, 0x3C);
            }
            return;
        }
        if (u32(e, 0) == 0)
            return;
    }
}

/* ThreadBasicInformation's BasePriority. */
static int increment(HANDLE t)
{
    ULONG b[12] = {0};
    return query_thread(t, 0, b, sizeof b, NULL) == 0 ? (int)b[11] : 999;
}

/* ProcessBasicInformation's BasePriority. */
static int process_base(HANDLE p)
{
    ULONG b[12] = {0};
    return query_process(p, 0, b, sizeof b, NULL) == 0 ? (int)b[6] : 999;
}

/* Where thread t is: class, level, increment and absolute bases. */
static void where(HANDLE t)
{
    int process, thread;
    bases(GetThreadId(t), &process, &thread);
    int level = GetThreadPriority(t);
    printf("class %4lx, base %2d (list %2d); level %3d, increment %3d, base %2d\n", GetPriorityClass(GetCurrentProcess()), process_base(GetCurrentProcess()),
           process, level, increment(t), thread);
}

static HANDLE never;

static DWORD WINAPI waiter(LPVOID arg)
{
    (void)arg;
    return WaitForSingleObject(never, INFINITE);
}

/* A thread that waits until the program ends. */
static HANDLE waiting_thread(void)
{
    if (!never)
        never = CreateEventA(NULL, TRUE, FALSE, NULL);
    return CreateThread(NULL, 0, waiter, NULL, 0, NULL);
}
