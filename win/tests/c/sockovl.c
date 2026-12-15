/* Overlapped WSARecv, WSASend, WSARecvFrom and WSASendTo with events and
   completion routines: what each call and WSAGetOverlappedResult report
   while a request is pending, the order requests complete in, scatter and
   gather buffers, cancelling (CancelIo, CancelIoEx), the peer closing
   gracefully and abortively, the socket closed under a request, datagrams
   (the sender's address, one longer than the buffer) and a socket made
   without WSA_FLAG_OVERLAPPED. Compared with Windows. */
// libs: ws2_32
#include "helpers/sock.h"

/* The OVERLAPPED's status and count, as the kernel left them. */
static void show_ov(const char *what, WSAOVERLAPPED *ov)
{
    printf("%s: Internal 0x%08lx, InternalHigh %llu\n", what, (unsigned long)ov->Internal, (unsigned long long)ov->InternalHigh);
}

/* WSAGetOverlappedResult (waiting or not). */
static void result(const char *what, SOCKET s, WSAOVERLAPPED *ov, BOOL wait)
{
    DWORD n = 0, flags = 0;
    WSASetLastError(0);
    BOOL ok = WSAGetOverlappedResult(s, ov, &n, wait, &flags);
    int e = WSAGetLastError();
    if (ok)
        printf("%s: done, %lu bytes, flags %lu\n", what, n, flags);
    else
        printf("%s: FALSE, error %d\n", what, e);
}

/* kernel32's GetOverlappedResult on the same request. */
static void k32_result(const char *what, SOCKET s, WSAOVERLAPPED *ov)
{
    DWORD n = 0;
    SetLastError(0);
    BOOL ok = GetOverlappedResult((HANDLE)s, ov, &n, FALSE);
    DWORD e = GetLastError();
    if (ok)
        printf("%s: done, %lu bytes\n", what, n);
    else
        printf("%s: FALSE, error %lu\n", what, e);
}

static void waited(const char *what, HANDLE ev, DWORD ms)
{
    DWORD r = WaitForSingleObject(ev, ms);
    printf("%s: %s\n", what, r == WAIT_OBJECT_0 ? "signaled" : r == WAIT_TIMEOUT ? "not signaled" : "wait failed");
}

/* An overlapped receive into `buf`; prints what the call returned. */
static int post_recv(const char *what, SOCKET s, char *buf, ULONG len, WSAOVERLAPPED *ov, LPWSAOVERLAPPED_COMPLETION_ROUTINE routine)
{
    WSABUF b = {len, buf};
    DWORD n = 0, flags = 0;
    WSASetLastError(0);
    int r = WSARecv(s, &b, 1, &n, &flags, ov, routine);
    int e = WSAGetLastError();
    if (r == 0)
        printf("%s: 0 (at once), %lu bytes\n", what, n);
    else
        printf("%s: %d, error %d\n", what, r, e);
    return r;
}

static int post_send(const char *what, SOCKET s, const char *buf, ULONG len, WSAOVERLAPPED *ov)
{
    WSABUF b = {len, (char *)buf};
    DWORD n = 0;
    WSASetLastError(0);
    int r = WSASend(s, &b, 1, &n, 0, ov, NULL);
    int e = WSAGetLastError();
    if (r == 0)
        printf("%s: 0 (at once), %lu bytes\n", what, n);
    else
        printf("%s: %d, error %d\n", what, r, e);
    return r;
}

/* Waits until `s` has data (or an end) to read, up to 5 s. */
static void readable(SOCKET s)
{
    fd_set r;
    FD_ZERO(&r);
    FD_SET(s, &r);
    struct timeval tv = {5, 0};
    select(0, &r, NULL, NULL, &tv);
}

static SOCKET ovl_socket(int type)
{
    return WSASocketW(AF_INET, type, 0, NULL, 0, WSA_FLAG_OVERLAPPED);
}

/* A connected pair: *c made with WSASocket, the accepted end returned. */
static SOCKET pair(SOCKET l, SOCKET *c)
{
    *c = ovl_socket(SOCK_STREAM);
    struct sockaddr_in a = loop_addr(port_of(l));
    if (connect(*c, (struct sockaddr *)&a, sizeof a) != 0)
        printf("pair: connect error %d\n", WSAGetLastError());
    SOCKET s = accept(l, NULL, NULL);
    if (s == INVALID_SOCKET)
        printf("pair: accept error %d\n", WSAGetLastError());
    return s;
}

