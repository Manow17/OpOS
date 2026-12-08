/* A terminate handler that does not end the process itself: `terminate`
   calls it inside the equivalent of `__try { handler(); }
   __except (EXCEPTION_EXECUTE_HANDLER) {}` and then aborts. So an
   exception leaving the handler (a fault, or a C++ exception it throws)
   goes no further than `terminate`: the `__except` and `catch` blocks
   around the code that called `terminate` never see it. Each case runs in
   a child process (this program started again with the case's name); the
   parent prints how each ended. The handler is called once, and abort ends
   the process (UCRT: __fastfail, 0xC0000409).

   MSVC only (__try); /MD builds test OpOS's ucrtbase.dll, /MT carries its
   own runtime. */
// toolchains: mt md md3
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <exception>

static volatile int *nowhere;
static int calls;

static void faulting_handler()
{
    printf("  handler (call %d) writes through a null pointer\n", ++calls);
    *nowhere = 1;
}

static void throwing_handler()
{
    printf("  handler (call %d) throws\n", ++calls);
    throw 5;
}

static void returning_handler()
{
    printf("  handler (call %d) returns\n", ++calls);
}

static void violates() noexcept
{
    throw 1;
}

static int filter(unsigned code)
{
    printf("  outer __except saw %08x\n", code);
    return EXCEPTION_EXECUTE_HANDLER;
}

static void in_try()
{
    __try {
        violates();
    } __except (filter(GetExceptionCode())) {
        printf("  went on after the outer __except\n");
    }
}

static void in_catch()
{
    try {
        violates();
    } catch (...) {
        printf("  outer catch (...) took it\n");
    }
}

static void run_child(const char *self, const char *name)
{
    char cmd[MAX_PATH + 64];
    snprintf(cmd, sizeof cmd, "\"%s\" %s", self, name);
    STARTUPINFOA si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
    si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    PROCESS_INFORMATION pi;
    printf("== %s\n", name);
    if (!CreateProcessA(self, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        printf("CreateProcess failed: %lu\n", GetLastError());
        return;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    printf("exit code %08lx\n", code);
}

int main(int argc, char **argv)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc > 1) {
        if (strncmp(argv[1], "fault", 5) == 0)
            std::set_terminate(faulting_handler);
        else if (strncmp(argv[1], "throw", 5) == 0)
            std::set_terminate(throwing_handler);
        else
            std::set_terminate(returning_handler);
        if (strstr(argv[1], "-catch"))
            in_catch();
        else
            in_try();
        printf("  not reached\n");
        return 1;
    }
    char self[MAX_PATH];
    GetModuleFileNameA(NULL, self, MAX_PATH);
    run_child(self, "fault-try");
    run_child(self, "fault-catch");
    run_child(self, "throw-try");
    run_child(self, "throw-catch");
    run_child(self, "return-try");
    return 0;
}
