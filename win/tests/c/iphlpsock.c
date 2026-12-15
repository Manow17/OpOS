/* iphlpapi's connection tables, for this program's own sockets:
   GetExtendedTcpTable's and GetExtendedUdpTable's errors and size rule,
   the rows of a listener and a connected pair on 127.0.0.1 and on ::1 in
   each table class (states, addresses, ports, the owning process), a UDP
   socket's rows, what is not listed (a TCP socket only bound, a UDP
   socket not bound), the order of a sorted table, and the states after
   one end and then both close. Other programs' rows are left out. */
// libs: iphlpapi ws2_32
#include "helpers/sock.h"
#include <iphlpapi.h>
#include <stdlib.h>

static DWORD me;

static void *tcp_table(ULONG family, TCP_TABLE_CLASS c, BOOL order)
{
    DWORD size = 0;
    DWORD e = GetExtendedTcpTable(NULL, &size, order, family, c, 0);
    if (e != ERROR_INSUFFICIENT_BUFFER) {
        printf("GetExtendedTcpTable(%lu, %d) sizing: %lu\n", family, c, e);
        return NULL;
    }
    size += 4096;
    void *t = malloc(size);
    e = GetExtendedTcpTable(t, &size, order, family, c, 0);
    if (e) {
        printf("GetExtendedTcpTable(%lu, %d): %lu\n", family, c, e);
        free(t);
        return NULL;
    }
    return t;
}

static void *udp_table(ULONG family, UDP_TABLE_CLASS c)
{
    DWORD size = 0;
    DWORD e = GetExtendedUdpTable(NULL, &size, TRUE, family, c, 0);
    if (e != ERROR_INSUFFICIENT_BUFFER) {
        printf("GetExtendedUdpTable(%lu, %d) sizing: %lu\n", family, c, e);
        return NULL;
    }
    size += 4096;
    void *t = malloc(size);
    e = GetExtendedUdpTable(t, &size, TRUE, family, c, 0);
    if (e) {
        printf("GetExtendedUdpTable(%lu, %d): %lu\n", family, c, e);
        free(t);
        return NULL;
    }
    return t;
}

static const char *pid_text(DWORD pid)
{
    return pid == me ? "mine" : pid == 0 ? "0" : "another";
}

/* The rows on ports `a` and `b` (host order) of each IPv4 TCP class. */
static void tcp4(const char *what, unsigned short a, unsigned short b)
{
    printf("-- TCP, IPv4, %s\n", what);
    for (int c = TCP_TABLE_BASIC_LISTENER; c <= TCP_TABLE_OWNER_MODULE_ALL; c++) {
        void *t = tcp_table(AF_INET, c, TRUE);
        if (!t)
            continue;
        DWORD n = *(DWORD *)t;
        /* The rows on A, then those on B (which comes first in the table
           depends on the ports the system chose). */
        for (int pass = 0; pass < 2; pass++)
        for (DWORD i = 0; i < n; i++) {
            DWORD state, laddr, lport, raddr, rport, pid = 0;
            if (c <= TCP_TABLE_BASIC_ALL) {
                MIB_TCPROW *r = &((MIB_TCPTABLE *)t)->table[i];
                state = r->dwState, laddr = r->dwLocalAddr, lport = r->dwLocalPort, raddr = r->dwRemoteAddr, rport = r->dwRemotePort;
            } else if (c <= TCP_TABLE_OWNER_PID_ALL) {
                MIB_TCPROW_OWNER_PID *r = &((MIB_TCPTABLE_OWNER_PID *)t)->table[i];
                state = r->dwState, laddr = r->dwLocalAddr, lport = r->dwLocalPort, raddr = r->dwRemoteAddr, rport = r->dwRemotePort, pid = r->dwOwningPid;
            } else {
                MIB_TCPROW_OWNER_MODULE *r = &((MIB_TCPTABLE_OWNER_MODULE *)t)->table[i];
                state = r->dwState, laddr = r->dwLocalAddr, lport = r->dwLocalPort, raddr = r->dwRemoteAddr, rport = r->dwRemotePort, pid = r->dwOwningPid;
            }
            unsigned short lp = ntohs((u_short)lport), rp = ntohs((u_short)rport);
            if (lp != (pass ? b : a) || lp == 0)
                continue;
            if (lport >> 16 || rport >> 16)
                printf("  ports' high bits set\n");
            printf("  class %d: state %lu local %s:%s remote %s:%s", c, state, laddr == htonl(INADDR_LOOPBACK) ? "127.0.0.1" : "other",
                   lp == a ? "A" : "B", raddr == htonl(INADDR_LOOPBACK) ? "127.0.0.1" : raddr == 0 ? "0" : "other",
                   rp == 0 ? "0" : rp == a ? "A" : rp == b ? "B" : "other");
            if (c > TCP_TABLE_BASIC_ALL)
                printf(" pid %s", pid_text(pid));
            printf("\n");
        }
        free(t);
    }
}

