/* I/O completion ports: packets posted and taken by several threads, pipe
   I/O completing through a port and served by several threads,
   GetQueuedCompletionStatusEx, waits on a port, the skip-on-success mode,
   events whose low bit is set, cancelled I/O and the errors. Which thread
   takes which packet is up to the system: only totals are printed. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define NAME "\\\\.\\pipe\\opos-iocp"
#define THREADS 4
#define PACKETS 1000
#define READS 8
#define MESSAGES 200

static HANDLE port;
static volatile LONG taken, wrong;
static volatile LONG64 sum;

static DWORD WINAPI taker(void *arg)
{
    (void)arg;
    for (;;) {
        DWORD n;
        ULONG_PTR key;
        OVERLAPPED *ov;
        if (!GetQueuedCompletionStatus(port, &n, &key, &ov, INFINITE))
            return 1;
        if (key == 0)
            return 0;
        if (n != key * 2 || (ULONG_PTR)ov != key + 0x1000)
            InterlockedIncrement(&wrong);
        InterlockedAdd64(&sum, (LONG64)key);
        InterlockedIncrement(&taken);
    }
}

/* Pipe reads served through the port. */
static HANDLE server;
static OVERLAPPED reads[READS];
static char buffers[READS][64];
static volatile LONG messages, broken, odd;
static volatile LONG64 total;

/* Starts read `i`; an error at once is the end of the pipe. */
static void issue(int i)
{
    memset(&reads[i], 0, sizeof reads[i]);
    if (!ReadFile(server, buffers[i], sizeof buffers[i], NULL, &reads[i])) {
        DWORD e = GetLastError();
        if (e == ERROR_BROKEN_PIPE)
            InterlockedIncrement(&broken);
        else if (e != ERROR_IO_PENDING)
            InterlockedIncrement(&odd);
    }
}

static DWORD WINAPI serve(void *arg)
{
    (void)arg;
    for (;;) {
        DWORD n;
        ULONG_PTR key;
        OVERLAPPED *ov;
        BOOL ok = GetQueuedCompletionStatus(port, &n, &key, &ov, INFINITE);
        if (ov == NULL)
            return 0; /* the stop packet */
        int i = (int)(ov - reads);
        if (ok) {
            InterlockedIncrement(&messages);
            InterlockedAdd64(&total, atoi(buffers[i] + 4));
            issue(i);
        } else if (GetLastError() == ERROR_BROKEN_PIPE) {
            InterlockedIncrement(&broken);
        } else {
            InterlockedIncrement(&odd);
        }
    }
}

static const char *state(HANDLE h)
{
    DWORD r = WaitForSingleObject(h, 0);
    return r == WAIT_OBJECT_0 ? "signaled" : r == WAIT_TIMEOUT ? "not signaled" : "wait failed";
}

/* Takes one packet without waiting and prints it; `base` names the
   OVERLAPPEDs. */
static void take(const char *what, HANDLE p, OVERLAPPED *base)
{
    DWORD n = 77;
    ULONG_PTR key = 77;
    OVERLAPPED *ov = (OVERLAPPED *)77;
    BOOL ok = GetQueuedCompletionStatus(p, &n, &key, &ov, 0);
    DWORD e = ok ? 0 : GetLastError();
    if (ov == NULL)
        printf("%s: %d, error %lu, %lu bytes, key %lu, no OVERLAPPED\n", what, ok, e, n, (unsigned long)key);
    else
        printf("%s: %d, error %lu, %lu bytes, key %lu, OVERLAPPED %d\n", what, ok, e, n, (unsigned long)key, (int)(ov - base));
}

static void call(const char *what, BOOL ok)
{
    DWORD e = ok ? 0 : GetLastError();
    printf("%s: %d, error %lu\n", what, ok, e);
}

static void CALLBACK apc(ULONG_PTR arg)
{
    (void)arg;
}

