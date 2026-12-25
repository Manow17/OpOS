/* The memory of another process: this program started again with "child",
 * whose memory the first reads, writes, allocates, protects and frees. Then
 * the same functions on itself, and what they refuse. */
#define _WIN32_WINNT 0x0A00
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define PAGE 4096

/* What the two tell each other: in a section the child inherits. */
struct shared {
    char *text;   /* in the child */
    int (*code)(void);
    char seen[32];
};

static char text[32] = "written by the child";

static int code(void)
{
    return 5;
}

static void say(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    if (ok)
        printf("%s: ok\n", what);
    else
        printf("%s: error %lu\n", what, (unsigned long)e);
}

static void moved(const char *what, BOOL ok, SIZE_T n)
{
    DWORD e = GetLastError();
    printf("%s: %d, %lu bytes", what, ok, (unsigned long)n);
    if (!ok)
        printf(", error %lu", (unsigned long)e);
    printf("\n");
}

static int child(HANDLE section, HANDLE ready, HANDLE go)
{
    struct shared *s = MapViewOfFile(section, FILE_MAP_ALL_ACCESS, 0, 0, 0);
    s->text = text;
    s->code = code;
    SetEvent(ready);
    WaitForSingleObject(go, 20000);
    strcpy(s->seen, text);
    return 3;
}