static void tcp6(const char *what, unsigned short a, unsigned short b)
{
    printf("-- TCP, IPv6, %s\n", what);
    for (int c = TCP_TABLE_OWNER_PID_LISTENER; c <= TCP_TABLE_OWNER_MODULE_ALL; c++) {
        void *t = tcp_table(AF_INET6, c, TRUE);
        if (!t)
            continue;
        DWORD n = *(DWORD *)t;
        for (int pass = 0; pass < 2; pass++)
        for (DWORD i = 0; i < n; i++) {
            const UCHAR *la, *ra;
            DWORD state, lport, rport, pid, ls, rs;
            if (c <= TCP_TABLE_OWNER_PID_ALL) {
                MIB_TCP6ROW_OWNER_PID *r = &((MIB_TCP6TABLE_OWNER_PID *)t)->table[i];
                la = r->ucLocalAddr, ra = r->ucRemoteAddr, state = r->dwState, lport = r->dwLocalPort, rport = r->dwRemotePort, pid = r->dwOwningPid,
                ls = r->dwLocalScopeId, rs = r->dwRemoteScopeId;
            } else {
                MIB_TCP6ROW_OWNER_MODULE *r = &((MIB_TCP6TABLE_OWNER_MODULE *)t)->table[i];
                la = r->ucLocalAddr, ra = r->ucRemoteAddr, state = r->dwState, lport = r->dwLocalPort, rport = r->dwRemotePort, pid = r->dwOwningPid,
                ls = r->dwLocalScopeId, rs = r->dwRemoteScopeId;
            }
            unsigned short lp = ntohs((u_short)lport), rp = ntohs((u_short)rport);
            if (lp != (pass ? b : a) || lp == 0)
                continue;
            static const UCHAR one[16] = {0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1}, zero[16];
            printf("  class %d: state %lu local %s%%%lu:%s remote %s%%%lu:%s pid %s\n", c, state, !memcmp(la, one, 16) ? "::1" : "other", ls,
                   lp == a ? "A" : "B", !memcmp(ra, one, 16) ? "::1" : !memcmp(ra, zero, 16) ? "::" : "other", rs,
                   rp == 0 ? "0" : rp == a ? "A" : rp == b ? "B" : "other", pid_text(pid));
        }
        free(t);
    }
}

