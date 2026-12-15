/* Sockets on I/O completion ports: the packets of overlapped receives and
   sends in order, keys, FILE_SKIP_COMPLETION_PORT_ON_SUCCESS, an OVERLAPPED
   whose event has its low bit set, the packets of failures (a reset, a
   cancel, the socket closed), AcceptEx's packet, a completion routine on a
   socket bound to a port; then an echo server on a port and AcceptEx
   serving 32 clients at once with 4 threads. Compared with Windows; the
   echo server's rate is an OPOS-METRIC figure. */
// libs: ws2_32 mswsock
#include "helpers/sock.h"
#include <mswsock.h>

static WSAOVERLAPPED ovs[8];

static int index_of(LPOVERLAPPED o)
{
    for (int k = 0; k < 8; k++)
        if (o == (LPOVERLAPPED)&ovs[k])
            return k;
    return o ? -2 : -1;
}

/* GetQueuedCompletionStatus with a timeout: what it took. */
static void take(const char *what, HANDLE port, DWORD ms)
{
    DWORD n = 0;
    ULONG_PTR key = 0;
    LPOVERLAPPED o = NULL;
    SetLastError(0);
    BOOL ok = GetQueuedCompletionStatus(port, &n, &key, &o, ms);
    DWORD e = GetLastError();
    if (ok)
        printf("%s: TRUE, %lu bytes, key %llu, ov %d\n", what, n, (unsigned long long)key, index_of(o));
    else if (o)
        printf("%s: FALSE, error %lu, %lu bytes, key %llu, ov %d\n", what, e, n, (unsigned long long)key, index_of(o));
    else
        printf("%s: FALSE, error %lu, no packet\n", what, e);
}

static void post_recv(const char *what, SOCKET s, char *buf, ULONG len, int k)
{
    WSABUF b = {len, buf};
    DWORD n = 0, flags = 0;
    memset(&ovs[k], 0, sizeof ovs[k]);
    WSASetLastError(0);
    int r = WSARecv(s, &b, 1, &n, &flags, &ovs[k], NULL);
    int e = WSAGetLastError();
    if (r == 0)
        printf("%s: 0 (at once), %lu bytes\n", what, n);
    else
        printf("%s: %d, error %d\n", what, r, e);
}

static void post_send(const char *what, SOCKET s, const char *buf, ULONG len, int k)
{
    WSABUF b = {len, (char *)buf};
    DWORD n = 0;
    memset(&ovs[k], 0, sizeof ovs[k]);
    WSASetLastError(0);
    int r = WSASend(s, &b, 1, &n, 0, &ovs[k], NULL);
    int e = WSAGetLastError();
    if (r == 0)
        printf("%s: 0 (at once), %lu bytes\n", what, n);
    else
        printf("%s: %d, error %d\n", what, r, e);
}

static SOCKET new_tcp(void)
{
    return WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
}

static void CALLBACK routine(DWORD e, DWORD n, LPWSAOVERLAPPED o, DWORD f)
{
    printf("  routine %lu %lu\n", e, n);
}

/* ------------------------------------------------------- echo server ---- */

#define CLIENTS 32
#define MESSAGES 40
#define WORKERS 4
#define ACCEPTS 8

enum op { OP_ACCEPT, OP_RECV, OP_SEND };

typedef struct {
    WSAOVERLAPPED ov;
    enum op op;
    SOCKET s;
    char buf[2048];
    char addrs[2 * (sizeof(struct sockaddr_in) + 16)];
    WSABUF wb;
    DWORD sent, len;
} Conn;

static HANDLE echo_port;
static SOCKET echo_listener;
static volatile LONG served, accepted, closed_conns, bad;
static volatile LONG64 echoed;

static void echo_accept(Conn *c)
{
    memset(&c->ov, 0, sizeof c->ov);
    c->op = OP_ACCEPT;
    c->s = new_tcp();
    DWORD n;
    if (!AcceptEx(echo_listener, c->s, c->addrs, 0, sizeof(struct sockaddr_in) + 16, sizeof(struct sockaddr_in) + 16, &n, &c->ov) && WSAGetLastError() != ERROR_IO_PENDING)
        InterlockedIncrement(&bad);
}

