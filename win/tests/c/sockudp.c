/* UDP on 127.0.0.1: sendto and recvfrom with the sender's address, the
   boundaries of datagrams, a datagram larger than the buffer
   (WSAEMSGSIZE, the part that fits, the rest dropped), empty datagrams,
   MSG_PEEK, FIONREAD, connected UDP (send, recv, getpeername, others'
   datagrams), a datagram to a port nobody has (WSAECONNRESET on the next
   receive), broadcasts without SO_BROADCAST, the largest datagram, the
   errors of each call, and what SO_RCVBUF lets a socket hold (over IPv4
   and IPv6). Compared with Windows. */
// libs: ws2_32
#include "helpers/sock.h"

/* A datagram socket on the loopback address of `family`, and its address. */
static SOCKET bound(int family, int rcvbuf, int before, struct sockaddr_storage *a, int *len)
{
    SOCKET s = socket(family, SOCK_DGRAM, 0);
    memset(a, 0, sizeof *a);
    a->ss_family = (ADDRESS_FAMILY)family;
    if (family == AF_INET6)
        ((struct sockaddr_in6 *)a)->sin6_addr.s6_addr[15] = 1;
    else
        ((struct sockaddr_in *)a)->sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (before)
        setsockopt(s, SOL_SOCKET, SO_RCVBUF, (char *)&rcvbuf, sizeof rcvbuf);
    *len = family == AF_INET6 ? sizeof(struct sockaddr_in6) : sizeof(struct sockaddr_in);
    if (bind(s, (struct sockaddr *)a, *len) != 0)
        printf("bind: error %d\n", WSAGetLastError());
    if (!before)
        setsockopt(s, SOL_SOCKET, SO_RCVBUF, (char *)&rcvbuf, sizeof rcvbuf);
    getsockname(s, (struct sockaddr *)a, len);
    u_long nb = 1;
    ioctlsocket(s, FIONBIO, &nb);
    return s;
}

static char data[65507];

/* Sends `n` datagrams of `size`, size + 1, ... bytes and lets them arrive
   (some at a time: what is under way is bounded too). */
static void burst(SOCKET s, const struct sockaddr_storage *to, int len, int n, int size, int step)
{
    for (int k = 0; k < n; k++) {
        if (sendto(s, data, size + k * step, 0, (const struct sockaddr *)to, len) == SOCKET_ERROR)
            printf("sendto: error %d\n", WSAGetLastError());
        if (k % 250 == 249)
            Sleep(10);
    }
    Sleep(150);
}

/* Receives all that is there: how many, their bytes, the last one's. */
static void drain(const char *what, SOCKET s)
{
    int n = 0, last = -1, r;
    long long bytes = 0;
    u_long unread = 0;
    ioctlsocket(s, FIONREAD, &unread);
    while ((r = recv(s, data, sizeof data, 0)) >= 0) {
        n++;
        bytes += r;
        last = r;
    }
    printf("%s: FIONREAD %lu, got %d, %lld bytes, the last %d\n", what, unread, n, bytes, last);
}

/* A datagram is taken whole while the socket holds less than SO_RCVBUF, or
   nothing, and only the datagrams' bytes count, however small they are; a
   smaller SO_RCVBUF drops nothing that is held. */
