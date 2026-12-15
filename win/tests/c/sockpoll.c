/* WSAPoll: revents for a listener, a connection and a datagram socket in
   each state (data, room to send, the peer's end, a reset, a refused
   connection, a socket closed), POLLNVAL for what is not a socket,
   negative entries, the timeout and the errors. Compared with Windows. */
// libs: ws2_32
#include "helpers/sock.h"

static void flags(short v)
{
    static const struct {
        short bit;
        const char *name;
    } all[] = {{POLLRDNORM, "RDNORM"}, {POLLRDBAND, "RDBAND"}, {POLLPRI, "PRI"}, {POLLWRNORM, "WRNORM"}, {POLLWRBAND, "WRBAND"}, {POLLERR, "ERR"}, {POLLHUP, "HUP"}, {POLLNVAL, "NVAL"}};
    if (v == 0) {
        printf(" 0");
        return;
    }
    for (int k = 0; k < 8; k++)
        if (v & all[k].bit)
            printf(" %s", all[k].name);
    if (v & ~(POLLRDNORM | POLLRDBAND | POLLPRI | POLLWRNORM | POLLWRBAND | POLLERR | POLLHUP | POLLNVAL))
        printf(" (0x%x)", v);
}

/* WSAPoll on `n` entries; prints the result and each entry's revents. */
static void poll(const char *what, WSAPOLLFD *f, ULONG n, INT ms)
{
    for (ULONG k = 0; k < n; k++)
        f[k].revents = 0x5555;
    WSASetLastError(0);
    int r = WSAPoll(f, n, ms);
    int e = WSAGetLastError();
    if (r == SOCKET_ERROR) {
        printf("%s: -1, error %d\n", what, e);
        return;
    }
    printf("%s: %d;", what, r);
    for (ULONG k = 0; k < n; k++) {
        printf(" [");
        flags(f[k].revents);
        printf(" ]");
    }
    printf("\n");
}

static DWORD WINAPI late_send(void *arg)
{
    Sleep(200);
    send((SOCKET)arg, "late", 4, 0);
    return 0;
}