static void echo_recv(Conn *c)
{
    memset(&c->ov, 0, sizeof c->ov);
    c->op = OP_RECV;
    c->wb.buf = c->buf;
    c->wb.len = sizeof c->buf;
    DWORD n, flags = 0;
    if (WSARecv(c->s, &c->wb, 1, &n, &flags, &c->ov, NULL) != 0 && WSAGetLastError() != WSA_IO_PENDING)
        InterlockedIncrement(&bad);
}

static void echo_send(Conn *c)
{
    memset(&c->ov, 0, sizeof c->ov);
    c->op = OP_SEND;
    c->wb.buf = c->buf + c->sent;
    c->wb.len = c->len - c->sent;
    DWORD n;
    if (WSASend(c->s, &c->wb, 1, &n, 0, &c->ov, NULL) != 0 && WSAGetLastError() != WSA_IO_PENDING)
        InterlockedIncrement(&bad);
}

static DWORD WINAPI worker(void *arg)
{
    for (;;) {
        DWORD n = 0;
        ULONG_PTR key = 0;
        LPOVERLAPPED o = NULL;
        BOOL ok = GetQueuedCompletionStatus(echo_port, &n, &key, &o, INFINITE);
        if (!o)
            return 0; /* the end */
        Conn *c = (Conn *)o;
        switch (c->op) {
        case OP_ACCEPT: {
            if (!ok) {
                InterlockedIncrement(&bad);
                break;
            }
            InterlockedIncrement(&accepted);
            setsockopt(c->s, SOL_SOCKET, SO_UPDATE_ACCEPT_CONTEXT, (char *)&echo_listener, sizeof echo_listener);
            Conn *d = (Conn *)calloc(1, sizeof *d);
            d->s = c->s;
            CreateIoCompletionPort((HANDLE)d->s, echo_port, 2, 0);
            echo_recv(d);
            echo_accept(c);
            break;
        }
        case OP_RECV:
            if (!ok || n == 0) {
                closesocket(c->s);
                InterlockedIncrement(&closed_conns);
                free(c);
                break;
            }
            c->len = n;
            c->sent = 0;
            echo_send(c);
            break;
        case OP_SEND:
            if (!ok) {
                InterlockedIncrement(&bad);
                break;
            }
            c->sent += n;
            InterlockedAdd64(&echoed, n);
            if (c->sent < c->len)
                echo_send(c);
            else
                echo_recv(c);
            break;
        }
    }
}

static unsigned short echo_port_number;
static volatile LONG clients_ok, clients_bad;

static DWORD WINAPI client(void *arg)
{
    int id = (int)(INT_PTR)arg;
    SOCKET s = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a = loop_addr(echo_port_number);
    if (connect(s, (struct sockaddr *)&a, sizeof a) != 0) {
        InterlockedIncrement(&clients_bad);
        return 1;
    }
    char out[1500], in[1500];
    int good = 1;
    for (int m = 0; m < MESSAGES && good; m++) {
        int len = 1 + (id * 37 + m * 101) % (int)sizeof out;
        for (int k = 0; k < len; k++)
            out[k] = (char)(id + m + k);
        if (send(s, out, len, 0) != len) {
            good = 0;
            break;
        }
        int got = 0;
        while (got < len) {
            int r = recv(s, in + got, len - got, 0);
            if (r <= 0) {
                good = 0;
                break;
            }
            got += r;
        }
        if (good && memcmp(in, out, len) != 0)
            good = 0;
    }
    shutdown(s, SD_SEND);
    char tail[16];
    if (recv(s, tail, sizeof tail, 0) != 0)
        good = 0;
    closesocket(s);
    InterlockedIncrement(good ? &clients_ok : &clients_bad);
    return 0;
}

