/* IPv6 sockets on ::1 and dual-stack sockets: IPV6_V6ONLY (on by
   default, set only before bind, an IPv6 level an IPv4 socket does not
   have), SOCKADDR_IN6 from bind, getsockname, getpeername, accept and
   recvfrom (28 bytes; shorter buffers refused), addresses of the other
   family, UDP and TCP over ::1, IPv4-mapped addresses (::ffff:127.0.0.1)
   on a socket with IPV6_V6ONLY off and on, the protocol information of
   IPv6 sockets. Nothing listens on a wildcard address. Compared with
   Windows. */
// libs: ws2_32
#include "helpers/sock.h"

/* ::1 or ::ffff:127.0.0.1 (`mapped`), port in host order. */
static struct sockaddr_in6 addr6(int mapped, unsigned short port)
{
    struct sockaddr_in6 a;
    memset(&a, 0, sizeof a);
    a.sin6_family = AF_INET6;
    a.sin6_port = htons(port);
    if (mapped) {
        a.sin6_addr.s6_addr[10] = 0xFF;
        a.sin6_addr.s6_addr[11] = 0xFF;
        a.sin6_addr.s6_addr[12] = 127;
        a.sin6_addr.s6_addr[15] = 1;
    } else {
        a.sin6_addr.s6_addr[15] = 1;
    }
    return a;
}

static unsigned short port6(SOCKET s)
{
    struct sockaddr_in6 a;
    int len = sizeof a;
    memset(&a, 0, sizeof a);
    if (getsockname(s, (struct sockaddr *)&a, &len) != 0)
        return 0;
    return ntohs(a.sin6_port);
}

/* An IPv6 address as text, with its family, flow information and scope
   (not the port: the system picks it). */
static const char *text6(const struct sockaddr_in6 *a, int len)
{
    static char buf[128];
    char t[64] = "?";
    if (a->sin6_family == AF_INET6)
        inet_ntop(AF_INET6, &a->sin6_addr, t, sizeof t);
    else if (a->sin6_family == AF_INET)
        inet_ntop(AF_INET, &((const struct sockaddr_in *)a)->sin_addr, t, sizeof t);
    snprintf(buf, sizeof buf, "family %d %s flow %lu scope %lu, length %d", a->sin6_family, t, (unsigned long)a->sin6_flowinfo, (unsigned long)a->sin6_scope_id, len);
    return buf;
}

static void show_v6only(const char *what, SOCKET s)
{
    DWORD v = 7;
    int len = sizeof v;
    WSASetLastError(0);
    int r = getsockopt(s, IPPROTO_IPV6, IPV6_V6ONLY, (char *)&v, &len);
    int e = WSAGetLastError();
    if (r == SOCKET_ERROR)
        printf("%s: IPV6_V6ONLY -1, error %d\n", what, e);
    else
        printf("%s: IPV6_V6ONLY %lu (length %d)\n", what, (unsigned long)v, len);
}

static int set_v6only(SOCKET s, DWORD on)
{
    return setsockopt(s, IPPROTO_IPV6, IPV6_V6ONLY, (const char *)&on, sizeof on);
}

static void protocol_info(const char *what, SOCKET s)
{
    WSAPROTOCOL_INFOA p;
    int len = sizeof p;
    memset(&p, 0, sizeof p);
    if (getsockopt(s, SOL_SOCKET, SO_PROTOCOL_INFOA, (char *)&p, &len) != 0) {
        printf("%s: SO_PROTOCOL_INFOA error %d\n", what, WSAGetLastError());
        return;
    }
    printf("%s: family %d, addresses %d to %d bytes, type %d, protocol %d, [%s]\n", what, p.iAddressFamily, p.iMinSockAddr, p.iMaxSockAddr, p.iSocketType, p.iProtocol, p.szProtocol);
}

