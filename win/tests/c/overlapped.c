/* Overlapped I/O on disk files: handles opened with FILE_FLAG_OVERLAPPED,
   reads and writes at offsets given in the OVERLAPPED, completion through
   its event or through the file handle (file handles are waitable objects,
   signaled when an I/O completes), GetOverlappedResult(Ex), the end of the
   file, OVERLAPPED with a handle opened for synchronous I/O, completion
   routines (ReadFileEx, WriteFileEx) and a completion port. Whether a disk
   I/O completes at once or later is up to the system: the program prints
   only what does not depend on it. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static const char *state(HANDLE h)
{
    DWORD r = WaitForSingleObject(h, 0);
    return r == WAIT_OBJECT_0 ? "signaled" : r == WAIT_TIMEOUT ? "not signaled" : "wait failed";
}

/* An overlapped call's start: done at once or pending are both fine. */
static const char *started(BOOL ok)
{
    if (ok)
        return "started";
    DWORD e = GetLastError();
    static char buf[32];
    if (e == ERROR_IO_PENDING)
        return "started";
    snprintf(buf, sizeof buf, "error %lu", e);
    return buf;
}

static void result(const char *what, HANDLE h, OVERLAPPED *ov)
{
    DWORD n = 77;
    SetLastError(0);
    BOOL ok = GetOverlappedResult(h, ov, &n, TRUE);
    DWORD e = ok ? 0 : GetLastError();
    printf("%s: %d, %lu bytes, error %lu, Internal %#lx, done %d\n", what, ok, n, e, (unsigned long)ov->Internal, HasOverlappedIoCompleted(ov));
}

static int routine_calls;

static void CALLBACK routine(DWORD error, DWORD n, OVERLAPPED *ov)
{
    routine_calls++;
    printf("  completion routine: error %lu, %lu bytes, hEvent %p\n", error, n, ov->hEvent);
}

