/* Non-blocking sockets (FIONBIO): connect in progress (WSAEWOULDBLOCK,
   WSAEALREADY, then WSAEISCONN), accept and recv with nothing there,
   sends until the buffers are full, a refused connection seen through
   select and SO_ERROR; and the blocking calls' timeouts (SO_RCVTIMEO,
   SO_SNDTIMEO). Compared with Windows. */
// libs: ws2_32
#include "helpers/sock.h"

static void nonblocking(SOCKET s, int on)
{
    u_long v = on;
    if (ioctlsocket(s, FIONBIO, &v) != 0)
        printf("FIONBIO failed: %d\n", WSAGetLastError());
}

/* Waits up to 5 s for s to be writable or to have failed. */
static void wait_connect(const char *what, SOCKET s)
{
    fd_set w, e;
    FD_ZERO(&w);
    FD_ZERO(&e);
    FD_SET(s, &w);
    FD_SET(s, &e);
    struct timeval tv = {5, 0};
    int n = select(0, NULL, &w, &e, &tv);
    printf("%s: select %d, writable %d, failed %d\n", what, n, FD_ISSET(s, &w) != 0, FD_ISSET(s, &e) != 0);
}

int main(void)
{
    start();
    SOCKET l = listener(5);
    struct sockaddr_in a = loop_addr(port_of(l));
    nonblocking(l, 1);
    SHOW("accept with nothing waiting", (int)accept(l, NULL, NULL));

    SOCKET c = socket(AF_INET, SOCK_STREAM, 0);
    nonblocking(c, 1);
    char buf[64];
    SHOW("recv before connect", recv(c, buf, sizeof buf, 0));
    SHOW("connect", connect(c, (struct sockaddr *)&a, sizeof a));
    wait_connect("the connection", c);
    SHOW("connect again", connect(c, (struct sockaddr *)&a, sizeof a));
    int err = -1, len = sizeof err;
    getsockopt(c, SOL_SOCKET, SO_ERROR, (char *)&err, &len);
    printf("SO_ERROR: %d\n", err);

    SOCKET d;
    SHOW("accept", (d = accept(l, NULL, NULL)) == INVALID_SOCKET ? SOCKET_ERROR : 0);
    SHOW("accept again", (int)accept(l, NULL, NULL));
    SHOW("recv with nothing there (accepted, inherits non-blocking)", recv(d, buf, sizeof buf, 0));
    nonblocking(d, 0);
    SHOW("send", send(c, "hello", 5, 0));
    memset(buf, 0, sizeof buf);
    SHOW("recv (blocking again)", recv(d, buf, sizeof buf, 0));
    printf("  [%s]\n", buf);
    nonblocking(d, 1);
    SHOW("recv with nothing there", recv(d, buf, sizeof buf, 0));
    SHOW("recv 0 bytes with nothing there", recv(d, buf, 0, 0));

    /* Fill both ends' buffers: nobody reads. */
    static char big[65536];
    memset(big, 'z', sizeof big);
    long long total = 0;
    int n, calls = 0, partial = 0;
    for (;;) {
        n = send(c, big, sizeof big, 0);
        if (n == SOCKET_ERROR)
            break;
        if (n < (int)sizeof big)
            partial++;
        total += n;
        if (++calls > 10000)
            break;
    }
    int e = WSAGetLastError();
    printf("sends until full: error %d, took some %d, fewer calls than 10000 %d\n", e, total > 0, calls < 10000);
    SHOW("send 1 more byte", send(c, "x", 1, 0));
    fd_set w;
    FD_ZERO(&w);
    FD_SET(c, &w);
    struct timeval tv = {0, 0};
    SHOW("select writable when full", select(0, NULL, &w, NULL, &tv));
    /* Read it all at the other end. */
    long long got = 0;
    nonblocking(d, 0);
    while (got < total) {
        n = recv(d, big, sizeof big, 0);
        if (n <= 0)
            break;
        got += n;
    }
    printf("the other end read all of it: %d\n", got == total);
    FD_ZERO(&w);
    FD_SET(c, &w);
    tv.tv_sec = 5;
    SHOW("select writable after the reads", select(0, NULL, &w, NULL, &tv));
    SHOW("send again", send(c, "y", 1, 0));
    closesocket(c);
    closesocket(d);

    /* A refused connection, non-blocking. */
    SOCKET gone = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in g = loop_addr(0);
    bind(gone, (struct sockaddr *)&g, sizeof g);
    g = loop_addr(port_of(gone));
    closesocket(gone);
    c = socket(AF_INET, SOCK_STREAM, 0);
    nonblocking(c, 1);
    SHOW("connect to a closed port", connect(c, (struct sockaddr *)&g, sizeof g));
    wait_connect("the refusal", c);
    err = -1;
    len = sizeof err;
    getsockopt(c, SOL_SOCKET, SO_ERROR, (char *)&err, &len);
    printf("SO_ERROR: %d\n", err);
    err = -1;
    getsockopt(c, SOL_SOCKET, SO_ERROR, (char *)&err, &len);
    printf("SO_ERROR again: %d\n", err);
    SHOW("connect after the refusal", connect(c, (struct sockaddr *)&g, sizeof g));
    SHOW("send after the refusal", send(c, "x", 1, 0));
    closesocket(c);

    /* Timeouts of blocking calls. */
    c = socket(AF_INET, SOCK_STREAM, 0);
    nonblocking(l, 0);
    SHOW("connect (blocking)", connect(c, (struct sockaddr *)&a, sizeof a));
    d = accept(l, NULL, NULL);
    int ms = 300;
    setsockopt(d, SOL_SOCKET, SO_RCVTIMEO, (char *)&ms, sizeof ms);
    DWORD t0 = GetTickCount();
    SHOW("recv with SO_RCVTIMEO 300", recv(d, buf, sizeof buf, 0));
    DWORD took = GetTickCount() - t0;
    printf("  waited at least 250 ms %d, less than 3 s %d\n", took >= 250, took < 3000);
    SHOW("the connection still works: send", send(c, "after", 5, 0));
    memset(buf, 0, sizeof buf);
    SHOW("recv", recv(d, buf, sizeof buf, 0));
    printf("  [%s]\n", buf);
    ms = 300;
    setsockopt(c, SOL_SOCKET, SO_SNDTIMEO, (char *)&ms, sizeof ms);
    total = 0;
    t0 = GetTickCount();
    for (int k = 0; k < 1000; k++) {
        n = send(c, big, sizeof big, 0);
        if (n == SOCKET_ERROR)
            break;
        total += n;
    }
    e = WSAGetLastError();
    took = GetTickCount() - t0;
    printf("blocking sends with SO_SNDTIMEO 300 until one fails: error %d, sent some %d, less than 30 s %d\n", n == SOCKET_ERROR ? e : 0, total > 0, took < 30000);
    closesocket(c);
    closesocket(d);
    closesocket(l);
    WSACleanup();
    return 0;
}
