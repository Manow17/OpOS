/* SetPriorityClass and GetPriorityClass: every class, several at once and
   none, background mode, the rights a handle needs, bad handles; the class
   a child process gets from CreateProcess's flags and from its parent, one
   changed from outside before it runs; the process's boost flag and its
   threads'; NtSetInformationProcess's classes behind them. The program
   starts itself with "child". */
#include "helpers/priority.h"

#define ME GetCurrentProcess()

static void set(DWORD class)
{
    SetLastError(0);
    BOOL ok = SetPriorityClass(ME, class);
    DWORD error = GetLastError();
    printf("SetPriorityClass(%lx): %d, error %lu, now %lx, base %d\n", class, ok, error, GetPriorityClass(ME), process_base(ME));
}

static void classes(void)
{
    static const DWORD all[] = {IDLE_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS};
    static const DWORD odd[] = {0, 1, 0x200, 0x10000, 0x300000, 0x21, 0x100020, 0x200080, 0xFFFFFFFF};
    for (int i = 0; i < 6; i++)
        set(all[i]);
    printf("two at once:\n");
    for (int i = 0; i < 6; i++)
        for (int k = i + 1; k < 6; k++)
            set(all[i] | all[k]);
    printf("others:\n");
    for (int i = 0; i < 9; i++) {
        SetPriorityClass(ME, NORMAL_PRIORITY_CLASS);
        set(odd[i]);
    }
    SetPriorityClass(ME, NORMAL_PRIORITY_CLASS);
    printf("background mode:\n");
    HANDLE t = waiting_thread();
    set(PROCESS_MODE_BACKGROUND_END);
    set(PROCESS_MODE_BACKGROUND_BEGIN);
    where(t);
    set(PROCESS_MODE_BACKGROUND_BEGIN);
    set(HIGH_PRIORITY_CLASS);
    set(NORMAL_PRIORITY_CLASS);
    set(PROCESS_MODE_BACKGROUND_END);
    where(t);
    set(PROCESS_MODE_BACKGROUND_END);
}

static void on(const char *what, HANDLE h)
{
    BOOL off = 77;
    SetLastError(0);
    BOOL ok = SetPriorityClass(h, NORMAL_PRIORITY_CLASS);
    DWORD e1 = GetLastError();
    SetLastError(0);
    DWORD class = GetPriorityClass(h), e2 = GetLastError();
    SetLastError(0);
    BOOL got = GetProcessPriorityBoost(h, &off);
    DWORD e3 = GetLastError();
    SetLastError(0);
    BOOL boost = SetProcessPriorityBoost(h, FALSE);
    DWORD e4 = GetLastError();
    printf("%s: set %d %lu, get %lx %lu, boost get %d %lu (%d), set %d %lu\n", what, ok, e1, class, e2, got, e3, off, boost, e4);
}

static void handles(void)
{
    static const struct {
        const char *name;
        DWORD access;
    } rights[] = {
        {"SET_INFORMATION", PROCESS_SET_INFORMATION}, {"QUERY_INFORMATION", PROCESS_QUERY_INFORMATION}, {"QUERY_LIMITED", PROCESS_QUERY_LIMITED_INFORMATION},
        {"SYNCHRONIZE", SYNCHRONIZE}, {"GENERIC_READ", GENERIC_READ}, {"GENERIC_EXECUTE", GENERIC_EXECUTE}, {"PROCESS_ALL_ACCESS", PROCESS_ALL_ACCESS},
    };
    HANDLE event = CreateEventA(NULL, FALSE, FALSE, NULL), bad = (HANDLE)(ULONG_PTR)0x7FF0;
    printf("handles:\n");
    for (int i = 0; i < 7; i++) {
        HANDLE h = OpenProcess(rights[i].access, FALSE, GetCurrentProcessId());
        on(rights[i].name, h);
        CloseHandle(h);
    }
    on("NULL", NULL);
    on("no handle", bad);
    on("an event", event);
    on("the thread", GetCurrentThread());
    SetLastError(0);
    BOOL ok = SetPriorityClass(bad, 3);
    printf("no handle, no class: %d, error %lu\n", ok, GetLastError());
    SetLastError(0);
    ok = SetPriorityClass(bad, PROCESS_MODE_BACKGROUND_BEGIN);
    printf("no handle, background: %d, error %lu\n", ok, GetLastError());
    CloseHandle(event);
}