int main(void)
{
    start();
    const short RD = POLLRDNORM | POLLRDBAND, WR = POLLWRNORM;
    SOCKET l = listener(8);
    struct sockaddr_in a = loop_addr(port_of(l));
    WSAPOLLFD f[4];
    memset(f, 0, sizeof f);
    f[0].fd = l;
    f[0].events = RD;
    poll("listener, nothing waiting", f, 1, 0);
    SOCKET c = socket(AF_INET, SOCK_STREAM, 0);
    SHOW("connect", connect(c, (struct sockaddr *)&a, sizeof a));
    poll("listener, a connection waiting", f, 1, 1000);
    f[0].events = POLLIN | POLLOUT;
    poll("listener, POLLIN | POLLOUT", f, 1, 0);
    SOCKET d = accept(l, NULL, NULL);

    f[0].fd = c;
    f[0].events = RD | WR;
    f[1].fd = d;
    f[1].events = RD | WR;
    poll("connected pair", f, 2, 0);
    f[0].events = RD;
    f[1].events = RD;
    poll("connected pair, reading, 100 ms", f, 2, 100);
    SHOW("send", send(c, "abc", 3, 0));
    poll("after a send", f, 2, 1000);
    HANDLE th = CreateThread(NULL, 0, late_send, (void *)d, 0, NULL);
    f[1].events = 0;
    poll("waiting for data that comes later", f, 2, 5000);
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);
    f[0].events = 0;
    f[1].events = 0;
    poll("no events asked for", f, 2, 0);
    f[0].events = POLLPRI;
    poll("POLLPRI", f, 1, 0);
    f[0].events = POLLRDBAND;
    poll("POLLRDBAND only", f, 1, 0);
    f[0].events = POLLWRBAND;
    poll("POLLWRBAND", f, 1, 0);
    f[0].events = POLLERR | POLLHUP | POLLNVAL;
    poll("POLLERR | POLLHUP | POLLNVAL", f, 1, 0);
    f[0].events = 0x7fff;
    poll("every bit", f, 1, 0);

    printf("-- ends\n");
    char buf[64];
    recv(c, buf, sizeof buf, 0);
    recv(d, buf, sizeof buf, 0);
    SHOW("shutdown(SD_SEND) of one end", shutdown(c, SD_SEND));
    f[0].fd = c;
    f[0].events = RD | WR;
    f[1].fd = d;
    f[1].events = RD | WR;
    poll("after the end", f, 2, 1000);
    SHOW("recv at the end", recv(d, buf, sizeof buf, 0));
    poll("after reading the end", f, 2, 0);
    SHOW("shutdown(SD_SEND) of the other", shutdown(d, SD_SEND));
    poll("both ended", f, 2, 1000);
    SHOW("shutdown(SD_RECEIVE)", shutdown(c, SD_RECEIVE));
    poll("after SD_RECEIVE", f, 2, 0);
    closesocket(c);
    closesocket(d);

    c = socket(AF_INET, SOCK_STREAM, 0);
    connect(c, (struct sockaddr *)&a, sizeof a);
    d = accept(l, NULL, NULL);
    struct linger lg = {1, 0};
    setsockopt(d, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    SHOW("abortive close of the peer", closesocket(d));
    f[0].fd = c;
    f[0].events = RD | WR;
    poll("after a reset", f, 1, 1000);
    f[0].events = 0;
    poll("after a reset, nothing asked", f, 1, 0);
    closesocket(c);

    printf("-- not connected\n");
    SOCKET n = socket(AF_INET, SOCK_STREAM, 0);
    f[0].fd = n;
    f[0].events = RD | WR;
    poll("a new TCP socket", f, 1, 0);
    {
        SOCKET b = socket(AF_INET, SOCK_STREAM, 0);
        struct sockaddr_in any = loop_addr(0);
        bind(b, (struct sockaddr *)&any, sizeof any);
        struct sockaddr_in to = loop_addr(port_of(b));
        u_long on = 1;
        ioctlsocket(n, FIONBIO, &on);
        SHOW("connect to a port nobody listens on", connect(n, (struct sockaddr *)&to, sizeof to));
        /* Not polled at once: Windows tries a refused SYN again for about
           a second, OpOS takes the reset at once. */
        poll("refused", f, 1, 10000);
        closesocket(b);
    }
    closesocket(n);

    printf("-- datagrams\n");
    SOCKET u = socket(AF_INET, SOCK_DGRAM, 0);
    f[0].fd = u;
    f[0].events = RD | WR;
    poll("unbound", f, 1, 0);
    struct sockaddr_in any = loop_addr(0);
    bind(u, (struct sockaddr *)&any, sizeof any);
    poll("bound", f, 1, 0);
    struct sockaddr_in to = loop_addr(port_of(u));
    sendto(u, "x", 1, 0, (struct sockaddr *)&to, sizeof to);
    poll("a datagram", f, 1, 1000);

    printf("-- errors\n");
    HANDLE ev = WSACreateEvent();
    f[0].fd = (SOCKET)ev;
    f[0].events = RD;
    f[1].fd = u;
    f[1].events = RD;
    poll("a handle that is not a socket", f, 2, 0);
    SOCKET gone = socket(AF_INET, SOCK_STREAM, 0);
    closesocket(gone);
    f[0].fd = gone;
    poll("a closed socket", f, 2, 0);
    f[0].fd = (SOCKET)-1;
    poll("fd -1", f, 2, 0);
    f[0].fd = (SOCKET)-5;
    f[0].events = RD;
    poll("fd -5", f, 2, 0);
    f[1].fd = (SOCKET)-1;
    poll("all negative", f, 2, 0);
    f[1].fd = (SOCKET)-1;
    f[0].fd = (SOCKET)-1;
    poll("all negative, 100 ms", f, 2, 100);
    f[0].fd = u;
    poll("no entries", f, 0, 0);
    SHOW("NULL entries", WSAPoll(NULL, 1, 0));
    f[0].fd = (SOCKET)ev;
    poll("only a handle that is not a socket, 100 ms", f, 1, 100);
    f[0].fd = u;
    f[0].events = RD;
    recv(u, buf, sizeof buf, 0);
    poll("timeout 50 ms", f, 1, 50);
    f[0].events = WR;
    poll("timeout -1, writable", f, 1, -1);
    closesocket(u);
    closesocket(l);
    WSACloseEvent(ev);
    WSACleanup();
    return 0;
}
