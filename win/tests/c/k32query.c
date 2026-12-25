/* Questions about programs, the system and the processor, and old requests
 * to it: kinds of programs, names of languages, power requests, cycles, CPU
 * sets, the firmware, the console's window. */
// libs: version
#define _WIN32_WINNT 0x0A00
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef BOOL (WINAPI *CpuSets)(void *sets, ULONG size, ULONG *needed, HANDLE process, ULONG flags);
typedef BOOL (WINAPI *SelectSets)(HANDLE thread, const ULONG *ids, ULONG count);
typedef BOOL (WINAPI *FirmwareType)(int *type);

static void tell(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    printf("%s: %d, error %lu\n", what, ok, e);
    SetLastError(0);
}

static void kind(const char *what, const char *path)
{
    DWORD type = 77;
    BOOL ok = GetBinaryTypeA(path, &type);
    DWORD e = GetLastError();
    printf("%s: %d, error %lu, kind %lu\n", what, ok, e, ok ? type : 0);
    SetLastError(0);
}

static void programs(void)
{
    char self[MAX_PATH], line[MAX_PATH + 20];
    DWORD level = 0, flags = 0;
    UINT r;
    FILE *f;
    BOOL ok;
    GetModuleFileNameA(NULL, self, MAX_PATH);
    f = fopen("k32query.txt", "w");
    fprintf(f, "This is no program, however long it may be, and none of its bytes say otherwise.\n");
    fclose(f);
    SetLastError(0);
    kind("this program", self);
    kind("a DLL", "C:\\Windows\\System32\\kernel32.dll");
    kind("a text", "k32query.txt");
    kind("no file", "k32none.exe");
    DeleteFileA("k32query.txt");

    r = WinExec("k32none.exe", SW_HIDE);
    printf("no such program: %u\n", r);
    snprintf(line, sizeof line, "\"%s\" child", self);
    r = WinExec(line, SW_HIDE);
    printf("a program: %d\n", r > 31);

    SetEnvironmentVariableA("NoDefaultCurrentDirectoryInExePath", NULL);
    printf("the current folder: %d %d\n", NeedCurrentDirectoryForExePathA("a"), NeedCurrentDirectoryForExePathA("a\\b"));
    SetEnvironmentVariableA("NoDefaultCurrentDirectoryInExePath", "1");
    printf("not by itself: %d %d %d\n", NeedCurrentDirectoryForExePathA("a"), NeedCurrentDirectoryForExePathA("a\\b"), NeedCurrentDirectoryForExePathA("a/b"));

    ok = GetProcessShutdownParameters(&level, &flags);
    printf("at the end: %d, %lx %lx\n", ok, level, flags);
    SetLastError(0);
    ok = SetProcessShutdownParameters(0x300, SHUTDOWN_NORETRY);
    GetProcessShutdownParameters(&level, &flags);
    printf("changed: %d, %lx %lx\n", ok, level, flags);
    ok = SetProcessShutdownParameters(0x500, 0);
    tell("too early", ok);
    ok = SetProcessShutdownParameters(0x100, 4);
    tell("an unknown flag", ok);
}

static void names(void)
{
    static const WORD ids[] = { 0x409, 0x407, 0x40C, 0xC0A, 0x809, 9, 7, 0, 0x400, 0x7F };
    char name[100];
    DWORD type = 7, n;
    BOOL ok;
    int i;
    for (i = 0; i < (int)(sizeof ids / sizeof *ids); i++) {
        n = VerLanguageNameA(ids[i], name, sizeof name);
        printf("%x: %lu, %s\n", ids[i], n, name);
    }
    for (i = 0; i < 6; i++) {
        strcpy(name, "#####");
        n = VerLanguageNameA(9, name, i);
        printf("room for %d: %lu, %s\n", i, n, name);
    }
    ok = GetProductInfo(10, 0, 0, 0, &type);
    printf("an edition %d %d\n", ok, type != 0);
    ok = GetProductInfo(5, 1, 0, 0, &type);
    printf("one of version 5: %d %lu\n", ok, type);
    SetLastError(0);
    ok = GetProductInfo(10, 0, 0, 0, NULL);
    tell("nowhere", ok);
}

