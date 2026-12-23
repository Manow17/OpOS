/* mswsock's calls: AcceptEx (with and without a first receive, pending,
   cancelled, the listener closed), GetAcceptExSockaddrs (where the
   addresses are), SO_UPDATE_ACCEPT_CONTEXT, ConnectEx (with data, on an
   unbound socket), SO_UPDATE_CONNECT_CONTEXT, DisconnectEx and a socket
   used again (TF_REUSE_SOCKET), TransmitFile (a file with head and tail),
   WSARecvMsg and WSASendMsg on datagrams, a message's flags and control
   length when its datagram comes later (whole, cut short, cancelled,
   refused, through a port), WSARecvEx, and AcceptEx,
   ConnectEx, WSARecvMsg and WSASendMsg over IPv6 and on dual-stack
   sockets (IPv4 peers as IPv4-mapped addresses). Compared with
   Windows. */
// libs: ws2_32 mswsock
#include "helpers/sock.h"
#include <mswsock.h>

static LPFN_CONNECTEX connect_ex;
static LPFN_DISCONNECTEX disconnect_ex;
static LPFN_WSARECVMSG recv_msg;
static LPFN_WSASENDMSG send_msg;

static void *ext(SOCKET s, GUID g)
{
    void *fn = NULL;
    DWORD n;
    if (WSAIoctl(s, SIO_GET_EXTENSION_FUNCTION_POINTER, &g, sizeof g, &fn, sizeof fn, &n, NULL, NULL) != 0)
        printf("extension function: error %d\n", WSAGetLastError());
    return fn;
}

static void show_ov(const char *what, WSAOVERLAPPED *ov)
{
    printf("%s: Internal 0x%08lx, InternalHigh %llu\n", what, (unsigned long)ov->Internal, (unsigned long long)ov->InternalHigh);
}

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

/* A BOOL-returning call: TRUE, or FALSE and the error. */
#define SHOWB(what, expr)                                                    \
    do {                                                                     \
        WSASetLastError(0);                                                  \
        BOOL r_ = (expr);                                                    \
        int e_ = WSAGetLastError();                                          \
        if (r_)                                                              \
            printf("%s: TRUE\n", what);                                      \
        else                                                                 \
            printf("%s: FALSE, error %d\n", what, e_);                       \
    } while (0)

static void waited(const char *what, HANDLE ev, DWORD ms)
{
    DWORD r = WaitForSingleObject(ev, ms);
    printf("%s: %s\n", what, r == WAIT_OBJECT_0 ? "signaled" : r == WAIT_TIMEOUT ? "not signaled" : "wait failed");
}

