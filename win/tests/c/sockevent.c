/* WSAEventSelect and WSAEnumNetworkEvents: which network events are
   recorded and when (FD_ACCEPT, FD_CONNECT, FD_WRITE, FD_READ, FD_CLOSE and
   their errors), what re-enables each (accept, recv, a send that would
   block), what an accepted socket inherits, a refused connection, a
   datagram socket, choosing again and cancelling, and the socket made
   non-blocking. Compared with Windows. */
// libs: ws2_32
#include "helpers/sock.h"

static const char *names[] = {"FD_READ", "FD_WRITE", "FD_OOB", "FD_ACCEPT", "FD_CONNECT", "FD_CLOSE", "FD_QOS", "FD_GROUP_QOS", "FD_ROUTING_INTERFACE_CHANGE", "FD_ADDRESS_LIST_CHANGE"};

/* Waits up to `ms` for the event, then lets the rest come (100 ms). */
static void settle(HANDLE ev, DWORD ms)
{
    WaitForSingleObject(ev, ms);
    Sleep(100);
}

static void signaled(const char *what, HANDLE ev)
{
    printf("%s: event %s\n", what, WaitForSingleObject(ev, 0) == WAIT_OBJECT_0 ? "signaled" : "not signaled");
}

/* WSAEnumNetworkEvents: the events recorded, with their errors. */
static void events(const char *what, SOCKET s, HANDLE ev)
{
    WSANETWORKEVENTS ne;
    memset(&ne, 0, sizeof ne);
    WSASetLastError(0);
    int r = WSAEnumNetworkEvents(s, ev, &ne);
    int e = WSAGetLastError();
    if (r != 0) {
        printf("%s: -1, error %d\n", what, e);
        return;
    }
    printf("%s:", what);
    if (ne.lNetworkEvents == 0)
        printf(" none");
    for (int b = 0; b < FD_MAX_EVENTS; b++) {
        if (ne.lNetworkEvents & (1 << b)) {
            printf(" %s", names[b]);
            if (ne.iErrorCode[b] != 0)
                printf("(%d)", ne.iErrorCode[b]);
        }
    }
    printf("\n");
}

static void nonblocking(const char *what, SOCKET s, u_long on)
{
    SHOW(what, ioctlsocket(s, FIONBIO, &on));
}