static int routine_calls;
static void CALLBACK routine(DWORD error, DWORD bytes, LPWSAOVERLAPPED ov, DWORD flags)
{
    routine_calls++;
    printf("  routine: error %lu, %lu bytes, flags %lu, hEvent %p\n", error, bytes, flags, ov->hEvent);
}

static DWORD WINAPI late_send(void *arg)
{
    Sleep(300);
    send((SOCKET)arg, "late", 4, 0);
    return 0;
}

int main(void)
{
    start();
    SOCKET l = listener(8);
    SOCKET c, d;
    d = pair(l, &c);
    char buf[64];
    WSAOVERLAPPED ov;
    HANDLE ev = WSACreateEvent();

    printf("-- a receive that waits\n");
    memset(&ov, 0, sizeof ov);
    ov.hEvent = ev;
    memset(buf, 0, sizeof buf);
    post_recv("WSARecv", d, buf, sizeof buf, &ov, NULL);
    show_ov("pending", &ov);
    result("WSAGetOverlappedResult, no wait", d, &ov, FALSE);
    k32_result("GetOverlappedResult, no wait", d, &ov);
    waited("event", ev, 0);
    SHOW("send", send(c, "hello", 5, 0));
    waited("event", ev, 5000);
    show_ov("completed", &ov);
    result("WSAGetOverlappedResult", d, &ov, FALSE);
    printf("  [%s]\n", buf);

    printf("-- data already there\n");
    SHOW("send", send(c, "there", 5, 0));
    readable(d);
    WSAResetEvent(ev);
    memset(buf, 0, sizeof buf);
    post_recv("WSARecv", d, buf, sizeof buf, &ov, NULL);
    show_ov("after", &ov);
    waited("event", ev, 0);
    result("WSAGetOverlappedResult", d, &ov, FALSE);
    printf("  [%s]\n", buf);

    printf("-- three receives, one send\n");
    {
        WSAOVERLAPPED o[3];
        HANDLE e[3];
        char b[3][8];
        memset(b, 0, sizeof b);
        for (int k = 0; k < 3; k++) {
            memset(&o[k], 0, sizeof o[k]);
            e[k] = WSACreateEvent();
            o[k].hEvent = e[k];
            post_recv("WSARecv of 4", d, b[k], 4, &o[k], NULL);
        }
        SHOW("send of 10", send(c, "0123456789", 10, 0));
        for (int k = 0; k < 3; k++) {
            waited("event", e[k], 5000);
            result("WSAGetOverlappedResult", d, &o[k], FALSE);
            printf("  [%s]\n", b[k]);
            WSACloseEvent(e[k]);
        }
    }

    printf("-- scatter and gather\n");
    {
        char x[3], y[3], z[8];
        memset(z, 0, sizeof z);
        WSABUF bufs[3] = {{3, x}, {3, y}, {4, z}};
        DWORD n = 0, flags = 0;
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        WSAResetEvent(ev);
        SHOW("WSARecv into 3 buffers", WSARecv(d, bufs, 3, &n, &flags, &ov, NULL));
        WSABUF out[3] = {{2, "ab"}, {5, "cdefg"}, {3, "hij"}};
        SHOW("WSASend of 3 buffers", WSASend(c, out, 3, &n, 0, NULL, NULL));
        printf("  sent %lu\n", n);
        waited("event", ev, 5000);
        result("WSAGetOverlappedResult", d, &ov, FALSE);
        printf("  [%.3s] [%.3s] [%s]\n", x, y, z);
        WSABUF two[2] = {{4, buf}, {4, buf + 4}};
        memset(buf, 0, sizeof buf);
        SHOW("send", send(c, "12345678", 8, 0));
        n = 0;
        flags = 0;
        SHOW("WSARecv without OVERLAPPED", WSARecv(d, two, 2, &n, &flags, NULL, NULL));
        printf("  %lu bytes, flags %lu, [%s]\n", n, flags, buf);
        n = 0;
        SHOW("WSASend without OVERLAPPED", WSASend(d, two, 2, &n, 0, NULL, NULL));
        printf("  %lu bytes\n", n);
        memset(buf, 0, sizeof buf);
        readable(c);
        SHOW("recv", recv(c, buf, sizeof buf, 0));
        printf("  [%s]\n", buf);
        SHOW("WSARecv with no count and no OVERLAPPED", (send(c, "z", 1, 0), WSARecv(d, two, 2, NULL, &flags, NULL, NULL)));
        SHOW("WSARecv with no buffers", WSARecv(d, NULL, 0, &n, &flags, NULL, NULL));
        SHOW("WSARecv with no flags", WSARecv(d, two, 1, &n, NULL, NULL, NULL));
    }

    printf("-- cancelling\n");
    {
        WSAOVERLAPPED o1, o2;
        HANDLE e1 = WSACreateEvent(), e2 = WSACreateEvent();
        memset(&o1, 0, sizeof o1);
        memset(&o2, 0, sizeof o2);
        o1.hEvent = e1;
        o2.hEvent = e2;
        char b1[16] = {0}, b2[16] = {0};
        post_recv("WSARecv 1", d, b1, sizeof b1, &o1, NULL);
        post_recv("WSARecv 2", d, b2, sizeof b2, &o2, NULL);
        SetLastError(0);
        BOOL ok = CancelIoEx((HANDLE)d, &o1);
        DWORD e = GetLastError();
        printf("CancelIoEx of the first: %d%s\n", ok, ok ? "" : " (failed)");
        if (!ok)
            printf("  error %lu\n", e);
        waited("first's event", e1, 5000);
        show_ov("first", &o1);
        result("first", d, &o1, FALSE);
        k32_result("first (kernel32)", d, &o1);
        waited("second's event", e2, 0);
        result("second", d, &o2, FALSE);
        SetLastError(0);
        ok = CancelIoEx((HANDLE)d, &o1);
        e = GetLastError();
        printf("CancelIoEx of the first again: %d, error %lu\n", ok, ok ? 0 : e);
        SHOW("send", send(c, "after", 5, 0));
        waited("second's event", e2, 5000);
        result("second", d, &o2, FALSE);
        printf("  [%s]\n", b2);
        WSAResetEvent(e1);
        /* The data there first (OpOS's loopback may hold a small send
           for the previous one's acknowledgment). */
        readable(d);
        post_recv("WSARecv 3", d, b1, sizeof b1, &o1, NULL);
        printf("CancelIo: %d\n", CancelIo((HANDLE)d));
        waited("event", e1, 5000);
        show_ov("third", &o1);
        result("third", d, &o1, FALSE);
        SHOW("send", send(c, "more", 4, 0));
        readable(d);
        memset(b1, 0, sizeof b1);
        SHOW("recv after the cancels", recv(d, b1, sizeof b1, 0));
        printf("  [%s]\n", b1);
        /* The later of two cancelled. */
        WSAResetEvent(e1);
        WSAResetEvent(e2);
        memset(b1, 0, sizeof b1);
        memset(b2, 0, sizeof b2);
        post_recv("WSARecv 4", d, b1, sizeof b1, &o1, NULL);
        post_recv("WSARecv 5", d, b2, sizeof b2, &o2, NULL);
        printf("CancelIoEx of the second: %d\n", CancelIoEx((HANDLE)d, &o2));
        waited("second's event", e2, 5000);
        result("second", d, &o2, FALSE);
        waited("first's event", e1, 0);
        SHOW("send", send(c, "kept", 4, 0));
        waited("first's event", e1, 5000);
        result("first", d, &o1, FALSE);
        printf("  [%s]\n", b1);
        WSACloseEvent(e1);
        WSACloseEvent(e2);
    }

    printf("-- completion routines\n");
    {
        memset(&ov, 0, sizeof ov);
        ov.hEvent = (HANDLE)0x1234;
        /* "kept" there first (see WSARecv 3). */
        readable(d);
        post_recv("WSARecv with a routine", d, buf, sizeof buf, &ov, routine);
        show_ov("pending", &ov);
        SHOW("send", send(c, "rout", 4, 0));
        Sleep(200);
        printf("routine calls before an alertable wait: %d\n", routine_calls);
        DWORD r = SleepEx(5000, TRUE);
        printf("SleepEx: 0x%lx, routine calls %d\n", r, routine_calls);
        SHOW("send", send(c, "now!", 4, 0));
        readable(d);
        memset(&ov, 0, sizeof ov);
        post_recv("WSARecv with a routine, data there", d, buf, sizeof buf, &ov, routine);
        printf("routine calls: %d\n", routine_calls);
        HANDLE never = WSACreateEvent();
        r = WSAWaitForMultipleEvents(1, &never, FALSE, 5000, TRUE);
        printf("WSAWaitForMultipleEvents alertable: 0x%lx, routine calls %d\n", r, routine_calls);
        r = WSAWaitForMultipleEvents(1, &never, FALSE, 0, TRUE);
        printf("again: 0x%lx\n", r);
        WSACloseEvent(never);
        memset(&ov, 0, sizeof ov);
        post_recv("WSARecv with a routine, cancelled", d, buf, sizeof buf, &ov, routine);
        CancelIo((HANDLE)d);
        r = SleepEx(5000, TRUE);
        printf("SleepEx: 0x%lx, routine calls %d\n", r, routine_calls);
    }

    printf("-- the peer closes\n");
    {
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        WSAResetEvent(ev);
        post_recv("WSARecv", d, buf, sizeof buf, &ov, NULL);
        SHOW("shutdown(SD_SEND) of the peer", shutdown(c, SD_SEND));
        waited("event", ev, 5000);
        show_ov("completed", &ov);
        result("WSAGetOverlappedResult", d, &ov, FALSE);
        WSAResetEvent(ev);
        post_recv("WSARecv after the end", d, buf, sizeof buf, &ov, NULL);
        result("WSAGetOverlappedResult", d, &ov, FALSE);
        post_send("WSASend back", d, "bye", 3, &ov);
        closesocket(c);
        closesocket(d);
    }

    printf("-- the peer resets\n");
    {
        d = pair(l, &c);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        WSAResetEvent(ev);
        post_recv("WSARecv", d, buf, sizeof buf, &ov, NULL);
        struct linger lg = {1, 0};
        setsockopt(c, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
        SHOW("closesocket of the peer (abortive)", closesocket(c));
        waited("event", ev, 5000);
        show_ov("completed", &ov);
        result("WSAGetOverlappedResult", d, &ov, FALSE);
        k32_result("GetOverlappedResult", d, &ov);
        WSAResetEvent(ev);
        post_recv("WSARecv after the reset", d, buf, sizeof buf, &ov, NULL);
        post_send("WSASend after the reset", d, "x", 1, &ov);
        closesocket(d);
    }

    printf("-- the socket closed under requests\n");
    {
        d = pair(l, &c);
        WSAOVERLAPPED o2;
        HANDLE e2 = WSACreateEvent();
        memset(&ov, 0, sizeof ov);
        memset(&o2, 0, sizeof o2);
        ov.hEvent = ev;
        o2.hEvent = e2;
        WSAResetEvent(ev);
        post_recv("WSARecv", d, buf, sizeof buf, &ov, NULL);
        char b2[8];
        post_recv("WSARecv on the other end", c, b2, sizeof b2, &o2, NULL);
        SHOW("closesocket", closesocket(d));
        waited("event", ev, 5000);
        show_ov("completed", &ov);
        k32_result("GetOverlappedResult", d, &ov);
        waited("the other end's event", e2, 5000);
        show_ov("the other end", &o2);
        result("the other end", c, &o2, FALSE);
        closesocket(c);
        WSACloseEvent(e2);
    }

    printf("-- a send the buffers cannot take\n");
    {
        d = pair(l, &c);
        static char big[1 << 20];
        memset(big, 'b', sizeof big);
        int at_once = 0, k;
        WSAOVERLAPPED o[64];
        HANDLE e[64];
        for (k = 0; k < 64; k++) {
            memset(&o[k], 0, sizeof o[k]);
            e[k] = WSACreateEvent();
            o[k].hEvent = e[k];
            WSABUF b = {sizeof big, big};
            DWORD n = 0;
            int r = WSASend(c, &b, 1, &n, 0, &o[k], NULL);
            if (r != 0)
                break;
            at_once++;
        }
        int err = WSAGetLastError();
        printf("sends done at once: some %d, then error %d\n", at_once > 0, err);
        show_ov("the one that waits", &o[k]);
        long long total = 0;
        static char sink[65536];
        long long want = (long long)(k + 1) * sizeof big;
        while (total < want) {
            int n = recv(d, sink, sizeof sink, 0);
            if (n <= 0)
                break;
            total += n;
        }
        printf("received all: %d\n", total == want);
        waited("its event", e[k], 5000);
        result("it", c, &o[k], FALSE);
        for (int j = 0; j <= k && j < 64; j++)
            WSACloseEvent(e[j]);
        closesocket(c);
        closesocket(d);
    }

    printf("-- datagrams\n");
    {
        SOCKET u1 = ovl_socket(SOCK_DGRAM), u2 = ovl_socket(SOCK_DGRAM);
        struct sockaddr_in a = loop_addr(0);
        bind(u1, (struct sockaddr *)&a, sizeof a);
        bind(u2, (struct sockaddr *)&a, sizeof a);
        struct sockaddr_in to = loop_addr(port_of(u1)), from;
        int from_len = sizeof from;
        memset(&from, 0, sizeof from);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        WSAResetEvent(ev);
        WSABUF b = {sizeof buf, buf};
        DWORD n = 0, flags = 0;
        memset(buf, 0, sizeof buf);
        SHOW("WSARecvFrom", WSARecvFrom(u1, &b, 1, &n, &flags, (struct sockaddr *)&from, &from_len, &ov, NULL));
        WSABUF sb = {5, "dgram"};
        WSAOVERLAPPED so;
        HANDLE se = WSACreateEvent();
        memset(&so, 0, sizeof so);
        so.hEvent = se;
        SHOW("WSASendTo", WSASendTo(u2, &sb, 1, &n, 0, (struct sockaddr *)&to, sizeof to, &so, NULL));
        waited("the send's event", se, 5000);
        result("the send", u2, &so, FALSE);
        waited("event", ev, 5000);
        result("WSARecvFrom", u1, &ov, FALSE);
        printf("  [%s] from the sender: %d, length %d\n", buf, from.sin_port == htons(port_of(u2)) && from.sin_addr.s_addr == htonl(INADDR_LOOPBACK), from_len);

        WSABUF four = {4, buf};
        WSAResetEvent(ev);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        memset(buf, 0, sizeof buf);
        SHOW("WSARecvFrom into 4 bytes", WSARecvFrom(u1, &four, 1, &n, &flags, NULL, NULL, &ov, NULL));
        SHOW("sendto of 10", sendto(u2, "0123456789", 10, 0, (struct sockaddr *)&to, sizeof to));
        waited("event", ev, 5000);
        show_ov("completed", &ov);
        result("WSAGetOverlappedResult", u1, &ov, FALSE);
        printf("  [%s]\n", buf);
        SHOW("sendto of 10", sendto(u2, "abcdefghij", 10, 0, (struct sockaddr *)&to, sizeof to));
        readable(u1);
        memset(buf, 0, sizeof buf);
        n = 99;
        flags = 0;
        WSASetLastError(0);
        int r = WSARecvFrom(u1, &four, 1, &n, &flags, NULL, NULL, &ov, NULL);
        int e = WSAGetLastError();
        printf("WSARecvFrom into 4 bytes, datagram there: %d, error %d, flags %lu, [%s]\n", r, r ? e : 0, flags, buf);
        show_ov("after", &ov);
        SHOW("sendto of 10", sendto(u2, "ABCDEFGHIJ", 10, 0, (struct sockaddr *)&to, sizeof to));
        readable(u1);
        n = 99;
        flags = 0;
        memset(buf, 0, sizeof buf);
        WSASetLastError(0);
        r = WSARecvFrom(u1, &four, 1, &n, &flags, NULL, NULL, NULL, NULL);
        e = WSAGetLastError();
        printf("WSARecvFrom into 4 bytes, no OVERLAPPED: %d, error %d, %lu bytes, flags %lu, [%s]\n", r, r ? e : 0, n, flags, buf);
        closesocket(u1);
        closesocket(u2);
        WSACloseEvent(se);
    }

    printf("-- a socket without WSA_FLAG_OVERLAPPED\n");
    {
        SOCKET s = WSASocketW(AF_INET, SOCK_STREAM, 0, NULL, 0, 0);
        struct sockaddr_in a = loop_addr(port_of(l));
        SHOW("connect", connect(s, (struct sockaddr *)&a, sizeof a));
        SOCKET t = accept(l, NULL, NULL);
        HANDLE th = CreateThread(NULL, 0, late_send, (void *)t, 0, NULL);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        WSAResetEvent(ev);
        memset(buf, 0, sizeof buf);
        post_recv("WSARecv with an OVERLAPPED", s, buf, sizeof buf, &ov, NULL);
        show_ov("after", &ov);
        printf("  [%s]\n", buf);
        WaitForSingleObject(th, INFINITE);
        CloseHandle(th);
        SHOW("send", send(t, "file", 4, 0));
        DWORD got = 0;
        memset(buf, 0, sizeof buf);
        BOOL ok = ReadFile((HANDLE)s, buf, sizeof buf, &got, NULL);
        printf("ReadFile without OVERLAPPED: %d, %lu bytes [%s]\n", ok, got, buf);
        closesocket(s);
        closesocket(t);
    }

    WSACloseEvent(ev);
    closesocket(l);
    WSACleanup();
    return 0;
}
