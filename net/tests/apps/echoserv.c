/* echoserv: a TCP echo server on an I/O completion port.

   echoserv [-a address] [-p port] [-w workers] [-n connections]

   Listens on `address` (default 127.0.0.1) at `port` (default 0: the
   system chooses; the port is printed), keeps several AcceptEx calls
   waiting, and echoes everything each client sends with overlapped
   WSARecv and WSASend, completed on one completion port by `workers`
   threads (default 4). A client's half close is answered with the
   server's, once everything before it has been echoed. With -n the
   server stops after that many connections have ended; it prints what it
   served. An ordinary Winsock program. */
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <mswsock.h>
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// libs: ws2_32

#define BUF_SIZE 16384
#define ACCEPTS 4
#define MAX_WORKERS 32
#define ADDR_SPACE (sizeof(struct sockaddr_in6) + 16)

enum op { OP_ACCEPT, OP_RECV, OP_SEND };

/* One overlapped operation; the OVERLAPPED comes first, so the pointer
   the port gives back is the operation. */
typedef struct Io {
    OVERLAPPED ov;
    enum op op;
    struct Conn *conn;
    SOCKET accepted;                      /* OP_ACCEPT */
    char addrs[2 * ADDR_SPACE];           /* OP_ACCEPT */
    WSABUF wb;
    char buf[BUF_SIZE];
    DWORD len, done;                      /* OP_SEND: bytes to send, sent */
} Io;

typedef struct Conn {
    SOCKET s;
    Io rx, tx;
    unsigned long long bytes;
} Conn;

static SOCKET listener;
static HANDLE port;
static LPFN_ACCEPTEX accept_ex;
static Io accepts[ACCEPTS];
static int want_conns = -1;
static volatile LONG ended, accepted, failures;
static volatile LONGLONG echoed;
static volatile LONG stopping;
static int family = AF_INET;

static void fail(const char *what)
{
    printf("echoserv: %s failed: error %d\n", what, WSAGetLastError());
    fflush(stdout);
    exit(1);
}