static void echo_server(void)
{
    printf("-- an echo server\n");
    echo_port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, WORKERS);
    echo_listener = new_tcp();
    struct sockaddr_in a = loop_addr(0);
    bind(echo_listener, (struct sockaddr *)&a, sizeof a);
    listen(echo_listener, SOMAXCONN);
    echo_port_number = port_of(echo_listener);
    CreateIoCompletionPort((HANDLE)echo_listener, echo_port, 1, 0);
    static Conn accepts[ACCEPTS];
    for (int k = 0; k < ACCEPTS; k++)
        echo_accept(&accepts[k]);
    HANDLE workers[WORKERS], clients[CLIENTS];
    for (int k = 0; k < WORKERS; k++)
        workers[k] = CreateThread(NULL, 0, worker, NULL, 0, NULL);
    LARGE_INTEGER f, t0, t1;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&t0);
    for (int k = 0; k < CLIENTS; k++)
        clients[k] = CreateThread(NULL, 0, client, (void *)(INT_PTR)k, 0, NULL);
    WaitForMultipleObjects(CLIENTS, clients, TRUE, 60000);
    QueryPerformanceCounter(&t1);
    /* The server sees each client's end. */
    for (int k = 0; k < 500 && closed_conns < CLIENTS; k++)
        Sleep(10);
    printf("clients that got every echo right: %ld of %d, failed %ld\n", clients_ok, CLIENTS, clients_bad);
    printf("connections accepted %ld, closed by the server %ld, bytes echoed %lld, failures %ld\n", accepted, closed_conns, (long long)echoed, bad);
    double secs = (double)(t1.QuadPart - t0.QuadPart) / (double)f.QuadPart;
    printf("OPOS-METRIC sockiocp_echo round_trips_per_s=%.0f clients=%d\n", CLIENTS * MESSAGES / secs, CLIENTS);
    closesocket(echo_listener);
    for (int k = 0; k < WORKERS; k++)
        PostQueuedCompletionStatus(echo_port, 0, 0, NULL);
    WaitForMultipleObjects(WORKERS, workers, TRUE, 10000);
    for (int k = 0; k < CLIENTS; k++)
        CloseHandle(clients[k]);
    for (int k = 0; k < WORKERS; k++)
        CloseHandle(workers[k]);
    CloseHandle(echo_port);
}