/* Starts this program as "child" with `flags`. */
static HANDLE start_child(DWORD flags, HANDLE *thread)
{
    char path[MAX_PATH], cmd[MAX_PATH + 16];
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    GetModuleFileNameA(NULL, path, MAX_PATH);
    snprintf(cmd, sizeof cmd, "\"%s\" child", path);
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    fflush(stdout);
    if (!CreateProcessA(path, cmd, NULL, NULL, FALSE, flags, NULL, NULL, &si, &pi)) {
        printf("CreateProcess(%lx): error %lu\n", flags, GetLastError());
        return NULL;
    }
    if (thread)
        *thread = pi.hThread;
    else
        CloseHandle(pi.hThread);
    return pi.hProcess;
}

/* The child's exit code is what it found: base * 1000 + thread's base * 10
   + its boost flag. */
static int child(void)
{
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    int process, thread;
    BOOL off = FALSE;
    query_system = (LIST)(void *)GetProcAddress(ntdll, "NtQuerySystemInformation");
    list = malloc(LIST_SIZE);
    bases(GetCurrentThreadId(), &process, &thread);
    GetProcessPriorityBoost(ME, &off);
    return process * 1000 + thread * 10 + off;
}

static void finish(HANDLE process)
{
    DWORD code = 0;
    WaitForSingleObject(process, 30000);
    GetExitCodeProcess(process, &code);
    printf("child's base %lu, its thread's %lu, boost off %lu\n", code / 1000, code / 10 % 100, code % 10);
}

static void children(void)
{
    static const DWORD parents[] = {IDLE_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS};
    static const DWORD flags[] = {IDLE_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, REALTIME_PRIORITY_CLASS,
                                  NORMAL_PRIORITY_CLASS | HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS | BELOW_NORMAL_PRIORITY_CLASS, PROCESS_MODE_BACKGROUND_BEGIN};
    printf("children:\n");
    /* Neither the thread's level nor the boost flag is inherited. */
    SetThreadPriority(GetCurrentThread(), 1);
    SetProcessPriorityBoost(ME, TRUE);
    for (int i = 0; i < 5; i++) {
        SetPriorityClass(ME, parents[i]);
        HANDLE p = start_child(0, NULL);
        printf("parent %lx: %lx, ", parents[i], GetPriorityClass(p));
        finish(p);
        SetLastError(0);
        BOOL ok = SetPriorityClass(p, IDLE_PRIORITY_CLASS);
        DWORD error = GetLastError();
        printf("  after its end: set %d, error %lu, get %lx\n", ok, error, GetPriorityClass(p));
        CloseHandle(p);
    }
    SetPriorityClass(ME, IDLE_PRIORITY_CLASS);
    for (int i = 0; i < 9; i++) {
        HANDLE p = start_child(flags[i], NULL);
        printf("flags %lx: %lx, ", flags[i], GetPriorityClass(p));
        finish(p);
        CloseHandle(p);
    }
    SetPriorityClass(ME, NORMAL_PRIORITY_CLASS);
    SetProcessPriorityBoost(ME, FALSE);
    SetThreadPriority(GetCurrentThread(), 0);
    HANDLE thread, p = start_child(CREATE_SUSPENDED | IDLE_PRIORITY_CLASS, &thread);
    BOOL class = SetPriorityClass(p, ABOVE_NORMAL_PRIORITY_CLASS), level = SetThreadPriority(thread, -1);
    printf("changed while suspended: %d %d, now %lx and %d, ", class, level, GetPriorityClass(p), GetThreadPriority(thread));
    ResumeThread(thread);
    finish(p);
    CloseHandle(thread);
    CloseHandle(p);
}

static void flag(const char *what, HANDLE t)
{
    BOOL process = 77, thread = 77;
    GetProcessPriorityBoost(ME, &process);
    GetThreadPriorityBoost(t, &thread);
    printf("%s: process off %d, thread off %d\n", what, process, thread);
}

