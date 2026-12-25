/* File operations that end on the thread pool: what the callback is told,
 * which files can be used, waiting, and giving up. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

static HANDLE done;
static volatile LONG calls;
static DWORD result;
static ULONG_PTR moved;
static int right;
static int cancelled;

static VOID CALLBACK finished(PTP_CALLBACK_INSTANCE instance, void *context, void *over, ULONG error, ULONG_PTR bytes, PTP_IO io)
{
    (void)instance;
    (void)io;
    result = error;
    moved = bytes;
    right = context == (void *)&calls && over != NULL;
    InterlockedIncrement(&calls);
    SetEvent(done);
}

static VOID CALLBACK given_up(void *context, void *cleanup)
{
    cancelled += context == (void *)&calls && cleanup == (void *)&done;
}

static void report(const char *what)
{
    BOOL came = WaitForSingleObject(done, 5000) == WAIT_OBJECT_0;
    printf("%s: called %d, error %lu, %d bytes, its arguments %d\n", what, came, result, (int)moved, right);
}

static void refused(const char *what, HANDLE h)
{
    DWORD e;
    PTP_IO io;
    SetLastError(0);
    io = CreateThreadpoolIo(h, finished, NULL, NULL);
    e = GetLastError();
    printf("%s: %d, error %lu\n", what, io != NULL, e);
}

static void files(void)
{
    char self[MAX_PATH], byte[16];
    OVERLAPPED over;
    HANDLE file, plain;
    PTP_IO io;
    DWORD e;
    BOOL ok;
    GetModuleFileNameA(NULL, self, MAX_PATH);
    file = CreateFileA(self, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    plain = CreateFileA(self, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    io = CreateThreadpoolIo(file, finished, (void *)&calls, NULL);
    memset(&over, 0, sizeof over);
    StartThreadpoolIo(io);
    ok = ReadFile(file, byte, 10, NULL, &over);
    e = GetLastError();
    printf("reading %d\n", ok || e == ERROR_IO_PENDING);
    report("a read");
    memset(&over, 0, sizeof over);
    over.Offset = 0x40000000;
    StartThreadpoolIo(io);
    ok = ReadFile(file, byte, 10, NULL, &over);
    e = GetLastError();
    if (!ok && e != ERROR_IO_PENDING) {
        /* It failed at once: nothing comes. */
        CancelThreadpoolIo(io);
        printf("past the end: error %lu\n", e);
    } else {
        report("past the end");
    }
    WaitForThreadpoolIoCallbacks(io, FALSE);
    refused("the same file again", file);
    refused("no handle", (HANDLE)(ULONG_PTR)0x12340);
    refused("a file without FILE_FLAG_OVERLAPPED", plain);
    CloseThreadpoolIo(io);
    CloseHandle(file);
    CloseHandle(plain);
}

static HANDLE server, client;

static void pipe(int number)
{
    char name[64];
    snprintf(name, sizeof name, "\\\\.\\pipe\\k32tpio_%lu_%d", GetCurrentProcessId(), number);
    server = CreateNamedPipeA(name, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, 0, 1, 100, 100, 0, NULL);
    client = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
}

static void start(PTP_IO io, char *into, OVERLAPPED *over)
{
    memset(over, 0, sizeof *over);
    ResetEvent(done);
    StartThreadpoolIo(io);
    ReadFile(server, into, 5, NULL, over);
}

static void answer(void)
{
    DWORD n;
    WriteFile(client, "hi", 2, &n, NULL);
}

static DWORD WINAPI waiting(void *io)
{
    WaitForThreadpoolIoCallbacks(io, FALSE);
    return 0;
}

static void pipes(void)
{
    char into[8];
    OVERLAPPED over;
    HANDLE thread;
    PTP_IO io;
    LONG before;
    pipe(1);
    io = CreateThreadpoolIo(server, finished, (void *)&calls, NULL);
    start(io, into, &over);
    thread = CreateThread(NULL, 0, waiting, io, 0, NULL);
    printf("waits for what is under way %d\n", WaitForSingleObject(thread, 200) == WAIT_TIMEOUT);
    answer();
    printf("until it is done %d\n", WaitForSingleObject(thread, 5000) == WAIT_OBJECT_0);
    CloseHandle(thread);
    report("a pipe");
    start(io, into, &over);
    before = calls;
    WaitForThreadpoolIoCallbacks(io, TRUE);
    answer();
    printf("given up, called %d\n", WaitForSingleObject(done, 200) == WAIT_OBJECT_0 || calls != before);
    /* One that is announced, given up with the others, then taken back. */
    StartThreadpoolIo(io);
    WaitForThreadpoolIoCallbacks(io, TRUE);
    CancelThreadpoolIo(io);
    start(io, into, &over);
    answer();
    report("after one taken back");
    start(io, into, &over);
    CloseThreadpoolIo(io);
    answer();
    report("closed before it was done");
    CloseHandle(client);
    CloseHandle(server);
}

static void group(void)
{
    TP_CALLBACK_ENVIRON environment;
    PTP_CLEANUP_GROUP members = CreateThreadpoolCleanupGroup();
    pipe(2);
    InitializeThreadpoolEnvironment(&environment);
    SetThreadpoolCallbackCleanupGroup(&environment, members, given_up);
    CreateThreadpoolIo(server, finished, (void *)&calls, &environment);
    CloseThreadpoolCleanupGroupMembers(members, TRUE, (void *)&done);
    CloseThreadpoolCleanupGroup(members);
    CloseHandle(client);
    CloseHandle(server);
}

int main(void)
{
    done = CreateEventA(NULL, FALSE, FALSE, NULL);
    files();
    pipes();
    group();
    printf("closed with its group, called %d\n", cancelled);
    return 0;
}
