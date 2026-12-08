/* Named pipes in one process: creating instances (and the errors for the
   wrong parameters), the states an instance goes through (listening,
   connected, closing, disconnected) and what reads, writes, peeks and
   ConnectNamedPipe do in each, overlapped ConnectNamedPipe and reads,
   messages and bytes, the buffer quota (writes that wait for the reader),
   read modes, information about pipes, TransactNamedPipe, CallNamedPipe
   (answered by a second thread), cancelling, and WaitNamedPipe while the
   pipe goes away (a new pipe of that name may then have other settings). */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define NAME "\\\\.\\pipe\\opos-npipes"

static const char *state(HANDLE h)
{
    DWORD r = WaitForSingleObject(h, 0);
    return r == WAIT_OBJECT_0 ? "signaled" : r == WAIT_TIMEOUT ? "not signaled" : "wait failed";
}

static void show(const char *what, BOOL ok)
{
    DWORD e = ok ? 0 : GetLastError();
    printf("%s: %d, error %lu\n", what, ok, e);
}

static void made(const char *what, HANDLE h)
{
    DWORD e = GetLastError();
    printf("%s: %s, error %lu\n", what, h == INVALID_HANDLE_VALUE ? "failed" : "made", e);
}

/* The result of an overlapped call once it is done. */
static void finish(const char *what, HANDLE h, OVERLAPPED *ov, const char *data)
{
    DWORD n = 77;
    BOOL ok = GetOverlappedResult(h, ov, &n, TRUE);
    DWORD e = ok ? 0 : GetLastError();
    if (data)
        printf("%s: %d, error %lu, %lu bytes [%.*s]\n", what, ok, e, n, (int)n, data);
    else
        printf("%s: %d, error %lu, %lu bytes\n", what, ok, e, n);
}

/* An overlapped call's immediate result. */
static void start(const char *what, BOOL ok)
{
    DWORD e = ok ? 0 : GetLastError();
    printf("%s: %d, error %lu\n", what, ok, e);
}

static void peek(const char *what, HANDLE h)
{
    char buf[128];
    DWORD n = 77, avail = 77, left = 77;
    BOOL ok = PeekNamedPipe(h, buf, 3, &n, &avail, &left);
    DWORD e = ok ? 0 : GetLastError();
    if (ok)
        printf("%s: %lu bytes [%.*s], %lu available, %ld left in the message\n", what, n, (int)n, buf, avail, (long)left);
    else
        printf("%s: error %lu\n", what, e);
}

static void info(const char *what, HANDLE h)
{
    DWORD flags = 77, out = 77, in = 77, max = 77, st = 77, cur = 77;
    BOOL ok = GetNamedPipeInfo(h, &flags, &out, &in, &max);
    BOOL ok2 = GetNamedPipeHandleStateA(h, &st, &cur, NULL, NULL, NULL, 0);
    printf("%s: %d flags %#lx, out %lu, in %lu, max %lu; %d state %#lx, %lu instances\n", what, ok, flags, out, in, max, ok2, st, cur);
}

static DWORD WINAPI answer(void *arg)
{
    /* The server of CallNamedPipe: one request, one answer. */
    HANDLE h = (HANDLE)arg;
    char buf[64];
    DWORD n = 0;
    if (!ConnectNamedPipe(h, NULL) && GetLastError() != ERROR_PIPE_CONNECTED)
        return 1;
    if (!ReadFile(h, buf, sizeof buf, &n, NULL))
        return 2;
    char reply[96];
    int len = snprintf(reply, sizeof reply, "answer to [%.*s]", (int)n, buf);
    WriteFile(h, reply, len, &n, NULL);
    FlushFileBuffers(h);
    /* Wait for the client to close before disconnecting. */
    ReadFile(h, buf, sizeof buf, &n, NULL);
    DisconnectNamedPipe(h);
    return 0;
}

static volatile LONG wait_done;
static volatile BOOL wait_ok = 77;
static volatile DWORD wait_error = 77;