static void udp(void)
{
    printf("-- UDP over ::1\n");
    SOCKET a = socket(AF_INET6, SOCK_DGRAM, 0), b = socket(AF_INET6, SOCK_DGRAM, IPPROTO_UDP);
    printf("sockets: %d %d\n", a != INVALID_SOCKET, b != INVALID_SOCKET);
    show_v6only("a new UDP socket", a);
    protocol_info("UDP", a);
    struct sockaddr_in6 got;
    int len = sizeof got;
    SHOW("getsockname before bind", getsockname(a, (struct sockaddr *)&got, &len));
    struct sockaddr_in6 la = addr6(0, 0);
    SHOW("bind with a length of 16", bind(a, (struct sockaddr *)&la, 16));
    struct sockaddr_in four = loop_addr(0);
    SHOW("bind to an IPv4 address", bind(a, (struct sockaddr *)&four, sizeof four));
    SHOW("bind to ::1", bind(a, (struct sockaddr *)&la, sizeof la));
    memset(&got, 0xAA, sizeof got);
    len = sizeof got;
    SHOW("getsockname", getsockname(a, (struct sockaddr *)&got, &len));
    printf("  %s, a port %d\n", text6(&got, len), ntohs(got.sin6_port) != 0);
    len = 16;
    SHOW("getsockname with 16 bytes", getsockname(a, (struct sockaddr *)&got, &len));
    printf("  length %d\n", len);
    SHOW("set IPV6_V6ONLY after bind", set_v6only(a, 0));
    show_v6only("after", a);

    struct sockaddr_in6 to = addr6(0, port6(a));
    SHOW("sendto ::1", sendto(b, "six", 3, 0, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto with a length of 16", sendto(b, "six", 3, 0, (struct sockaddr *)&to, 16));
    struct sockaddr_in four_to = loop_addr(port6(a));
    SHOW("sendto an IPv4 address", sendto(b, "four", 4, 0, (struct sockaddr *)&four_to, sizeof four_to));
    struct sockaddr_in6 mapped_to = addr6(1, port6(a));
    SHOW("sendto ::ffff:127.0.0.1 with IPV6_V6ONLY on", sendto(b, "mapped", 6, 0, (struct sockaddr *)&mapped_to, sizeof mapped_to));
    Sleep(100);
    char buf[256];
    memset(buf, 0, sizeof buf);
    len = 16;
    SHOW("recvfrom with an address length of 16", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&got, &len));
    memset(&got, 0xAA, sizeof got);
    len = sizeof got;
    SHOW("recvfrom", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&got, &len));
    printf("  [%s] from %s, the sender's port %d\n", buf, text6(&got, len), ntohs(got.sin6_port) == port6(b));
    u_long n = 0;
    ioctlsocket(a, FIONREAD, &n);
    printf("FIONREAD after: %lu\n", n);

    /* A port nobody has: the next receive hears of it. */
    struct sockaddr_in6 nobody = addr6(0, 9);
    SHOW("sendto a closed port", sendto(b, "x", 1, 0, (struct sockaddr *)&nobody, sizeof nobody));
    Sleep(100);
    SHOW("recv after it", recv(b, buf, sizeof buf, 0));

    /* Connected. */
    SHOW("connect", connect(b, (struct sockaddr *)&to, sizeof to));
    len = sizeof got;
    SHOW("getpeername", getpeername(b, (struct sockaddr *)&got, &len));
    printf("  %s\n", text6(&got, len));
    SHOW("send", send(b, "connected", 9, 0));
    Sleep(50);
    memset(buf, 0, sizeof buf);
    SHOW("recv", recv(a, buf, sizeof buf, 0));
    printf("  [%s]\n", buf);
    closesocket(a);
    closesocket(b);

    /* IPv4 sockets and IPv6 addresses. */
    SOCKET f = socket(AF_INET, SOCK_DGRAM, 0);
    show_v6only("an IPv4 socket", f);
    SHOW("set IPV6_V6ONLY off on an IPv4 socket", set_v6only(f, 0));
    show_v6only("then", f);
    SHOW("bind an IPv4 socket to ::1", bind(f, (struct sockaddr *)&la, sizeof la));
    SHOW("sendto ::1 from an IPv4 socket", sendto(f, "x", 1, 0, (struct sockaddr *)&to, sizeof to));
    closesocket(f);
}

