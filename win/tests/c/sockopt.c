/* getsockopt and setsockopt: the defaults of the common options on TCP and
   UDP sockets, values set and read back, the lengths each accepts, unknown
   options and levels; what an accepted socket inherits from its listener;
   SO_REUSEADDR and SO_EXCLUSIVEADDRUSE on bind; ioctlsocket's FIONBIO,
   FIONREAD and SIOCATMARK. Compared with Windows. */
// libs: ws2_32
#include "helpers/sock.h"

struct opt {
    const char *name;
    int level, opt;
};

static const struct opt opts[] = {
    {"SO_TYPE", SOL_SOCKET, SO_TYPE},
    {"SO_RCVBUF", SOL_SOCKET, SO_RCVBUF},
    {"SO_SNDBUF", SOL_SOCKET, SO_SNDBUF},
    {"SO_KEEPALIVE", SOL_SOCKET, SO_KEEPALIVE},
    {"SO_DONTLINGER", SOL_SOCKET, SO_DONTLINGER},
    {"SO_REUSEADDR", SOL_SOCKET, SO_REUSEADDR},
    {"SO_EXCLUSIVEADDRUSE", SOL_SOCKET, SO_EXCLUSIVEADDRUSE},
    {"SO_BROADCAST", SOL_SOCKET, SO_BROADCAST},
    {"SO_ERROR", SOL_SOCKET, SO_ERROR},
    {"SO_RCVTIMEO", SOL_SOCKET, SO_RCVTIMEO},
    {"SO_SNDTIMEO", SOL_SOCKET, SO_SNDTIMEO},
    {"SO_ACCEPTCONN", SOL_SOCKET, SO_ACCEPTCONN},
    {"SO_OOBINLINE", SOL_SOCKET, SO_OOBINLINE},
    {"SO_DEBUG", SOL_SOCKET, SO_DEBUG},
    {"SO_DONTROUTE", SOL_SOCKET, SO_DONTROUTE},
    {"TCP_NODELAY", IPPROTO_TCP, TCP_NODELAY},
};

static void get_all(const char *what, SOCKET s)
{
    printf("%s:\n", what);
    for (size_t i = 0; i < sizeof opts / sizeof opts[0]; i++) {
        int v = 0x5A5A5A5A, len = sizeof v;
        WSASetLastError(0);
        int r = getsockopt(s, opts[i].level, opts[i].opt, (char *)&v, &len);
        int e = WSAGetLastError();
        if (r == 0)
            printf("  %s = %d (length %d)\n", opts[i].name, v, len);
        else
            printf("  %s: error %d\n", opts[i].name, e);
    }
    struct linger lg = {0x5A5A, 0x5A5A};
    int len = sizeof lg;
    WSASetLastError(0);
    int r = getsockopt(s, SOL_SOCKET, SO_LINGER, (char *)&lg, &len);
    int e = WSAGetLastError();
    if (r == 0)
        printf("  SO_LINGER = {%u, %u} (length %d)\n", lg.l_onoff, lg.l_linger, len);
    else
        printf("  SO_LINGER: error %d\n", e);
}

static void get_len(SOCKET s, int level, int opt, const char *name, int len)
{
    char buf[16];
    memset(buf, 0x5A, sizeof buf);
    int l = len;
    WSASetLastError(0);
    int r = getsockopt(s, level, opt, buf, &l);
    int e = WSAGetLastError();
    printf("getsockopt %s with length %d: %d", name, len, r == 0 ? 0 : -1);
    if (r != 0)
        printf(", error %d", e);
    else
        printf(", length %d, bytes %02x %02x %02x %02x %02x", l, (unsigned char)buf[0], (unsigned char)buf[1], (unsigned char)buf[2], (unsigned char)buf[3], (unsigned char)buf[4]);
    printf("\n");
}

static void set_int(SOCKET s, int level, int opt, const char *name, int v, int len)
{
    WSASetLastError(0);
    int r = setsockopt(s, level, opt, (const char *)&v, len);
    int e = WSAGetLastError();
    int got = 0x5A5A5A5A, gl = sizeof got;
    int g = getsockopt(s, level, opt, (char *)&got, &gl);
    if (r == 0)
        printf("setsockopt %s %d (length %d): 0, reads back %d\n", name, v, len, g == 0 ? got : -999);
    else
        printf("setsockopt %s %d (length %d): -1, error %d\n", name, v, len, e);
}