int main(void)
{
    start();
    HANDLE ev = WSACreateEvent(), ev2 = WSACreateEvent();
    char buf[256];

    printf("-- a listener\n");
    SOCKET l = listener(8);
    struct sockaddr_in a = loop_addr(port_of(l));
    SHOW("WSAEventSelect(FD_ACCEPT)", WSAEventSelect(l, ev, FD_ACCEPT));
    signaled("at once", ev);
    events("nothing yet", l, ev);
    SOCKET c1 = socket(AF_INET, SOCK_STREAM, 0), c2 = socket(AF_INET, SOCK_STREAM, 0);
    SHOW("connect 1", connect(c1, (struct sockaddr *)&a, sizeof a));
    settle(ev, 5000);
    signaled("after a connection", ev);
    events("events", l, ev);
    signaled("after WSAEnumNetworkEvents", ev);
    SHOW("connect 2", connect(c2, (struct sockaddr *)&a, sizeof a));
    settle(ev, 300);
    signaled("after a second connection, before accept", ev);
    events("events", l, ev);
    SOCKET d1 = accept(l, NULL, NULL);
    printf("accept: %s\n", d1 == INVALID_SOCKET ? "failed" : "ok");
    settle(ev, 1000);
    signaled("after accept, one still waiting", ev);
    events("events", l, ev);
    SOCKET d2 = accept(l, NULL, NULL);
    printf("accept: %s\n", d2 == INVALID_SOCKET ? "failed" : "ok");
    settle(ev, 300);
    signaled("after the last accept", ev);
    events("events", l, ev);
    nonblocking("FIONBIO 0 on the listener", l, 0);
    SHOW("accept with nothing there", (int)accept(l, NULL, NULL));
    nonblocking("FIONBIO 1 on the listener", l, 1);

    printf("-- what an accepted socket inherits\n");
    SHOW("WSAEventSelect(FD_ACCEPT | FD_READ | FD_CLOSE) on the listener", WSAEventSelect(l, ev, FD_ACCEPT | FD_READ | FD_CLOSE));
    SOCKET c3 = socket(AF_INET, SOCK_STREAM, 0);
    SHOW("connect 3", connect(c3, (struct sockaddr *)&a, sizeof a));
    settle(ev, 5000);
    events("listener", l, ev);
    SOCKET d3 = accept(l, NULL, NULL);
    settle(ev, 300);
    events("listener after accept", l, ev);
    events("accepted, before data", d3, NULL);
    SHOW("send to it", send(c3, "inherit", 7, 0));
    settle(ev, 5000);
    signaled("after data", ev);
    events("accepted", d3, ev);
    nonblocking("FIONBIO 0 on the accepted socket", d3, 0);
    memset(buf, 0, sizeof buf);
    SHOW("recv", recv(d3, buf, sizeof buf, 0));
    SHOW("recv with nothing there", recv(d3, buf, sizeof buf, 0));
    SHOW("shutdown(SD_SEND) of the peer", shutdown(c3, SD_SEND));
    settle(ev, 5000);
    events("accepted", d3, ev);
    closesocket(c3);
    closesocket(d3);
    SHOW("WSAEventSelect(FD_ACCEPT) on the listener", WSAEventSelect(l, ev, FD_ACCEPT));
    events("listener", l, ev);

    printf("-- a connection\n");
    SOCKET c = socket(AF_INET, SOCK_STREAM, 0);
    WSAResetEvent(ev2);
    SHOW("WSAEventSelect(all but FD_ACCEPT)", WSAEventSelect(c, ev2, FD_CONNECT | FD_WRITE | FD_READ | FD_CLOSE | FD_OOB));
    signaled("before connect", ev2);
    events("before connect", c, ev2);
    SHOW("connect", connect(c, (struct sockaddr *)&a, sizeof a));
    settle(ev2, 5000);
    signaled("connected", ev2);
    events("events", c, ev2);
    settle(ev, 5000);
    events("listener", l, ev);
    SOCKET d = accept(l, NULL, NULL);
    SHOW("connect again", connect(c, (struct sockaddr *)&a, sizeof a));
    events("events", c, ev2);

    printf("-- data\n");
    SHOW("send 10", send(d, "0123456789", 10, 0));
    settle(ev2, 5000);
    events("events", c, ev2);
    SHOW("send 10 more", send(d, "abcdefghij", 10, 0));
    settle(ev2, 300);
    signaled("more data, no recv yet", ev2);
    events("events", c, ev2);
    memset(buf, 0, sizeof buf);
    SHOW("recv 4", recv(c, buf, 4, 0));
    settle(ev2, 1000);
    signaled("after a recv that left some", ev2);
    events("events", c, ev2);
    SHOW("recv the rest", recv(c, buf, sizeof buf, 0));
    settle(ev2, 300);
    signaled("after the last recv", ev2);
    events("events", c, ev2);
    SHOW("recv with nothing there", recv(c, buf, sizeof buf, 0));
    settle(ev2, 300);
    events("events", c, ev2);
    SHOW("send 1", send(d, "!", 1, 0));
    settle(ev2, 5000);
    events("events", c, ev2);
    SHOW("recv with MSG_PEEK", recv(c, buf, sizeof buf, MSG_PEEK));
    settle(ev2, 1000);
    events("events after a peek", c, ev2);
    SHOW("recv", recv(c, buf, sizeof buf, 0));
    settle(ev2, 300);
    events("events", c, ev2);

    printf("-- choosing again\n");
    SHOW("send 3", send(d, "abc", 3, 0));
    settle(ev2, 5000);
    events("events", c, ev2);
    SHOW("WSAEventSelect again, data unread", WSAEventSelect(c, ev2, FD_READ | FD_WRITE | FD_CLOSE));
    settle(ev2, 1000);
    signaled("after it", ev2);
    events("events", c, ev2);
    SHOW("WSAEventSelect(FD_CLOSE) only", WSAEventSelect(c, ev2, FD_CLOSE));
    settle(ev2, 300);
    events("events", c, ev2);
    SHOW("WSAEventSelect(FD_READ) with another event", WSAEventSelect(c, ev, FD_READ));
    settle(ev, 1000);
    signaled("the new event", ev);
    signaled("the old event", ev2);
    events("events", c, ev);
    SHOW("recv", recv(c, buf, sizeof buf, 0));
    SHOW("WSAEventSelect(FD_READ | FD_WRITE | FD_CLOSE)", WSAEventSelect(c, ev2, FD_READ | FD_WRITE | FD_CLOSE));
    settle(ev2, 1000);
    events("events", c, ev2);

    printf("-- a send that would block\n");
    {
        static char big[65536];
        memset(big, 'z', sizeof big);
        int n, calls = 0;
        long long total = 0;
        for (;;) {
            n = send(c, big, sizeof big, 0);
            if (n == SOCKET_ERROR)
                break;
            total += n;
            if (++calls > 10000)
                break;
        }
        int e = WSAGetLastError();
        printf("sends until full: error %d\n", e);
        settle(ev2, 300);
        events("full", c, ev2);
        long long got = 0;
        nonblocking("FIONBIO 1 on the reader", d, 1);
        for (int idle = 0; idle < 50 && got < total;) {
            n = recv(d, big, sizeof big, 0);
            if (n > 0) {
                got += n;
                idle = 0;
            } else {
                Sleep(10);
                idle++;
            }
        }
        printf("read it all: %d\n", got == total);
        settle(ev2, 5000);
        signaled("after the reader read", ev2);
        events("events", c, ev2);
        SHOW("send 5", send(c, "fifth", 5, 0));
        settle(ev2, 300);
        events("after a send that did not block", c, ev2);
        for (int idle = 0; idle < 20;) {
            n = recv(d, big, sizeof big, 0);
            if (n > 0)
                idle = 0;
            else {
                Sleep(10);
                idle++;
            }
        }
    }

    printf("-- the peer closes\n");
    SHOW("send 2", send(d, "zz", 2, 0));
    SHOW("shutdown(SD_SEND) of the peer", shutdown(d, SD_SEND));
    settle(ev2, 5000);
    events("events", c, ev2);
    SHOW("recv", recv(c, buf, sizeof buf, 0));
    settle(ev2, 300);
    events("events", c, ev2);
    SHOW("recv at the end", recv(c, buf, sizeof buf, 0));
    settle(ev2, 300);
    events("events", c, ev2);
    SHOW("shutdown(SD_SEND)", shutdown(c, SD_SEND));
    settle(ev2, 300);
    events("events", c, ev2);
    closesocket(d);
    closesocket(c);

    printf("-- the peer resets\n");
    c = socket(AF_INET, SOCK_STREAM, 0);
    SHOW("connect", connect(c, (struct sockaddr *)&a, sizeof a));
    settle(ev, 5000);
    events("listener", l, ev);
    d = accept(l, NULL, NULL);
    WSAResetEvent(ev2);
    SHOW("WSAEventSelect(FD_READ | FD_WRITE | FD_CLOSE)", WSAEventSelect(c, ev2, FD_READ | FD_WRITE | FD_CLOSE));
    signaled("at once", ev2);
    settle(ev2, 1000);
    events("events", c, ev2);
    struct linger lg = {1, 0};
    setsockopt(d, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    SHOW("closesocket of the peer (abortive)", closesocket(d));
    settle(ev2, 5000);
    events("events", c, ev2);
    SHOW("recv", recv(c, buf, sizeof buf, 0));
    closesocket(c);

    printf("-- recorded before the selection, then read\n");
    c = socket(AF_INET, SOCK_STREAM, 0);
    SHOW("connect", connect(c, (struct sockaddr *)&a, sizeof a));
    settle(ev, 5000);
    events("listener", l, ev);
    d = accept(l, NULL, NULL);
    SHOW("send 3", send(d, "abc", 3, 0));
    Sleep(200);
    WSAResetEvent(ev2);
    SHOW("WSAEventSelect(FD_READ), data there", WSAEventSelect(c, ev2, FD_READ));
    signaled("at once", ev2);
    settle(ev2, 300);
    events("events", c, ev2);
    SHOW("send 3", send(d, "def", 3, 0));
    settle(ev2, 5000);
    signaled("more data", ev2);
    SHOW("recv all, not enumerated", recv(c, buf, sizeof buf, 0));
    signaled("after recv", ev2);
    events("events", c, ev2);
    SHOW("WSAEventSelect(FD_READ | FD_WRITE)", WSAEventSelect(c, ev2, FD_READ | FD_WRITE));
    signaled("at once", ev2);
    events("events", c, ev2);
    closesocket(c);
    closesocket(d);

    printf("-- a refused connection\n");
    {
        SOCKET b = socket(AF_INET, SOCK_STREAM, 0);
        struct sockaddr_in any = loop_addr(0);
        bind(b, (struct sockaddr *)&any, sizeof any);
        struct sockaddr_in to = loop_addr(port_of(b));
        c = socket(AF_INET, SOCK_STREAM, 0);
        WSAResetEvent(ev2);
        SHOW("WSAEventSelect(FD_CONNECT | FD_WRITE | FD_CLOSE)", WSAEventSelect(c, ev2, FD_CONNECT | FD_WRITE | FD_CLOSE));
        SHOW("connect to a port nobody listens on", connect(c, (struct sockaddr *)&to, sizeof to));
        settle(ev2, 10000);
        events("events", c, ev2);
        int err = -1, len = sizeof err;
        getsockopt(c, SOL_SOCKET, SO_ERROR, (char *)&err, &len);
        printf("SO_ERROR: %d\n", err);
        closesocket(c);
        closesocket(b);
    }

    printf("-- cancelling\n");
    c = socket(AF_INET, SOCK_STREAM, 0);
    SHOW("connect", connect(c, (struct sockaddr *)&a, sizeof a));
    settle(ev, 5000);
    events("listener", l, ev);
    d = accept(l, NULL, NULL);
    SHOW("WSAEventSelect(FD_READ)", WSAEventSelect(c, ev2, FD_READ));
    nonblocking("FIONBIO 0 while selected", c, 0);
    SHOW("WSAEventSelect(0)", WSAEventSelect(c, ev2, 0));
    SHOW("recv, still non-blocking", recv(c, buf, sizeof buf, 0));
    nonblocking("FIONBIO 0 after", c, 0);
    WSAResetEvent(ev2);
    SHOW("send", send(d, "x", 1, 0));
    settle(ev2, 300);
    signaled("data after the cancel", ev2);
    SHOW("WSAEventSelect(NULL, FD_READ)", WSAEventSelect(c, NULL, FD_READ));
    SHOW("WSAEventSelect(NULL, 0)", WSAEventSelect(c, NULL, 0));
    SHOW("WSAEventSelect(unknown bits)", WSAEventSelect(c, ev2, 0x40000000));
    settle(ev2, 300);
    events("events", c, ev2);
    SHOW("WSAEventSelect(0)", WSAEventSelect(c, ev2, 0));
    SHOW("WSAEnumNetworkEvents(NULL record)", WSAEnumNetworkEvents(c, ev2, NULL));
    SHOW("WSAEventSelect on a handle that is not a socket", WSAEventSelect((SOCKET)ev, ev2, FD_READ));
    events("WSAEnumNetworkEvents on a handle that is not a socket", (SOCKET)ev, NULL);
    closesocket(c);
    closesocket(d);

    printf("-- datagrams\n");
    {
        SOCKET u = socket(AF_INET, SOCK_DGRAM, 0), v = socket(AF_INET, SOCK_DGRAM, 0);
        struct sockaddr_in any = loop_addr(0);
        WSAResetEvent(ev2);
        SHOW("WSAEventSelect(FD_READ | FD_WRITE) before bind", WSAEventSelect(u, ev2, FD_READ | FD_WRITE));
        settle(ev2, 300);
        events("events", u, ev2);
        SHOW("bind", bind(u, (struct sockaddr *)&any, sizeof any));
        settle(ev2, 300);
        events("events", u, ev2);
        SHOW("WSAEventSelect again", WSAEventSelect(u, ev2, FD_READ | FD_WRITE));
        settle(ev2, 300);
        events("events", u, ev2);
        struct sockaddr_in to = loop_addr(port_of(u));
        SHOW("sendto", sendto(v, "dg", 2, 0, (struct sockaddr *)&to, sizeof to));
        SHOW("sendto", sendto(v, "dg2", 3, 0, (struct sockaddr *)&to, sizeof to));
        settle(ev2, 5000);
        events("events", u, ev2);
        SHOW("recv", recv(u, buf, sizeof buf, 0));
        settle(ev2, 1000);
        events("events", u, ev2);
        SHOW("recv", recv(u, buf, sizeof buf, 0));
        settle(ev2, 300);
        events("events", u, ev2);
        closesocket(u);
        closesocket(v);
    }

    printf("-- closed while selected\n");
    {
        SOCKET u = socket(AF_INET, SOCK_DGRAM, 0);
        WSAResetEvent(ev2);
        SHOW("WSAEventSelect(FD_CLOSE)", WSAEventSelect(u, ev2, FD_CLOSE));
        SHOW("closesocket", closesocket(u));
        settle(ev2, 300);
        signaled("after closesocket", ev2);
    }

    closesocket(c1);
    closesocket(c2);
    closesocket(d1);
    closesocket(d2);
    closesocket(l);
    WSACloseEvent(ev);
    WSACloseEvent(ev2);
    WSACleanup();
    return 0;
}
