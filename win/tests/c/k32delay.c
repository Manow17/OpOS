/* What a program that loads its DLLs at the first call gets for a function
 * that is not there: an exception with both names. (That one is found needs
 * tables of the linker, which no program here has for the system.) */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef FARPROC (WINAPI *Hook)(const char *dll, const char *function);

static const char *function;

static LONG CALLBACK handler(EXCEPTION_POINTERS *p)
{
    const EXCEPTION_RECORD *r = p->ExceptionRecord;
    if (r->ExceptionCode != 0x505)
        return EXCEPTION_CONTINUE_SEARCH;
    printf("raised, cannot be continued %lu, %lu arguments", r->ExceptionFlags & EXCEPTION_NONCONTINUABLE, r->NumberParameters);
    printf(", the DLL %d, the function %d\n", !strcmp((const char *)r->ExceptionInformation[0], "k32none.dll"), (const char *)r->ExceptionInformation[1] == function);
    ExitThread(0);
}

static DWORD WINAPI fail(void *hook)
{
    ((Hook)hook)("k32none.dll", function);
    printf("came back\n");
    return 0;
}

int main(void)
{
    static const char *const functions[2] = { "None", MAKEINTRESOURCEA(7) };
    void *hook = (void *)GetProcAddress(GetModuleHandleA("kernel32.dll"), "DelayLoadFailureHook");
    int i;
    AddVectoredExceptionHandler(1, handler);
    for (i = 0; i < 2; i++) {
        HANDLE thread;
        function = functions[i];
        thread = CreateThread(NULL, 0, fail, hook, 0, NULL);
        WaitForSingleObject(thread, INFINITE);
        CloseHandle(thread);
    }
    return 0;
}
