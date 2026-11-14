/* The DLL loader, with the helper DLLs of win/tests/c/helpers (built once
   with MSVC, next to this program): failed loads, forwarders, static TLS,
   LoadLibraryEx flags and search paths, and what ExitProcess does. The
   helpers print with WriteFile, so stdout is unbuffered here. No paths are
   printed. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static void loaded(const char *a, const char *b)
{
    printf("  still loaded: %s %s", a, GetModuleHandleA(a) ? "yes" : "no");
    if (b)
        printf(", %s %s", b, GetModuleHandleA(b) ? "yes" : "no");
    printf("\n");
}

static HMODULE load(const char *name)
{
    SetLastError(0xDEAD);
    HMODULE h = LoadLibraryA(name);
    printf("  LoadLibrary(%s): %s, error %lu\n", name, h ? "loaded" : "NULL", GetLastError());
    return h;
}

static void failed_loads(void)
{
    printf("== DllMain returns FALSE\n");
    load("ldrfail.dll");
    loaded("ldrfail.dll", "ldrdep.dll");
    printf("== again\n");
    load("ldrfail.dll");
    loaded("ldrfail.dll", "ldrdep.dll");

    printf("== a missing import\n");
    load("ldrbadimp.dll");
    loaded("ldrbadimp.dll", "ldrdep.dll");
    printf("== a missing DLL\n");
    load("ldrbaddll.dll");
    loaded("ldrbaddll.dll", "ldrdep.dll");

    printf("== the dependency on its own, freed\n");
    HMODULE h = load("ldrdep.dll");
    HMODULE h2 = load("ldrdep.dll");
    printf("  same handle: %d\n", h == h2);
    printf("  FreeLibrary: %d\n", FreeLibrary(h));
    loaded("ldrdep.dll", NULL);
    printf("  FreeLibrary: %d\n", FreeLibrary(h2));
    loaded("ldrdep.dll", NULL);

    printf("== kept loaded, then a failing DLL that imports it\n");
    h = load("ldrdep.dll");
    load("ldrfail.dll");
    loaded("ldrfail.dll", "ldrdep.dll");
    load("ldrbadimp.dll");
    loaded("ldrbadimp.dll", "ldrdep.dll");
    printf("  FreeLibrary: %d\n", FreeLibrary(h));
    loaded("ldrdep.dll", NULL);
}

static void forwarders(void)
{
    printf("== forwarders\n");
    HMODULE f = load("ldrfwd.dll");
    loaded("ldrfwdt.dll", NULL);
    int (*fn)(void) = (int (*)(void))GetProcAddress(f, "fwd_value");
    printf("  fwd_value: %d\n", fn ? fn() : -1);
    loaded("ldrfwdt.dll", NULL);
    fn = (int (*)(void))GetProcAddress(f, "fwd_value");
    printf("  fwd_value again: %d\n", fn ? fn() : -1);
    fn = (int (*)(void))GetProcAddress(f, "fwd_other");
    printf("  fwd_other (by ordinal): %d\n", fn ? fn() : -1);
    HMODULE t = GetModuleHandleA("ldrfwdt.dll");
    printf("  same function as the target's: %d\n", t && (FARPROC)fn == GetProcAddress(t, "target_value"));
    printf("  FreeLibrary(ldrfwd): %d\n", FreeLibrary(f));
    loaded("ldrfwd.dll", "ldrfwdt.dll");
}

/* Runs `name` (next to this program) with our standard handles. */
static void run_helper(const char *name)
{
    char path[MAX_PATH];
    DWORD n = GetModuleFileNameA(NULL, path, MAX_PATH);
    while (n > 0 && path[n - 1] != '\\')
        n--;
    strcpy(path + n, name);
    STARTUPINFOA si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
    si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(path, NULL, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        printf("  cannot start %s: error %lu\n", name, GetLastError());
        return;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("  %s exit code %lu\n", name, code);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
}

static int (*tls_get)(void);
static void (*tls_set)(int);
static HANDLE go, done;
static volatile int seen;

/* A thread that exists before ldrtls.dll is loaded: reads and sets its
   own TLS value whenever `go` is signalled, until told to stop (-1). */
static DWORD WINAPI early_thread(LPVOID p)
{
    (void)p;
    SetEvent(done); /* running its own code: its start-up is over */
    for (;;) {
        WaitForSingleObject(go, INFINITE);
        if (seen == -1)
            return 0;
        seen = tls_get();
        tls_set(99);
        SetEvent(done);
    }
}

static DWORD WINAPI late_thread(LPVOID p)
{
    (void)p;
    seen = tls_get();
    return 0;
}

static void ask_early(const char *what)
{
    SetEvent(go);
    WaitForSingleObject(done, INFINITE);
    printf("  %s: %d\n", what, seen);
}

static void static_tls(void)
{
    printf("== static TLS of a DLL loaded during start-up from a DllMain\n");
    run_helper("ldrstart.exe");

    printf("== static TLS of a DLL loaded later, in a thread that existed before\n");
    go = CreateEventA(NULL, FALSE, FALSE, NULL);
    done = CreateEventA(NULL, FALSE, FALSE, NULL);
    HANDLE early = CreateThread(NULL, 0, early_thread, NULL, 0, NULL);
    WaitForSingleObject(done, INFINITE);
    HMODULE h = load("ldrtls.dll");
    tls_get = (int (*)(void))GetProcAddress(h, "tls_get");
    tls_set = (void (*)(int))GetProcAddress(h, "tls_set");
    if (!tls_get || !tls_set) {
        printf("  no tls_get\n");
        return;
    }
    printf("  this thread: %d\n", tls_get());
    ask_early("the earlier thread");
    printf("  this thread after the other set its own: %d\n", tls_get());
    HANDLE late = CreateThread(NULL, 0, late_thread, NULL, 0, NULL);
    WaitForSingleObject(late, INFINITE);
    CloseHandle(late);
    printf("  a later thread: %d\n", seen);
    printf("  FreeLibrary: %d\n", FreeLibrary(h));
    loaded("ldrtls.dll", NULL);
    printf("== loaded again: every thread starts from the template\n");
    h = load("ldrtls.dll");
    tls_get = (int (*)(void))GetProcAddress(h, "tls_get");
    tls_set = (void (*)(int))GetProcAddress(h, "tls_set");
    printf("  this thread: %d\n", tls_get());
    ask_early("the earlier thread");
    seen = -1;
    SetEvent(go);
    WaitForSingleObject(early, INFINITE);
    CloseHandle(early);
    printf("  FreeLibrary: %d\n", FreeLibrary(h));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    failed_loads();
    forwarders();
    static_tls();

    printf("== ExitProcess with another thread running\n");
    HMODULE x = load("ldrexit.dll");
    LPTHREAD_START_ROUTINE spin = x ? (LPTHREAD_START_ROUTINE)GetProcAddress(x, "ldrexit_spin") : NULL;
    void (*watch)(HANDLE) = x ? (void (*)(HANDLE))GetProcAddress(x, "ldrexit_watch") : NULL;
    void (*wait_running)(void) = x ? (void (*)(void))GetProcAddress(x, "ldrexit_wait_running") : NULL;
    if (spin && watch && wait_running) {
        watch(CreateThread(NULL, 0, spin, NULL, 0, NULL));
        wait_running();
        printf("  the thread runs\n");
    }
    printf("== end of main\n");
    return 5;
}