static int post_accept(Io *io)
{
    DWORD got = 0;
    memset(&io->ov, 0, sizeof io->ov);
    io->op = OP_ACCEPT;
    io->accepted = WSASocketW(family, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
    if (io->accepted == INVALID_SOCKET)
        return -1;
    if (!accept_ex(listener, io->accepted, io->addrs, 0, ADDR_SPACE, ADDR_SPACE, &got, &io->ov) && WSAGetLastError() != ERROR_IO_PENDING) {
        closesocket(io->accepted);
        io->accepted = INVALID_SOCKET;
        return -1;
    }
    return 0;
}

static void finish(Conn *c)
{
    closesocket(c->s);
    InterlockedExchangeAdd64(&echoed, (LONGLONG)c->bytes);
    free(c);
    if (InterlockedIncrement(&ended) == want_conns) {
        /* Done: wake every worker with an empty packet. */
        InterlockedExchange(&stopping, 1);
        for (int i = 0; i < MAX_WORKERS; i++)
            PostQueuedCompletionStatus(port, 0, 0, NULL);
    }
}

static int post_recv(Conn *c)
{
    DWORD flags = 0;
    memset(&c->rx.ov, 0, sizeof c->rx.ov);
    c->rx.op = OP_RECV;
    c->rx.wb.buf = c->rx.buf;
    c->rx.wb.len = BUF_SIZE;
    if (WSARecv(c->s, &c->rx.wb, 1, NULL, &flags, &c->rx.ov, NULL) == SOCKET_ERROR && WSAGetLastError() != WSA_IO_PENDING)
        return -1;
    return 0;
}

static int post_send(Conn *c)
{
    memset(&c->tx.ov, 0, sizeof c->tx.ov);
    c->tx.op = OP_SEND;
    c->tx.wb.buf = c->tx.buf + c->tx.done;
    c->tx.wb.len = c->tx.len - c->tx.done;
    if (WSASend(c->s, &c->tx.wb, 1, NULL, 0, &c->tx.ov, NULL) == SOCKET_ERROR && WSAGetLastError() != WSA_IO_PENDING)
        return -1;
    return 0;
}

static void accepted_one(Io *io)
{
    SOCKET s = io->accepted;
    io->accepted = INVALID_SOCKET;
    if (setsockopt(s, SOL_SOCKET, SO_UPDATE_ACCEPT_CONTEXT, (char *)&listener, sizeof listener) != 0) {
        closesocket(s);
        InterlockedIncrement(&failures);
    } else {
        Conn *c = calloc(1, sizeof *c);
        c->s = s;
        c->rx.conn = c->tx.conn = c;
        InterlockedIncrement(&accepted);
        if (!CreateIoCompletionPort((HANDLE)s, port, (ULONG_PTR)c, 0) || post_recv(c) != 0) {
            InterlockedIncrement(&failures);
            finish(c);
        }
    }
    if (!stopping && post_accept(io) != 0)
        InterlockedIncrement(&failures);
}

static DWORD WINAPI worker(void *arg)
{
    (void)arg;
    for (;;) {
        DWORD n = 0;
        ULONG_PTR key = 0;
        OVERLAPPED *ov = NULL;
        BOOL ok = GetQueuedCompletionStatus(port, &n, &key, &ov, INFINITE);
        if (!ov)
            return 0; /* the stop packet, or the port closed */
        Io *io = (Io *)ov;
        if (io->op == OP_ACCEPT) {
            if (ok)
                accepted_one(io);
            else if (io->accepted != INVALID_SOCKET) {
                closesocket(io->accepted);
                io->accepted = INVALID_SOCKET;
            }
            continue;
        }
        Conn *c = io->conn;
        if (!ok) {
            /* Reset by the client, or cancelled. */
            finish(c);
            continue;
        }
        if (io->op == OP_RECV) {
            if (n == 0) {
                /* The client's half close: everything it sent has been
                   echoed (sends finish before the next receive), so the
                   server closes its side too. */
                shutdown(c->s, SD_SEND);
                finish(c);
                continue;
            }
            memcpy(c->tx.buf, c->rx.buf, n);
            c->tx.len = n;
            c->tx.done = 0;
            c->bytes += n;
            if (post_send(c) != 0)
                finish(c);
        } else {
            c->tx.done += n;
            if (c->tx.done < c->tx.len ? post_send(c) != 0 : post_recv(c) != 0)
                finish(c);
        }
    }
}

int main(int argc, char **argv)
{
    const char *addr = "127.0.0.1";
    int want_port = 0, workers = 4;
    WSADATA wsa;
    setvbuf(stdout, NULL, _IONBF, 0);
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "-a") && i + 1 < argc)
            addr = argv[++i];
        else if (!strcmp(argv[i], "-p") && i + 1 < argc)
            want_port = atoi(argv[++i]);
        else if (!strcmp(argv[i], "-w") && i + 1 < argc)
            workers = atoi(argv[++i]);
        else if (!strcmp(argv[i], "-n") && i + 1 < argc)
            want_conns = atoi(argv[++i]);
        else {
            printf("usage: echoserv [-a address] [-p port] [-w workers] [-n connections]\n");
            return 2;
        }
    }
    if (workers < 1 || workers > MAX_WORKERS) {
        printf("echoserv: 1 to %d workers\n", MAX_WORKERS);
        return 2;
    }
    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0)
        fail("WSAStartup");

    struct addrinfo hints, *res;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = AI_NUMERICHOST | AI_PASSIVE;
    char service[16];
    sprintf(service, "%d", want_port);
    if (getaddrinfo(addr, service, &hints, &res) != 0)
        fail("getaddrinfo");
    family = res->ai_family;
    listener = WSASocketW(family, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
    if (listener == INVALID_SOCKET)
        fail("WSASocket");
    if (bind(listener, res->ai_addr, (int)res->ai_addrlen) != 0)
        fail("bind");
    freeaddrinfo(res);
    if (listen(listener, SOMAXCONN) != 0)
        fail("listen");

    GUID guid = WSAID_ACCEPTEX;
    DWORD got = 0;
    if (WSAIoctl(listener, SIO_GET_EXTENSION_FUNCTION_POINTER, &guid, sizeof guid, &accept_ex, sizeof accept_ex, &got, NULL, NULL) != 0)
        fail("WSAIoctl(AcceptEx)");

    port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, (DWORD)workers);
    if (!port || !CreateIoCompletionPort((HANDLE)listener, port, 0, 0))
        fail("CreateIoCompletionPort");
    for (int i = 0; i < ACCEPTS; i++) {
        accepts[i].accepted = INVALID_SOCKET;
        if (post_accept(&accepts[i]) != 0)
            fail("AcceptEx");
    }

    struct sockaddr_storage me;
    int len = sizeof me;
    getsockname(listener, (struct sockaddr *)&me, &len);
    unsigned short p = ntohs(family == AF_INET6 ? ((struct sockaddr_in6 *)&me)->sin6_port : ((struct sockaddr_in *)&me)->sin_port);
    printf("echoserv: listening on port %u with %d workers\n", p, workers);

    HANDLE threads[MAX_WORKERS];
    for (int i = 0; i < workers; i++)
        threads[i] = CreateThread(NULL, 0, worker, NULL, 0, NULL);
    WaitForMultipleObjects((DWORD)workers, threads, TRUE, INFINITE);

    /* The waiting accepts end with the listener. */
    closesocket(listener);
    for (int i = 0; i < ACCEPTS; i++)
        if (accepts[i].accepted != INVALID_SOCKET)
            closesocket(accepts[i].accepted);
    CloseHandle(port);
    printf("echoserv: %ld connections, %lld bytes echoed, %ld failures\n", accepted, (long long)echoed, failures);
    WSACleanup();
    return failures ? 1 : 0;
}
