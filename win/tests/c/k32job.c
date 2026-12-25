/* Job objects: names and rights, limits, accounting, jobs in jobs, children
   and those that leave, messages to a completion port, TerminateJobObject and
   KILL_ON_JOB_CLOSE. The program starts itself as the processes. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

static char self[MAX_PATH];
static HANDLE port;

static HANDLE start(const char *what, DWORD flags, HANDLE *thread)
{
    char line[MAX_PATH + 40];
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    snprintf(line, sizeof line, "\"%s\" %s", self, what);
    if (!CreateProcessA(NULL, line, NULL, NULL, FALSE, flags, NULL, NULL, &si, &pi)) {
        return NULL;
    }
    if (thread) {
        *thread = pi.hThread;
    } else {
        CloseHandle(pi.hThread);
    }
    return pi.hProcess;
}

/* Starts itself inside a job. */
static HANDLE start_in(HANDLE job, const char *what)
{
    HANDLE thread, process = start(what, CREATE_SUSPENDED, &thread);
    if (!AssignProcessToJobObject(job, process)) {
        printf("(not assigned: %lu) ", GetLastError());
    }
    ResumeThread(thread);
    CloseHandle(thread);
    return process;
}

static DWORD ended(HANDLE process)
{
    DWORD code = 0;
    if (WaitForSingleObject(process, 10000) != WAIT_OBJECT_0) {
        return 0xdead;
    }
    GetExitCodeProcess(process, &code);
    return code;
}

static void say(const char *what, BOOL ok)
{
    DWORD error = GetLastError();
    printf("%s: %d", what, ok != 0);
    if (!ok) {
        printf(" %lu", error);
    }
    printf("\n");
}

static void count(const char *what, HANDLE job)
{
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION a;
    QueryInformationJobObject(job, JobObjectBasicAccountingInformation, &a, sizeof a, NULL);
    printf("%s: total %lu, active %lu, terminated %lu\n", what, a.TotalProcesses, a.ActiveProcesses, a.TotalTerminatedProcesses);
}

static BOOL limit(HANDLE job, DWORD flags, DWORD active, SIZE_T memory)
{
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION x;
    memset(&x, 0, sizeof x);
    x.BasicLimitInformation.LimitFlags = flags;
    x.BasicLimitInformation.ActiveProcessLimit = active;
    x.ProcessMemoryLimit = memory;
    return SetInformationJobObject(job, JobObjectExtendedLimitInformation, &x, sizeof x);
}

static HANDLE limited(DWORD flags, DWORD active, SIZE_T memory)
{
    HANDLE job = CreateJobObjectW(NULL, NULL);
    limit(job, flags, active, memory);
    return job;
}

static BOOL in(HANDLE process, HANDLE job)
{
    BOOL is = 7;
    IsProcessInJob(process, job, &is);
    return is;
}

static void names(void)
{
    HANDLE a, b, event;
    DWORD error;
    SetLastError(5);
    a = CreateJobObjectA(NULL, "k32job name");
    error = GetLastError();
    b = CreateJobObjectW(NULL, L"k32job name");
    printf("made %d %lu, again %d %lu\n", a != NULL, error, b != NULL, GetLastError());
    CloseHandle(b);
    say("open a missing one", OpenJobObjectA(JOB_OBJECT_QUERY, FALSE, "k32job missing") != NULL);
    say("open no name", OpenJobObjectW(JOB_OBJECT_QUERY, FALSE, NULL) != NULL);
    event = CreateEventA(NULL, FALSE, FALSE, "k32job event");
    say("an event's name", CreateJobObjectA(NULL, "k32job event") != NULL);
    say("an event as job", TerminateJobObject(event, 1));
    b = OpenJobObjectA(JOB_OBJECT_QUERY, FALSE, "k32job name");
    say("only to query: terminate", TerminateJobObject(b, 1));
    say("set", limit(b, 0, 0, 0));
    say("assign", AssignProcessToJobObject(b, GetCurrentProcess()));
    count("query", b);
    CloseHandle(a);
    CloseHandle(b);
    say("open it when it is closed", OpenJobObjectA(JOB_OBJECT_QUERY, FALSE, "k32job name") != NULL);
    CloseHandle(event);
}