static void receive_buffers(int family)
{
    static const struct {
        int rcvbuf, size, n;
    } t[] = {
        {65536, 1000, 100}, {65536, 65507, 5}, {0, 1000, 5}, {0, 65507, 3}, {1, 100, 5}, {1000, 100, 40}, {1023, 100, 40}, {4096, 1000, 20}, {4096, 65507, 3}, {200000, 1000, 250}, {-1, 1000, 300}, {65536, 32, 3000}, {1048576, 100, 12000},
    };
    struct sockaddr_storage a;
    int len;
    char what[80];
    SOCKET from = socket(family, SOCK_DGRAM, 0);
    printf("-- SO_RCVBUF, %s\n", family == AF_INET6 ? "IPv6" : "IPv4");
    for (int k = 0; k < (int)(sizeof t / sizeof t[0]); k++) {
        SOCKET s = bound(family, t[k].rcvbuf, k % 2, &a, &len);
        burst(from, &a, len, t[k].n, t[k].size, 0);
        snprintf(what, sizeof what, "SO_RCVBUF %d %s bind, %d of %d", t[k].rcvbuf, k % 2 ? "before" : "after", t[k].n, t[k].size);
        drain(what, s);
        closesocket(s);
    }
    SOCKET s = bound(family, 65536, 1, &a, &len);
    burst(from, &a, len, 20, 1000, 1);
    int v = 2000;
    SHOW("made smaller than what is held", setsockopt(s, SOL_SOCKET, SO_RCVBUF, (char *)&v, sizeof v));
    burst(from, &a, len, 1, 7, 0);
    drain("nothing held is lost, nothing more taken", s);
    burst(from, &a, len, 20, 1000, 0);
    drain("then the new size holds", s);
    v = 10000;
    SHOW("made larger", setsockopt(s, SOL_SOCKET, SO_RCVBUF, (char *)&v, sizeof v));
    burst(from, &a, len, 20, 1000, 0);
    drain("the larger size holds", s);

    /* A receive that waits takes its datagram past the buffer. */
    v = 0;
    SHOW("made 0", setsockopt(s, SOL_SOCKET, SO_RCVBUF, (char *)&v, sizeof v));
    WSAOVERLAPPED ov[4];
    static char into[4][sizeof data];
    for (int size = 1000; size <= 60000; size += 59000) {
        printf("receives that wait, datagrams of %d bytes and more\n", size);
        for (int k = 0; k < 4; k++) {
            WSABUF b = {sizeof into[k], into[k]};
            DWORD flags = 0;
            memset(&ov[k], 0, sizeof ov[k]);
            ov[k].hEvent = WSACreateEvent();
            SHOW("WSARecv", WSARecv(s, &b, 1, NULL, &flags, &ov[k], NULL));
        }
        burst(from, &a, len, 7, size, 1);
        for (int k = 0; k < 4; k++) {
            DWORD n = 0, flags = 0;
            BOOL ok = WSAGetOverlappedResult(s, &ov[k], &n, FALSE, &flags);
            printf("  receive %d: %d, %lu bytes\n", k, ok, n);
            WSACloseEvent(ov[k].hEvent);
        }
        drain("behind them", s);
    }
    closesocket(s);
    closesocket(from);
}