static void dual_udp(void)
{
    printf("-- UDP, IPV6_V6ONLY off\n");
    SOCKET d = socket(AF_INET6, SOCK_DGRAM, 0);
    SHOW("IPV6_V6ONLY off", set_v6only(d, 0));
    show_v6only("now", d);
    struct sockaddr_in6 m = addr6(1, 0);
    SHOW("bind to ::ffff:127.0.0.1", bind(d, (struct sockaddr *)&m, sizeof m));
    struct sockaddr_in6 got;
    int len = sizeof got;
    getsockname(d, (struct sockaddr *)&got, &len);
    printf("  %s\n", text6(&got, len));
    SOCKET f = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in to = loop_addr(port6(d));
    SHOW("IPv4 sendto 127.0.0.1", sendto(f, "four", 4, 0, (struct sockaddr *)&to, sizeof to));
    Sleep(100);
    char buf[64];
    memset(buf, 0, sizeof buf);
    memset(&got, 0xAA, sizeof got);
    len = sizeof got;
    SHOW("recvfrom", recvfrom(d, buf, sizeof buf, 0, (struct sockaddr *)&got, &len));
    printf("  [%s] from %s, the sender's port %d\n", buf, text6(&got, len), ntohs(got.sin6_port) == port_of(f));
    SHOW("sendto back to the mapped address", sendto(d, "back", 4, 0, (struct sockaddr *)&got, len));
    Sleep(100);
    struct sockaddr_in from;
    memset(buf, 0, sizeof buf);
    len = sizeof from;
    SHOW("IPv4 recvfrom", recvfrom(f, buf, sizeof buf, 0, (struct sockaddr *)&from, &len));
    printf("  [%s] from %s, length %d\n", buf, addr_text(&from, 0), len);
    struct sockaddr_in6 six = addr6(0, port6(f));
    SHOW("sendto ::1 from a socket bound to ::ffff:127.0.0.1", sendto(d, "x", 1, 0, (struct sockaddr *)&six, sizeof six));
    closesocket(d);
    closesocket(f);

    /* With IPV6_V6ONLY on, a mapped address to bind to. */
    SOCKET o = socket(AF_INET6, SOCK_DGRAM, 0);
    SHOW("bind to ::ffff:127.0.0.1 with IPV6_V6ONLY on", bind(o, (struct sockaddr *)&m, sizeof m));
    closesocket(o);
}

static void tcp(void)
{
    printf("-- TCP over ::1\n");
    SOCKET l = socket(AF_INET6, SOCK_STREAM, 0);
    show_v6only("a new TCP socket", l);
    protocol_info("TCP", l);
    struct sockaddr_in6 la = addr6(0, 0);
    SHOW("bind to ::1", bind(l, (struct sockaddr *)&la, sizeof la));
    SHOW("listen", listen(l, 4));
    struct sockaddr_in6 to = addr6(0, port6(l));
    SOCKET c = socket(AF_INET6, SOCK_STREAM, 0);
    SHOW("connect", connect(c, (struct sockaddr *)&to, sizeof to));
    struct sockaddr_in6 got;
    int len = 16;
    SOCKET s = accept(l, (struct sockaddr *)&got, &len);
    printf("accept with 16 bytes: %d, error %d\n", s != INVALID_SOCKET, s == INVALID_SOCKET ? WSAGetLastError() : 0);
    if (s == INVALID_SOCKET) {
        memset(&got, 0xAA, sizeof got);
        len = sizeof got;
        s = accept(l, (struct sockaddr *)&got, &len);
        printf("accept: %d\n", s != INVALID_SOCKET);
    }
    printf("  peer %s, the client's port %d\n", text6(&got, len), ntohs(got.sin6_port) == port6(c));
    len = sizeof got;
    SHOW("getpeername", getpeername(c, (struct sockaddr *)&got, &len));
    printf("  %s\n", text6(&got, len));
    len = sizeof got;
    SHOW("getsockname of the accepted socket", getsockname(s, (struct sockaddr *)&got, &len));
    printf("  %s\n", text6(&got, len));
    show_v6only("the accepted socket", s);
    SHOW("send", send(c, "hello over ::1", 14, 0));
    char buf[64];
    memset(buf, 0, sizeof buf);
    SHOW("recv", recv(s, buf, sizeof buf, 0));
    printf("  [%s]\n", buf);
    closesocket(s);
    closesocket(c);
    closesocket(l);

    /* IPV6_V6ONLY of an IPv4 TCP socket. */
    SOCKET t4 = socket(AF_INET, SOCK_STREAM, 0);
    show_v6only("an IPv4 TCP socket", t4);
    SHOW("set IPV6_V6ONLY off on an IPv4 TCP socket", set_v6only(t4, 0));
    show_v6only("then", t4);
    closesocket(t4);

    /* A port nobody listens on. */
    SOCKET r = socket(AF_INET6, SOCK_STREAM, 0);
    struct sockaddr_in6 nobody = addr6(0, 9);
    SHOW("connect to a closed port", connect(r, (struct sockaddr *)&nobody, sizeof nobody));
    closesocket(r);
}