static void udp(const char *what, unsigned short a)
{
    printf("-- UDP, %s\n", what);
    for (int f = 0; f < 2; f++) {
        ULONG family = f ? AF_INET6 : AF_INET;
        for (int c = UDP_TABLE_BASIC; c <= UDP_TABLE_OWNER_MODULE; c++) {
            void *t = udp_table(family, c);
            if (!t)
                continue;
            DWORD n = *(DWORD *)t;
            for (DWORD i = 0; i < n; i++) {
                DWORD port, pid = 0;
                const char *addr;
                static const UCHAR one[16] = {0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1};
                if (!f) {
                    DWORD la;
                    if (c == UDP_TABLE_BASIC) {
                        MIB_UDPROW *r = &((MIB_UDPTABLE *)t)->table[i];
                        la = r->dwLocalAddr, port = r->dwLocalPort;
                    } else if (c == UDP_TABLE_OWNER_PID) {
                        MIB_UDPROW_OWNER_PID *r = &((MIB_UDPTABLE_OWNER_PID *)t)->table[i];
                        la = r->dwLocalAddr, port = r->dwLocalPort, pid = r->dwOwningPid;
                    } else {
                        MIB_UDPROW_OWNER_MODULE *r = &((MIB_UDPTABLE_OWNER_MODULE *)t)->table[i];
                        la = r->dwLocalAddr, port = r->dwLocalPort, pid = r->dwOwningPid;
                    }
                    addr = la == htonl(INADDR_LOOPBACK) ? "127.0.0.1" : "other";
                } else {
                    const UCHAR *la;
                    if (c == UDP_TABLE_BASIC) {
                        MIB_UDP6ROW *r = &((MIB_UDP6TABLE *)t)->table[i];
                        la = r->dwLocalAddr.u.Byte, port = r->dwLocalPort;
                    } else if (c == UDP_TABLE_OWNER_PID) {
                        MIB_UDP6ROW_OWNER_PID *r = &((MIB_UDP6TABLE_OWNER_PID *)t)->table[i];
                        la = r->ucLocalAddr, port = r->dwLocalPort, pid = r->dwOwningPid;
                    } else {
                        MIB_UDP6ROW_OWNER_MODULE *r = &((MIB_UDP6TABLE_OWNER_MODULE *)t)->table[i];
                        la = r->ucLocalAddr, port = r->dwLocalPort, pid = r->dwOwningPid;
                    }
                    addr = !memcmp(la, one, 16) ? "::1" : "other";
                }
                if (ntohs((u_short)port) != a)
                    continue;
                printf("  family %lu class %d: local %s:A", family, c, addr);
                if (c != UDP_TABLE_BASIC)
                    printf(" pid %s", pid_text(pid));
                printf("\n");
            }
            free(t);
        }
    }
}

