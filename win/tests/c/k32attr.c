/* Attribute lists for new processes: InitializeProcThreadAttributeList,
   UpdateProcThreadAttribute, and CreateProcess with a list of handles, another
   parent, and jobs. Then CreateRemoteThread in a child. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define PARENT ProcThreadAttributeValue(0, FALSE, TRUE, FALSE)
#define HANDLES ProcThreadAttributeValue(2, FALSE, TRUE, FALSE)
#define JOBS ProcThreadAttributeValue(13, FALSE, TRUE, FALSE)

static char self[MAX_PATH];
static union {
    SIZE_T align;
    char bytes[1024];
} room;
static LPPROC_THREAD_ATTRIBUTE_LIST list = (LPPROC_THREAD_ATTRIBUTE_LIST)&room;
static HANDLE first, second, private_one;

static void say(const char *what, BOOL ok)
{
    DWORD error = GetLastError();
    printf("%s: %d", what, ok != 0);
    if (!ok) {
        printf(" %lu", error);
    }
    printf("\n");
}

static BOOL make(DWORD count)
{
    SIZE_T size = sizeof room;
    return InitializeProcThreadAttributeList(list, count, 0, &size);
}

static BOOL put(DWORD_PTR attribute, void *value, SIZE_T size)
{
    return UpdateProcThreadAttribute(list, 0, attribute, value, size, NULL, NULL);
}

static void measure(const char *what, LPPROC_THREAD_ATTRIBUTE_LIST to, DWORD count, DWORD flags, SIZE_T size)
{
    BOOL ok = InitializeProcThreadAttributeList(to, count, flags, &size);
    DWORD error = GetLastError();
    printf("%s: %d %lu, size %lu\n", what, ok, ok ? 0 : error, (DWORD)size);
}

static void lists(void)
{
    HANDLE two[2];
    void *before = NULL;
    two[0] = first;
    two[1] = second;
    measure("none", NULL, 0, 0, 0);
    measure("three", NULL, 3, 0, 0);
    measure("too small", list, 3, 0, 95);
    measure("a flag", NULL, 1, 1, 0);
    measure("a thousand", NULL, 1000, 0, 0);
    measure("three with room", list, 3, 0, sizeof room);
    say("no handles", put(HANDLES, two, 0));
    say("half a handle", put(HANDLES, two, 12));
    say("half a parent", put(PARENT, two, 4));
    say("two parents", put(PARENT, two, 16));
    say("no such attribute", put(0x2FFFF, two, 8));
    say("a flag", UpdateProcThreadAttribute(list, 1, HANDLES, two, 16, NULL, NULL));
    say("the value before", UpdateProcThreadAttribute(list, 0, HANDLES, two, 16, &before, NULL));
    say("two handles", put(HANDLES, two, 16));
    say("once more", put(HANDLES, two, 16));
    say("a parent", put(PARENT, two, 8));
    say("a job", put(JOBS, two, 8));
    say("a fourth", put(HANDLES, two, 16));
    DeleteProcThreadAttributeList(list);
}

/* Starts itself with the list; the process, if it was made, or NULL. */
static HANDLE start(const char *what, const char *argument, BOOL inherit, DWORD flags)
{
    char line[MAX_PATH + 80];
    STARTUPINFOEXA si;
    PROCESS_INFORMATION pi;
    BOOL ok;
    memset(&si, 0, sizeof si);
    si.StartupInfo.cb = sizeof si;
    si.lpAttributeList = list;
    if (argument) {
        snprintf(line, sizeof line, "\"%s\" %s", self, argument);
    } else {
        snprintf(line, sizeof line, "\"%s\" show %lu %lu", self, (DWORD)(ULONG_PTR)first, (DWORD)(ULONG_PTR)second);
    }
    ok = CreateProcessA(NULL, line, NULL, NULL, inherit, flags, NULL, NULL, &si.StartupInfo, &pi);
    say(what, ok);
    if (!ok) {
        return NULL;
    }
    CloseHandle(pi.hThread);
    return pi.hProcess;
}

/* As start(), and which of the two events the child could set. */
static void show(const char *what, BOOL inherit, DWORD flags)
{
    HANDLE p = start(what, NULL, inherit, flags);
    if (p) {
        WaitForSingleObject(p, 10000);
        printf("  the child has the first %d", WaitForSingleObject(first, 0) == WAIT_OBJECT_0);
        printf(", the second %d\n", WaitForSingleObject(second, 0) == WAIT_OBJECT_0);
        CloseHandle(p);
    }
}