int main(void)
{
    start();
    SOCKET t = socket(AF_INET, SOCK_STREAM, 0);
    SOCKET u = socket(AF_INET, SOCK_DGRAM, 0);
    get_all("a new TCP socket", t);
    get_all("a new UDP socket", u);

    /* Lengths. */
    for (int len = 0; len <= 5; len++)
        get_len(t, SOL_SOCKET, SO_RCVBUF, "SO_RCVBUF", len);
    for (int len = 0; len <= 2; len++)
        get_len(t, SOL_SOCKET, SO_KEEPALIVE, "SO_KEEPALIVE", len);
    get_len(t, IPPROTO_TCP, TCP_NODELAY, "TCP_NODELAY", 1);
    get_len(t, SOL_SOCKET, SO_REUSEADDR, "SO_REUSEADDR", 1);
    get_len(t, SOL_SOCKET, SO_LINGER, "SO_LINGER", 2);
    get_len(t, SOL_SOCKET, SO_LINGER, "SO_LINGER", 3);
    get_len(t, SOL_SOCKET, SO_LINGER, "SO_LINGER", 8);
    get_len(t, SOL_SOCKET, 0x7777, "option 0x7777", 4);
    get_len(t, 12345, SO_RCVBUF, "level 12345", 4);
    get_len(t, IPPROTO_TCP, 0x7777, "TCP option 0x7777", 4);
    get_len(u, IPPROTO_TCP, TCP_NODELAY, "TCP_NODELAY on UDP", 4);
    get_len(t, IPPROTO_UDP, 1, "UDP_NOCHECKSUM on TCP", 4);
    /* Every option with lengths 1 and 2, and set with length 1 and 2. */
    for (size_t i = 0; i < sizeof opts / sizeof opts[0]; i++) {
        SOCKET k = socket(AF_INET, opts[i].opt == SO_BROADCAST ? SOCK_DGRAM : SOCK_STREAM, 0);
        get_len(k, opts[i].level, opts[i].opt, opts[i].name, 1);
        get_len(k, opts[i].level, opts[i].opt, opts[i].name, 2);
        if (opts[i].opt != SO_RCVBUF && opts[i].opt != SO_SNDBUF && opts[i].opt != SO_ERROR) {
            set_int(k, opts[i].level, opts[i].opt, opts[i].name, 1, 1);
            set_int(k, opts[i].level, opts[i].opt, opts[i].name, 0x0101, 2);
        }
        closesocket(k);
    }
    int v, len = sizeof v;
    SHOW("getsockopt with no length", getsockopt(t, SOL_SOCKET, SO_RCVBUF, (char *)&v, NULL));
    SHOW("getsockopt with no buffer", getsockopt(t, SOL_SOCKET, SO_RCVBUF, NULL, &len));
    SHOW("getsockopt on a non-socket", getsockopt((SOCKET)GetCurrentProcess(), SOL_SOCKET, SO_RCVBUF, (char *)&v, &len));

    /* Values set and read back. */
    set_int(t, SOL_SOCKET, SO_RCVBUF, "SO_RCVBUF", 8192, 4);
    set_int(t, SOL_SOCKET, SO_RCVBUF, "SO_RCVBUF", 0, 4);
    set_int(t, SOL_SOCKET, SO_RCVBUF, "SO_RCVBUF", 1, 4);
    set_int(t, SOL_SOCKET, SO_RCVBUF, "SO_RCVBUF", -1, 4);
    set_int(t, SOL_SOCKET, SO_RCVBUF, "SO_RCVBUF", 1 << 20, 4);
    set_int(t, SOL_SOCKET, SO_RCVBUF, "SO_RCVBUF", 100000, 3);
    set_int(t, SOL_SOCKET, SO_SNDBUF, "SO_SNDBUF", 0, 4);
    set_int(t, SOL_SOCKET, SO_SNDBUF, "SO_SNDBUF", 12345, 4);
    set_int(t, SOL_SOCKET, SO_SNDBUF, "SO_SNDBUF", 65536, 8);
    set_int(t, SOL_SOCKET, SO_KEEPALIVE, "SO_KEEPALIVE", 1, 4);
    set_int(t, SOL_SOCKET, SO_KEEPALIVE, "SO_KEEPALIVE", 5, 4);
    set_int(t, SOL_SOCKET, SO_KEEPALIVE, "SO_KEEPALIVE", 256, 1);
    set_int(t, SOL_SOCKET, SO_KEEPALIVE, "SO_KEEPALIVE", 256, 4);
    set_int(t, SOL_SOCKET, SO_KEEPALIVE, "SO_KEEPALIVE", 0x1000000, 4);
    set_int(t, SOL_SOCKET, SO_KEEPALIVE, "SO_KEEPALIVE", 256, 2);
    set_int(t, SOL_SOCKET, SO_REUSEADDR, "SO_REUSEADDR", 256, 1);
    set_int(t, SOL_SOCKET, SO_REUSEADDR, "SO_REUSEADDR", 256, 4);
    set_int(t, SOL_SOCKET, SO_REUSEADDR, "SO_REUSEADDR", 0, 4);
    set_int(t, SOL_SOCKET, SO_REUSEADDR, "SO_REUSEADDR", 1, 2);
    set_int(t, SOL_SOCKET, SO_REUSEADDR, "SO_REUSEADDR", 0, 4);
    set_int(t, SOL_SOCKET, SO_RCVTIMEO, "SO_RCVTIMEO", 300, 2);
    set_int(t, SOL_SOCKET, SO_DEBUG, "SO_DEBUG", 1, 4);
    set_int(t, SOL_SOCKET, SO_DONTROUTE, "SO_DONTROUTE", 1, 4);
    set_int(t, SOL_SOCKET, SO_KEEPALIVE, "SO_KEEPALIVE", 0, 4);
    set_int(t, SOL_SOCKET, SO_KEEPALIVE, "SO_KEEPALIVE", 1, 0);
    set_int(t, IPPROTO_TCP, TCP_NODELAY, "TCP_NODELAY", 1, 4);
    set_int(t, IPPROTO_TCP, TCP_NODELAY, "TCP_NODELAY", 7, 1);
    set_int(t, IPPROTO_TCP, TCP_NODELAY, "TCP_NODELAY", 256, 4);
    set_int(t, IPPROTO_TCP, TCP_NODELAY, "TCP_NODELAY", 0, 4);
    set_int(u, IPPROTO_TCP, TCP_NODELAY, "TCP_NODELAY on UDP", 1, 4);
    set_int(t, SOL_SOCKET, SO_RCVTIMEO, "SO_RCVTIMEO", 1500, 4);
    set_int(t, SOL_SOCKET, SO_RCVTIMEO, "SO_RCVTIMEO", -2, 4);
    set_int(t, SOL_SOCKET, SO_SNDTIMEO, "SO_SNDTIMEO", 250, 4);
    set_int(t, SOL_SOCKET, SO_SNDTIMEO, "SO_SNDTIMEO", 0, 4);
    set_int(t, SOL_SOCKET, SO_BROADCAST, "SO_BROADCAST on TCP", 1, 4);
    set_int(u, SOL_SOCKET, SO_BROADCAST, "SO_BROADCAST", 1, 4);
    set_int(u, SOL_SOCKET, SO_BROADCAST, "SO_BROADCAST", 0, 4);
    set_int(t, SOL_SOCKET, SO_TYPE, "SO_TYPE", 2, 4);
    set_int(t, SOL_SOCKET, SO_ERROR, "SO_ERROR", 5, 4);
    set_int(t, SOL_SOCKET, SO_ACCEPTCONN, "SO_ACCEPTCONN", 1, 4);
    set_int(t, SOL_SOCKET, SO_OOBINLINE, "SO_OOBINLINE", 1, 4);
    set_int(t, SOL_SOCKET, SO_OOBINLINE, "SO_OOBINLINE", 0, 4);
    set_int(t, SOL_SOCKET, SO_DONTLINGER, "SO_DONTLINGER", 0, 4);
    set_int(t, SOL_SOCKET, SO_DONTLINGER, "SO_DONTLINGER", 1, 4);
    set_int(t, SOL_SOCKET, 0x7777, "option 0x7777", 1, 4);
    set_int(t, 12345, SO_RCVBUF, "level 12345", 1, 4);
    SHOW("setsockopt with no buffer", setsockopt(t, SOL_SOCKET, SO_RCVBUF, NULL, 4));

    struct linger lg = {1, 7};
    SHOW("setsockopt SO_LINGER {1, 7}", setsockopt(t, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg));
    get_all("after setting options", t);
    lg.l_onoff = 5;
    lg.l_linger = 65535;
    SHOW("setsockopt SO_LINGER {5, 65535}", setsockopt(t, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg));
    lg.l_onoff = 0x5A5A;
    lg.l_linger = 0x5A5A;
    len = sizeof lg;
    getsockopt(t, SOL_SOCKET, SO_LINGER, (char *)&lg, &len);
    printf("  SO_LINGER = {%u, %u}\n", lg.l_onoff, lg.l_linger);
    SHOW("setsockopt SO_LINGER with length 2", setsockopt(t, SOL_SOCKET, SO_LINGER, (char *)&lg, 2));
    SHOW("setsockopt SO_LINGER with length 8", setsockopt(t, SOL_SOCKET, SO_LINGER, (char *)&lg, 8));
    set_int(t, SOL_SOCKET, SO_DONTLINGER, "SO_DONTLINGER", 1, 4);
    len = sizeof lg;
    getsockopt(t, SOL_SOCKET, SO_LINGER, (char *)&lg, &len);
    printf("  SO_LINGER = {%u, %u}\n", lg.l_onoff, lg.l_linger);
    set_int(u, SOL_SOCKET, SO_DONTLINGER, "SO_DONTLINGER on UDP", 0, 4);
    SHOW("setsockopt SO_LINGER on UDP", setsockopt(u, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg));

    /* SO_REUSEADDR and SO_EXCLUSIVEADDRUSE together. */
    SOCKET x = socket(AF_INET, SOCK_STREAM, 0);
    set_int(x, SOL_SOCKET, SO_REUSEADDR, "SO_REUSEADDR", 1, 4);
    set_int(x, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, "then SO_EXCLUSIVEADDRUSE", 1, 4);
    set_int(x, SOL_SOCKET, SO_REUSEADDR, "SO_REUSEADDR off", 0, 4);
    set_int(x, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, "then SO_EXCLUSIVEADDRUSE", 1, 4);
    set_int(x, SOL_SOCKET, SO_REUSEADDR, "then SO_REUSEADDR", 1, 4);
    struct sockaddr_in a = loop_addr(0);
    bind(x, (struct sockaddr *)&a, sizeof a);
    set_int(x, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, "SO_EXCLUSIVEADDRUSE off after bind", 0, 4);
    closesocket(x);

    /* What a second bind to the same address and port gets, for each pair
       of settings (none, reuse, exclusive), the first socket bound only
       or listening. */
    const char *mode[] = {"default", "SO_REUSEADDR", "SO_EXCLUSIVEADDRUSE"};
    for (int listening = 0; listening < 2; listening++)
        for (int m1 = 0; m1 < 3; m1++)
            for (int m2 = 0; m2 < 3; m2++) {
                SOCKET f = socket(AF_INET, SOCK_STREAM, 0), g = socket(AF_INET, SOCK_STREAM, 0);
                int one = 1;
                if (m1)
                    setsockopt(f, SOL_SOCKET, m1 == 1 ? SO_REUSEADDR : SO_EXCLUSIVEADDRUSE, (char *)&one, sizeof one);
                if (m2)
                    setsockopt(g, SOL_SOCKET, m2 == 1 ? SO_REUSEADDR : SO_EXCLUSIVEADDRUSE, (char *)&one, sizeof one);
                a = loop_addr(0);
                bind(f, (struct sockaddr *)&a, sizeof a);
                if (listening)
                    listen(f, 1);
                a = loop_addr(port_of(f));
                WSASetLastError(0);
                int r = bind(g, (struct sockaddr *)&a, sizeof a);
                int e = WSAGetLastError();
                printf("TCP: first %s%s, second %s: %d", mode[m1], listening ? " listening" : "", mode[m2], r);
                if (r)
                    printf(", error %d", e);
                printf("\n");
                closesocket(g);
                closesocket(f);
            }
    for (int m1 = 0; m1 < 3; m1++)
        for (int m2 = 0; m2 < 3; m2++) {
            SOCKET f = socket(AF_INET, SOCK_DGRAM, 0), g = socket(AF_INET, SOCK_DGRAM, 0);
            int one = 1;
            if (m1)
                setsockopt(f, SOL_SOCKET, m1 == 1 ? SO_REUSEADDR : SO_EXCLUSIVEADDRUSE, (char *)&one, sizeof one);
            if (m2)
                setsockopt(g, SOL_SOCKET, m2 == 1 ? SO_REUSEADDR : SO_EXCLUSIVEADDRUSE, (char *)&one, sizeof one);
            a = loop_addr(0);
            bind(f, (struct sockaddr *)&a, sizeof a);
            a = loop_addr(port_of(f));
            WSASetLastError(0);
            int r = bind(g, (struct sockaddr *)&a, sizeof a);
            int e = WSAGetLastError();
            printf("UDP: first %s, second %s: %d", mode[m1], mode[m2], r);
            if (r)
                printf(", error %d", e);
            printf("\n");
            closesocket(g);
            closesocket(f);
        }

    /* An accepted socket's options are its listener's. */
    SOCKET l = socket(AF_INET, SOCK_STREAM, 0);
    int one = 1, size = 20000;
    setsockopt(l, SOL_SOCKET, SO_KEEPALIVE, (char *)&one, sizeof one);
    setsockopt(l, IPPROTO_TCP, TCP_NODELAY, (char *)&one, sizeof one);
    setsockopt(l, SOL_SOCKET, SO_RCVBUF, (char *)&size, sizeof size);
    setsockopt(l, SOL_SOCKET, SO_SNDBUF, (char *)&size, sizeof size);
    int tmo = 900;
    setsockopt(l, SOL_SOCKET, SO_RCVTIMEO, (char *)&tmo, sizeof tmo);
    lg.l_onoff = 1;
    lg.l_linger = 3;
    setsockopt(l, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    u_long nb = 1;
    ioctlsocket(l, FIONBIO, &nb);
    nb = 0;
    ioctlsocket(l, FIONBIO, &nb);
    a = loop_addr(0);
    bind(l, (struct sockaddr *)&a, sizeof a);
    listen(l, 1);
    get_all("a listener", l);
    SOCKET c;
    SOCKET d = connect_pair(l, &c);
    get_all("the socket it accepted", d);
    get_all("the client", c);

    /* ioctlsocket. */
    u_long n = 77;
    SHOW("FIONREAD with nothing", ioctlsocket(d, FIONREAD, &n));
    printf("  %lu\n", n);
    send(c, "0123456789", 10, 0);
    send(c, "abcde", 5, 0);
    Sleep(100);
    n = 77;
    SHOW("FIONREAD", ioctlsocket(d, FIONREAD, &n));
    printf("  %lu\n", n);
    n = 77;
    SHOW("SIOCATMARK", ioctlsocket(d, SIOCATMARK, &n));
    printf("  %lu\n", n);
    n = 77;
    SHOW("FIONREAD on a listener", ioctlsocket(l, FIONREAD, &n));
    printf("  %lu\n", n);
    n = 77;
    SHOW("SIOCATMARK on UDP", ioctlsocket(u, SIOCATMARK, &n));
    printf("  %lu\n", n);
    SHOW("FIONREAD with no argument", ioctlsocket(d, FIONREAD, NULL));
    SHOW("FIONBIO with no argument", ioctlsocket(d, FIONBIO, NULL));
    SHOW("an unknown request", ioctlsocket(d, 0x12345678, &n));
    SHOW("_IOR('f', 99)", ioctlsocket(d, _IOR('f', 99, u_long), &n));
    SHOW("FIONBIO on a non-socket", ioctlsocket((SOCKET)GetCurrentProcess(), FIONBIO, &n));
    nb = 2;
    SHOW("FIONBIO 2", ioctlsocket(d, FIONBIO, &nb));
    char buf[4];
    SHOW("recv after FIONBIO 2", recv(d, buf, 4, 0));
    nb = 0;
    SHOW("FIONBIO 0", ioctlsocket(d, FIONBIO, &nb));

    /* SO_ERROR after a refused connection. */
    SOCKET gone = socket(AF_INET, SOCK_STREAM, 0);
    a = loop_addr(0);
    bind(gone, (struct sockaddr *)&a, sizeof a);
    a = loop_addr(port_of(gone));
    closesocket(gone);
    SOCKET r = socket(AF_INET, SOCK_STREAM, 0);
    connect(r, (struct sockaddr *)&a, sizeof a);
    get_len(r, SOL_SOCKET, SO_ERROR, "SO_ERROR after a refused connect", 4);
    get_len(r, SOL_SOCKET, SO_ERROR, "SO_ERROR again", 4);
    closesocket(r);

    closesocket(c);
    closesocket(d);
    closesocket(l);
    closesocket(t);
    closesocket(u);
    WSACleanup();
    return 0;
}