static void other(void)
{
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE section = CreateFileMappingW(INVALID_HANDLE_VALUE, &sa, PAGE_READWRITE, 0, PAGE, NULL);
    HANDLE ready = CreateEventW(&sa, TRUE, FALSE, NULL), go = CreateEventW(&sa, TRUE, FALSE, NULL);
    struct shared *s = MapViewOfFile(section, FILE_MAP_ALL_ACCESS, 0, 0, 0);
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    MEMORY_BASIC_INFORMATION m;
    char path[MAX_PATH], line[MAX_PATH + 100], buffer[32];
    SIZE_T n = 77;
    DWORD old = 0, exit_code = 0;
    HANDLE h;
    char *p;
    BOOL ok;

    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    GetModuleFileNameA(NULL, path, sizeof path);
    sprintf(line, "\"%s\" child %u %u %u", path, (unsigned)(ULONG_PTR)section, (unsigned)(ULONG_PTR)ready, (unsigned)(ULONG_PTR)go);
    ok = CreateProcessA(path, line, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi);
    say("child", ok);
    WaitForSingleObject(ready, 20000);

    ok = ReadProcessMemory(pi.hProcess, s->text, buffer, sizeof buffer, &n);
    moved("read", ok, n);
    printf("%s\n", buffer);
    ok = WriteProcessMemory(pi.hProcess, s->text, "written by the parent", 22, &n);
    moved("write", ok, n);
    ok = WriteProcessMemory(pi.hProcess, (void *)(ULONG_PTR)s->code, "\xCC", 1, &n);
    moved("write code", ok, n);
    ok = VirtualQueryEx(pi.hProcess, (void *)(ULONG_PTR)s->code, &m, sizeof m) != 0;
    printf("still code: %d %lx\n", ok, (unsigned long)m.Protect);

    p = VirtualAllocEx(pi.hProcess, NULL, 3 * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    say("allocate", p != NULL);
    n = VirtualQueryEx(pi.hProcess, p, &m, sizeof m);
    printf("asked: %lu, %lx bytes, state %lx, protection %lx\n", (unsigned long)n, (unsigned long)m.RegionSize, (unsigned long)m.State, (unsigned long)m.Protect);
    ok = VirtualProtectEx(pi.hProcess, p + PAGE, PAGE, PAGE_READONLY, &old);
    say("protect", ok);
    printf("was %lx\n", (unsigned long)old);
    ok = WriteProcessMemory(pi.hProcess, p, "abc", 3, &n);
    moved("write the first page", ok, n);
    n = 77;
    ok = WriteProcessMemory(pi.hProcess, p + PAGE, "abc", 3, &n);
    moved("write the second", ok, n);
    ok = WriteProcessMemory(pi.hProcess, p + PAGE - 2, "abc", 3, &n);
    moved("write both", ok, n);
    ok = ReadProcessMemory(pi.hProcess, p, buffer, 4, &n);
    moved("read the first", ok, n);
    printf("%s\n", buffer);
    ok = VirtualFreeEx(pi.hProcess, p, PAGE, MEM_RELEASE);
    say("release a part", ok);
    ok = VirtualFreeEx(pi.hProcess, p, 0, MEM_RELEASE);
    say("release", ok);
    ok = ReadProcessMemory(pi.hProcess, p, buffer, 4, &n);
    moved("read it", ok, n);

    h = OpenProcess(PROCESS_QUERY_INFORMATION, FALSE, pi.dwProcessId);
    n = 77;
    ok = ReadProcessMemory(h, s->text, buffer, 4, &n);
    moved("read without the right", ok, n);
    n = 77;
    ok = WriteProcessMemory(h, s->text, buffer, 4, &n);
    moved("write without the right", ok, n);
    say("allocate without the right", VirtualAllocEx(h, NULL, PAGE, MEM_RESERVE, PAGE_READWRITE) != NULL);
    ok = VirtualProtectEx(h, s->text, 1, PAGE_READWRITE, &old);
    say("protect without the right", ok);
    say("query with the right", VirtualQueryEx(h, s->text, &m, sizeof m) != 0);
    CloseHandle(h);
    h = OpenProcess(PROCESS_VM_READ, FALSE, pi.dwProcessId);
    say("query without the right", VirtualQueryEx(h, s->text, &m, sizeof m) != 0);
    ok = ReadProcessMemory(h, s->text, buffer, 8, &n);
    moved("read with the right", ok, n);
    CloseHandle(h);

    SetEvent(go);
    printf("ended: %lu\n", (unsigned long)WaitForSingleObject(pi.hProcess, 20000));
    GetExitCodeProcess(pi.hProcess, &exit_code);
    printf("code %lu, it saw: %s\n", (unsigned long)exit_code, s->seen);
    n = 77;
    ok = ReadProcessMemory(pi.hProcess, s->text, buffer, 4, &n);
    moved("read it now", ok, n);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
}

static void own(void)
{
    HANDLE me = GetCurrentProcess();
    char *p = VirtualAlloc(NULL, 4 * PAGE, MEM_RESERVE, PAGE_READWRITE), buffer[8] = "";
    MEMORY_BASIC_INFORMATION m;
    SIZE_T n;
    BOOL ok;

    VirtualAlloc(p, 2 * PAGE, MEM_COMMIT, PAGE_READWRITE);
    memset(p, 'x', 2 * PAGE);
    ok = ReadProcessMemory(me, p + 2 * PAGE - 4, buffer, 4, &n);
    moved("own: to the end", ok, n);
    ok = ReadProcessMemory(me, p + 2 * PAGE - 4, buffer, 8, &n);
    moved("own: past the end", ok, n);
    ok = ReadProcessMemory(me, NULL, buffer, 4, &n);
    moved("own: from null", ok, n);
    ok = ReadProcessMemory(me, p, NULL, 4, &n);
    moved("own: to null", ok, n);
    ok = ReadProcessMemory(me, (void *)(ULONG_PTR)0xFFFF800000000000, buffer, 4, &n);
    moved("own: from the kernel", ok, n);
    ok = ReadProcessMemory(me, NULL, buffer, 0, &n);
    moved("own: nothing", ok, n);
    ok = ReadProcessMemory(NULL, p, buffer, 4, &n);
    moved("no process", ok, n);
    n = 77;
    ok = WriteProcessMemory(me, p + 2 * PAGE, "abc", 3, &n);
    moved("own: write reserved", ok, n);
    ok = WriteProcessMemory(me, NULL, "abc", 3, &n);
    moved("own: write null", ok, n);
    ok = WriteProcessMemory(me, p, NULL, 3, &n);
    moved("own: write from null", ok, n);
    ok = WriteProcessMemory(me, p + 2 * PAGE - 2, "abcd", 4, &n);
    moved("own: write past the end", ok, n);
    ok = ReadProcessMemory(me, p, buffer, 4, NULL);
    say("own: no count", ok);
    SetLastError(1);
    say("query to 47 bytes", VirtualQueryEx(me, p, &m, 47) != 0);
    say("query a bad handle", VirtualQueryEx((HANDLE)(ULONG_PTR)0x7770, p, &m, sizeof m) != 0);
    say("allocate on node 0", VirtualAllocExNuma(me, NULL, PAGE, MEM_RESERVE, PAGE_READWRITE, 0) != NULL);
    say("allocate on node 200", VirtualAllocExNuma(me, NULL, PAGE, MEM_RESERVE, PAGE_READWRITE, 200) != NULL);
}

int main(int argc, char **argv)
{
    unsigned a, b, c;

    if (argc == 5 && sscanf(argv[2], "%u", &a) == 1 && sscanf(argv[3], "%u", &b) == 1 && sscanf(argv[4], "%u", &c) == 1)
        return child((HANDLE)(ULONG_PTR)a, (HANDLE)(ULONG_PTR)b, (HANDLE)(ULONG_PTR)c);
    other();
    own();
    return 0;
}