static void power(void)
{
    REASON_CONTEXT why;
    WCHAR text[] = L"k32query";
    HANDLE request, event = CreateEventA(NULL, FALSE, FALSE, NULL);
    BOOL ok;
    memset(&why, 0, sizeof why);
    why.Version = POWER_REQUEST_CONTEXT_VERSION;
    why.Flags = POWER_REQUEST_CONTEXT_SIMPLE_STRING;
    why.Reason.SimpleReasonString = text;
    SetLastError(0);
    request = PowerCreateRequest(&why);
    tell("a power request", request != INVALID_HANDLE_VALUE);
    ok = PowerClearRequest(request, PowerRequestSystemRequired);
    tell("cleared before it was set", ok);
    ok = PowerSetRequest(request, PowerRequestSystemRequired);
    tell("set", ok);
    ok = PowerSetRequest(request, PowerRequestSystemRequired);
    tell("set again", ok);
    ok = PowerClearRequest(request, PowerRequestSystemRequired);
    tell("cleared", ok);
    ok = PowerClearRequest(request, PowerRequestSystemRequired);
    tell("cleared again", ok);
    ok = PowerClearRequest(request, PowerRequestSystemRequired);
    tell("once too often", ok);
    ok = PowerSetRequest(request, PowerRequestDisplayRequired);
    tell("for the screen", ok);
    ok = PowerSetRequest(event, PowerRequestSystemRequired);
    tell("on an event", ok);
    ok = PowerSetRequest((HANDLE)(ULONG_PTR)0x12340, PowerRequestSystemRequired);
    tell("on nothing", ok);
    CloseHandle(request);
    why.Version = 1;
    SetLastError(0);
    request = PowerCreateRequest(&why);
    tell("an unknown version", request != INVALID_HANDLE_VALUE);
}

static void cycles(void)
{
    static ULONG64 idle[256];
    ULONG64 before = 0, after = 0, whole = 0;
    ULONG size = 0;
    volatile int k;
    BOOL ok;
    ok = QueryThreadCycleTime(GetCurrentThread(), &before);
    for (k = 0; k < 1000000; k++)
        ;
    QueryThreadCycleTime(GetCurrentThread(), &after);
    printf("cycles: %d, more %d\n", ok, after > before);
    ok = QueryProcessCycleTime(GetCurrentProcess(), &whole);
    printf("the process's: %d, no less %d\n", ok, whole >= after);
    SetLastError(0);
    ok = QueryThreadCycleTime((HANDLE)(ULONG_PTR)0x12340, &before);
    tell("no thread's", ok);
    ok = QueryProcessCycleTime((HANDLE)(ULONG_PTR)0x12340, &before);
    tell("no process's", ok);
    ok = QueryIdleProcessorCycleTime(&size, NULL);
    printf("room for the idle ones': %d, %d a processor\n", ok, (int)(size / GetActiveProcessorCount(ALL_PROCESSOR_GROUPS)));
    size = sizeof idle;
    ok = QueryIdleProcessorCycleTime(&size, idle);
    printf("the idle ones': %d, some %d\n", ok, idle[0] != 0);
}

static void cpu_sets(void)
{
    static ULONG room[4096];
    HMODULE kernel = GetModuleHandleA("kernel32.dll");
    CpuSets list = (CpuSets)(void *)GetProcAddress(kernel, "GetSystemCpuSetInformation");
    SelectSets select_sets = (SelectSets)(void *)GetProcAddress(kernel, "SetThreadSelectedCpuSets");
    ULONG needed = 0, id = 0x999;
    BOOL ok;
    SetLastError(0);
    ok = list(NULL, 0, &needed, GetCurrentProcess(), 0);
    tell("CPU sets, no room", ok);
    printf("bytes for each %d\n", (int)(needed / GetActiveProcessorCount(ALL_PROCESSOR_GROUPS)));
    ok = list(room, sizeof room, &needed, GetCurrentProcess(), 0);
    printf("the first: %d, size %lu, kind %lu, id %lx\n", ok, room[0], room[1], room[2]);
    SetLastError(0);
    ok = select_sets(GetCurrentThread(), &id, 1);
    tell("an unknown one", ok);
    ok = select_sets(GetCurrentThread(), NULL, 0);
    tell("none", ok);
}

static void machine(void)
{
    FirmwareType firmware = (FirmwareType)(void *)GetProcAddress(GetModuleHandleA("kernel32.dll"), "GetFirmwareType");
    CONSOLE_FONT_INFOEX font;
    DWORD mode = 7;
    int type = 77;
    BOOL ok;
    ok = firmware(&type);
    printf("firmware %d, UEFI %d\n", ok, type == 2);
    SetLastError(0);
    ok = firmware(NULL);
    tell("nowhere", ok);
    ok = GetConsoleDisplayMode(&mode);
    printf("the console's window %d, full screen %lu\n", ok, mode);
    memset(&font, 0, sizeof font);
    font.cbSize = 4;
    SetLastError(0);
    ok = GetCurrentConsoleFontEx((HANDLE)(ULONG_PTR)0x12340, FALSE, &font);
    tell("its font, a wrong size", ok);
    font.cbSize = sizeof font;
    ok = GetCurrentConsoleFontEx((HANDLE)(ULONG_PTR)0x12340, FALSE, &font);
    tell("its font, no console", ok);
}

int main(int argc, char **argv)
{
    (void)argv;
    if (argc > 1)
        return 0;
    programs();
    names();
    power();
    cycles();
    cpu_sets();
    machine();
    return 0;
}
