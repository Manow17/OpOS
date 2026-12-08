/* Exceptions whose frames cannot be searched or unwound normally, each in
   a child process (this program started again with the case's name):

   stack:  RaiseException on a stack outside the thread's limits (a heap
           block). The vectored handler sees it; the frame search stops at
           the first frame (EXCEPTION_STACK_INVALID). The top-level filter
           is not called (Windows calls it from the thread's first frame,
           which the search never reaches), no __finally runs, and the
           process ends with the exception's code.
   target: RtlUnwind to a target frame 8 bytes above a real one: the unwind
           passes it and raises STATUS_BAD_STACK (0xC0000028),
           noncontinuable.
   beyond: RtlUnwind to a target frame above every frame (just below the
           stack's base): the unwind reaches the end of the stack and
           raises STATUS_BAD_FUNCTION_TABLE (0xC00000FF), as an exit
           unwind does.

   The parent prints each child's exit code. Only codes and flags are
   printed, never addresses.

   MSVC only: MinGW's C compiler has no __try. */
// toolchains: mt md
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define NOINLINE __declspec(noinline)

static LONG CALLBACK vectored(EXCEPTION_POINTERS *p)
{
    printf("vectored handler: code %08lx flags %lx\n", p->ExceptionRecord->ExceptionCode, p->ExceptionRecord->ExceptionFlags);
    return EXCEPTION_CONTINUE_SEARCH;
}

/* ------------------------------------------------------------ bad stack -- */

static LONG WINAPI top_filter(EXCEPTION_POINTERS *p)
{
    printf("top-level filter: code %08lx flags %lx\n", p->ExceptionRecord->ExceptionCode, p->ExceptionRecord->ExceptionFlags);
    return EXCEPTION_CONTINUE_SEARCH;
}

NOINLINE static void on_heap(void)
{
    __try {
        RaiseException(0xE0000002, 0, 0, NULL);
    } __finally {
        printf("__finally ran (abnormal %d)\n", AbnormalTermination());
    }
    printf("RaiseException returned\n");
    ExitProcess(1);
}

static void bad_stack(void)
{
    static __declspec(align(16)) CONTEXT c;
    unsigned char *stack = (unsigned char *)malloc(1 << 20);
    SetUnhandledExceptionFilter(top_filter);
    AddVectoredExceptionHandler(1, vectored);
    RtlCaptureContext(&c);
    /* on_heap runs as if called with this stack: a return address of 0
       on top. */
    ULONG64 top = ((ULONG64)(stack + (1 << 20) - 0x100)) & ~15ull;
    *(ULONG64 *)(top - 8) = 0;
    c.Rsp = top - 8;
    c.Rip = (ULONG64)on_heap;
    RtlRestoreContext(&c, NULL);
}

/* ---------------------------------------------------------- bad target -- */

static volatile LONG first_seen;

static LONG CALLBACK first_exception(EXCEPTION_POINTERS *p)
{
    if (InterlockedExchange(&first_seen, 1) == 0) {
        printf("first exception: code %08lx flags %lx\n", p->ExceptionRecord->ExceptionCode, p->ExceptionRecord->ExceptionFlags);
        ExitProcess(3);
    }
    return EXCEPTION_CONTINUE_SEARCH;
}

NOINLINE static void unwind_to(ULONG64 target)
{
    RtlUnwind((PVOID)target, NULL, NULL, 0);
}

/* The establisher frame of the caller's frame. */
NOINLINE static ULONG64 caller_frame(void)
{
    CONTEXT c;
    DWORD64 base, frame;
    void *data;
    RtlCaptureContext(&c);
    PRUNTIME_FUNCTION f = RtlLookupFunctionEntry(c.Rip, &base, NULL);
    RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, c.Rip, f, &c, &data, &frame, NULL);
    f = RtlLookupFunctionEntry(c.Rip, &base, NULL);
    RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, c.Rip, f, &c, &data, &frame, NULL);
    return frame;
}

NOINLINE static void bad_target(void)
{
    volatile char pad[64];
    pad[0] = 1;
    AddVectoredExceptionHandler(1, first_exception);
    unwind_to(caller_frame() + 8);
    printf("RtlUnwind returned\n");
}

static void beyond_stack(void)
{
    AddVectoredExceptionHandler(1, first_exception);
    NT_TIB *tib = (NT_TIB *)NtCurrentTeb();
    unwind_to((ULONG64)tib->StackBase - 8);
    printf("RtlUnwind returned\n");
}

/* --------------------------------------------------------------- parent -- */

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
    if (argc > 1 && strcmp(argv[1], "stack") == 0) {
        bad_stack();
        return 1;
    }
    if (argc > 1 && strcmp(argv[1], "target") == 0) {
        bad_target();
        return 1;
    }
    if (argc > 1 && strcmp(argv[1], "beyond") == 0) {
        beyond_stack();
        return 1;
    }
    char self[MAX_PATH];
    GetModuleFileNameA(NULL, self, MAX_PATH);
    run_child(self, "stack");
    run_child(self, "target");
    run_child(self, "beyond");
    return 0;
}
