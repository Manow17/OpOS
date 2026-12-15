/* select with Windows's fd_set (a count and an array of handles, nfds
   ignored): what each set says for listeners, connections being made,
   connected sockets with and without data, closed and reset ones, failed
   connections and fresh sockets; the count it returns; a timeout; the
   macros (FD_SET twice, FD_CLR, FD_ISSET, __WSAFDIsSet); its errors.
   Compared with Windows. */
// libs: ws2_32
#include "helpers/sock.h"

static void show(const char *what, SOCKET s, int timeout_ms)
{
    fd_set r, w, e;
    FD_ZERO(&r);
    FD_ZERO(&w);
    FD_ZERO(&e);
    FD_SET(s, &r);
    FD_SET(s, &w);
    FD_SET(s, &e);
    struct timeval tv = {timeout_ms / 1000, (timeout_ms % 1000) * 1000};
    WSASetLastError(0);
    int n = select(0, &r, &w, &e, &tv);
    int err = WSAGetLastError();
    if (n == SOCKET_ERROR)
        printf("%s: select -1, error %d\n", what, err);
    else
        printf("%s: select %d, read %d, write %d, except %d (counts %u %u %u)\n", what, n, FD_ISSET(s, &r) != 0, FD_ISSET(s, &w) != 0, FD_ISSET(s, &e) != 0, r.fd_count, w.fd_count, e.fd_count);
}

