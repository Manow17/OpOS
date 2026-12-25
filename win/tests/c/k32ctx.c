/* GetThreadContext and SetThreadContext: which parts of a CONTEXT are filled
 * in, threads that run, are suspended, wait, have not started and have
 * ended, what may be set, and the errors. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define PATTERN 0xAAAAAAAAAAAAAAAAull

static volatile LONG64 turns;
static volatile LONG stop, there;
static CONTEXT c; /* (its type is aligned) */
static DWORD error;

static DWORD WINAPI busy(void *unused)
{
    (void)unused;
    while (!stop)
        turns++;
    return 5;
}

static DWORD WINAPI asleep(void *unused)
{
    (void)unused;
    Sleep(200);
    return 6;
}

static DWORD WINAPI gives_back(void *value)
{
    return (DWORD)(ULONG_PTR)value;
}

static void elsewhere(void)
{
    InterlockedIncrement(&there);
    ExitThread(77);
}

static int get(HANDLE t, DWORD flags)
{
    BOOL ok;
    c.ContextFlags = flags;
    SetLastError(0);
    ok = GetThreadContext(t, &c);
    error = GetLastError();
    return ok;
}

static int set(HANDLE t, DWORD flags)
{
    BOOL ok;
    c.ContextFlags = flags;
    SetLastError(0);
    ok = SetThreadContext(t, &c);
    error = GetLastError();
    return ok;
}

/* Sends a thread, whose control registers are in `c`, to `elsewhere`. */
static void divert(void)
{
    c.Rsp = ((c.Rsp - 1024) & ~(DWORD64)15) - 8;
    c.Rip = (DWORD64)(ULONG_PTR)elsewhere;
}

static DWORD ended(HANDLE t)
{
    DWORD code = 0;
    WaitForSingleObject(t, INFINITE);
    GetExitCodeThread(t, &code);
    CloseHandle(t);
    return code;
}

static int in_module(DWORD64 at, const char *name)
{
    HMODULE m = NULL;
    GetModuleHandleExA(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, (const char *)(ULONG_PTR)at, &m);
    return m == GetModuleHandleA(name);
}

static void parts(HANDLE t, DWORD flags)
{
    int ok;
    memset(&c, 0xAA, sizeof c);
    ok = get(t, flags);
    printf("parts %lx: %d %lx", flags, ok, c.ContextFlags);
    printf(" Rip %d Rsp %d EFlags %d SegCs %d SegSs %d", c.Rip != PATTERN, c.Rsp != PATTERN, c.EFlags != 0xAAAAAAAA, c.SegCs != 0xAAAA, c.SegSs != 0xAAAA);
    printf(" Rax %d Rbp %d R15 %d SegDs %d", c.Rax != PATTERN, c.Rbp != PATTERN, c.R15 != PATTERN, c.SegDs != 0xAAAA);
    printf(" MxCsr %d FltSave %d Dr7 %d P1Home %d\n", c.MxCsr != 0xAAAAAAAA, c.FltSave.MxCsr != 0xAAAAAAAA, c.Dr7 != PATTERN, c.P1Home != PATTERN);
}

static DWORD WINAPI diverts_itself(void *unused)
{
    (void)unused;
    get(GetCurrentThread(), CONTEXT_CONTROL);
    divert();
    set(GetCurrentThread(), CONTEXT_CONTROL);
    return 1;
}

