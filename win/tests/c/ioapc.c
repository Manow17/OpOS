/* Completion routines (ReadFileEx, WriteFileEx) and cancelling I/O on
   named pipes: routines run as APCs of the thread that started the I/O, in
   the order the I/O completed, at its next alertable wait; CancelIo
   cancels only the calling thread's I/O, CancelIoEx any thread's; a
   thread's I/O is cancelled when it ends (its routines never run); a
   handle closing ends the I/O on it. An error returned at once (a read at
   the end of a file, or of NUL) is no completion: no routine runs; on a
   handle opened for synchronous I/O the status block and the event are
   written, on an asynchronous one neither. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define NAME "\\\\.\\pipe\\opos-ioapc"

static OVERLAPPED ovs[8];
static char bufs[8][32];

static void CALLBACK routine(DWORD error, DWORD n, OVERLAPPED *ov)
{
    int i = (int)(ov - ovs);
    printf("  routine for %d: error %lu, %lu bytes", i, error, n);
    if (i < 4 && n > 0)
        printf(" [%.*s]", (int)n, bufs[i]);
    printf(", hEvent %p\n", ov->hEvent);
}

static void CALLBACK apc_routine(ULONG_PTR arg)
{
    printf("  APC %lu\n", (unsigned long)arg);
}

static void call(const char *what, BOOL ok)
{
    DWORD e = ok ? 0 : GetLastError();
    printf("%s: %d, error %lu\n", what, ok, e);
}

static void alertable(const char *what, DWORD ms)
{
    DWORD r = SleepEx(ms, TRUE);
    printf("%s: SleepEx %lu\n", what, r);
}

static HANDLE s, c;

/* Starts a read with a routine and ends without waiting. */
static DWORD WINAPI leaver(void *arg)
{
    (void)arg;
    memset(&ovs[5], 0, sizeof ovs[5]);
    ovs[5].hEvent = (HANDLE)0x55;
    return ReadFileEx(s, bufs[5], 10, &ovs[5], routine);
}

/* Starts a read with a routine and waits for it, alertably. */
static DWORD WINAPI waiter(void *arg)
{
    HANDLE ready = (HANDLE)arg;
    memset(&ovs[6], 0, sizeof ovs[6]);
    ReadFileEx(c, bufs[6], 10, &ovs[6], routine);
    SetEvent(ready);
    DWORD r = SleepEx(INFINITE, TRUE);
    return r;
}

static DWORD WINAPI canceller(void *arg)
{
    return CancelIo((HANDLE)arg);
}