static void information(void)
{
    char b[200];
    DWORD n = 77;
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION x;
    JOBOBJECT_BASIC_LIMIT_INFORMATION basic;
    HANDLE job = CreateJobObjectW(NULL, NULL);
    memset(b, 0, sizeof b);
    say("accounting", QueryInformationJobObject(job, JobObjectBasicAccountingInformation, b, 48, &n));
    printf("size %lu\n", n);
    say("one byte less", QueryInformationJobObject(job, JobObjectBasicAccountingInformation, b, 47, NULL));
    say("one byte more", QueryInformationJobObject(job, JobObjectBasicAccountingInformation, b, 49, NULL));
    say("class 77", QueryInformationJobObject(job, (JOBOBJECTINFOCLASS)77, b, 48, NULL));
    say("set class 77", SetInformationJobObject(job, (JOBOBJECTINFOCLASS)77, b, 48));
    say("set accounting", SetInformationJobObject(job, JobObjectBasicAccountingInformation, b, 48));
    say("set limits of 48 bytes", SetInformationJobObject(job, JobObjectExtendedLimitInformation, b, 48));
    QueryInformationJobObject(job, JobObjectExtendedLimitInformation, &x, sizeof x, &n);
    printf("new: %lu bytes, flags %lx, active %lu, priority %lx, scheduling %lu, memory %lu\n", n, x.BasicLimitInformation.LimitFlags,
           x.BasicLimitInformation.ActiveProcessLimit, x.BasicLimitInformation.PriorityClass, x.BasicLimitInformation.SchedulingClass, (DWORD)x.ProcessMemoryLimit);
    say("four flags", limit(job, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, 0, 0));
    say("no such flag", limit(job, 0x100000, 0, 0));
    say("no memory", limit(job, JOB_OBJECT_LIMIT_PROCESS_MEMORY, 0, 0));
    say("memory and number", limit(job, JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_ACTIVE_PROCESS, 3, 1 << 24));
    QueryInformationJobObject(job, JobObjectBasicLimitInformation, &basic, sizeof basic, &n);
    QueryInformationJobObject(job, JobObjectExtendedLimitInformation, &x, sizeof x, NULL);
    printf("now: basic %lu bytes, flags %lx and %lx, active %lu, memory %lu\n", n, basic.LimitFlags, x.BasicLimitInformation.LimitFlags, basic.ActiveProcessLimit, (DWORD)x.ProcessMemoryLimit);
    memset(&basic, 0, sizeof basic);
    basic.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    say("kill on close among the basic limits", SetInformationJobObject(job, JobObjectBasicLimitInformation, &basic, sizeof basic));
    memset(b, 0, sizeof b);
    say("no UI restriction", SetInformationJobObject(job, JobObjectBasicUIRestrictions, b, 4));
    CloseHandle(job);
}

static void members(void)
{
    struct {
        JOBOBJECT_BASIC_PROCESS_ID_LIST list;
        ULONG_PTR more[3];
    } ids;
    const ULONG_PTR *id = ids.list.ProcessIdList;
    DWORD n;
    BOOL is;
    HANDLE job = CreateJobObjectW(NULL, NULL), other = CreateJobObjectW(NULL, NULL), third = CreateJobObjectW(NULL, NULL);
    HANDLE a = start("sleep", 0, NULL), b = start("sleep", 0, NULL), c = start("sleep", 0, NULL), weak;
    printf("in %d", in(a, job));
    say(", assign", AssignProcessToJobObject(job, a));
    printf("in %d, in any %d", in(a, job), in(a, NULL));
    say(", assign again", AssignProcessToJobObject(job, a));
    AssignProcessToJobObject(job, b);
    count("two", job);
    say("list", QueryInformationJobObject(job, JobObjectBasicProcessIdList, &ids, sizeof ids, &n));
    printf("%lu bytes, %lu and %lu, right %d %d\n", n, ids.list.NumberOfAssignedProcesses, ids.list.NumberOfProcessIdsInList, id[0] == GetProcessId(a), id[1] == GetProcessId(b));
    say("list of one", QueryInformationJobObject(job, JobObjectBasicProcessIdList, &ids, 16, &n));
    printf("%lu bytes, %lu and %lu\n", n, ids.list.NumberOfAssignedProcesses, ids.list.NumberOfProcessIdsInList);
    say("list of none", QueryInformationJobObject(job, JobObjectBasicProcessIdList, &ids, 8, NULL));

    say("a job in the job", AssignProcessToJobObject(other, a));
    printf("in both %d %d, the other one %d\n", in(a, job), in(a, other), in(b, other));
    say("its brother too", AssignProcessToJobObject(other, b));
    AssignProcessToJobObject(third, c);
    say("into a job with a stranger", AssignProcessToJobObject(third, a));
    count("the inner job", other);
    say("end the inner job", TerminateJobObject(other, 21));
    printf("codes %lu %lu\n", ended(a), ended(b));
    count("the outer job", job);
    printf("still in it %d", in(a, job));
    say(", assign what has ended", AssignProcessToJobObject(job, a));

    weak = OpenProcess(PROCESS_TERMINATE, FALSE, GetProcessId(c));
    say("without the right to set quotas", AssignProcessToJobObject(job, weak));
    CloseHandle(weak);
    say("no process", AssignProcessToJobObject(job, (HANDLE)(ULONG_PTR)0x12344));
    say("no job", AssignProcessToJobObject((HANDLE)(ULONG_PTR)0x12344, c));
    say("is no process in it", IsProcessInJob((HANDLE)(ULONG_PTR)0x12344, job, &is));
    say("close the third", CloseHandle(third));
    printf("its process lives: %lx\n", WaitForSingleObject(c, 100));
    TerminateProcess(c, 0);
    CloseHandle(job);
    CloseHandle(other);
}