static unsigned short port6(SOCKET s)
{
    struct sockaddr_in6 a;
    int len = sizeof a;
    memset(&a, 0, sizeof a);
    getsockname(s, (struct sockaddr *)&a, &len);
    return ntohs(a.sin6_port);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WSADATA wsa;
    WSAStartup(MAKEWORD(2, 2), &wsa);
    me = GetCurrentProcessId();

    printf("== errors\n");
    DWORD size = 0, e;
    e = GetExtendedTcpTable(NULL, NULL, TRUE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);
    printf("TCP, no size: %lu\n", e);
    for (int c = 0; c <= 10; c++) {
        size = 0;
        e = GetExtendedTcpTable(NULL, &size, TRUE, AF_INET6, c, 0);
        printf("TCP, IPv6, class %d: %lu\n", c, e);
    }
    size = 0;
    e = GetExtendedTcpTable(NULL, &size, TRUE, AF_INET, 9, 0);
    printf("TCP, IPv4, class 9: %lu\n", e);
    size = 0;
    e = GetExtendedTcpTable(NULL, &size, TRUE, 99, TCP_TABLE_OWNER_PID_ALL, 0);
    printf("TCP, family 99: %lu\n", e);
    size = 0;
    e = GetExtendedTcpTable(NULL, &size, TRUE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 1);
    printf("TCP, reserved 1: %lu, size given: %s\n", e, size >= 4 ? "yes" : "no");
    e = GetExtendedUdpTable(NULL, NULL, TRUE, AF_INET, UDP_TABLE_OWNER_PID, 0);
    printf("UDP, no size: %lu\n", e);
    for (int c = 0; c <= 4; c++) {
        size = 0;
        e = GetExtendedUdpTable(NULL, &size, TRUE, AF_INET6, c, 0);
        printf("UDP, IPv6, class %d: %lu\n", c, e);
    }
    size = 0;
    e = GetExtendedUdpTable(NULL, &size, TRUE, 99, UDP_TABLE_OWNER_PID, 0);
    printf("UDP, family 99: %lu\n", e);

    printf("== IPv4\n");
    SOCKET l = listener(4);
    unsigned short a = port_of(l);
    tcp4("a listener on A", a, 0);
    size = 0;
    GetExtendedTcpTable(NULL, &size, TRUE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);
    DWORD before = size;
    SOCKET c;
    SOCKET s = connect_pair(l, &c);
    unsigned short b = port_of(c);
    size = 0;
    GetExtendedTcpTable(NULL, &size, TRUE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);
    printf("the size grew with the pair: %s\n", size > before ? "yes" : "no");
    {
        DWORD four = 4;
        DWORD buf[1];
        e = GetExtendedTcpTable(buf, &four, TRUE, AF_INET, TCP_TABLE_OWNER_PID_ALL, 0);
        printf("TCP, 4 bytes: %lu, size given: %s\n", e, four > 4 ? "yes" : "no");
    }
    tcp4("the listener on A, a pair A to B", a, b);
    {
        MIB_TCPTABLE_OWNER_PID *t = tcp_table(AF_INET, TCP_TABLE_OWNER_PID_ALL, TRUE);
        int sorted = 1;
        for (DWORD i = 1; t && i < t->dwNumEntries; i++) {
            MIB_TCPROW_OWNER_PID *p = &t->table[i - 1], *q = &t->table[i];
            unsigned long pa = ntohl(p->dwLocalAddr), qa = ntohl(q->dwLocalAddr);
            if (pa > qa || (pa == qa && ntohs((u_short)p->dwLocalPort) > ntohs((u_short)q->dwLocalPort)))
                sorted = 0;
        }
        printf("sorted by local address and port: %s\n", sorted ? "yes" : "no");
        free(t);
    }
    SOCKET bound = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    struct sockaddr_in ba = loop_addr(0);
    bind(bound, (struct sockaddr *)&ba, sizeof ba);
    unsigned short bp = port_of(bound);
    tcp4("a socket only bound, on A", bp, 0);
    closesocket(bound);

    closesocket(s);
    Sleep(200);
    tcp4("the accepted end closed", a, b);
    closesocket(c);
    Sleep(200);
    tcp4("both ends closed", a, b);
    closesocket(l);
    Sleep(200);
    tcp4("the listener closed too", a, b);

    printf("== IPv6\n");
    SOCKET l6 = socket(AF_INET6, SOCK_STREAM, IPPROTO_TCP);
    struct sockaddr_in6 sa6;
    memset(&sa6, 0, sizeof sa6);
    sa6.sin6_family = AF_INET6;
    sa6.sin6_addr = in6addr_loopback;
    bind(l6, (struct sockaddr *)&sa6, sizeof sa6);
    listen(l6, 4);
    unsigned short a6 = port6(l6);
    SOCKET c6 = socket(AF_INET6, SOCK_STREAM, IPPROTO_TCP);
    sa6.sin6_port = htons(a6);
    connect(c6, (struct sockaddr *)&sa6, sizeof sa6);
    SOCKET s6 = accept(l6, NULL, NULL);
    tcp6("a listener on A, a pair A to B", a6, port6(c6));
    closesocket(s6);
    closesocket(c6);
    closesocket(l6);

    printf("== UDP\n");
    SOCKET u = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    struct sockaddr_in ua = loop_addr(0);
    bind(u, (struct sockaddr *)&ua, sizeof ua);
    unsigned short up = port_of(u);
    udp("a socket bound to 127.0.0.1:A", up);
    closesocket(u);
    udp("closed", up);
    SOCKET u6 = socket(AF_INET6, SOCK_DGRAM, IPPROTO_UDP);
    memset(&sa6, 0, sizeof sa6);
    sa6.sin6_family = AF_INET6;
    sa6.sin6_addr = in6addr_loopback;
    bind(u6, (struct sockaddr *)&sa6, sizeof sa6);
    unsigned short up6 = port6(u6);
    udp("a socket bound to [::1]:A", up6);
    closesocket(u6);
    SOCKET un = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    DWORD n = 0;
    {
        MIB_UDPTABLE_OWNER_PID *t = udp_table(AF_INET, UDP_TABLE_OWNER_PID);
        for (DWORD i = 0; t && i < t->dwNumEntries; i++)
            if (t->table[i].dwOwningPid == me)
                n++;
        free(t);
    }
    printf("rows of mine with a UDP socket not bound: %lu\n", n);
    closesocket(un);
    return 0;
}