int main(void)
{
    start();
    SOCKET l = listener(8);
    struct sockaddr_in la = loop_addr(port_of(l));
    SOCKET c = new_tcp();
    connect(c, (struct sockaddr *)&la, sizeof la);
    SOCKET d = accept(l, NULL, NULL);
    HANDLE port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 1);
    printf("bind the accepted socket with key 7: %d\n", CreateIoCompletionPort((HANDLE)d, port, 7, 0) == port);
    printf("bind it again: %d\n", CreateIoCompletionPort((HANDLE)d, port, 8, 0) == port);
    char b[3][8], buf[64];
    memset(b, 0, sizeof b);

    printf("-- three receives, one send\n");
    for (int k = 0; k < 3; k++)
        post_recv("WSARecv of 4", d, b[k], 4, k);
    take("nothing yet", port, 0);
    SHOW("send 10", send(c, "0123456789", 10, 0));
    for (int k = 0; k < 3; k++)
        take("packet", port, 5000);
    printf("  [%s] [%s] [%s]\n", b[0], b[1], b[2]);
    take("no more", port, 0);

    printf("-- at once\n");
    post_send("WSASend", d, "back", 4, 3);
    take("packet", port, 0);
    SHOW("send", send(c, "x", 1, 0));
    Sleep(100);
    post_recv("WSARecv, data there", d, buf, sizeof buf, 4);
    take("packet", port, 0);
    recv(c, buf, sizeof buf, 0);
    printf("SetFileCompletionNotificationModes(SKIP_COMPLETION_PORT_ON_SUCCESS): %d\n", SetFileCompletionNotificationModes((HANDLE)d, FILE_SKIP_COMPLETION_PORT_ON_SUCCESS));
    post_send("WSASend", d, "back", 4, 3);
    take("packet", port, 0);
    SHOW("send", send(c, "y", 1, 0));
    Sleep(100);
    post_recv("WSARecv, data there", d, buf, sizeof buf, 4);
    take("packet", port, 0);
    post_recv("WSARecv, nothing there", d, buf, sizeof buf, 4);
    SHOW("send", send(c, "z", 1, 0));
    take("packet", port, 5000);
    recv(c, buf, sizeof buf, 0);

    printf("-- an event with its low bit set\n");
    {
        HANDLE ev = WSACreateEvent();
        WSABUF wb = {sizeof buf, buf};
        DWORD n = 0, flags = 0;
        memset(&ovs[5], 0, sizeof ovs[5]);
        ovs[5].hEvent = (HANDLE)((ULONG_PTR)ev | 1);
        SHOW("WSARecv", WSARecv(d, &wb, 1, &n, &flags, &ovs[5], NULL));
        SHOW("send", send(c, "low", 3, 0));
        printf("event: %s\n", WaitForSingleObject(ev, 5000) == WAIT_OBJECT_0 ? "signaled" : "not signaled");
        take("packet", port, 300);
        WSABUF sb = {2, "hi"};
        SHOW("WSASend, completion routine on a socket bound to a port", WSASend(d, &sb, 1, &n, 0, &ovs[6], routine));
        SleepEx(0, TRUE);
        WSACloseEvent(ev);
    }

    printf("-- failures\n");
    post_recv("WSARecv", d, buf, sizeof buf, 0);
    printf("CancelIoEx: %d\n", CancelIoEx((HANDLE)d, (LPOVERLAPPED)&ovs[0]));
    take("cancelled", port, 5000);
    post_recv("WSARecv", d, buf, sizeof buf, 1);
    struct linger lg = {1, 0};
    setsockopt(c, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    SHOW("abortive close of the peer", closesocket(c));
    take("reset", port, 5000);
    post_send("WSASend after the reset", d, "x", 1, 2);
    take("packet", port, 0);
    closesocket(d);

    c = new_tcp();
    connect(c, (struct sockaddr *)&la, sizeof la);
    d = accept(l, NULL, NULL);
    CreateIoCompletionPort((HANDLE)d, port, 9, 0);
    post_recv("WSARecv", d, buf, sizeof buf, 3);
    SHOW("closesocket under it", closesocket(d));
    take("closed", port, 5000);
    closesocket(c);

    printf("-- AcceptEx\n");
    {
        printf("bind the listener with key 1: %d\n", CreateIoCompletionPort((HANDLE)l, port, 1, 0) == port);
        SOCKET a = new_tcp();
        char addrs[64];
        DWORD n = 0;
        memset(&ovs[4], 0, sizeof ovs[4]);
        BOOL ok = AcceptEx(l, a, addrs, 0, 32, 32, &n, &ovs[4]);
        int e = WSAGetLastError();
        printf("AcceptEx: %d, error %d\n", ok, ok ? 0 : e);
        take("nothing yet", port, 0);
        c = socket(AF_INET, SOCK_STREAM, 0);
        connect(c, (struct sockaddr *)&la, sizeof la);
        take("accepted", port, 5000);
        closesocket(a);
        closesocket(c);
        a = new_tcp();
        memset(&ovs[4], 0, sizeof ovs[4]);
        AcceptEx(l, a, addrs, 0, 32, 32, &n, &ovs[4]);
        SHOW("closesocket of the listener", closesocket(l));
        take("cancelled", port, 5000);
        closesocket(a);
    }

    printf("-- GetQueuedCompletionStatusEx\n");
    {
        SOCKET l2 = listener(2);
        struct sockaddr_in a2 = loop_addr(port_of(l2));
        c = new_tcp();
        connect(c, (struct sockaddr *)&a2, sizeof a2);
        d = accept(l2, NULL, NULL);
        CreateIoCompletionPort((HANDLE)d, port, 11, 0);
        for (int k = 0; k < 3; k++)
            post_recv("WSARecv of 4", d, b[k], 4, k);
        SHOW("send 12", send(c, "abcdefghijkl", 12, 0));
        Sleep(200);
        OVERLAPPED_ENTRY ent[8];
        ULONG got = 0;
        BOOL ok = GetQueuedCompletionStatusEx(port, ent, 8, &got, 5000, FALSE);
        printf("GetQueuedCompletionStatusEx: %d, %lu entries\n", ok, got);
        for (ULONG k = 0; k < got; k++)
            printf("  key %llu, ov %d, %lu bytes, Internal 0x%llx\n", (unsigned long long)ent[k].lpCompletionKey, index_of(ent[k].lpOverlapped), ent[k].dwNumberOfBytesTransferred, (unsigned long long)ent[k].Internal);
        closesocket(c);
        closesocket(d);
        closesocket(l2);
    }
    CloseHandle(port);

    echo_server();
    WSACleanup();
    return 0;
}