static void messages(const char *what)
{
    static const char *const names[] = {"0", "1", "2", "too many", "none left", "5", "new", "ended", "crashed", "memory"};
    DWORD message;
    ULONG_PTR key;
    OVERLAPPED *about;
    printf("%s:", what);
    while (GetQueuedCompletionStatus(port, &message, &key, &about, 300)) {
        printf(" [%s%s%s]", names[message], about ? "" : ", no process", key == 5 ? "" : ", wrong key");
    }
    printf("\n");
}

static void watch(HANDLE job)
{
    JOBOBJECT_ASSOCIATE_COMPLETION_PORT to;
    to.CompletionKey = (void *)5;
    to.CompletionPort = port;
    say("a port", SetInformationJobObject(job, JobObjectAssociateCompletionPortInformation, &to, sizeof to));
}

static void told(void)
{
    HANDLE p, q, job = CreateJobObjectW(NULL, NULL);
    port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 1);
    p = start_in(job, "sleep");
    watch(job);
    watch(job);
    messages("already there");
    TerminateProcess(p, 3);
    messages("ended");
    p = start_in(job, "crash");
    messages("one that crashes");
    printf("code %lx, signaled %lx\n", ended(p), WaitForSingleObject(job, 0));
    start_in(job, "sleep");
    TerminateJobObject(job, 4);
    messages("all of them");
    printf("signaled %lx\n", WaitForSingleObject(job, 0));
    count("in all", job);
    limit(job, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, 1, 0);
    p = start_in(job, "sleep");
    q = start_in(job, "sleep");
    messages("one too many");
    printf("it lives: %lx\n", WaitForSingleObject(q, 100));
    TerminateProcess(q, 0);
    TerminateJobObject(job, 0);
    CloseHandle(job);
    CloseHandle(port);
}

static void children(void)
{
    HANDLE p, job = limited(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, 0, 0);
    p = start_in(job, "parent");
    Sleep(1000);
    count("with its child", job);
    CloseHandle(job);
    printf("job closed: %lu\n", ended(p));

    job = limited(0, 0, 0);
    printf("a child that leaves:\n");
    fflush(stdout);
    ended(start_in(job, "leave"));
    count("refused", job);
    limit(job, JOB_OBJECT_LIMIT_BREAKAWAY_OK, 0, 0);
    ended(start_in(job, "leave"));
    count("let go", job);
    limit(job, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, 0, 0);
    ended(start_in(job, "quick"));
    count("silently", job);
    limit(job, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, 1, 0);
    ended(start_in(job, "quick"));
    count("no room for a child", job);
    CloseHandle(job);

    job = limited(JOB_OBJECT_LIMIT_PROCESS_MEMORY, 0, 1 << 24);
    ended(start_in(job, "memory"));
    CloseHandle(job);
}

/* What the processes in the jobs do. */
static int child(const char *what)
{
    volatile ULONG_PTR nowhere = 8;
    HANDLE p;
    DWORD error;
    if (strcmp(what, "sleep") == 0) {
        Sleep(30000);
    } else if (strcmp(what, "crash") == 0) {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        *(volatile int *)nowhere = 1;
    } else if (strcmp(what, "parent") == 0) {
        start("sleep", 0, NULL);
        Sleep(30000);
    } else if (strcmp(what, "memory") == 0) {
        void *much = VirtualAlloc(NULL, 1 << 26, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
        error = GetLastError();
        printf("64 MiB: %d %lu, reserved %d\n", much != NULL, much ? 0 : error, VirtualAlloc(NULL, 1 << 26, MEM_RESERVE, PAGE_READWRITE) != NULL);
    } else if (strcmp(what, "leave") == 0 || strcmp(what, "quick") == 0) {
        p = start("nothing", what[0] == 'l' ? CREATE_BREAKAWAY_FROM_JOB : 0, NULL);
        error = GetLastError();
        printf("child %d %lu\n", p != NULL, p ? 0 : error);
        if (p) {
            WaitForSingleObject(p, 10000);
        }
    }
    return 7;
}

int main(int argc, char **argv)
{
    GetModuleFileNameA(NULL, self, sizeof self);
    if (argc > 1) {
        return child(argv[1]);
    }
    setvbuf(stdout, NULL, _IONBF, 0);
    names();
    information();
    members();
    told();
    children();
    return 0;
}
