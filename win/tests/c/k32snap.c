/* Snapshots of the processes, threads and modules, and psapi's list of a
 * process's modules. Prints nothing that depends on what else runs. */
// libs: psapi
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <psapi.h>
#include <stdio.h>
#include <string.h>
#include <tlhelp32.h>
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
    return WaitForSingleObject(event, INFINITE);
}

/* The name after the last backslash. */
static const WCHAR *file_part(const WCHAR *path)
{
    const WCHAR *slash = wcsrchr(path, L'\\');
    return slash ? slash + 1 : path;
}

static void processes(void)
{
    HANDLE s = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    PROCESSENTRY32W e;
    PROCESSENTRY32 a;
    WCHAR path[MAX_PATH];
    int found = 0, same = 0;
    BOOL ok;

    GetModuleFileNameW(NULL, path, MAX_PATH);
    say("snapshot", s != INVALID_HANDLE_VALUE);
    e.dwSize = sizeof e;
    ok = Process32FirstW(s, &e);
    printf("first: %d, number %lu, %ls\n", ok, (unsigned long)e.th32ProcessID, e.szExeFile);
    ok = Process32NextW(s, &e);
    printf("next: %d, number %lu, %ls\n", ok, (unsigned long)e.th32ProcessID, e.szExeFile);
    for (; ok; ok = Process32NextW(s, &e))
        if (e.th32ProcessID == GetCurrentProcessId()) {
            found++;
            same = _wcsicmp(e.szExeFile, file_part(path)) == 0;
            printf("this one: threads %d, priority %ld, %lu %lu\n", e.cntThreads > 0, (long)e.pcPriClassBase, (unsigned long)e.cntUsage, (unsigned long)e.dwFlags);
        }
    say("the end", ok);
    printf("found %d, its name %d\n", found, same);
    ok = Process32NextW(s, &e);
    say("again", ok);
    ok = Process32FirstW(s, &e);
    printf("first again: %d, number %lu\n", ok, (unsigned long)e.th32ProcessID);
    a.dwSize = sizeof a;
    ok = Process32First(s, &a);
    printf("ansi: %d, %s, size %lu\n", ok, a.szExeFile, (unsigned long)a.dwSize);
    e.dwSize = sizeof e - 1;
    ok = Process32FirstW(s, &e);
    say("wrong size", ok);
    CloseHandle(s);
}

static void threads(void)
{
    HANDLE event = CreateEventW(NULL, TRUE, FALSE, NULL);
    DWORD other = 0, flags = 0;
    HANDLE t = CreateThread(NULL, 0, waits, event, 0, &other);
    HANDLE s = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD | TH32CS_INHERIT, 0);
    THREADENTRY32 e;
    MODULEENTRY32W m;
    int first = 0, second = 0;
    BOOL ok;

    GetHandleInformation(s, &flags);
    printf("inherited: %lu\n", (unsigned long)flags);
    e.dwSize = sizeof e;
    for (ok = Thread32First(s, &e); ok; ok = Thread32Next(s, &e))
        if (e.th32OwnerProcessID == GetCurrentProcessId()) {
            first += e.th32ThreadID == GetCurrentThreadId() && e.tpBasePri == 8;
            second += e.th32ThreadID == other && e.tpBasePri == 8;
        }
    say("the end", ok);
    printf("both threads: %d %d\n", first, second);
    m.dwSize = sizeof m;
    ok = Module32FirstW(s, &m);
    say("no modules", ok);
    e.dwSize = 4;
    ok = Thread32First(s, &e);
    say("wrong size", ok);
    CloseHandle(s);
    e.dwSize = sizeof e;
    ok = Thread32First(event, &e);
    say("not a snapshot", ok);
    SetEvent(event);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    CloseHandle(event);
}

static void modules(DWORD id, const char *whose)
{
    HANDLE s = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, id);
    MODULEENTRY32W e;
    MODULEENTRY32 a;
    MODULEINFO info;
    WCHAR path[MAX_PATH];
    HMODULE kernel = GetModuleHandleW(L"kernel32.dll");
    int n = 0, found = 0;
    BOOL ok;

    printf("%s\n", whose);
    say("snapshot", s != INVALID_HANDLE_VALUE);
    GetModuleFileNameW(NULL, path, MAX_PATH);
    e.dwSize = sizeof e;
    ok = Module32FirstW(s, &e);
    printf("the program first: %d %d %d\n", ok, _wcsicmp(e.szModule, file_part(path)) == 0, _wcsicmp(e.szExePath, path) == 0);
    printf("%lu %d %lx %lx\n", (unsigned long)e.th32ModuleID, e.th32ProcessID == (id ? id : GetCurrentProcessId()), (unsigned long)e.GlblcntUsage, (unsigned long)e.ProccntUsage);
    for (; ok; ok = Module32NextW(s, &e), n++)
        if (_wcsicmp(e.szModule, L"kernel32.dll") == 0) {
            GetModuleInformation(GetCurrentProcess(), kernel, &info, sizeof info);
            found += e.hModule == kernel && e.modBaseAddr == (BYTE *)kernel && e.modBaseSize == info.SizeOfImage;
        }
    say("the end", ok);
    printf("kernel32: %d, more than two: %d\n", found, n > 2);
    a.dwSize = sizeof a;
    ok = Module32First(s, &a);
    printf("ansi: %d, a path %d\n", ok, strchr(a.szExePath, '\\') != NULL);
    CloseHandle(s);
}