int main(void)
{
    const char *name = "overlapped.tmp";
    DeleteFileA(name);
    HANDLE s = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    printf("new handle for synchronous I/O: %s\n", state(s));
    DWORD n;
    WriteFile(s, "0123456789abcdefghij", 20, &n, NULL);
    printf("after a write: %s\n", state(s));

    /* OVERLAPPED on a handle for synchronous I/O: done at once, offset
       taken from it; the end of the file is ERROR_HANDLE_EOF. */
    char buf[64];
    OVERLAPPED ov;
    memset(&ov, 0, sizeof ov);
    ov.Offset = 5;
    ov.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    memset(buf, 0, sizeof buf);
    BOOL ok = ReadFile(s, buf, 4, &n, &ov);
    printf("synchronous handle, offset 5: %d, %lu [%s], Internal %#lx, InternalHigh %lu, event %s\n", ok, n, buf,
           (unsigned long)ov.Internal, (unsigned long)ov.InternalHigh, state(ov.hEvent));
    ov.Offset = 100;
    ResetEvent(ov.hEvent);
    SetLastError(0);
    ok = ReadFile(s, buf, 4, &n, &ov);
    DWORD e0 = GetLastError();
    printf("synchronous handle, past the end: %d, error %lu, Internal %#lx, event %s, file %s\n", ok, e0, (unsigned long)ov.Internal,
           state(ov.hEvent), state(s));
    LARGE_INTEGER pos = {0}, now;
    SetFilePointerEx(s, pos, &now, FILE_CURRENT);
    printf("file position: %lld\n", now.QuadPart);
    CloseHandle(s);

    /* A handle for overlapped I/O. */
    HANDLE a = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    printf("new handle for overlapped I/O: %s\n", state(a));
    SetLastError(0);
    ok = ReadFile(a, buf, 4, &n, NULL);
    printf("ReadFile without an OVERLAPPED: %d, error %lu\n", ok, GetLastError());
    /* No event: the file handle is signaled when the I/O completes. */
    memset(&ov, 0, sizeof ov);
    ov.Offset = 10;
    memset(buf, 0, sizeof buf);
    printf("read at 10: %s\n", started(ReadFile(a, buf, 6, NULL, &ov)));
    result("  result", a, &ov);
    printf("  data [%s], file %s\n", buf, state(a));
    /* With an event: the event is signaled, not the file handle. */
    memset(&ov, 0, sizeof ov);
    ov.hEvent = CreateEventA(NULL, TRUE, TRUE, NULL);
    ov.Offset = 20;
    printf("write at 20: %s\n", started(WriteFile(a, "KLMNOP", 6, NULL, &ov)));
    WaitForSingleObject(ov.hEvent, INFINITE);
    printf("  event %s, file %s\n", state(ov.hEvent), state(a));
    result("  result", a, &ov);
    /* Several writes at once, at different offsets. */
    OVERLAPPED w[4];
    HANDLE ev[4];
    for (int i = 0; i < 4; i++) {
        memset(&w[i], 0, sizeof w[i]);
        w[i].Offset = 30 + 3 * i;
        ev[i] = w[i].hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
        char piece[4];
        snprintf(piece, sizeof piece, "<%d>", i);
        printf("write %d: %s\n", i, started(WriteFile(a, piece, 3, NULL, &w[i])));
    }
    printf("all writes: %lu\n", WaitForMultipleObjects(4, ev, TRUE, INFINITE));
    for (int i = 0; i < 4; i++) {
        GetOverlappedResult(a, &w[i], &n, FALSE);
        printf("  write %d: %lu bytes\n", i, n);
    }
    /* The end of the file. */
    memset(&ov, 0, sizeof ov);
    ov.Offset = 1000;
    printf("read at 1000: %s\n", started(ReadFile(a, buf, 4, NULL, &ov)));
    result("  result", a, &ov);
    /* A read of 0 bytes. */
    memset(&ov, 0, sizeof ov);
    printf("read of 0 bytes: %s\n", started(ReadFile(a, buf, 0, NULL, &ov)));
    result("  result", a, &ov);
    /* GetOverlappedResultEx with no time to wait on a finished I/O. */
    n = 0;
    ok = GetOverlappedResultEx(a, &ov, &n, 0, FALSE);
    printf("GetOverlappedResultEx (0 ms): %d, %lu bytes\n", ok, n);
    /* An I/O still to be done reads as incomplete. */
    OVERLAPPED fake;
    memset(&fake, 0, sizeof fake);
    fake.Internal = 0x103;
    SetLastError(0);
    ok = GetOverlappedResult(a, &fake, &n, FALSE);
    printf("GetOverlappedResult on a pending OVERLAPPED: %d, error %lu\n", ok, GetLastError());
    fake.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    SetLastError(0);
    ok = GetOverlappedResultEx(a, &fake, &n, 10, FALSE);
    printf("GetOverlappedResultEx (10 ms): %d, error %lu\n", ok, GetLastError());
    SetLastError(0);
    ok = CancelIoEx(a, NULL);
    DWORD e = GetLastError();
    printf("CancelIoEx with nothing to cancel: %d, error %lu\n", ok, e);
    ok = CancelIo(a);
    printf("CancelIo with nothing to cancel: %d\n", ok);

    /* Completion routines: they run in the next alertable wait. */
    memset(&ov, 0, sizeof ov);
    ov.Offset = 0;
    ov.hEvent = (HANDLE)0x1234; /* the application's to use */
    memset(buf, 0, sizeof buf);
    ok = ReadFileEx(a, buf, 10, &ov, routine);
    printf("ReadFileEx: %d, routine run %d times\n", ok, routine_calls);
    DWORD wr_ = SleepEx(0, TRUE);
    printf("SleepEx: %lu, routine run %d times, [%s]\n", wr_, routine_calls, buf);
    memset(&ov, 0, sizeof ov);
    ov.Offset = 2000;
    ok = ReadFileEx(a, buf, 10, &ov, routine);
    printf("ReadFileEx past the end: %d\n", ok);
    wr_ = WaitForSingleObjectEx(GetCurrentProcess(), 0, TRUE);
    printf("WaitForSingleObjectEx: %lu\n", wr_);
    memset(&ov, 0, sizeof ov);
    ov.Offset = 40;
    ok = WriteFileEx(a, "!!", 2, &ov, routine);
    printf("WriteFileEx: %d\n", ok);
    wr_ = SleepEx(0, TRUE);
    printf("SleepEx: %lu\n", wr_);
    wr_ = SleepEx(0, TRUE);
    printf("SleepEx again: %lu\n", wr_);

    /* A completion port: every I/O on the file queues a packet. */
    HANDLE port = CreateIoCompletionPort(a, NULL, 42, 0);
    printf("port: %s, %s\n", port ? "made" : "failed", state(port));
    SetLastError(0);
    ok = ReadFileEx(a, buf, 4, &ov, routine);
    e = GetLastError();
    printf("ReadFileEx on a file with a port: %d, error %lu\n", ok, e);
    /* Without an event, the OVERLAPPED is filled in (and the file handle
       signaled) when the packet is taken. The two may complete in either
       order. */
    memset(&w[0], 0, sizeof w[0]);
    memset(&w[1], 0, sizeof w[1]);
    w[1].Offset = 1;
    char rbuf[8] = "";
    printf("read: %s\n", started(ReadFile(a, rbuf, 5, NULL, &w[0])));
    printf("write: %s\n", started(WriteFile(a, "z", 1, NULL, &w[1])));
    DWORD bytes[2] = {0, 0};
    ULONG_PTR keys[2] = {0, 0};
    for (int i = 0; i < 2; i++) {
        ULONG_PTR key = 0;
        OVERLAPPED *got = NULL;
        n = 0;
        ok = GetQueuedCompletionStatus(port, &n, &key, &got, INFINITE);
        int which = got == &w[0] ? 0 : got == &w[1] ? 1 : -1;
        if (!ok || which < 0) {
            printf("  packet: %d, OVERLAPPED %d\n", ok, which);
        } else {
            bytes[which] = n;
            keys[which] = key;
        }
    }
    printf("  read: %lu bytes, key %lu, Internal %#lx, done %d\n", bytes[0], (unsigned long)keys[0], (unsigned long)w[0].Internal, HasOverlappedIoCompleted(&w[0]));
    printf("  write: %lu bytes, key %lu, Internal %#lx\n", bytes[1], (unsigned long)keys[1], (unsigned long)w[1].Internal);
    printf("  file handle: %s\n", state(a));
    ULONG_PTR key = 7;
    OVERLAPPED *got = &ov;
    n = 7;
    SetLastError(0);
    ok = GetQueuedCompletionStatus(port, &n, &key, &got, 0);
    e = GetLastError();
    printf("no more packets: %d, error %lu, %lu bytes, key %lu, OVERLAPPED %p\n", ok, e, n, (unsigned long)key, (void *)got);
    memset(&w[0], 0, sizeof w[0]);
    w[0].Offset = 5000;
    printf("read past the end: %s\n", started(ReadFile(a, buf, 5, NULL, &w[0])));
    ok = GetQueuedCompletionStatus(port, &n, &key, &got, INFINITE);
    e = ok ? 0 : GetLastError();
    printf("  packet: %d, error %lu, %lu bytes, OVERLAPPED %d, Internal %#lx\n", ok, e, n, got == &w[0], (unsigned long)w[0].Internal);
    CloseHandle(a);
    CloseHandle(port);

    s = CreateFileA(name, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    memset(buf, 0, sizeof buf);
    ReadFile(s, buf, sizeof buf - 1, &n, NULL);
    printf("file now: %lu bytes [%s]\n", n, buf);
    CloseHandle(s);
    DeleteFileA(name);

    /* Anonymous pipes and the null device are file objects too. */
    HANDLE r, wr;
    CreatePipe(&r, &wr, NULL, 0);
    printf("anonymous pipe: read end %s, write end %s\n", state(r), state(wr));
    WriteFile(wr, "x", 1, &n, NULL);
    ReadFile(r, buf, 1, &n, NULL);
    printf("after I/O: read end %s, write end %s\n", state(r), state(wr));
    CloseHandle(wr);
    SetLastError(0);
    ok = ReadFile(r, buf, 1, &n, NULL);
    e = GetLastError();
    printf("read at the end: %d, error %lu, read end %s\n", ok, e, state(r));
    CloseHandle(r);
    HANDLE nul = CreateFileA("NUL", GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    printf("NUL: %s\n", state(nul));
    CloseHandle(nul);
    return 0;
}