int main(void)
{
    s = CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 2, 64, 64, 0, NULL);
    c = CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    DWORD mode = PIPE_READMODE_MESSAGE;
    SetNamedPipeHandleState(c, &mode, NULL, NULL);

    /* A read that waits and a write that completes it: the routines run
       at the next alertable wait, the read's first. */
    ovs[0].hEvent = (HANDLE)0x1234; /* the application's to use */
    call("ReadFileEx", ReadFileEx(s, bufs[0], 10, &ovs[0], routine));
    printf("  Internal %#lx\n", (unsigned long)ovs[0].Internal);
    memcpy(bufs[1], "hello", 5);
    call("WriteFileEx", WriteFileEx(c, bufs[1], 5, &ovs[1], routine));
    printf("  Internal %#lx %#lx (no routine yet)\n", (unsigned long)ovs[0].Internal, (unsigned long)ovs[1].Internal);
    Sleep(0);
    printf("Sleep (not alertable) ran none\n");
    alertable("alertable", 0);
    alertable("again", 0);

    /* A message longer than the buffer: the routine gets no error. */
    WriteFile(c, "0123456789", 10, NULL, &ovs[7]);
    call("ReadFileEx of 4", ReadFileEx(s, bufs[2], 4, &ovs[2], routine));
    call("ReadFileEx of the rest", ReadFileEx(s, bufs[3], 20, &ovs[3], routine));
    alertable("alertable", 0);

    /* A wait that the routines end, even with its object signaled. */
    HANDLE ev = CreateEventA(NULL, TRUE, TRUE, NULL);
    ReadFileEx(s, bufs[0], 10, &ovs[0], routine);
    WriteFile(c, "x", 1, NULL, &ovs[7]);
    DWORD r = WaitForSingleObjectEx(ev, INFINITE, TRUE);
    printf("WaitForSingleObjectEx on a signaled event: %lu\n", r);
    r = WaitForSingleObjectEx(ev, INFINITE, TRUE);
    printf("again: %lu\n", r);

    /* Cancelling: the routine reports ERROR_OPERATION_ABORTED. */
    call("ReadFileEx", ReadFileEx(s, bufs[0], 10, &ovs[0], routine));
    call("CancelIo", CancelIo(s));
    alertable("alertable", 0);

    /* CancelIo in another thread leaves this thread's I/O alone;
       CancelIoEx cancels it. */
    memset(&ovs[4], 0, sizeof ovs[4]);
    ovs[4].hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    call("ReadFile", ReadFile(s, bufs[4], 10, NULL, &ovs[4]));
    HANDLE t = CreateThread(NULL, 0, canceller, s, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    DWORD code = 9;
    GetExitCodeThread(t, &code);
    CloseHandle(t);
    printf("CancelIo in another thread: %lu, Internal %#lx\n", code, (unsigned long)ovs[4].Internal);
    call("CancelIoEx", CancelIoEx(s, &ovs[4]));
    printf("  Internal %#lx, event %lu\n", (unsigned long)ovs[4].Internal, WaitForSingleObject(ovs[4].hEvent, 0));
    DWORD n = 77;
    call("  GetOverlappedResult", GetOverlappedResult(s, &ovs[4], &n, TRUE));
    call("CancelIoEx with nothing to cancel", CancelIoEx(s, &ovs[4]));
    call("CancelIoEx for the whole file, nothing to cancel", CancelIoEx(s, NULL));

    /* A thread that ends with its I/O pending: it is cancelled; the
       routine never runs. */
    t = CreateThread(NULL, 0, leaver, NULL, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    GetExitCodeThread(t, &code);
    CloseHandle(t);
    printf("thread's ReadFileEx: %lu; after it ended: Internal %#lx\n", code, (unsigned long)ovs[5].Internal);
    WriteFile(c, "still here", 10, NULL, &ovs[7]);
    alertable("alertable", 0);
    memset(bufs[4], 0, sizeof bufs[4]);
    ReadFile(s, bufs[4], 20, &n, &ovs[4]);
    GetOverlappedResult(s, &ovs[4], &n, TRUE);
    printf("the data is still there: %lu bytes [%.*s]\n", n, (int)n, bufs[4]);

    /* A routine runs in the thread that started the I/O. */
    HANDLE ready = CreateEventA(NULL, FALSE, FALSE, NULL);
    t = CreateThread(NULL, 0, waiter, ready, 0, NULL);
    WaitForSingleObject(ready, INFINITE);
    WriteFile(s, "to the thread", 13, NULL, &ovs[7]);
    WaitForSingleObject(t, INFINITE);
    GetExitCodeThread(t, &code);
    CloseHandle(t);
    printf("the thread's SleepEx: %lu; here: ", code);
    alertable("alertable", 0);

    /* GetOverlappedResultEx, alertable: an APC ends the wait. */
    memset(&ovs[4], 0, sizeof ovs[4]);
    ovs[4].hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    ReadFile(s, bufs[4], 10, NULL, &ovs[4]);
    WriteFileEx(c, "abc", 3, &ovs[1], routine);
    n = 77;
    BOOL ok = GetOverlappedResultEx(s, &ovs[4], &n, INFINITE, TRUE);
    DWORD e = ok ? 0 : GetLastError();
    printf("GetOverlappedResultEx (alertable): %d, error %lu, %lu bytes\n", ok, e, n);
    ok = GetOverlappedResultEx(s, &ovs[4], &n, INFINITE, TRUE);
    e = ok ? 0 : GetLastError();
    printf("again: %d, error %lu, %lu bytes\n", ok, e, n);

    /* GetOverlappedResultEx waits whenever it may wait alertably, even
       for an I/O that is done, and does not look at the status again
       after a wait. */
    OVERLAPPED done;
    memset(&done, 0, sizeof done);
    done.InternalHigh = 5;
    done.hEvent = CreateEventA(NULL, TRUE, TRUE, NULL);
    QueueUserAPC(apc_routine, GetCurrentThread(), 0);
    n = 77;
    ok = GetOverlappedResultEx(s, &done, &n, INFINITE, TRUE);
    e = ok ? 0 : GetLastError();
    printf("done, alertable, an APC queued: %d, error %lu, %lu bytes\n", ok, e, n);
    QueueUserAPC(apc_routine, GetCurrentThread(), 0);
    ok = GetOverlappedResultEx(s, &done, &n, 0, TRUE);
    e = ok ? 0 : GetLastError();
    printf("the same, no time to wait: %d, error %lu, %lu bytes\n", ok, e, n);
    ok = GetOverlappedResultEx(s, &done, &n, INFINITE, FALSE);
    e = ok ? 0 : GetLastError();
    printf("the same, not alertable: %d, error %lu, %lu bytes\n", ok, e, n);
    alertable("alertable", 0);
    ResetEvent(done.hEvent);
    ok = GetOverlappedResultEx(s, &done, &n, 20, TRUE);
    e = ok ? 0 : GetLastError();
    printf("done, event not signaled, alertable 20 ms: %d, error %lu\n", ok, e);
    SetEvent(done.hEvent);
    done.Internal = STATUS_PENDING;
    ok = GetOverlappedResultEx(s, &done, &n, INFINITE, FALSE);
    e = ok ? 0 : GetLastError();
    printf("still pending, event signaled: %d, error %lu, %lu bytes\n", ok, e, n);

    /* Closing the handle ends the I/O on it and on the other end. */
    ReadFileEx(s, bufs[0], 10, &ovs[0], routine);
    ReadFileEx(c, bufs[1], 10, &ovs[1], routine);
    CloseHandle(s);
    alertable("after the server closed", 0);
    call("WriteFileEx to the closed pipe", WriteFileEx(c, "x", 1, &ovs[2], routine));
    alertable("alertable", 0);
    CloseHandle(c);

    /* Errors returned at once. */
    const char *path = "opos-ioapc.tmp";
    HANDLE f = CreateFileA(path, GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    n = 0;
    WriteFile(f, "0123456789", 10, &n, NULL);
    memset(&ovs[0], 0, sizeof ovs[0]);
    ovs[0].Offset = 100;
    ovs[0].Internal = 0x1234;
    call("ReadFileEx past the end of a file", ReadFileEx(f, bufs[0], 16, &ovs[0], routine));
    printf("its status block: %#lx\n", (unsigned long)ovs[0].Internal);
    alertable("alertable", 0);
    CloseHandle(f);

    HANDLE nul = CreateFileA("NUL", GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, 0, NULL);
    memset(&ovs[1], 0, sizeof ovs[1]);
    ovs[1].Internal = 0x1234;
    call("ReadFileEx on NUL", ReadFileEx(nul, bufs[1], 16, &ovs[1], routine));
    printf("its status block: %#lx\n", (unsigned long)ovs[1].Internal);
    alertable("alertable", 0);
    ResetEvent(ev);
    memset(&ovs[1], 0, sizeof ovs[1]);
    ovs[1].hEvent = ev;
    n = 77;
    call("ReadFile on NUL with an OVERLAPPED", ReadFile(nul, bufs[1], 16, &n, &ovs[1]));
    printf("bytes %lu, status block %#lx, event %s\n", n, (unsigned long)ovs[1].Internal, WaitForSingleObject(ev, 0) == WAIT_OBJECT_0 ? "set" : "not set");
    CloseHandle(nul);
    nul = CreateFileA("NUL", GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    ResetEvent(ev);
    memset(&ovs[1], 0, sizeof ovs[1]);
    ovs[1].hEvent = ev;
    call("the same on NUL opened for overlapped I/O", ReadFile(nul, bufs[1], 16, &n, &ovs[1]));
    printf("status block %#lx, event %s, handle %s\n", (unsigned long)ovs[1].Internal, WaitForSingleObject(ev, 0) == WAIT_OBJECT_0 ? "set" : "not set",
           WaitForSingleObject(nul, 0) == WAIT_OBJECT_0 ? "signaled" : "not signaled");
    memset(&ovs[1], 0, sizeof ovs[1]);
    call("ReadFileEx on it", ReadFileEx(nul, bufs[1], 16, &ovs[1], routine));
    alertable("alertable", 0);
    CloseHandle(nul);

    return 0;
}