static void handles(void)
{
    HANDLE some[2];
    make(1);
    show("a list with nothing", TRUE, EXTENDED_STARTUPINFO_PRESENT);
    some[0] = first;
    put(HANDLES, some, 8);
    show("the first", TRUE, EXTENDED_STARTUPINFO_PRESENT);
    show("without the flag", TRUE, 0);
    show("nothing to inherit", FALSE, EXTENDED_STARTUPINFO_PRESENT);
    make(1);
    put(HANDLES, some, 16);
    some[1] = second;
    show("both", TRUE, EXTENDED_STARTUPINFO_PRESENT);
    some[1] = first;
    show("one twice", TRUE, EXTENDED_STARTUPINFO_PRESENT);
    some[1] = private_one;
    show("one that is not inheritable", TRUE, EXTENDED_STARTUPINFO_PRESENT);
    some[1] = (HANDLE)(ULONG_PTR)0x12344;
    show("one that is none", TRUE, EXTENDED_STARTUPINFO_PRESENT);
}

static void parents_and_jobs(void)
{
    HANDLE parent, weak, child, jobs[2];
    BOOL in = 7;
    list = NULL;
    child = start("a process", "sleep", FALSE, 0);
    list = (LPPROC_THREAD_ATTRIBUTE_LIST)&room;
    jobs[0] = CreateJobObjectW(NULL, NULL);
    jobs[1] = CreateJobObjectW(NULL, NULL);
    AssignProcessToJobObject(jobs[0], child);

    parent = OpenProcess(PROCESS_CREATE_PROCESS, FALSE, GetProcessId(child));
    weak = OpenProcess(PROCESS_QUERY_INFORMATION, FALSE, GetProcessId(child));
    make(1);
    put(PARENT, &weak, sizeof weak);
    start("a parent that may not", "sleep", FALSE, EXTENDED_STARTUPINFO_PRESENT);
    make(1);
    put(PARENT, &parent, sizeof parent);
    IsProcessInJob(start("another parent", "sleep", FALSE, EXTENDED_STARTUPINFO_PRESENT), jobs[0], &in);
    printf("in its job: %d\n", in);
    TerminateJobObject(jobs[0], 0);

    make(1);
    put(JOBS, jobs, sizeof jobs);
    child = start("two jobs", "sleep", FALSE, EXTENDED_STARTUPINFO_PRESENT);
    IsProcessInJob(child, jobs[0], &in);
    printf("in the first %d", in);
    IsProcessInJob(child, jobs[1], &in);
    printf(", in the second %d\n", in);
    TerminateJobObject(jobs[0], 0);
    printf("gone with the first: %lx\n", WaitForSingleObject(child, 10000));
    jobs[1] = first;
    start("an event as job", "sleep", FALSE, EXTENDED_STARTUPINFO_PRESENT);
}

/* A thread in another process: kernel32 is at the same address there. */
static void remote_thread(void)
{
    HANDLE thread, child;
    DWORD id = 0, code = 0;
    LPTHREAD_START_ROUTINE exit_process = (LPTHREAD_START_ROUTINE)(ULONG_PTR)GetProcAddress(GetModuleHandleA("kernel32"), "ExitProcess");
    list = NULL;
    child = start("a process", "sleep", FALSE, 0);
    thread = CreateRemoteThread(child, NULL, 0, exit_process, (void *)77, CREATE_SUSPENDED, &id);
    say("a thread", thread != NULL);
    printf("its id %d, its process %d\n", id == GetThreadId(thread), GetProcessIdOfThread(thread) == GetProcessId(child));
    ResumeThread(thread);
    printf("ended %lx", WaitForSingleObject(child, 10000));
    GetExitCodeProcess(child, &code);
    printf(", code %lu\n", code);
}

int main(int argc, char **argv)
{
    SECURITY_ATTRIBUTES inheritable = {sizeof inheritable, NULL, TRUE};
    GetModuleFileNameA(NULL, self, sizeof self);
    if (argc > 3) {
        SetEvent((HANDLE)(ULONG_PTR)strtoul(argv[2], NULL, 10));
        SetEvent((HANDLE)(ULONG_PTR)strtoul(argv[3], NULL, 10));
        return 0;
    }
    if (argc > 1) {
        Sleep(30000);
        return 0;
    }
    setvbuf(stdout, NULL, _IONBF, 0);
    first = CreateEventA(&inheritable, FALSE, FALSE, NULL);
    second = CreateEventA(&inheritable, FALSE, FALSE, NULL);
    private_one = CreateEventA(NULL, FALSE, FALSE, NULL);
    lists();
    handles();
    parents_and_jobs();
    remote_thread();
    return 0;
}