static DWORD WINAPI wait_pipe(void *arg)
{
    (void)arg;
    BOOL ok = WaitNamedPipeA(NAME, 5000);
    DWORD e = ok ? 0 : GetLastError();
    wait_ok = ok;
    wait_error = e;
    wait_done = 1;
    return 0;
}

int main(void)
{
    char buf[256];
    DWORD n;
    BOOL ok;

    /* Creating. */
    HANDLE s = CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 2, 64, 64, 0, NULL);
    made("server", s);
    printf("  %s, file type %lu\n", state(s), GetFileType(s));
    made("maximum 0", CreateNamedPipeA("\\\\.\\pipe\\opos-npipes-x", PIPE_ACCESS_DUPLEX, 0, 0, 64, 64, 0, NULL));
    made("maximum 256", CreateNamedPipeA("\\\\.\\pipe\\opos-npipes-x", PIPE_ACCESS_DUPLEX, 0, 256, 64, 64, 0, NULL));
    made("not a pipe name", CreateNamedPipeA("\\\\.\\pipx\\opos-npipes-x", PIPE_ACCESS_DUPLEX, 0, 1, 64, 64, 0, NULL));
    made("message reads of a byte pipe", CreateNamedPipeA("\\\\.\\pipe\\opos-npipes-x", PIPE_ACCESS_DUPLEX, PIPE_READMODE_MESSAGE, 1, 64, 64, 0, NULL));
    made("first instance again", CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_MESSAGE, 2, 64, 64, 0, NULL));
    made("other direction", CreateNamedPipeA(NAME, PIPE_ACCESS_INBOUND, PIPE_TYPE_MESSAGE, 2, 64, 64, 0, NULL));
    HANDLE s2 = CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX, PIPE_TYPE_MESSAGE, 2, 64, 64, 0, NULL);
    made("second instance", s2);
    made("third instance", CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX, PIPE_TYPE_MESSAGE, 2, 64, 64, 0, NULL));
    info("server", s);
    CloseHandle(s2);
    info("server", s);

    /* Listening. */
    show("WaitNamedPipe (an instance listens)", WaitNamedPipeA(NAME, 0));
    show("WaitNamedPipe (no such pipe)", WaitNamedPipeA("\\\\.\\pipe\\opos-no-such-pipe", 0));
    OVERLAPPED any;
    memset(&any, 0, sizeof any);
    start("read while listening", ReadFile(s, buf, 10, NULL, &any));
    start("write while listening", WriteFile(s, "x", 1, NULL, &any));
    peek("peek while listening", s);
    OVERLAPPED c1, c2;
    memset(&c1, 0, sizeof c1);
    memset(&c2, 0, sizeof c2);
    c1.hEvent = CreateEventA(NULL, TRUE, TRUE, NULL);
    c2.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    start("ConnectNamedPipe", ConnectNamedPipe(s, &c1));
    printf("  event %s, server %s, Internal %#lx\n", state(c1.hEvent), state(s), (unsigned long)c1.Internal);
    start("ConnectNamedPipe again", ConnectNamedPipe(s, &c2));

    /* A client connects (names ignore case). */
    HANDLE c = CreateFileA("\\\\.\\PIPE\\OPOS-NPIPES", GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    made("client", c);
    printf("  type %lu, events %s %s\n", GetFileType(c), state(c1.hEvent), state(c2.hEvent));
    finish("  first ConnectNamedPipe", s, &c1, NULL);
    finish("  second ConnectNamedPipe", s, &c2, NULL);
    made("another client", CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL));
    show("WaitNamedPipe (busy, 30 ms)", WaitNamedPipeA(NAME, 30));
    memset(&c1, 0, sizeof c1);
    start("ConnectNamedPipe when connected", ConnectNamedPipe(s, &c1));
    printf("  Internal %#lx\n", (unsigned long)c1.Internal);
    info("server", s);
    info("client", c);

    /* Messages. */
    OVERLAPPED r, w;
    memset(&r, 0, sizeof r);
    memset(&w, 0, sizeof w);
    r.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    w.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    start("read of an empty pipe", ReadFile(s, buf, 4, NULL, &r));
    printf("  event %s, server %s\n", state(r.hEvent), state(s));
    start("client writes 10 bytes", WriteFile(c, "0123456789", 10, &n, &w));
    printf("  read's event %s\n", state(r.hEvent));
    finish("  read of 4", s, &r, buf);
    peek("peek", s);
    start("read the rest", ReadFile(s, buf, 100, &n, &r));
    printf("  %lu bytes [%.*s]\n", n, (int)n, buf);
    WriteFile(c, "abc", 3, &n, &w);
    WriteFile(c, "defgh", 5, &n, &w);
    WriteFile(c, "", 0, &n, &w);
    WriteFile(c, "ij", 2, &n, &w);
    peek("four messages", s);
    for (int i = 0; i < 4; i++) {
        ok = ReadFile(s, buf, 100, &n, &r);
        printf("  message %d: %d, %lu bytes [%.*s]\n", i, ok, n, (int)n, buf);
    }
    start("read of 0 bytes", ReadFile(s, buf, 0, NULL, &r));
    WriteFile(c, "xyz", 3, &n, &w);
    finish("  with a message waiting", s, &r, NULL);
    start("read of 0 bytes again", ReadFile(s, buf, 0, NULL, &r));
    finish("  result", s, &r, NULL);
    peek("  the message is still there", s);
    ReadFile(s, buf, 100, &n, &r);
    start("a read to cancel", ReadFile(s, buf, 100, NULL, &r));
    show("CancelIo", CancelIo(s));
    finish("  result", s, &r, NULL);

    /* Read modes: the client reads bytes, across messages, until it
       switches to messages. */
    WriteFile(s, "XYZ", 3, &n, &w);
    WriteFile(s, "UVW", 3, &n, &w);
    peek("client peeks", c);
    ok = ReadFile(c, buf, 100, &n, &r);
    printf("client reads bytes: %d, %lu bytes [%.*s]\n", ok, n, (int)n, buf);
    DWORD mode = PIPE_READMODE_MESSAGE;
    show("SetNamedPipeHandleState (messages)", SetNamedPipeHandleState(c, &mode, NULL, NULL));
    DWORD collect = 1;
    show("SetNamedPipeHandleState (collection count)", SetNamedPipeHandleState(c, NULL, &collect, NULL));
    info("client", c);
    WriteFile(s, "XYZ", 3, &n, &w);
    WriteFile(s, "UVW", 3, &n, &w);
    ok = ReadFile(c, buf, 100, &n, &r);
    printf("client reads a message: %d, %lu bytes [%.*s]\n", ok, n, (int)n, buf);
    ReadFile(c, buf, 100, &n, &r);

    /* The quota: a write waits until what is queued up to its end fits in
       the 64-byte buffer; its data can be read meanwhile. */
    char big[200];
    for (int i = 0; i < 200; i++)
        big[i] = (char)('a' + i % 26);
    OVERLAPPED w1, w2;
    memset(&w1, 0, sizeof w1);
    memset(&w2, 0, sizeof w2);
    w1.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    w2.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    start("write 100 bytes", WriteFile(c, big, 100, NULL, &w1));
    start("write 10 more", WriteFile(c, big, 10, NULL, &w2));
    peek("peek", s);
    for (int i = 0; i < 4; i++) {
        ok = ReadFile(s, buf, 35, &n, &r);
        DWORD e = ok ? 0 : GetLastError();
        if (!ok && e == ERROR_IO_PENDING) {
            ok = GetOverlappedResult(s, &r, &n, TRUE);
            e = ok ? 0 : GetLastError();
        }
        printf("  read: %d, error %lu, %lu bytes; writes %s, %s\n", ok, e, n, state(w1.hEvent), state(w2.hEvent));
    }
    finish("  first write", c, &w1, NULL);
    finish("  second write", c, &w2, NULL);

    /* Transactions: a write and a read in one call (messages only). */
    OVERLAPPED t;
    memset(&t, 0, sizeof t);
    t.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    char reply[64];
    start("TransactNamedPipe", TransactNamedPipe(c, "question", 8, reply, sizeof reply, NULL, &t));
    ok = ReadFile(s, buf, 100, &n, &r);
    printf("  the server gets: %d [%.*s]\n", ok, (int)n, buf);
    WriteFile(s, "the answer", 10, &n, &w);
    finish("  transaction", c, &t, reply);
    WriteFile(s, "pending data", 12, &n, &w);
    start("TransactNamedPipe with data waiting", TransactNamedPipe(c, "q", 1, reply, sizeof reply, NULL, &t));
    ReadFile(c, buf, 100, &n, &r);
    start("TransactNamedPipe, short answer buffer", TransactNamedPipe(c, "q2", 2, reply, 4, NULL, &t));
    ReadFile(s, buf, 100, &n, &r);
    WriteFile(s, "a long answer", 13, &n, &w);
    finish("  transaction", c, &t, reply);
    ok = ReadFile(c, buf, 100, &n, &r);
    printf("  the rest: %d, %lu bytes [%.*s]\n", ok, n, (int)n, buf);
    mode = 0;
    SetNamedPipeHandleState(c, &mode, NULL, NULL);
    start("TransactNamedPipe reading bytes", TransactNamedPipe(c, "q", 1, reply, sizeof reply, NULL, &t));

    /* Disconnecting. */
    show("DisconnectNamedPipe", DisconnectNamedPipe(s));
    start("client read", ReadFile(c, buf, 10, NULL, &r));
    start("client write", WriteFile(c, "x", 1, NULL, &w));
    peek("client peek", c);
    start("server read", ReadFile(s, buf, 10, NULL, &r));
    start("server write", WriteFile(s, "x", 1, NULL, &w));
    peek("server peek", s);
    show("DisconnectNamedPipe again", DisconnectNamedPipe(s));
    show("WaitNamedPipe (disconnected)", WaitNamedPipeA(NAME, 20));
    made("client while disconnected", CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL));
    show("DisconnectNamedPipe on a client", DisconnectNamedPipe(c));
    start("ConnectNamedPipe on a client", ConnectNamedPipe(c, &c1));
    CloseHandle(c);
    memset(&c1, 0, sizeof c1);
    c1.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    start("ConnectNamedPipe", ConnectNamedPipe(s, &c1));
    show("DisconnectNamedPipe while listening", DisconnectNamedPipe(s));
    finish("  ConnectNamedPipe", s, &c1, NULL);
    start("ConnectNamedPipe", ConnectNamedPipe(s, &c1));
    c = CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    made("new client", c);
    finish("  ConnectNamedPipe", s, &c1, NULL);

    /* The client goes: the server reads what is left, then the end. */
    start("server read", ReadFile(s, buf, 10, NULL, &r));
    WriteFile(c, "last", 4, &n, &w);
    finish("  result", s, &r, buf);
    WriteFile(c, "left over", 9, &n, &w);
    start("server read", ReadFile(s, buf, 3, NULL, &r));
    finish("  result", s, &r, buf);
    CloseHandle(c);
    info("server", s);
    peek("peek", s);
    ok = ReadFile(s, buf, 100, &n, &r);
    printf("read: %d, %lu bytes [%.*s]\n", ok, n, (int)n, buf);
    start("read", ReadFile(s, buf, 10, NULL, &r));
    start("write", WriteFile(s, "x", 1, NULL, &w));
    peek("peek", s);
    start("ConnectNamedPipe", ConnectNamedPipe(s, &c1));
    show("WaitNamedPipe (closing)", WaitNamedPipeA(NAME, 20));
    /* A read waiting when the client goes. */
    show("DisconnectNamedPipe", DisconnectNamedPipe(s));
    ConnectNamedPipe(s, &c1);
    c = CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    start("server read", ReadFile(s, buf, 10, NULL, &r));
    CloseHandle(c);
    finish("  when the client closes", s, &r, NULL);
    CloseHandle(s);
    show("WaitNamedPipe (gone)", WaitNamedPipeA(NAME, 0));

    /* A byte pipe: writes run together; a read takes what is there. */
    s = CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE, 1, 64, 64, 0, NULL);
    c = CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    info("byte server", s);
    WriteFile(c, "abc", 3, &n, NULL);
    WriteFile(c, "", 0, &n, NULL);
    WriteFile(c, "defgh", 5, &n, NULL);
    peek("peek", s);
    ok = ReadFile(s, buf, 6, &n, NULL);
    printf("read 6: %d, %lu bytes [%.*s]\n", ok, n, (int)n, buf);
    ok = ReadFile(s, buf, 100, &n, NULL);
    printf("read the rest: %d, %lu bytes [%.*s]\n", ok, n, (int)n, buf);
    mode = PIPE_READMODE_MESSAGE;
    show("message reads of a byte pipe", SetNamedPipeHandleState(c, &mode, NULL, NULL));
    /* A client with read access only, on a new instance. */
    CloseHandle(c);
    CloseHandle(s);
    s = CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE, 1, 64, 64, 0, NULL);
    c = CreateFileA(NAME, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    made("client for reading", c);
    show("its write", WriteFile(c, "x", 1, &n, NULL));
    WriteFile(s, "to the client", 13, &n, NULL);
    ok = ReadFile(c, buf, 100, &n, NULL);
    printf("its read: %d, %lu bytes [%.*s]\n", ok, n, (int)n, buf);
    CloseHandle(c);
    CloseHandle(s);

    /* CallNamedPipe, answered by another thread. */
    s = CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 1, 64, 64, 0, NULL);
    HANDLE th = CreateThread(NULL, 0, answer, s, 0, NULL);
    memset(reply, 0, sizeof reply);
    n = 0;
    ok = CallNamedPipeA(NAME, "hello", 5, reply, sizeof reply, &n, NMPWAIT_WAIT_FOREVER);
    DWORD e = ok ? 0 : GetLastError();
    WaitForSingleObject(th, INFINITE);
    DWORD code = 99;
    GetExitCodeThread(th, &code);
    printf("CallNamedPipe: %d, error %lu, %lu bytes [%.*s], server thread %lu\n", ok, e, n, (int)n, reply, code);
    CloseHandle(th);
    CloseHandle(s);
    ok = CallNamedPipeA(NAME, "hello", 5, reply, sizeof reply, &n, 0);
    e = ok ? 0 : GetLastError();
    printf("CallNamedPipe without a pipe: %d, error %lu\n", ok, e);

    /* WaitNamedPipe while the pipe goes away: the waiter fails at once
       with ERROR_FILE_NOT_FOUND, and the name is free for a new pipe. */
    s = CreateNamedPipeA(NAME, PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE, 1, 512, 512, 0, NULL);
    c = CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    th = CreateThread(NULL, 0, wait_pipe, NULL, 0, NULL);
    Sleep(200);
    printf("WaitNamedPipe while the only instance is connected: still waiting: %s\n", wait_done ? "no" : "yes");
    CloseHandle(c);
    CloseHandle(s);
    DWORD waited = WaitForSingleObject(th, 2000);
    printf("the pipe gone: the waiter returned at once: %s, %d, error %lu\n", waited == WAIT_OBJECT_0 ? "yes" : "no", wait_ok, wait_error);
    s = CreateNamedPipeA(NAME, PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE, 4, 512, 512, 0, NULL);
    e = s == INVALID_HANDLE_VALUE ? GetLastError() : 0;
    DWORD flags = 0, most = 0;
    GetNamedPipeInfo(s, &flags, NULL, NULL, &most);
    printf("a new pipe of that name, other settings: %s, error %lu, flags %lu, max instances %lu\n", s != INVALID_HANDLE_VALUE ? "created" : "failed", e, flags, most);
    CloseHandle(s);
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);
    return 0;
}
