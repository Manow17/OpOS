/* What else is asked and set about a process, and about power: architecture,
 * debugger, handles, working set, hints, the execution state. */
// libs: psapi
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <psapi.h>
#include <stdio.h>

static HANDLE me;

static void say(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    if (ok)
        printf("%s: ok\n", what);
    else
        printf("%s: error %lu\n", what, (unsigned long)e);
}

static void process(void)
{
    HANDLE bad = (HANDLE)(ULONG_PTR)0x7770, event;
    BOOL yes = 5, ok;
    USHORT machine = 9, native = 9;
    DWORD before = 0, after = 0;

    ok = IsWow64Process(me, &yes);
    printf("wow64: %d %d\n", ok, yes);
    ok = IsWow64Process2(me, &machine, &native);
    printf("machines: %d %x %x\n", ok, machine, native);
    yes = 5;
    ok = IsWow64Process(bad, &yes);
    say("wow64 of nothing", ok);
    printf("left alone: %d\n", yes);
    ok = CheckRemoteDebuggerPresent(me, &yes);
    printf("debugger: %d %d\n", ok, yes);
    ok = CheckRemoteDebuggerPresent(me, NULL);
    say("debugger, no answer", ok);

    GetProcessHandleCount(me, &before);
    event = CreateEventW(NULL, FALSE, FALSE, NULL);
    GetProcessHandleCount(me, &after);
    printf("one handle more: %d\n", after == before + 1);
    CloseHandle(event);
    ok = GetProcessHandleCount(bad, &after);
    say("handles of nothing", ok);
}

static void show_working_set(const char *what)
{
    SIZE_T low = 1, high = 1;
    DWORD flags = 0;
    BOOL ok = GetProcessWorkingSetSizeEx(me, &low, &high, &flags);
    printf("%s: %d, %lx to %lx, flags %lx\n", what, ok, (unsigned long)low, (unsigned long)high, (unsigned long)flags);
}

static void working_set(void)
{
    BOOL ok;

    show_working_set("at first");
    ok = SetProcessWorkingSetSize(me, 0x40001, 0x200FFF);
    say("set", ok);
    show_working_set("then");
    ok = SetProcessWorkingSetSize(me, (SIZE_T)-1, (SIZE_T)-1);
    say("emptied", ok);
    show_working_set("still");
    ok = SetProcessWorkingSetSize(me, 0x200000, 0x100000);
    say("low above high", ok);
    ok = SetProcessWorkingSetSize(me, 0, 0);
    say("nothing", ok);
    ok = SetProcessWorkingSetSizeEx(me, 0x40000, 0x200000, 3);
    say("both ways", ok);
    ok = EmptyWorkingSet(me);
    say("emptied again", ok);
}

static void hints(void)
{
    MEMORY_PRIORITY_INFORMATION m;
    PROCESS_POWER_THROTTLING_STATE p;
    BOOL ok;

    m.MemoryPriority = 77;
    ok = GetProcessInformation(me, ProcessMemoryPriority, &m, sizeof m);
    printf("memory priority: %d %lu\n", ok, (unsigned long)m.MemoryPriority);
    m.MemoryPriority = MEMORY_PRIORITY_BELOW_NORMAL;
    ok = SetProcessInformation(me, ProcessMemoryPriority, &m, sizeof m);
    say("to below normal", ok);
    ok = GetProcessInformation(me, ProcessMemoryPriority, &m, sizeof m);
    printf("memory priority: %d %lu\n", ok, (unsigned long)m.MemoryPriority);
    m.MemoryPriority = 0;
    ok = SetProcessInformation(me, ProcessMemoryPriority, &m, sizeof m);
    say("to 0", ok);
    p.Version = PROCESS_POWER_THROTTLING_CURRENT_VERSION;
    p.ControlMask = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
    p.StateMask = 0;
    ok = SetProcessInformation(me, ProcessPowerThrottling, &p, sizeof p);
    say("throttling", ok);
    p.StateMask = 0x100;
    ok = SetProcessInformation(me, ProcessPowerThrottling, &p, sizeof p);
    say("throttling unknown", ok);
    p.Version = 9;
    p.StateMask = 0;
    ok = SetProcessInformation(me, ProcessPowerThrottling, &p, sizeof p);
    say("throttling version 9", ok);
    ok = SetProcessInformation(me, ProcessPowerThrottling, &p, 8);
    say("throttling, 8 bytes", ok);
    ok = SetProcessInformation(me, (PROCESS_INFORMATION_CLASS)99, &p, sizeof p);
    say("class 99", ok);
}

static void power(void)
{
    SYSTEM_POWER_STATUS s;
    ULONGLONG t = 0, u = 0;
    BOOL ok;

    printf("state: %08lx\n", (unsigned long)SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED));
    printf("state: %08lx\n", (unsigned long)SetThreadExecutionState(ES_SYSTEM_REQUIRED));
    printf("state: %08lx\n", (unsigned long)SetThreadExecutionState(ES_CONTINUOUS));
    printf("state: %08lx\n", (unsigned long)SetThreadExecutionState(ES_CONTINUOUS));
    SetLastError(1);
    say("unknown state", SetThreadExecutionState(ES_CONTINUOUS | 0x100) != 0);
    ok = GetSystemPowerStatus(&s);
    printf("power: %d, percent told or 255: %d\n", ok, s.BatteryLifePercent <= 100 || s.BatteryLifePercent == 255);

    ok = QueryUnbiasedInterruptTime(&t);
    Sleep(50);
    QueryUnbiasedInterruptTime(&u);
    printf("time: %d, 40 ms went by: %d\n", ok, u - t >= 400000);
    ok = QueryUnbiasedInterruptTime(NULL);
    say("time to nowhere", ok);
}

int main(void)
{
    me = GetCurrentProcess();
    process();
    working_set();
    hints();
    power();
    return 0;
}