int main(void)
{
    start();
    SOCKET a = socket(AF_INET, SOCK_DGRAM, 0), b = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in la = loop_addr(0), from, to;
    char buf[2048];
    int len;
    SHOW("recvfrom on an unbound socket", recvfrom(a, buf, sizeof buf, 0, NULL, NULL));
    bind(a, (struct sockaddr *)&la, sizeof la);
    to = loop_addr(port_of(a));
    SHOW("sendto from an unbound socket", sendto(b, "first", 5, 0, (struct sockaddr *)&to, sizeof to));
    printf("  it got a port: %d\n", port_of(b) != 0);
    SHOW("sendto 0 bytes", sendto(b, "", 0, 0, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto 6", sendto(b, "second", 6, 0, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto 26", sendto(b, "abcdefghijklmnopqrstuvwxyz", 26, 0, (struct sockaddr *)&to, sizeof to));
    Sleep(100);
    u_long n = 0;
    ioctlsocket(a, FIONREAD, &n);
    printf("FIONREAD with four datagrams: %lu\n", n);
    len = sizeof from;
    memset(buf, 0, sizeof buf);
    SHOW("recvfrom", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&from, &len));
    printf("  [%s] from the sender's port %d, %s, length %d\n", buf, ntohs(from.sin_port) == port_of(b), addr_text(&from, 0), len);
    SHOW("recvfrom the empty datagram", recvfrom(a, buf, sizeof buf, 0, NULL, NULL));
    memset(buf, 0, sizeof buf);
    SHOW("recv peek 3", recv(a, buf, 3, MSG_PEEK));
    printf("  [%s]\n", buf);
    memset(buf, 0, sizeof buf);
    SHOW("recv peek", recv(a, buf, sizeof buf, MSG_PEEK));
    printf("  [%s]\n", buf);
    memset(buf, 0, sizeof buf);
    SHOW("recv", recv(a, buf, sizeof buf, 0));
    printf("  [%s]\n", buf);
    memset(buf, 0, sizeof buf);
    len = sizeof from;
    memset(&from, 0, sizeof from);
    SHOW("recvfrom 10 of 26", recvfrom(a, buf, 10, 0, (struct sockaddr *)&from, &len));
    printf("  [%s], address filled %d, length %d\n", buf, from.sin_family == AF_INET && ntohs(from.sin_port) == port_of(b), len);
    ioctlsocket(a, FIONREAD, &n);
    printf("FIONREAD after: %lu\n", n);

    /* recvfrom's address arguments. */
    sendto(b, "x", 1, 0, (struct sockaddr *)&to, sizeof to);
    sendto(b, "y", 1, 0, (struct sockaddr *)&to, sizeof to);
    sendto(b, "z", 1, 0, (struct sockaddr *)&to, sizeof to);
    Sleep(100);
    len = 8;
    SHOW("recvfrom with an address length of 8", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&from, &len));
    len = sizeof from;
    SHOW("recvfrom with a length but no address", recvfrom(a, buf, sizeof buf, 0, NULL, &len));
    SHOW("recvfrom with an address but no length", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&from, NULL));
    len = 64;
    struct sockaddr_storage ss;
    SHOW("recvfrom with a long address buffer", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&ss, &len));
    printf("  length %d\n", len);

    /* sendto's errors. */
    SHOW("sendto with a short address", sendto(b, "x", 1, 0, (struct sockaddr *)&to, 8));
    SHOW("sendto with no address", sendto(b, "x", 1, 0, NULL, sizeof to));
    SHOW("send with no address on an unconnected socket", send(b, "x", 1, 0));
    struct sockaddr_in zero = loop_addr(0);
    SHOW("sendto port 0", sendto(b, "x", 1, 0, (struct sockaddr *)&zero, sizeof zero));
    zero = loop_addr(port_of(a));
    zero.sin_addr.s_addr = 0;
    SHOW("sendto 0.0.0.0", sendto(b, "x", 1, 0, (struct sockaddr *)&zero, sizeof zero));
    struct sockaddr_in bc = loop_addr(9);
    bc.sin_addr.s_addr = INADDR_BROADCAST;
    SHOW("sendto 255.255.255.255 without SO_BROADCAST", sendto(b, "x", 1, 0, (struct sockaddr *)&bc, sizeof bc));
    bc.sin_family = AF_INET6;
    SHOW("sendto with family AF_INET6", sendto(b, "x", 1, 0, (struct sockaddr *)&bc, sizeof bc));
    static char huge[70000];
    SHOW("sendto 65507", sendto(b, huge, 65507, 0, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto 65508", sendto(b, huge, 65508, 0, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto 70000", sendto(b, huge, 70000, 0, (struct sockaddr *)&to, sizeof to));
    Sleep(100);
    len = sizeof from;
    SHOW("recvfrom the largest", recvfrom(a, huge, sizeof huge, 0, (struct sockaddr *)&from, &len));
    SHOW("sendto with a bad flag", sendto(b, "x", 1, 0x4000, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto with MSG_OOB", sendto(b, "x", 1, MSG_OOB, (struct sockaddr *)&to, sizeof to));
    SHOW("recvfrom with MSG_OOB", recvfrom(a, buf, sizeof buf, MSG_OOB, NULL, NULL));
    SHOW("recvfrom with MSG_WAITALL", recvfrom(a, buf, sizeof buf, MSG_WAITALL, NULL, NULL));

    /* A port nobody has: Windows reports the ICMP error on the next
       receive. */
    SOCKET gone = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in g = loop_addr(0);
    bind(gone, (struct sockaddr *)&g, sizeof g);
    g = loop_addr(port_of(gone));
    closesocket(gone);
    SOCKET c = socket(AF_INET, SOCK_DGRAM, 0);
    SHOW("sendto a closed port", sendto(c, "lost", 4, 0, (struct sockaddr *)&g, sizeof g));
    Sleep(200);
    u_long nb = 1;
    ioctlsocket(c, FIONBIO, &nb);
    len = sizeof from;
    memset(&from, 0, sizeof from);
    SHOW("recvfrom after it", recvfrom(c, buf, sizeof buf, 0, (struct sockaddr *)&from, &len));
    printf("  address filled: %d\n", from.sin_family == AF_INET);
    SHOW("recvfrom again", recvfrom(c, buf, sizeof buf, 0, NULL, NULL));
    SHOW("sendto the closed port again", sendto(c, "lost", 4, 0, (struct sockaddr *)&g, sizeof g));
    SHOW("sendto the closed port a third time", sendto(c, "lost", 4, 0, (struct sockaddr *)&g, sizeof g));
    Sleep(200);
    SHOW("recvfrom after two", recvfrom(c, buf, sizeof buf, 0, NULL, NULL));
    SHOW("recvfrom again", recvfrom(c, buf, sizeof buf, 0, NULL, NULL));
    closesocket(c);

    /* Connected UDP. */
    c = socket(AF_INET, SOCK_DGRAM, 0);
    len = sizeof from;
    SHOW("getpeername before connect", getpeername(c, (struct sockaddr *)&from, &len));
    SHOW("connect", connect(c, (struct sockaddr *)&to, sizeof to));
    len = sizeof from;
    SHOW("getpeername", getpeername(c, (struct sockaddr *)&from, &len));
    printf("  %s, the port given %d\n", addr_text(&from, 0), ntohs(from.sin_port) == port_of(a));
    SHOW("send", send(c, "connected", 9, 0));
    struct sockaddr_in back = loop_addr(port_of(c));
    sendto(a, "reply", 5, 0, (struct sockaddr *)&back, sizeof back);
    sendto(b, "stranger", 8, 0, (struct sockaddr *)&back, sizeof back);
    Sleep(100);
    memset(buf, 0, sizeof buf);
    SHOW("recv on the connected socket", recv(c, buf, sizeof buf, 0));
    printf("  [%s]\n", buf);
    ioctlsocket(c, FIONBIO, &nb);
    SHOW("recv again (the stranger's is not delivered)", recv(c, buf, sizeof buf, 0));
    memset(buf, 0, sizeof buf);
    len = sizeof from;
    SHOW("recvfrom at the other end", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&from, &len));
    printf("  [%s]\n", buf);
    SHOW("sendto on a connected socket, another address", sendto(c, "x", 1, 0, (struct sockaddr *)&back, sizeof back));
    SHOW("connect to another address", connect(c, (struct sockaddr *)&back, sizeof back));
    struct sockaddr_in unspec;
    memset(&unspec, 0, sizeof unspec);
    SHOW("connect to AF_UNSPEC", connect(c, (struct sockaddr *)&unspec, sizeof unspec));
    len = sizeof from;
    SHOW("getpeername after", getpeername(c, (struct sockaddr *)&from, &len));
    SHOW("shutdown send", shutdown(c, SD_SEND));
    SHOW("sendto after shutdown", sendto(c, "x", 1, 0, (struct sockaddr *)&to, sizeof to));
    closesocket(c);

    /* Datagrams queued then the socket closed with them unread. */
    sendto(b, "unread", 6, 0, (struct sockaddr *)&to, sizeof to);
    SHOW("closesocket with a datagram unread", closesocket(a));
    SHOW("sendto to it after", sendto(b, "x", 1, 0, (struct sockaddr *)&to, sizeof to));
    closesocket(b);

    receive_buffers(AF_INET);
    receive_buffers(AF_INET6);
    WSACleanup();
    return 0;
}