static void boosts(void)
{
    HANDLE t = waiting_thread();
    printf("the boost flags:\n");
    flag("at first", t);
    SetProcessPriorityBoost(ME, TRUE);
    flag("process off", t);
    flag("a new thread", waiting_thread());
    SetThreadPriorityBoost(t, FALSE);
    flag("thread on", t);
    SetThreadPriorityBoost(t, TRUE);
    SetProcessPriorityBoost(ME, FALSE);
    flag("process on", t);
    SetProcessPriorityBoost(ME, 2);
    flag("process 2", t);
    SetProcessPriorityBoost(ME, FALSE);
}

static void native(void)
{
    static const ULONG kinds[] = {5, 18, 22};
    HANDLE bad = (HANDLE)(ULONG_PTR)0x7FF0;
    DECLSPEC_ALIGN(8) unsigned char buffer[16];
    printf("NtSetInformationProcess:\n");
    for (int k = 0; k < 3; k++) {
        ULONG kind = kinds[k], good = kind == 18 ? 2 : 4;
        /* 8 as a base priority, NORMAL as a class, off as the flag. */
        unsigned char value[4] = {(unsigned char)(kind == 5 ? 8 : 0), (unsigned char)(kind == 18 ? 2 : 0), 0, 0};
        for (ULONG n = 0; n <= 8; n++) {
            memset(buffer, 0, sizeof buffer);
            memcpy(buffer, value, 4);
            printf("%s%lx", n ? " " : "  lengths: ", set_process(ME, kind, buffer, n));
        }
        memcpy(buffer, value, 4);
        LONG null = set_process(ME, kind, NULL, good), length = set_process(bad, kind, buffer, 3), handle = set_process(bad, kind, buffer, good);
        memcpy(buffer + 1, value, 4);
        LONG off = set_process(ME, kind, buffer + 1, good);
        printf("\n  class %lu: NULL %lx, at +1 %lx; no handle: length %lx, else %lx\n", kind, null, off, length, handle);
    }
    for (int class = 0; class <= 8; class++) {
        unsigned char value[2] = {1, (unsigned char)class}, got[2] = {9, 9};
        ULONG length = 99;
        LONG s = set_process(ME, 18, value, 2), q = query_process(ME, 18, got, 2, &length);
        printf("  class %d: %lx; %lx, %d %d, length %lu; %lx, base %d\n", class, s, q, got[0], got[1], length, GetPriorityClass(ME), process_base(ME));
    }
    /* A lower base priority than the class's; more needs a privilege. */
    static const ULONG bases_[] = {13, 14, 10, 12, 0x80000005, 0, 32, 31, 1};
    SetPriorityClass(ME, HIGH_PRIORITY_CLASS);
    HANDLE t = waiting_thread();
    for (int i = 0; i < 9; i++) {
        ULONG value = bases_[i];
        printf("  base priority %lx: %lx, ", value, set_process(ME, 5, &value, 4));
        where(t);
    }
    SetPriorityClass(ME, HIGH_PRIORITY_CLASS);
    where(t);
    /* Priorities stop at 1, and the level becomes what is left. */
    ULONG low = 2;
    SetPriorityClass(ME, NORMAL_PRIORITY_CLASS);
    SetThreadPriority(t, THREAD_PRIORITY_LOWEST);
    where(t);
    set_process(ME, 5, &low, 4);
    where(t);
    SetPriorityClass(ME, NORMAL_PRIORITY_CLASS);
    where(t);
    ULONG got = 77, length = 99;
    LONG s = query_process(ME, 22, &got, 4, &length);
    printf("NtQueryInformationProcess(22): %lx, %lu, length %lu;", s, got, length);
    printf(" 2 bytes %lx,", query_process(ME, 22, buffer, 2, NULL));
    printf(" at +1 %lx;", query_process(ME, 22, buffer + 1, 4, NULL));
    printf(" (18): 4 bytes %lx,", query_process(ME, 18, buffer, 4, NULL));
    printf(" at +1 %lx\n", query_process(ME, 18, buffer + 1, 2, NULL));
}

int main(int argc, char **argv)
{
    if (argc > 1 && strcmp(argv[1], "child") == 0)
        return child();
    start();
    classes();
    handles();
    children();
    boosts();
    native();
    return 0;
}
