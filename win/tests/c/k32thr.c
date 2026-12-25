/* What is asked and set about a thread: opening one by its number, its name,
 * its stack's limits, and the hints about how it runs. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <wchar.h>

static void say(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    if (ok)
        printf("%s: ok\n", what);
    else
        printf("%s: error %lu\n", what, (unsigned long)e);
}

static DWORD WINAPI waits(void *event)
{
    WaitForSingleObject(event, INFINITE);
    return 7;
}

static void opening(HANDLE thread, DWORD id, HANDLE event)
{
    HANDLE h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, FALSE, id);
    DWORD code = 0, flags = 9;
    BOOL ok;

    say("open", h != NULL);
    printf("its number: %d\n", GetThreadId(h) == id);
    printf("its process: %d\n", GetProcessIdOfThread(h) == GetCurrentProcessId());
    printf("suspend: %ld, ", (long)SuspendThread(h));
    printf("error %lu\n", (unsigned long)GetLastError());
    ok = TerminateThread(h, 1);
    say("terminate", ok);
    ok = SetThreadPriority(h, 1);
    say("priority", ok);
    printf("waiting: %lu\n", (unsigned long)WaitForSingleObject(h, 0));
    SetEvent(event);
    printf("ended: %lu\n", (unsigned long)WaitForSingleObject(h, 20000));
    ok = GetExitCodeThread(h, &code);
    printf("code: %d %lu\n", ok, (unsigned long)code);
    CloseHandle(h);
    CloseHandle(thread);

    h = OpenThread(THREAD_ALL_ACCESS, TRUE, GetCurrentThreadId());
    GetHandleInformation(h, &flags);
    printf("inherited: %lu\n", (unsigned long)flags);
    printf("runs: %lu\n", (unsigned long)WaitForSingleObject(h, 0));
    CloseHandle(h);
    SetLastError(1);
    say("number 0", OpenThread(THREAD_ALL_ACCESS, FALSE, 0) != NULL);
    say("no right", OpenThread(0, FALSE, GetCurrentThreadId()) != NULL);
}

static void names(void)
{
    WCHAR *text = (WCHAR *)1;
    HRESULT r = GetThreadDescription(GetCurrentThread(), &text);
    HANDLE h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, FALSE, GetCurrentThreadId());

    printf("no name: %08lx, %d letters\n", (unsigned long)r, (int)wcslen(text));
    LocalFree(text);
    r = SetThreadDescription(GetCurrentThread(), L"The main one \x263A");
    printf("set: %08lx\n", (unsigned long)r);
    r = GetThreadDescription(h, &text);
    printf("get: %08lx, the same %d\n", (unsigned long)r, wcscmp(text, L"The main one \x263A") == 0);
    LocalFree(text);
    r = SetThreadDescription(h, L"no right");
    printf("no right: %08lx\n", (unsigned long)r);
    r = GetThreadDescription((HANDLE)(ULONG_PTR)0x7770, &text);
    printf("bad handle: %08lx, null %d\n", (unsigned long)r, text == NULL);
    r = SetThreadDescription(GetCurrentThread(), NULL);
    printf("null: %08lx\n", (unsigned long)r);
    r = GetThreadDescription(GetCurrentThread(), &text);
    printf("then: %08lx, %d letters\n", (unsigned long)r, (int)wcslen(text));
    LocalFree(text);
    CloseHandle(h);
}

static void stack(void)
{
    ULONG_PTR low = 0, high = 0;
    MEMORY_BASIC_INFORMATION m;
    ULONG size = 0;
    BOOL ok;

    GetCurrentThreadStackLimits(&low, &high);
    printf("a local is inside: %d\n", (ULONG_PTR)&m > low && (ULONG_PTR)&m < high);
    VirtualQuery(&m, &m, sizeof m);
    printf("from its reservation on: %d\n", (ULONG_PTR)m.AllocationBase == low);

    ok = SetThreadStackGuarantee(&size);
    printf("guarantee: %d, %lu\n", ok, (unsigned long)size);
    size = 9000;
    ok = SetThreadStackGuarantee(&size);
    printf("9000: %d, was %lu\n", ok, (unsigned long)size);
    size = 5000;
    ok = SetThreadStackGuarantee(&size);
    printf("5000: %d, was %lu\n", ok, (unsigned long)size);
    size = 0;
    ok = SetThreadStackGuarantee(&size);
    printf("asked: %d, %lu\n", ok, (unsigned long)size);
    size = 0x40000000;
    ok = SetThreadStackGuarantee(&size);
    say("a gigabyte", ok);
}

static void hints(void)
{
    MEMORY_PRIORITY_INFORMATION m;
    THREAD_POWER_THROTTLING_STATE p;
    BOOL ok;

    m.MemoryPriority = 77;
    ok = GetThreadInformation(GetCurrentThread(), ThreadMemoryPriority, &m, sizeof m);
    printf("memory priority: %d %lu\n", ok, (unsigned long)m.MemoryPriority);
    m.MemoryPriority = MEMORY_PRIORITY_LOW;
    ok = SetThreadInformation(GetCurrentThread(), ThreadMemoryPriority, &m, sizeof m);
    say("to low", ok);
    ok = GetThreadInformation(GetCurrentThread(), ThreadMemoryPriority, &m, sizeof m);
    printf("memory priority: %d %lu\n", ok, (unsigned long)m.MemoryPriority);
    m.MemoryPriority = 6;
    ok = SetThreadInformation(GetCurrentThread(), ThreadMemoryPriority, &m, sizeof m);
    say("to 6", ok);
    ok = GetThreadInformation(GetCurrentThread(), ThreadMemoryPriority, &m, 3);
    say("three bytes", ok);
    p.Version = THREAD_POWER_THROTTLING_CURRENT_VERSION;
    p.ControlMask = THREAD_POWER_THROTTLING_EXECUTION_SPEED;
    p.StateMask = 0;
    ok = SetThreadInformation(GetCurrentThread(), ThreadPowerThrottling, &p, sizeof p);
    say("throttling", ok);
    p.ControlMask = 0x100;
    ok = SetThreadInformation(GetCurrentThread(), ThreadPowerThrottling, &p, sizeof p);
    say("throttling unknown", ok);
    ok = SetThreadInformation(GetCurrentThread(), (THREAD_INFORMATION_CLASS)99, &p, sizeof p);
    say("class 99", ok);
}

int main(void)
{
    HANDLE event = CreateEventW(NULL, TRUE, FALSE, NULL);
    DWORD id = 0;
    HANDLE thread = CreateThread(NULL, 0, waits, event, 0, &id);

    opening(thread, id, event);
    names();
    stack();
    hints();
    return 0;
}