int main(void)
{
    /* Packets posted, taken by four threads. */
    port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 0);
    printf("port: %s, %s\n", port ? "made" : "failed", state(port));
    HANDLE t[THREADS];
    for (int i = 0; i < THREADS; i++)
        t[i] = CreateThread(NULL, 0, taker, NULL, 0, NULL);
    for (ULONG_PTR k = 1; k <= PACKETS; k++)
        PostQueuedCompletionStatus(port, (DWORD)(k * 2), k, (OVERLAPPED *)(k + 0x1000));
    for (int i = 0; i < THREADS; i++)
        PostQueuedCompletionStatus(port, 0, 0, NULL);
    WaitForMultipleObjects(THREADS, t, TRUE, INFINITE);
    for (int i = 0; i < THREADS; i++) {
        DWORD code = 9;
        GetExitCodeThread(t[i], &code);
        if (code != 0)
            printf("thread %d ended with %lu\n", i, code);
        CloseHandle(t[i]);
    }
    printf("%ld packets taken, key sum %lld, %ld wrong\n", taken, (long long)sum, wrong);

    /* Pipe reads served by four threads: eight reads keep the pipe busy;
       each thread starts a new read when one completes. */
    server = CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 1, 4096, 4096, 0, NULL);
    HANDLE client = CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    printf("bound: %d\n", CreateIoCompletionPort(server, port, 5, 0) == port);
    for (int i = 0; i < THREADS; i++)
        t[i] = CreateThread(NULL, 0, serve, NULL, 0, NULL);
    for (int i = 0; i < READS; i++)
        issue(i);
    for (int m = 0; m < MESSAGES; m++) {
        char msg[32];
        DWORD n;
        int len = snprintf(msg, sizeof msg, "msg %d", m);
        WriteFile(client, msg, len, &n, NULL);
    }
    /* The reads still waiting end when the client closes. */
    while (messages < MESSAGES)
        Sleep(1);
    CloseHandle(client);
    while (broken < READS)
        Sleep(1);
    for (int i = 0; i < THREADS; i++)
        PostQueuedCompletionStatus(port, 0, 0, NULL);
    WaitForMultipleObjects(THREADS, t, TRUE, INFINITE);
    for (int i = 0; i < THREADS; i++)
        CloseHandle(t[i]);
    printf("%ld messages, number sum %lld, %ld reads ended by the closed pipe, %ld other\n", messages, (long long)total, broken, odd);
    CloseHandle(server);
    CloseHandle(port);

    /* One thread, step by step. */
    port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 0);
    HANDLE s = CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 1, 64, 64, 0, NULL);
    HANDLE c = CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    printf("server bound: %d\n", CreateIoCompletionPort(s, port, 11, 0) == port);
    printf("client bound: %d\n", CreateIoCompletionPort(c, port, 22, 0) == port);
    HANDLE again = CreateIoCompletionPort(c, port, 33, 0);
    DWORD e = GetLastError();
    printf("bound twice: %d, error %lu\n", again != NULL, e);
    OVERLAPPED ov[8];
    memset(ov, 0, sizeof ov);
    char buf[64];
    DWORD n;
    call("ReadFileEx on a bound file", ReadFileEx(s, buf, 10, &ov[7], NULL));
    take("nothing queued", port, ov);
    printf("port %s\n", state(port));

    /* A read that waits, then a write: two packets, the read's first. No
       event: the read's OVERLAPPED is filled in when its packet is
       taken. */
    call("read", ReadFile(s, buf, sizeof buf, NULL, &ov[0]));
    call("write", WriteFile(c, "abc", 3, &n, &ov[1]));
    printf("  read's Internal %#lx, server %s, port %s, port again %s\n", (unsigned long)ov[0].Internal, state(s), state(port), state(port));
    n = 77;
    call("  GetOverlappedResult", GetOverlappedResult(s, &ov[0], &n, FALSE));
    OVERLAPPED_ENTRY entries[4];
    ULONG got = 77;
    BOOL ok = GetQueuedCompletionStatusEx(port, entries, 4, &got, 0, FALSE);
    printf("GetQueuedCompletionStatusEx: %d, %lu entries\n", ok, got);
    for (ULONG i = 0; i < got; i++)
        printf("  key %lu, OVERLAPPED %d, Internal %#lx, %lu bytes\n", (unsigned long)entries[i].lpCompletionKey, (int)(entries[i].lpOverlapped - ov),
               (unsigned long)entries[i].Internal, entries[i].dwNumberOfBytesTransferred);
    printf("  read's Internal %#lx, server %s, data [%.3s]\n", (unsigned long)ov[0].Internal, state(s), buf);

    /* With an event, the OVERLAPPED and the event are set at once. */
    ov[0].hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    call("read with an event", ReadFile(s, buf, sizeof buf, NULL, &ov[0]));
    call("write", WriteFile(c, "defg", 4, &n, &ov[1]));
    printf("  read's Internal %#lx, event %s, server %s\n", (unsigned long)ov[0].Internal, state(ov[0].hEvent), state(s));
    take("packet", port, ov);
    take("packet", port, ov);
    CloseHandle(ov[0].hEvent);
    ov[0].hEvent = NULL;

    /* A message longer than the buffer: the read reports it pending. */
    call("write 10", WriteFile(c, "0123456789", 10, &n, &ov[1]));
    take("packet", port, ov);
    call("read 4", ReadFile(s, buf, 4, &n, &ov[2]));
    printf("  Internal %#lx, server %s\n", (unsigned long)ov[2].Internal, state(s));
    take("packet", port, ov);
    call("read the rest", ReadFile(s, buf, 64, &n, &ov[2]));
    take("packet", port, ov);

    /* Events with their low bit set: no packet. */
    HANDLE ev = CreateEventA(NULL, TRUE, FALSE, NULL);
    ov[3].hEvent = (HANDLE)((ULONG_PTR)ev | 1);
    call("write with a marked event", WriteFile(c, "q", 1, &n, &ov[3]));
    printf("  event %s\n", state(ev));
    take("no packet", port, ov);
    ov[3].hEvent = NULL;
    ReadFile(s, buf, 64, &n, &ov[3]);
    take("packet", port, ov);

    /* Cancelled I/O, and a read the closing client ends. */
    call("client read", ReadFile(c, buf, 64, NULL, &ov[4]));
    call("CancelIoEx", CancelIoEx(c, &ov[4]));
    take("packet", port, ov);
    call("CancelIoEx again", CancelIoEx(c, &ov[4]));

    /* Skip packets for I/O that succeeds at once. */
    call("SetFileCompletionNotificationModes", SetFileCompletionNotificationModes(s, FILE_SKIP_COMPLETION_PORT_ON_SUCCESS));
    WriteFile(c, "xy", 2, &n, &ov[1]);
    take("packet of the write", port, ov);
    call("read at once", ReadFile(s, buf, 64, &n, &ov[5]));
    take("no packet", port, ov);
    call("read that waits", ReadFile(s, buf, 64, NULL, &ov[5]));
    WriteFile(c, "zz", 2, &n, &ov[1]);
    take("packet", port, ov);
    take("packet", port, ov);
    WriteFile(c, "0123456789", 10, &n, &ov[1]);
    take("packet of the write", port, ov);
    call("short read at once", ReadFile(s, buf, 4, &n, &ov[5]));
    take("packet", port, ov);
    ReadFile(s, buf, 64, &n, &ov[5]);
    take("no packet", port, ov);

    call("server read", ReadFile(s, buf, 64, NULL, &ov[6]));
    CloseHandle(c);
    take("packet", port, ov);
    call("server read after the close", ReadFile(s, buf, 64, NULL, &ov[6]));
    take("no packet", port, ov);
    CloseHandle(s);

    /* Waiting on the port does not take a packet. */
    PostQueuedCompletionStatus(port, 1, 2, NULL);
    DWORD w = WaitForSingleObject(port, 0);
    printf("wait on the port: %lu, %s\n", w, state(port));
    take("packet", port, ov);
    printf("then %s\n", state(port));

    /* GetQueuedCompletionStatusEx: several at once, nothing, an APC. */
    for (int i = 1; i <= 3; i++)
        PostQueuedCompletionStatus(port, i, i, NULL);
    got = 77;
    ok = GetQueuedCompletionStatusEx(port, entries, 2, &got, 0, FALSE);
    printf("two of three: %d, %lu entries, keys %lu %lu\n", ok, got, (unsigned long)entries[0].lpCompletionKey, (unsigned long)entries[1].lpCompletionKey);
    ok = GetQueuedCompletionStatusEx(port, entries, 4, &got, 0, FALSE);
    printf("the last: %d, %lu entries, key %lu\n", ok, got, (unsigned long)entries[0].lpCompletionKey);
    got = 77;
    ok = GetQueuedCompletionStatusEx(port, entries, 4, &got, 10, FALSE);
    e = GetLastError();
    printf("none: %d, error %lu, %lu entries\n", ok, e, got);
    QueueUserAPC(apc, GetCurrentThread(), 0);
    got = 77;
    ok = GetQueuedCompletionStatusEx(port, entries, 4, &got, INFINITE, TRUE);
    e = GetLastError();
    printf("alertable, with an APC: %d, error %lu, %lu entries\n", ok, e, got);
    ok = GetQueuedCompletionStatusEx(port, entries, 0, &got, 0, FALSE);
    e = GetLastError();
    printf("room for none: %d, error %lu\n", ok, e);
    take("timed out", port, ov);

    /* Another handle keeps the port open. */
    HANDLE dup;
    DuplicateHandle(GetCurrentProcess(), port, GetCurrentProcess(), &dup, 0, FALSE, DUPLICATE_SAME_ACCESS);
    CloseHandle(port);
    call("post through the other handle", PostQueuedCompletionStatus(dup, 7, 8, NULL));
    take("packet", dup, ov);
    CloseHandle(dup);
    call("post to a closed handle", PostQueuedCompletionStatus(dup, 7, 8, NULL));
    take("closed handle", dup, ov);
    call("CreateIoCompletionPort with an existing port and no file", CreateIoCompletionPort(INVALID_HANDLE_VALUE, (HANDLE)4, 0, 0) != NULL);

    /* Only a handle opened for overlapped I/O can be bound to a port. */
    HANDLE sync = CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE, 1, 64, 64, 0, NULL);
    call("a pipe handle opened for synchronous I/O bound to a port", CreateIoCompletionPort(sync, NULL, 1, 0) != NULL);
    CloseHandle(sync);
    HANDLE nul = CreateFileA("NUL", GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    call("NUL opened for synchronous I/O bound to a port", CreateIoCompletionPort(nul, NULL, 1, 0) != NULL);
    CloseHandle(nul);
    return 0;
}