static SOCKET new_tcp(void)
{
    return WSASocketW(AF_INET, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
}

static void names(const char *what, SOCKET s)
{
    struct sockaddr_in a;
    int len = sizeof a;
    memset(&a, 0, sizeof a);
    WSASetLastError(0);
    int r = getsockname(s, (struct sockaddr *)&a, &len);
    int e = WSAGetLastError();
    if (r)
        printf("%s: getsockname error %d", what, e);
    else
        printf("%s: name %s", what, addr_text(&a, 0));
    len = sizeof a;
    memset(&a, 0, sizeof a);
    WSASetLastError(0);
    r = getpeername(s, (struct sockaddr *)&a, &len);
    e = WSAGetLastError();
    if (r)
        printf(", getpeername error %d\n", e);
    else
        printf(", peer %s\n", addr_text(&a, 0));
}

/* What GetAcceptExSockaddrs finds in an AcceptEx buffer. */
static void sockaddrs(const char *what, char *buf, DWORD recv_len, DWORD addr_len, SOCKET client)
{
    struct sockaddr *local = NULL, *remote = NULL;
    int ll = -1, rl = -1;
    GetAcceptExSockaddrs(buf, recv_len, addr_len, addr_len, &local, &ll, &remote, &rl);
    printf("%s: local at +%lld (%d bytes), remote at +%lld (%d bytes)\n", what, (long long)((char *)local - buf), ll, (long long)((char *)remote - buf), rl);
    printf("  local %s,", addr_text((struct sockaddr_in *)local, 0));
    printf(" remote %s, remote port is the client's %d\n", addr_text((struct sockaddr_in *)remote, 0), ((struct sockaddr_in *)remote)->sin_port == htons(port_of(client)));
    /* The family only: the port that follows differs from run to run. */
    printf("  the local slot starts with:");
    for (DWORD k = recv_len; k < recv_len + 2; k++)
        printf(" %02x", (unsigned char)buf[k]);
    printf("\n");
}

static void accept_ex(SOCKET l, SOCKET a, char *buf, DWORD recv_len, DWORD addr_len, WSAOVERLAPPED *ov)
{
    DWORD n = 77;
    WSASetLastError(0);
    BOOL ok = AcceptEx(l, a, buf, recv_len, addr_len, addr_len, &n, ov);
    int e = WSAGetLastError();
    if (ok)
        printf("AcceptEx: TRUE, %lu bytes\n", n);
    else
        printf("AcceptEx: FALSE, error %d\n", e);
}

/* An IPv6 SOCKADDR as text: [address]:port, or its family. */
static const char *text6(const struct sockaddr *sa)
{
    static char t[2][80];
    static int which;
    char *b = t[which ^= 1];
    if (!sa || sa->sa_family != AF_INET6) {
        snprintf(b, 80, "(family %d)", sa ? sa->sa_family : -1);
        return b;
    }
    const struct sockaddr_in6 *a = (const struct sockaddr_in6 *)sa;
    char addr[64] = "";
    inet_ntop(AF_INET6, &a->sin6_addr, addr, sizeof addr);
    snprintf(b, 80, "[%s]", addr);
    return b;
}

static unsigned short port6(SOCKET s)
{
    struct sockaddr_in6 a;
    int len = sizeof a;
    memset(&a, 0, sizeof a);
    getsockname(s, (struct sockaddr *)&a, &len);
    return ntohs(a.sin6_port);
}

static struct sockaddr_in6 addr6(int mapped, unsigned short port)
{
    struct sockaddr_in6 a;
    memset(&a, 0, sizeof a);
    a.sin6_family = AF_INET6;
    a.sin6_port = htons(port);
    if (mapped) {
        a.sin6_addr.s6_addr[10] = a.sin6_addr.s6_addr[11] = 0xFF;
        a.sin6_addr.s6_addr[12] = 127;
    }
    a.sin6_addr.s6_addr[15] = 1;
    return a;
}

/* A TCP socket of AF_INET6, overlapped; IPV6_V6ONLY off when `dual`. */
static SOCKET new_tcp6(int dual)
{
    SOCKET s = WSASocketW(AF_INET6, SOCK_STREAM, IPPROTO_TCP, NULL, 0, WSA_FLAG_OVERLAPPED);
    DWORD off = 0;
    if (dual)
        SHOW("IPV6_V6ONLY off", setsockopt(s, IPPROTO_IPV6, IPV6_V6ONLY, (char *)&off, sizeof off));
    return s;
}

/* Where GetAcceptExSockaddrs finds an IPv6 AcceptEx's addresses. */
static void sockaddrs6(const char *what, char *buf, DWORD addr_len, unsigned short client_port)
{
    struct sockaddr *local = NULL, *remote = NULL;
    int ll = -1, rl = -1;
    GetAcceptExSockaddrs(buf, 0, addr_len, addr_len, &local, &ll, &remote, &rl);
    printf("%s: local at +%lld (%d bytes) %s, remote at +%lld (%d bytes) %s, the client's port %d\n", what, (long long)((char *)local - buf), ll, text6(local), (long long)((char *)remote - buf), rl, text6(remote),
           remote && remote->sa_family == AF_INET6 && ((struct sockaddr_in6 *)remote)->sin6_port == htons(client_port));
}

/* What the kernel leaves in a WSAMSG whose WSARecvMsg was left pending:
   untouched while it waits, the flags and control length of the datagram
   once it is there, untouched when none comes. */
static void later(void)
{
    printf("-- WSARecvMsg, the datagram later\n");
    SOCKET u = socket(AF_INET, SOCK_DGRAM, 0), v = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in any = loop_addr(0), from;
    bind(u, (struct sockaddr *)&any, sizeof any);
    bind(v, (struct sockaddr *)&any, sizeof any);
    struct sockaddr_in to = loop_addr(port_of(u));
    char x[4], y[16], control[64];
    WSABUF two[2] = {{sizeof x, x}, {sizeof y, y}};
    WSAMSG m;
    WSAOVERLAPPED o;
    DWORD n;
    HANDLE ev = WSACreateEvent();
    static const char *how[] = {"one buffer, cut short", "two buffers, whole", "two buffers, cut short", "cancelled", "refused"};
    for (int k = 0; k < 5; k++) {
        memset(&from, 0, sizeof from);
        memset(x, 0, sizeof x);
        memset(&m, 0, sizeof m);
        memset(&o, 0, sizeof o);
        o.hEvent = ev;
        WSAResetEvent(ev);
        m.name = (struct sockaddr *)&from;
        m.namelen = sizeof from;
        m.lpBuffers = two;
        m.dwBufferCount = k == 0 ? 1 : 2;
        m.Control.buf = control;
        m.Control.len = sizeof control;
        SHOW(how[k], recv_msg(u, &m, &n, &o, NULL));
        printf("  waiting: control %lu, flags 0x%lx\n", m.Control.len, m.dwFlags);
        if (k == 3) {
            SHOWB("  CancelIoEx", CancelIoEx((HANDLE)u, &o));
        } else if (k == 4) {
            SOCKET gone = socket(AF_INET, SOCK_DGRAM, 0);
            bind(gone, (struct sockaddr *)&any, sizeof any);
            struct sockaddr_in g = loop_addr(port_of(gone));
            closesocket(gone);
            SHOW("  sendto a closed port", sendto(u, "lost", 4, 0, (struct sockaddr *)&g, sizeof g));
        } else {
            SHOW("  sendto", sendto(v, "0123456789abcdefghijklmnopqrst", k == 1 ? 20 : 30, 0, (struct sockaddr *)&to, sizeof to));
        }
        waited("  event", ev, 5000);
        show_ov("  request", &o);
        result("  result", u, &o, FALSE);
        printf("  control %lu, flags 0x%lx", m.Control.len, m.dwFlags);
        if (k < 3)
            printf(", from the sender %d, namelen %d, [%.4s]", from.sin_port == htons(port_of(v)), m.namelen, x);
        printf("\n");
    }

    /* The flags are there when the port's packet is. */
    HANDLE port = CreateIoCompletionPort((HANDLE)u, NULL, 7, 1);
    memset(&m, 0, sizeof m);
    memset(&o, 0, sizeof o);
    m.lpBuffers = two;
    m.dwBufferCount = 1;
    SHOW("WSARecvMsg on a port's socket", recv_msg(u, &m, &n, &o, NULL));
    sendto(v, "0123456789", 10, 0, (struct sockaddr *)&to, sizeof to);
    ULONG_PTR key = 0;
    OVERLAPPED *done = NULL;
    n = 0;
    SetLastError(0);
    BOOL ok = GetQueuedCompletionStatus(port, &n, &key, &done, 5000);
    DWORD e = GetLastError();
    printf("  packet: %d, error %lu, %lu bytes, flags 0x%lx\n", ok, ok ? 0 : e, n, m.dwFlags);
    CloseHandle(port);

    /* The message freed while the request waits: it completes the same. */
    WSAMSG *gone = (WSAMSG *)VirtualAlloc(NULL, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    gone->lpBuffers = two;
    gone->dwBufferCount = 1;
    memset(&o, 0, sizeof o);
    o.hEvent = (HANDLE)((ULONG_PTR)ev | 1);
    WSAResetEvent(ev);
    SHOW("WSARecvMsg, its message freed", recv_msg(u, gone, &n, &o, NULL));
    VirtualFree(gone, 0, MEM_RELEASE);
    sendto(v, "0123456789", 10, 0, (struct sockaddr *)&to, sizeof to);
    waited("  event", ev, 5000);
    show_ov("  request", &o);

    /* WSARecvFrom's flags say nothing of it. */
    SOCKET w = socket(AF_INET, SOCK_DGRAM, 0);
    bind(w, (struct sockaddr *)&any, sizeof any);
    to = loop_addr(port_of(w));
    DWORD flags = 0;
    memset(&o, 0, sizeof o);
    o.hEvent = ev;
    WSAResetEvent(ev);
    SHOW("WSARecvFrom into 4 bytes", WSARecvFrom(w, two, 1, &n, &flags, NULL, NULL, &o, NULL));
    sendto(v, "0123456789", 10, 0, (struct sockaddr *)&to, sizeof to);
    waited("  event", ev, 5000);
    result("  result", w, &o, FALSE);
    printf("  flags 0x%lx\n", flags);
    closesocket(w);
    closesocket(u);
    closesocket(v);
    WSACloseEvent(ev);
}

int main(void)
{
    start();
    SOCKET l = listener(8);
    struct sockaddr_in la = loop_addr(port_of(l));
    connect_ex = (LPFN_CONNECTEX)ext(l, (GUID)WSAID_CONNECTEX);
    disconnect_ex = (LPFN_DISCONNECTEX)ext(l, (GUID)WSAID_DISCONNECTEX);
    HANDLE ev = WSACreateEvent();
    WSAOVERLAPPED ov;
    char buf[512];
    const DWORD AL = sizeof(struct sockaddr_in) + 16;

    printf("-- AcceptEx without a receive\n");
    {
        SOCKET a = new_tcp();
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        memset(buf, 0xcc, sizeof buf);
        accept_ex(l, a, buf, 0, AL, &ov);
        show_ov("pending", &ov);
        names("the accept socket, pending", a);
        SOCKET c = socket(AF_INET, SOCK_STREAM, 0);
        SHOW("connect", connect(c, (struct sockaddr *)&la, sizeof la));
        waited("event", ev, 5000);
        result("AcceptEx", l, &ov, FALSE);
        sockaddrs("addresses", buf, 0, AL, c);
        names("the accepted socket", a);
        SHOW("SO_UPDATE_ACCEPT_CONTEXT", setsockopt(a, SOL_SOCKET, SO_UPDATE_ACCEPT_CONTEXT, (char *)&l, sizeof l));
        names("after SO_UPDATE_ACCEPT_CONTEXT", a);
        SHOW("send", send(a, "hi", 2, 0));
        memset(buf, 0, sizeof buf);
        SHOW("recv on the client", recv(c, buf, sizeof buf, 0));
        printf("  [%s]\n", buf);
        closesocket(c);
        closesocket(a);
    }

    printf("-- AcceptEx with a receive\n");
    {
        SOCKET a = new_tcp();
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        memset(buf, 0xcc, sizeof buf);
        accept_ex(l, a, buf, 16, AL, &ov);
        SOCKET c = socket(AF_INET, SOCK_STREAM, 0);
        SHOW("connect", connect(c, (struct sockaddr *)&la, sizeof la));
        waited("event before data", ev, 300);
        show_ov("connected, no data", &ov);
        SHOW("send 5", send(c, "first", 5, 0));
        waited("event", ev, 5000);
        result("AcceptEx", l, &ov, FALSE);
        printf("  [%.5s]\n", buf);
        sockaddrs("addresses", buf, 16, AL, c);
        closesocket(c);
        closesocket(a);

        a = new_tcp();
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        c = socket(AF_INET, SOCK_STREAM, 0);
        SHOW("connect first", connect(c, (struct sockaddr *)&la, sizeof la));
        SHOW("send 20 first", send(c, "01234567890123456789", 20, 0));
        Sleep(100);
        memset(buf, 0xcc, sizeof buf);
        accept_ex(l, a, buf, 16, AL, &ov);
        waited("event", ev, 5000);
        result("AcceptEx, the connection and data already there", l, &ov, FALSE);
        printf("  [%.16s]\n", buf);
        setsockopt(a, SOL_SOCKET, SO_UPDATE_ACCEPT_CONTEXT, (char *)&l, sizeof l);
        memset(buf, 0, sizeof buf);
        SHOW("recv the rest", recv(a, buf, sizeof buf, 0));
        printf("  [%s]\n", buf);
        closesocket(c);

        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        SOCKET b = new_tcp();
        c = socket(AF_INET, SOCK_STREAM, 0);
        accept_ex(l, b, buf, 16, AL, &ov);
        SHOW("connect", connect(c, (struct sockaddr *)&la, sizeof la));
        SHOW("shutdown(SD_SEND) with no data", shutdown(c, SD_SEND));
        waited("event", ev, 5000);
        result("AcceptEx, the peer's end before data", l, &ov, FALSE);
        closesocket(c);
        closesocket(b);
        closesocket(a);
    }

    printf("-- AcceptEx errors and cancelling\n");
    {
        SOCKET a = new_tcp();
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        accept_ex(l, a, buf, 0, AL, &ov);
        SOCKET a2 = new_tcp();
        WSAOVERLAPPED ov2;
        HANDLE ev2 = WSACreateEvent();
        memset(&ov2, 0, sizeof ov2);
        ov2.hEvent = ev2;
        accept_ex(l, a, buf + 256, 0, AL, &ov2);
        SHOWB("CancelIoEx of the AcceptEx", CancelIoEx((HANDLE)l, &ov));
        waited("event", ev, 5000);
        show_ov("cancelled", &ov);
        result("AcceptEx", l, &ov, FALSE);
        SOCKET c = socket(AF_INET, SOCK_STREAM, 0);
        SHOW("connect after the cancel", connect(c, (struct sockaddr *)&la, sizeof la));
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        accept_ex(l, a, buf, 0, AL, &ov);
        waited("event", ev, 5000);
        result("AcceptEx again (the connection waited)", l, &ov, FALSE);
        closesocket(c);
        closesocket(a);

        SOCKET u = socket(AF_INET, SOCK_DGRAM, 0);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        accept_ex(l, u, buf, 0, AL, &ov);
        SOCKET n = new_tcp();
        accept_ex(n, a2, buf, 0, AL, &ov);
        SOCKET bound = new_tcp();
        struct sockaddr_in any = loop_addr(0);
        bind(bound, (struct sockaddr *)&any, sizeof any);
        accept_ex(l, bound, buf, 0, AL, &ov);
        memset(&ov2, 0, sizeof ov2);
        ov2.hEvent = ev2;
        accept_ex(l, a2, buf + 256, 0, 8, &ov2);
        SHOWB("CancelIoEx of that", CancelIoEx((HANDLE)l, &ov2));
        waited("its event", ev2, 5000);
        result("its result", l, &ov2, FALSE);
        closesocket(bound);
        closesocket(u);
        closesocket(n);

        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        accept_ex(l, a2, buf, 0, AL, &ov);
        SOCKET l2 = listener(2);
        SOCKET a3 = new_tcp();
        memset(&ov2, 0, sizeof ov2);
        ov2.hEvent = ev2;
        accept_ex(l2, a3, buf + 256, 0, AL, &ov2);
        SHOW("closesocket of a listener with an AcceptEx pending", closesocket(l2));
        waited("its event", ev2, 5000);
        show_ov("its request", &ov2);
        DWORD nb = 0, fl = 0;
        WSASetLastError(0);
        BOOL ok = WSAGetOverlappedResult(l2, &ov2, &nb, FALSE, &fl);
        printf("WSAGetOverlappedResult on the closed listener: %d, error %d\n", ok, ok ? 0 : WSAGetLastError());
        SHOW("closesocket of the accept socket with an AcceptEx pending", closesocket(a2));
        waited("event", ev, 5000);
        show_ov("its request", &ov);
        result("AcceptEx", l, &ov, FALSE);
        closesocket(a3);
        WSACloseEvent(ev2);
    }

    printf("-- ConnectEx\n");
    {
        SOCKET c = new_tcp();
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        DWORD n = 0;
        SHOWB("ConnectEx on an unbound socket", connect_ex(c, (struct sockaddr *)&la, sizeof la, NULL, 0, &n, &ov));
        struct sockaddr_in any = loop_addr(0);
        SHOW("bind", bind(c, (struct sockaddr *)&any, sizeof any));
        SHOWB("ConnectEx with data", connect_ex(c, (struct sockaddr *)&la, sizeof la, "connect data", 12, &n, &ov));
        waited("event", ev, 5000);
        result("ConnectEx", c, &ov, FALSE);
        names("before SO_UPDATE_CONNECT_CONTEXT", c);
        int v = -1, len = sizeof v;
        WSASetLastError(0);
        int r = getsockopt(c, SOL_SOCKET, SO_CONNECT_TIME, (char *)&v, &len);
        printf("SO_CONNECT_TIME: %d, at most a second %d\n", r, r == 0 && v >= 0 && v <= 1);
        SHOW("SO_UPDATE_CONNECT_CONTEXT", setsockopt(c, SOL_SOCKET, SO_UPDATE_CONNECT_CONTEXT, NULL, 0));
        names("after", c);
        SOCKET d = accept(l, NULL, NULL);
        memset(buf, 0, sizeof buf);
        SHOW("recv on the accepted end", recv(d, buf, sizeof buf, 0));
        printf("  [%s]\n", buf);
        SHOWB("ConnectEx again", connect_ex(c, (struct sockaddr *)&la, sizeof la, NULL, 0, &n, &ov));

        printf("-- DisconnectEx\n");
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        SHOWB("DisconnectEx(TF_REUSE_SOCKET)", disconnect_ex(c, &ov, TF_REUSE_SOCKET, 0));
        waited("event, the peer still open", ev, 300);
        result("DisconnectEx while it waits", c, &ov, FALSE);
        SHOW("recv on the peer", recv(d, buf, sizeof buf, 0));
        SHOW("send on the disconnecting socket", send(c, "x", 1, 0));
        SHOW("closesocket of the peer", closesocket(d));
        waited("event", ev, 5000);
        result("DisconnectEx", c, &ov, FALSE);
        names("disconnected", c);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        SHOWB("ConnectEx on the reused socket (its address waits)", connect_ex(c, (struct sockaddr *)&la, sizeof la, NULL, 0, &n, &ov));
        waited("event", ev, 5000);
        result("ConnectEx", c, &ov, FALSE);
        closesocket(c);

        c = new_tcp();
        connect(c, (struct sockaddr *)&la, sizeof la);
        d = accept(l, NULL, NULL);
        SHOWB("DisconnectEx without an OVERLAPPED", disconnect_ex(c, NULL, 0, 0));
        SHOW("recv on the peer", recv(d, buf, sizeof buf, 0));
        SHOW("send on the disconnected socket", send(c, "x", 1, 0));
        SHOWB("DisconnectEx again", disconnect_ex(c, NULL, 0, 0));
        closesocket(d);
        closesocket(c);
        c = new_tcp();
        SHOWB("DisconnectEx of a socket never connected", disconnect_ex(c, NULL, 0, 0));
        closesocket(c);

        /* A socket used for AcceptEx again after DisconnectEx. */
        SOCKET a = new_tcp();
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        accept_ex(l, a, buf, 0, AL, &ov);
        c = socket(AF_INET, SOCK_STREAM, 0);
        connect(c, (struct sockaddr *)&la, sizeof la);
        waited("event", ev, 5000);
        result("AcceptEx", l, &ov, FALSE);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        SHOWB("DisconnectEx(TF_REUSE_SOCKET) of the accepted socket", disconnect_ex(a, &ov, TF_REUSE_SOCKET, 0));
        SHOW("recv on the peer", recv(c, buf, sizeof buf, 0));
        closesocket(c);
        waited("event", ev, 5000);
        result("DisconnectEx", a, &ov, FALSE);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        accept_ex(l, a, buf, 0, AL, &ov);
        c = socket(AF_INET, SOCK_STREAM, 0);
        connect(c, (struct sockaddr *)&la, sizeof la);
        waited("event", ev, 5000);
        result("AcceptEx into the reused socket", l, &ov, FALSE);
        setsockopt(a, SOL_SOCKET, SO_UPDATE_ACCEPT_CONTEXT, (char *)&l, sizeof l);
        SHOW("send", send(a, "reused", 6, 0));
        memset(buf, 0, sizeof buf);
        SHOW("recv", recv(c, buf, sizeof buf, 0));
        printf("  [%s]\n", buf);
        closesocket(c);
        closesocket(a);

        c = new_tcp();
        bind(c, (struct sockaddr *)&any, sizeof any);
        SOCKET b = socket(AF_INET, SOCK_STREAM, 0);
        bind(b, (struct sockaddr *)&any, sizeof any);
        struct sockaddr_in refused = loop_addr(port_of(b));
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        SHOWB("ConnectEx to a port nobody listens on", connect_ex(c, (struct sockaddr *)&refused, sizeof refused, NULL, 0, &n, &ov));
        waited("event", ev, 10000);
        show_ov("completed", &ov);
        result("ConnectEx", c, &ov, FALSE);
        closesocket(b);
        closesocket(c);
    }

    printf("-- TransmitFile\n");
    {
        /* In the current directory, as the other file tests. */
        HANDLE f = CreateFileA("sockmsx.tmp", GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
        static char content[100000];
        for (int k = 0; k < (int)sizeof content; k++)
            content[k] = (char)('a' + k % 26);
        DWORD w;
        WriteFile(f, content, sizeof content, &w, NULL);
        SetFilePointer(f, 0, NULL, FILE_BEGIN);
        SOCKET d, c = new_tcp();
        connect(c, (struct sockaddr *)&la, sizeof la);
        d = accept(l, NULL, NULL);
        TRANSMIT_FILE_BUFFERS tb = {"HEAD:", 5, ":TAIL", 5};
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        SHOWB("TransmitFile of the whole file", TransmitFile(c, f, 0, 0, &ov, &tb, 0));
        waited("event", ev, 5000);
        result("TransmitFile", c, &ov, FALSE);
        static char got[200000];
        long long total = 0;
        while (total < (long long)sizeof content + 10) {
            int n = recv(d, got + total, (int)(sizeof got - total), 0);
            if (n <= 0)
                break;
            total += n;
        }
        printf("received %lld: head %d, file %d, tail %d\n", total, memcmp(got, "HEAD:", 5) == 0, memcmp(got + 5, content, sizeof content) == 0, memcmp(got + 5 + sizeof content, ":TAIL", 5) == 0);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        ov.Offset = 26 * 10;
        SHOWB("TransmitFile of 52 bytes from offset 260", TransmitFile(c, f, 52, 0, &ov, NULL, 0));
        waited("event", ev, 5000);
        result("TransmitFile", c, &ov, FALSE);
        memset(got, 0, 64);
        Sleep(100);
        SHOW("recv", recv(d, got, 64, 0));
        printf("  [%.52s]\n", got);
        SHOWB("TransmitFile without a file or OVERLAPPED", TransmitFile(c, NULL, 0, 0, NULL, &tb, 0));
        memset(got, 0, 64);
        Sleep(100);
        SHOW("recv", recv(d, got, 64, 0));
        printf("  [%s]\n", got);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        SHOWB("TransmitFile with TF_DISCONNECT | TF_REUSE_SOCKET", TransmitFile(c, NULL, 0, 0, &ov, &tb, TF_DISCONNECT | TF_REUSE_SOCKET));
        waited("event", ev, 5000);
        result("TransmitFile", c, &ov, FALSE);
        memset(got, 0, 64);
        Sleep(100);
        SHOW("recv", recv(d, got, 64, 0));
        SHOW("recv the end", recv(d, got + 10, 64, 0));
        printf("  [%s]\n", got);
        CloseHandle(f);
        closesocket(c);
        closesocket(d);
    }

    printf("-- WSASendMsg and WSARecvMsg\n");
    {
        SOCKET u = socket(AF_INET, SOCK_DGRAM, 0), v = socket(AF_INET, SOCK_DGRAM, 0);
        struct sockaddr_in any = loop_addr(0);
        bind(u, (struct sockaddr *)&any, sizeof any);
        bind(v, (struct sockaddr *)&any, sizeof any);
        recv_msg = (LPFN_WSARECVMSG)ext(u, (GUID)WSAID_WSARECVMSG);
        send_msg = (LPFN_WSASENDMSG)ext(u, (GUID)WSAID_WSASENDMSG);
        struct sockaddr_in to = loop_addr(port_of(u)), from;
        WSABUF parts[2] = {{3, "abc"}, {4, "defg"}};
        WSAMSG m;
        memset(&m, 0, sizeof m);
        m.name = (struct sockaddr *)&to;
        m.namelen = sizeof to;
        m.lpBuffers = parts;
        m.dwBufferCount = 2;
        DWORD n = 0;
        SHOW("WSASendMsg of two buffers", send_msg(v, &m, 0, &n, NULL, NULL));
        printf("  %lu bytes\n", n);
        char x[4] = {0}, y[16] = {0}, control[64];
        WSABUF in[2] = {{4, x}, {16, y}};
        memset(&m, 0, sizeof m);
        memset(&from, 0, sizeof from);
        m.name = (struct sockaddr *)&from;
        m.namelen = sizeof from;
        m.lpBuffers = in;
        m.dwBufferCount = 2;
        m.Control.buf = control;
        m.Control.len = sizeof control;
        m.dwFlags = 0;
        n = 0;
        SHOW("WSARecvMsg into two buffers", recv_msg(u, &m, &n, NULL, NULL));
        printf("  %lu bytes [%.4s][%s], from the sender %d, namelen %d, control %lu, flags 0x%lx\n", n, x, y, from.sin_port == htons(port_of(v)), m.namelen, m.Control.len, m.dwFlags);
        SHOW("sendto of 10", sendto(v, "0123456789", 10, 0, (struct sockaddr *)&to, sizeof to));
        WSABUF four = {4, x};
        m.lpBuffers = &four;
        m.dwBufferCount = 1;
        m.Control.len = sizeof control;
        m.dwFlags = 0;
        n = 0;
        SHOW("WSARecvMsg into 4 bytes", recv_msg(u, &m, &n, NULL, NULL));
        printf("  %lu bytes [%.4s], flags 0x%lx\n", n, x, m.dwFlags);
        WSAOVERLAPPED o;
        memset(&o, 0, sizeof o);
        o.hEvent = ev;
        WSAResetEvent(ev);
        m.lpBuffers = in;
        m.dwBufferCount = 2;
        m.Control.len = sizeof control;
        m.dwFlags = 0;
        memset(x, 0, sizeof x);
        memset(y, 0, sizeof y);
        SHOW("WSARecvMsg with an OVERLAPPED", recv_msg(u, &m, &n, &o, NULL));
        SHOW("sendto", sendto(v, "overlapped", 10, 0, (struct sockaddr *)&to, sizeof to));
        waited("event", ev, 5000);
        result("WSARecvMsg", u, &o, FALSE);
        printf("  [%.4s][%s], flags 0x%lx, namelen %d\n", x, y, m.dwFlags, m.namelen);
        SOCKET t = new_tcp();
        connect(t, (struct sockaddr *)&la, sizeof la);
        SOCKET d = accept(l, NULL, NULL);
        SHOW("WSARecvMsg on a TCP socket", recv_msg(t, &m, &n, NULL, NULL));
        m.name = NULL;
        m.namelen = 0;
        m.lpBuffers = parts;
        SHOW("WSASendMsg on a TCP socket", send_msg(t, &m, 0, &n, NULL, NULL));
        closesocket(d);
        closesocket(t);
        SHOW("WSASendMsg with no message", send_msg(v, NULL, 0, &n, NULL, NULL));

        printf("-- WSARecvEx\n");
        sendto(v, "0123456789", 10, 0, (struct sockaddr *)&to, sizeof to);
        int fl = 0;
        memset(buf, 0, sizeof buf);
        SHOW("WSARecvEx into 4 bytes", WSARecvEx(u, buf, 4, &fl));
        printf("  [%s] flags 0x%x\n", buf, fl);
        sendto(v, "abc", 3, 0, (struct sockaddr *)&to, sizeof to);
        fl = 0;
        SHOW("WSARecvEx", WSARecvEx(u, buf, sizeof buf, &fl));
        printf("  flags 0x%x\n", fl);
        closesocket(u);
        closesocket(v);
    }

    later();

    printf("-- IPv6: AcceptEx and ConnectEx\n");
    {
        const DWORD AL6 = sizeof(struct sockaddr_in6) + 16;
        SOCKET l6 = new_tcp6(0);
        struct sockaddr_in6 here = addr6(0, 0);
        SHOW("bind [::1]", bind(l6, (struct sockaddr *)&here, sizeof here));
        SHOW("listen", listen(l6, 8));
        struct sockaddr_in6 to6 = addr6(0, port6(l6));
        SOCKET a6 = new_tcp6(0);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        WSAResetEvent(ev);
        memset(buf, 0, sizeof buf);
        accept_ex(l6, a6, buf, 0, AL6, &ov);
        SOCKET c6 = new_tcp6(0);
        SHOW("bind the client", bind(c6, (struct sockaddr *)&here, sizeof here));
        WSAOVERLAPPED co;
        memset(&co, 0, sizeof co);
        co.hEvent = WSACreateEvent();
        DWORD n = 0;
        SHOWB("ConnectEx over IPv6 with data", connect_ex(c6, (struct sockaddr *)&to6, sizeof to6, "six", 3, &n, &co));
        waited("ConnectEx's event", co.hEvent, 5000);
        result("ConnectEx", c6, &co, FALSE);
        waited("AcceptEx's event", ev, 5000);
        result("AcceptEx", l6, &ov, FALSE);
        sockaddrs6("GetAcceptExSockaddrs", buf, AL6, port6(c6));
        SHOW("SO_UPDATE_ACCEPT_CONTEXT", setsockopt(a6, SOL_SOCKET, SO_UPDATE_ACCEPT_CONTEXT, (char *)&l6, sizeof l6));
        SHOW("SO_UPDATE_CONNECT_CONTEXT", setsockopt(c6, SOL_SOCKET, SO_UPDATE_CONNECT_CONTEXT, NULL, 0));
        struct sockaddr_in6 p;
        int len = sizeof p;
        memset(&p, 0, sizeof p);
        SHOW("getpeername of the accepted", getpeername(a6, (struct sockaddr *)&p, &len));
        printf("  %s, length %d\n", text6((struct sockaddr *)&p), len);
        memset(buf, 0, sizeof buf);
        SHOW("recv on the accepted", recv(a6, buf, sizeof buf, 0));
        printf("  [%s]\n", buf);
        closesocket(a6);
        closesocket(c6);
        WSACloseEvent(co.hEvent);
        closesocket(l6);

        printf("-- Dual stack: an IPv4 client accepted by AcceptEx\n");
        SOCKET ld = new_tcp6(1);
        struct sockaddr_in6 mapped = addr6(1, 0);
        SHOW("bind [::ffff:127.0.0.1]", bind(ld, (struct sockaddr *)&mapped, sizeof mapped));
        SHOW("listen", listen(ld, 8));
        SOCKET ad = new_tcp6(1);
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        WSAResetEvent(ev);
        memset(buf, 0, sizeof buf);
        accept_ex(ld, ad, buf, 0, AL6, &ov);
        SOCKET c4 = new_tcp();
        struct sockaddr_in to4 = loop_addr(port6(ld));
        SHOW("connect over IPv4", connect(c4, (struct sockaddr *)&to4, sizeof to4));
        waited("AcceptEx's event", ev, 5000);
        result("AcceptEx", ld, &ov, FALSE);
        sockaddrs6("GetAcceptExSockaddrs", buf, AL6, port_of(c4));
        closesocket(ad);
        closesocket(c4);
        closesocket(ld);

        printf("-- Dual stack: ConnectEx to an IPv4 listener\n");
        SOCKET cd = new_tcp6(1);
        struct sockaddr_in6 from_mapped = addr6(1, 0);
        SHOW("bind [::ffff:127.0.0.1]", bind(cd, (struct sockaddr *)&from_mapped, sizeof from_mapped));
        struct sockaddr_in6 tol = addr6(1, port_of(l));
        memset(&ov, 0, sizeof ov);
        ov.hEvent = ev;
        WSAResetEvent(ev);
        SHOWB("ConnectEx to [::ffff:127.0.0.1]", connect_ex(cd, (struct sockaddr *)&tol, sizeof tol, "four", 4, &n, &ov));
        waited("event", ev, 5000);
        result("ConnectEx", cd, &ov, FALSE);
        SHOW("SO_UPDATE_CONNECT_CONTEXT", setsockopt(cd, SOL_SOCKET, SO_UPDATE_CONNECT_CONTEXT, NULL, 0));
        len = sizeof p;
        memset(&p, 0, sizeof p);
        SHOW("getpeername", getpeername(cd, (struct sockaddr *)&p, &len));
        printf("  %s, length %d\n", text6((struct sockaddr *)&p), len);
        struct sockaddr_in who;
        int wl = sizeof who;
        SOCKET d = accept(l, (struct sockaddr *)&who, &wl);
        memset(buf, 0, sizeof buf);
        SHOW("recv on the IPv4 end", recv(d, buf, sizeof buf, 0));
        printf("  [%s] from %s\n", buf, addr_text(&who, 0));
        closesocket(d);
        closesocket(cd);

        printf("-- IPv6: WSASendMsg and WSARecvMsg\n");
        SOCKET u6 = socket(AF_INET6, SOCK_DGRAM, 0), v6 = socket(AF_INET6, SOCK_DGRAM, 0);
        SHOW("bind", bind(u6, (struct sockaddr *)&here, sizeof here));
        SHOW("bind", bind(v6, (struct sockaddr *)&here, sizeof here));
        struct sockaddr_in6 tou = addr6(0, port6(u6)), from6;
        WSABUF parts[2] = {{3, "abc"}, {4, "defg"}};
        WSAMSG m;
        memset(&m, 0, sizeof m);
        m.name = (struct sockaddr *)&tou;
        m.namelen = sizeof tou;
        m.lpBuffers = parts;
        m.dwBufferCount = 2;
        SHOW("WSASendMsg", send_msg(v6, &m, 0, &n, NULL, NULL));
        printf("  %lu bytes\n", n);
        char x[16] = {0}, control[64];
        WSABUF in = {sizeof x - 1, x};
        memset(&m, 0, sizeof m);
        memset(&from6, 0, sizeof from6);
        m.name = (struct sockaddr *)&from6;
        m.namelen = sizeof from6;
        m.lpBuffers = &in;
        m.dwBufferCount = 1;
        m.Control.buf = control;
        m.Control.len = sizeof control;
        n = 0;
        SHOW("WSARecvMsg", recv_msg(u6, &m, &n, NULL, NULL));
        printf("  %lu bytes [%s] from %s, the sender %d, namelen %d, control %lu, flags 0x%lx\n", n, x, text6((struct sockaddr *)&from6), from6.sin6_port == htons(port6(v6)), m.namelen, m.Control.len, m.dwFlags);
        closesocket(u6);
        closesocket(v6);
    }

    WSACloseEvent(ev);
    closesocket(l);
    WSACleanup();
    return 0;
}