static void dual_tcp(void)
{
    printf("-- TCP, IPV6_V6ONLY off\n");
    SOCKET l = socket(AF_INET6, SOCK_STREAM, 0);
    SHOW("IPV6_V6ONLY off", set_v6only(l, 0));
    struct sockaddr_in6 m = addr6(1, 0);
    SHOW("bind to ::ffff:127.0.0.1", bind(l, (struct sockaddr *)&m, sizeof m));
    SHOW("listen", listen(l, 4));
    SOCKET c = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in to = loop_addr(port6(l));
    SHOW("IPv4 connect to 127.0.0.1", connect(c, (struct sockaddr *)&to, sizeof to));
    struct sockaddr_in6 got;
    memset(&got, 0xAA, sizeof got);
    int len = sizeof got;
    SOCKET s = accept(l, (struct sockaddr *)&got, &len);
    printf("accept: %d\n", s != INVALID_SOCKET);
    printf("  peer %s, the client's port %d\n", text6(&got, len), ntohs(got.sin6_port) == port_of(c));
    len = sizeof got;
    getsockname(s, (struct sockaddr *)&got, &len);
    printf("  the accepted socket's address: %s\n", text6(&got, len));
    SHOW("send", send(s, "mapped", 6, 0));
    char buf[64];
    memset(buf, 0, sizeof buf);
    SHOW("IPv4 recv", recv(c, buf, sizeof buf, 0));
    printf("  [%s]\n", buf);
    closesocket(s);
    closesocket(c);

    /* IPv6 sockets connecting to the mapped address. */
    struct sockaddr_in6 mto = addr6(1, port6(l));
    SOCKET o = socket(AF_INET6, SOCK_STREAM, 0);
    SHOW("connect to ::ffff:127.0.0.1 with IPV6_V6ONLY on", connect(o, (struct sockaddr *)&mto, sizeof mto));
    closesocket(o);
    SOCKET d = socket(AF_INET6, SOCK_STREAM, 0);
    set_v6only(d, 0);
    SHOW("connect to ::ffff:127.0.0.1 with IPV6_V6ONLY off", connect(d, (struct sockaddr *)&mto, sizeof mto));
    len = sizeof got;
    getsockname(d, (struct sockaddr *)&got, &len);
    printf("  its address: %s\n", text6(&got, len));
    len = sizeof got;
    s = accept(l, (struct sockaddr *)&got, &len);
    printf("accept: %d, peer %s\n", s != INVALID_SOCKET, text6(&got, len));
    closesocket(s);
    closesocket(d);
    /* ::1 does not reach a listener on the mapped address. */
    SOCKET v = socket(AF_INET6, SOCK_STREAM, 0);
    struct sockaddr_in6 one = addr6(0, port6(l));
    SHOW("connect to ::1 at its port", connect(v, (struct sockaddr *)&one, sizeof one));
    closesocket(v);
    closesocket(l);
}

int main(void)
{
    start();
    udp();
    dual_udp();
    tcp();
    dual_tcp();
    WSACleanup();
    return 0;
}