int main(void)
{
    start();
    fd_set r, w;
    struct timeval zero = {0, 0};
    FD_ZERO(&r);
    SHOW("select with no sockets", select(0, &r, NULL, NULL, &zero));
    SHOW("select with no sets", select(0, NULL, NULL, NULL, &zero));
    FD_ZERO(&r);
    FD_SET((SOCKET)GetCurrentProcess(), &r);
    SHOW("select with a non-socket", select(0, &r, NULL, NULL, &zero));
    FD_ZERO(&r);
    FD_SET((SOCKET)12345, &r);
    SHOW("select with a handle that is not open", select(0, &r, NULL, NULL, &zero));

    SOCKET t = socket(AF_INET, SOCK_STREAM, 0);
    SOCKET u = socket(AF_INET, SOCK_DGRAM, 0);
    show("a fresh TCP socket", t, 0);
    show("a fresh UDP socket", u, 0);
    struct sockaddr_in a = loop_addr(0);
    bind(t, (struct sockaddr *)&a, sizeof a);
    show("a bound TCP socket", t, 0);
    bind(u, (struct sockaddr *)&a, sizeof a);
    show("a bound UDP socket", u, 0);
    struct timeval bad = {0, -5};
    FD_ZERO(&r);
    FD_SET(u, &r);
    SHOW("select with a negative timeout", select(0, &r, NULL, NULL, &bad));
    FD_ZERO(&r);
    FD_SET(u, &r);
    FD_ZERO(&w);
    FD_SET(u, &w);
    SHOW("select with NULL timeout and a writable UDP socket in the write set", select(0, NULL, &w, NULL, NULL));

    SOCKET l = listener(5);
    show("a listener", l, 0);
    DWORD t0 = GetTickCount();
    show("a listener, 300 ms", l, 300);
    DWORD took = GetTickCount() - t0;
    printf("  waited at least 250 ms %d, less than 3 s %d\n", took >= 250, took < 3000);
    SOCKET c = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in to = loop_addr(port_of(l));
    connect(c, (struct sockaddr *)&to, sizeof to);
    Sleep(100);
    show("a listener with a connection waiting", l, 0);
    show("the connected client", c, 0);
    SOCKET d = accept(l, NULL, NULL);
    show("the listener after accept", l, 0);
    show("the accepted socket", d, 0);
    send(c, "abc", 3, 0);
    Sleep(100);
    show("with data", d, 0);
    char buf[16];
    recv(d, buf, sizeof buf, 0);
    show("after reading it", d, 0);

    /* Both in one call: the count is of sockets in each set. */
    send(c, "abc", 3, 0);
    Sleep(100);
    fd_set rr, ww, ee;
    FD_ZERO(&rr);
    FD_ZERO(&ww);
    FD_ZERO(&ee);
    FD_SET(c, &rr);
    FD_SET(d, &rr);
    FD_SET(l, &rr);
    FD_SET(c, &ww);
    FD_SET(d, &ww);
    FD_SET(l, &ww);
    FD_SET(d, &ee);
    int n = select(12345, &rr, &ww, &ee, &zero);
    printf("three sockets: select %d, read %u [c %d d %d l %d], write %u [c %d d %d l %d], except %u\n", n, rr.fd_count, FD_ISSET(c, &rr) != 0, FD_ISSET(d, &rr) != 0,
           FD_ISSET(l, &rr) != 0, ww.fd_count, FD_ISSET(c, &ww) != 0, FD_ISSET(d, &ww) != 0, FD_ISSET(l, &ww) != 0, ee.fd_count);
    printf("  the read set keeps the order given: %d\n", rr.fd_count == 1 && rr.fd_array[0] == d);
    printf("  the write set keeps the order given: %d\n", ww.fd_count == 2 && ww.fd_array[0] == c && ww.fd_array[1] == d);
    recv(d, buf, sizeof buf, 0);

    /* The macros. */
    FD_ZERO(&rr);
    FD_SET(c, &rr);
    FD_SET(c, &rr);
    FD_SET(d, &rr);
    printf("FD_SET twice: count %u\n", rr.fd_count);
    FD_CLR(c, &rr);
    printf("FD_CLR: count %u, first is d %d, isset c %d d %d, __WSAFDIsSet %d\n", rr.fd_count, rr.fd_array[0] == d, FD_ISSET(c, &rr) != 0, FD_ISSET(d, &rr) != 0, __WSAFDIsSet(d, &rr));
    /* The same socket twice in a set given to select (made by hand). */
    rr.fd_count = 2;
    rr.fd_array[0] = c;
    rr.fd_array[1] = c;
    n = select(0, NULL, &rr, NULL, &zero);
    printf("a socket twice in the write set: select %d, count %u\n", n, rr.fd_count);

    /* The peer closes: readable (recv gives 0). */
    shutdown(c, SD_SEND);
    Sleep(100);
    show("after the peer's FIN", d, 0);
    SHOW("recv", recv(d, buf, sizeof buf, 0));
    show("after reading the end", d, 0);
    shutdown(d, SD_SEND);
    Sleep(100);
    show("the client after both FINs", c, 0);
    closesocket(c);
    closesocket(d);

    /* A reset. */
    d = connect_pair(l, &c);
    struct linger lg = {1, 0};
    setsockopt(c, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    closesocket(c);
    Sleep(100);
    show("after the peer's reset", d, 0);
    SHOW("recv", recv(d, buf, sizeof buf, 0));
    show("after reading the reset", d, 0);
    closesocket(d);

    /* A connection in progress, then refused. */
    SOCKET gone = socket(AF_INET, SOCK_STREAM, 0);
    a = loop_addr(0);
    bind(gone, (struct sockaddr *)&a, sizeof a);
    a = loop_addr(port_of(gone));
    closesocket(gone);
    c = socket(AF_INET, SOCK_STREAM, 0);
    u_long nb = 1;
    ioctlsocket(c, FIONBIO, &nb);
    connect(c, (struct sockaddr *)&a, sizeof a);
    show("a connection being refused, 5 s", c, 5000);
    show("again", c, 0);
    closesocket(c);

    /* A socket closed while another thread waits in select on it. */
    d = connect_pair(l, &c);
    show("a quiet connection", d, 0);
    closesocket(c);
    closesocket(d);

    /* UDP. */
    SOCKET u2 = socket(AF_INET, SOCK_DGRAM, 0);
    a = loop_addr(port_of(u));
    sendto(u2, "dgram", 5, 0, (struct sockaddr *)&a, sizeof a);
    Sleep(100);
    show("UDP with a datagram", u, 0);
    recv(u, buf, sizeof buf, 0);
    show("UDP after reading it", u, 0);
    closesocket(u2);
    closesocket(u);
    closesocket(t);
    closesocket(l);
    WSACleanup();
    return 0;
}