int main(void)
{
    HANDLE t, weak;
    DWORD id = 0, code, i;
    DWORD64 rip, rsp;
    LONG64 before;
    STARTUPINFOA start;
    PROCESS_INFORMATION child;
    char self[MAX_PATH], line[MAX_PATH + 16];

    if (strstr(GetCommandLineA(), " child"))
        return 9;

    /* Running. */
    t = CreateThread(NULL, 0, busy, NULL, 0, &id);
    while (turns == 0)
        Sleep(1);
    i = get(t, CONTEXT_FULL);
    printf("running: %lu, in the program %d\n", i, in_module(c.Rip, NULL));
    before = turns;
    Sleep(50);
    printf("runs on: %d\n", turns != before);

    /* Suspended. */
    SuspendThread(t);
    parts(t, CONTEXT_CONTROL);
    parts(t, CONTEXT_INTEGER);
    parts(t, CONTEXT_SEGMENTS);
    parts(t, CONTEXT_FLOATING_POINT);
    parts(t, CONTEXT_DEBUG_REGISTERS);
    parts(t, CONTEXT_FULL);
    parts(t, CONTEXT_CONTROL & 0xFF);
    parts(t, 0);
    i = get(t, CONTEXT_FULL | 0x40000000);
    printf("what it was doing: %lu %lx\n", i, c.ContextFlags);
    before = turns;
    Sleep(50);
    printf("stands still: %d\n", turns == before);

    /* What is set is read back. */
    get(t, CONTEXT_FULL);
    rip = c.Rip;
    rsp = c.Rsp;
    c.Rax = 0x111;
    c.Rcx = 0x222;
    c.R11 = 0x333;
    c.EFlags = 0xFFFFFFFF & ~0x100u;
    c.MxCsr = 0xFFFFFFFF;
    c.FltSave.XmmRegisters[9].Low = 0x444;
    i = set(t, CONTEXT_FULL);
    memset(&c, 0, sizeof c);
    get(t, CONTEXT_FULL);
    printf("set: %lu, %llx %llx %llx, xmm9 %llx\n", i, (unsigned long long)c.Rax, (unsigned long long)c.Rcx, (unsigned long long)c.R11, (unsigned long long)c.FltSave.XmmRegisters[9].Low);
    printf("the rest: %d %d, flags %lx, MxCsr %d\n", c.Rip == rip, c.Rsp == rsp, c.EFlags & 0x7ED5, c.MxCsr == (0xFFFFFFFF & c.FltSave.MxCsr_Mask));
    c.EFlags = 0;
    set(t, CONTEXT_CONTROL);
    get(t, CONTEXT_CONTROL);
    printf("no flags: interrupts %d\n", (c.EFlags & 0x200) != 0);
    c.MxCsr = 0x1F80;
    c.FltSave.MxCsr = 0x9FC0;
    set(t, CONTEXT_FLOATING_POINT);
    get(t, CONTEXT_FLOATING_POINT);
    printf("two MxCsr: %lx %lx\n", c.MxCsr, c.FltSave.MxCsr);

    /* Errors. */
    c.ContextFlags = CONTEXT_FULL;
    SetLastError(0);
    i = GetThreadContext(t, (CONTEXT *)((char *)&c + 8));
    code = GetLastError();
    printf("misaligned: %lu %lu\n", i, code);
    SetLastError(0);
    i = GetThreadContext(t, NULL);
    code = GetLastError();
    printf("none: %lu %lu\n", i, code);
    i = get(t, CONTEXT_AMD64 | 0x40);
    printf("extended state: %lu %lu\n", i, error);
    i = get((HANDLE)0x1234, CONTEXT_FULL);
    printf("no handle: %lu %lu\n", i, error);
    i = get(GetCurrentProcess(), CONTEXT_FULL);
    printf("a process: %lu %lu\n", i, error);
    weak = OpenThread(THREAD_GET_CONTEXT, FALSE, id);
    i = get(weak, CONTEXT_CONTROL);
    printf("right to get: %lu %lu", i, error);
    i = set(weak, CONTEXT_CONTROL);
    printf(", set %lu %lu\n", i, error);
    CloseHandle(weak);
    weak = OpenThread(THREAD_SET_CONTEXT, FALSE, id);
    i = set(weak, CONTEXT_CONTROL);
    printf("right to set: %lu %lu", i, error);
    i = get(weak, CONTEXT_CONTROL);
    printf(", get %lu %lu\n", i, error);
    CloseHandle(weak);

    /* It goes on elsewhere. */
    ResumeThread(t);
    get(t, CONTEXT_CONTROL);
    divert();
    c.EFlags = 0x202;
    i = set(t, CONTEXT_CONTROL);
    WaitForSingleObject(t, INFINITE);
    code = get(t, CONTEXT_FULL);
    printf("diverted: %lu, there %ld; ended: %lu %lu", i, there, code, error);
    code = set(t, CONTEXT_FULL);
    printf(", set %lu %lu", code, error);
    code = ended(t);
    printf(", code %lu\n", code);

    /* In a wait. */
    t = CreateThread(NULL, 0, asleep, NULL, 0, NULL);
    Sleep(50);
    SuspendThread(t);
    i = get(t, CONTEXT_FULL | 0x40000000);
    printf("asleep: %lu %lx, in ntdll %d\n", i, c.ContextFlags, in_module(c.Rip, "ntdll"));
    divert();
    set(t, CONTEXT_CONTROL);
    ResumeThread(t);
    code = ended(t);
    printf("diverted: %lu, there %ld\n", code, there);

    /* Not started yet: its start and its parameter are there. */
    t = CreateThread(NULL, 0, gives_back, (void *)3, CREATE_SUSPENDED, NULL);
    i = get(t, CONTEXT_FULL);
    printf("not started: %lu, Rcx %d, Rdx %llu\n", i, c.Rcx == (DWORD64)(ULONG_PTR)gives_back, (unsigned long long)c.Rdx);
    c.Rdx = 4;
    set(t, CONTEXT_INTEGER);
    ResumeThread(t);
    printf("another parameter: %lu\n", ended(t));

    /* Itself. */
    t = CreateThread(NULL, 0, diverts_itself, NULL, 0, NULL);
    code = ended(t);
    printf("itself: %lu, there %ld\n", code, there);

    /* Another process. */
    memset(&start, 0, sizeof start);
    start.cb = sizeof start;
    GetModuleFileNameA(NULL, self, MAX_PATH);
    snprintf(line, sizeof line, "\"%s\" child", self);
    CreateProcessA(NULL, line, NULL, NULL, FALSE, CREATE_SUSPENDED, NULL, NULL, &start, &child);
    i = get(child.hThread, CONTEXT_FULL);
    printf("child: %lu", i);
    i = set(child.hThread, CONTEXT_FULL);
    printf(" %lu", i);
    ResumeThread(child.hThread);
    WaitForSingleObject(child.hProcess, INFINITE);
    GetExitCodeProcess(child.hProcess, &code);
    printf(", ends with %lu\n", code);
    CloseHandle(child.hThread);
    CloseHandle(child.hProcess);
    return 0;
}