static void psapi(void)
{
    HANDLE me = GetCurrentProcess();
    HMODULE list[64], program = GetModuleHandleW(NULL), kernel = GetModuleHandleW(L"kernel32.dll");
    DWORD need = 0, n, i;
    MODULEINFO info;
    WCHAR name[MAX_PATH], path[MAX_PATH];
    char ansi[MAX_PATH];
    int found = 0;
    BOOL ok;

    ok = EnumProcessModules(me, list, sizeof list, &need);
    for (i = 0; i < need / sizeof *list && i < 64; i++)
        found += list[i] == kernel;
    printf("list: %d, the program first %d, kernel32 %d\n", ok, list[0] == program, found);
    list[1] = NULL;
    ok = EnumProcessModulesEx(me, list, sizeof *list, &n, LIST_MODULES_64BIT);
    printf("one: %d, needs the same %d, one written %d\n", ok, n == need, list[1] == NULL);
    ok = EnumProcessModules((HANDLE)(ULONG_PTR)0x7770, list, sizeof list, &n);
    say("bad handle", ok);
    ok = GetModuleInformation(me, program, &info, sizeof info);
    printf("information: %d %d %d %d\n", ok, info.lpBaseOfDll == program, info.SizeOfImage > 0x1000, info.EntryPoint != NULL);
    ok = GetModuleInformation(me, (HMODULE)(ULONG_PTR)0x1230, &info, sizeof info);
    say("no such module", ok);
    ok = GetModuleInformation(me, program, &info, sizeof info - 1);
    say("too small", ok);

    n = GetModuleBaseNameW(me, kernel, name, MAX_PATH);
    printf("base name: %lu %d\n", (unsigned long)n, _wcsicmp(name, L"kernel32.dll") == 0);
    SetLastError(1);
    n = GetModuleBaseNameA(me, kernel, ansi, 5);
    printf("cut: %lu, %d letters, error %lu\n", (unsigned long)n, (int)strlen(ansi), (unsigned long)GetLastError());
    n = GetModuleBaseNameW(me, NULL, name, MAX_PATH);
    GetModuleFileNameW(NULL, path, MAX_PATH);
    printf("the program's: %d %d\n", n == wcslen(name), _wcsicmp(name, file_part(path)) == 0);
    n = GetModuleFileNameExW(me, program, name, MAX_PATH);
    printf("its path: %d %d\n", n == wcslen(path), _wcsicmp(name, path) == 0);
    SetLastError(1);
    n = GetModuleFileNameExW(me, (HMODULE)(ULONG_PTR)0x1230, name, MAX_PATH);
    printf("no such module: %lu, error %lu\n", (unsigned long)n, (unsigned long)GetLastError());
}

int main(int argc, char **argv)
{
    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    WCHAR path[MAX_PATH], line[] = L"k32snap waits";
    HANDLE ready;
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE from, to;
    DWORD n;
    char c = 'x';

    (void)argv;
    if (argc == 2) {
        /* The child: says that it runs, and waits until it is let go. */
        WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), &c, 1, &n, NULL);
        WaitForSingleObject(GetStdHandle(STD_INPUT_HANDLE), 20000);
        return 0;
    }
    processes();
    threads();
    modules(0, "own");
    psapi();

    ready = CreateEventW(&sa, TRUE, FALSE, NULL);
    CreatePipe(&from, &to, &sa, 0);
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = ready;
    si.hStdOutput = to;
    GetModuleFileNameW(NULL, path, MAX_PATH);
    say("child", CreateProcessW(path, line, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi));
    ReadFile(from, &c, 1, &n, NULL);
    modules(pi.dwProcessId, "the child's");
    SetEvent(ready);
    WaitForSingleObject(pi.hProcess, 20000);
    SetLastError(1);
    say("a process that ended", CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, pi.dwProcessId) != INVALID_HANDLE_VALUE);
    return 0;
}
