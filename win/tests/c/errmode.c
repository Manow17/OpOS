/* SetErrorMode, GetErrorMode and the thread's own mode: which bits are kept,
   what a child is given, and the values the kernel and ntdll have. */
#include <windows.h>
#include <stdio.h>

typedef LONG(NTAPI *Query)(HANDLE, int, void *, ULONG, ULONG *);
typedef LONG(NTAPI *SetThread)(DWORD, DWORD *);
typedef DWORD(NTAPI *GetThread)(void);

static DWORD WINAPI other(void *unused)
{
    DWORD t = GetThreadErrorMode();
    UINT p = GetErrorMode();
    (void)unused;
    printf("a new thread: %lx, process %x\n", t, p);
    return 0;
}

static void process_mode(void)
{
    static const UINT modes[] = {0, 1, 2, 4, 8, 3, 0x8000, 0x8001, 0x8007, 0x10, 0x4000, 0x10000, 0xffffffff, 0};
    Query query = (Query)GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtQueryInformationProcess");
    int i;
    /* What the program was started with is the caller's business. */
    SetErrorMode(0);
    for (i = 0; i < (int)(sizeof modes / sizeof *modes); i++) {
        ULONG native = 99;
        UINT old, now;
        DWORD error;
        LONG s;
        SetLastError(0x1234);
        old = SetErrorMode(modes[i]);
        now = GetErrorMode();
        error = GetLastError();
        s = query(GetCurrentProcess(), 12, &native, sizeof native, NULL);
        printf("SetErrorMode(%x): %x, now %x, native %lx (%lx), error %lx\n", modes[i], old, now, native, s, error);
    }
}

static void thread_mode(void)
{
    static const DWORD modes[] = {0, 1, 2, 4, 3, 0x8000, 0x8003, 0x10, 0x8007, 1};
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    SetThread set = (SetThread)GetProcAddress(ntdll, "RtlSetThreadErrorMode");
    GetThread get = (GetThread)GetProcAddress(ntdll, "RtlGetThreadErrorMode");
    DWORD old, now, error;
    HANDLE h;
    LONG s;
    int i, ok;
    printf("at the start: %lx\n", GetThreadErrorMode());
    for (i = 0; i < (int)(sizeof modes / sizeof *modes); i++) {
        old = 0xdeadbeef;
        SetLastError(0x1234);
        ok = SetThreadErrorMode(modes[i], &old);
        error = GetLastError();
        now = GetThreadErrorMode();
        printf("SetThreadErrorMode(%lx): %d, old %lx, now %lx, ntdll's %lx, error %lx\n", modes[i], ok, old, now, get(), error);
    }
    ok = SetThreadErrorMode(0x8001, NULL);
    now = GetThreadErrorMode();
    printf("without old: %d, %lx, process %x\n", ok, now, GetErrorMode());
    h = CreateThread(NULL, 0, other, NULL, 0, NULL);
    WaitForSingleObject(h, INFINITE);
    CloseHandle(h);
    SetErrorMode(2);
    printf("after SetErrorMode: %lx\n", GetThreadErrorMode());
    old = 7;
    s = set(0x100, &old);
    printf("RtlSetThreadErrorMode(100): %lx, old %lx\n", s, old);
    s = set(0x70, &old);
    printf("RtlSetThreadErrorMode(70): %lx, old %lx\n", s, old);
}

static void child(const char *me, DWORD flags)
{
    STARTUPINFOA how = {sizeof how};
    PROCESS_INFORMATION p;
    char line[MAX_PATH + 8];
    DWORD code = 99;
    sprintf(line, "\"%s\" x", me);
    if (!CreateProcessA(me, line, NULL, NULL, FALSE, flags, NULL, NULL, &how, &p)) {
        printf("cannot start: %lu\n", GetLastError());
        return;
    }
    WaitForSingleObject(p.hProcess, 20000);
    GetExitCodeProcess(p.hProcess, &code);
    printf("a child with flags %lx: %lx\n", flags, code);
    CloseHandle(p.hThread);
    CloseHandle(p.hProcess);
}

int main(int argc, char **argv)
{
    char me[MAX_PATH];
    (void)argv;
    if (argc > 1)
        return (int)(GetErrorMode() | GetThreadErrorMode() << 16);
    process_mode();
    thread_mode();
    GetModuleFileNameA(NULL, me, sizeof me);
    SetErrorMode(0x8001);
    child(me, 0);
    child(me, CREATE_DEFAULT_ERROR_MODE);
    return 0;
}
