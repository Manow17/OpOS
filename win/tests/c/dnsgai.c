/* ws2_32's name resolution for what does not depend on the host's DNS:
   getaddrinfo with numeric names, NULL and the empty name, localhost, the
   hints (families, socket types, protocols, AI_PASSIVE, AI_CANONNAME,
   AI_NUMERICHOST, AI_NUMERICSERV, AI_V4MAPPED, AI_ADDRCONFIG), services
   by number and by name, and its errors; GetAddrInfoW and GetAddrInfoExW;
   getnameinfo and GetNameInfoW (numeric, the computer's own addresses,
   services, buffers, errors); gethostbyname, gethostbyaddr and
   gethostname. What names the computer itself (its name, its addresses)
   is printed as a relation: the same as gethostname's, or present. */
// libs: ws2_32
#include "helpers/sock.h"

static char me[256];

static void show(const struct addrinfo *res)
{
    for (const struct addrinfo *a = res; a; a = a->ai_next) {
        char host[64] = "?";
        unsigned port = 0;
        unsigned long scope = 0;
        if (a->ai_family == AF_INET) {
            const struct sockaddr_in *s = (const struct sockaddr_in *)a->ai_addr;
            inet_ntop(AF_INET, &s->sin_addr, host, sizeof host);
            port = ntohs(s->sin_port);
        } else if (a->ai_family == AF_INET6) {
            const struct sockaddr_in6 *s = (const struct sockaddr_in6 *)a->ai_addr;
            inet_ntop(AF_INET6, &s->sin6_addr, host, sizeof host);
            port = ntohs(s->sin6_port);
            scope = s->sin6_scope_id;
        }
        printf("  flags %#x family %d type %d protocol %d len %d: %s port %u", a->ai_flags, a->ai_family, a->ai_socktype, a->ai_protocol, (int)a->ai_addrlen, host, port);
        if (scope)
            printf(" scope %lu", scope);
        if (a->ai_canonname) {
            if (!strcmp(a->ai_canonname, me))
                printf(", canonical name: the computer's");
            else
                printf(", canonical name %s", a->ai_canonname);
        }
        printf("\n");
    }
}

static void gai(const char *node, const char *service, int flags, int family, int type, int protocol)
{
    struct addrinfo hints, *res = (struct addrinfo *)1;
    memset(&hints, 0, sizeof hints);
    hints.ai_flags = flags;
    hints.ai_family = family;
    hints.ai_socktype = type;
    hints.ai_protocol = protocol;
    WSASetLastError(1234);
    int r = getaddrinfo(node, service, &hints, &res);
    int e = WSAGetLastError();
    printf("getaddrinfo(%s, %s, flags %#x, family %d, type %d, protocol %d) = %d", node ? node : "NULL", service ? service : "NULL", flags, family, type, protocol, r);
    if (r)
        printf(", error %d, result %s", e, res ? "set" : "NULL");
    printf("\n");
    if (r == 0) {
        show(res);
        freeaddrinfo(res);
    }
}

/* localhost with AI_ADDRCONFIG: 127.0.0.1, and ::1 only when the
   computer has an IPv6 address other than ::1 (which depends on the
   host's network: printed as that relation). */
static void addrconfig_localhost(void)
{
    struct addrinfo hints, *res = NULL, *own = NULL;
    memset(&hints, 0, sizeof hints);
    hints.ai_flags = AI_ADDRCONFIG;
    int r = getaddrinfo("localhost", NULL, &hints, &res);
    int v4 = 0, v6 = 0;
    for (struct addrinfo *a = res; a; a = a->ai_next) {
        if (a->ai_family == AF_INET && ((struct sockaddr_in *)a->ai_addr)->sin_addr.s_addr == htonl(INADDR_LOOPBACK))
            v4++;
        else if (a->ai_family == AF_INET6)
            v6++;
    }
    if (res)
        freeaddrinfo(res);
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_INET6;
    /* Windows answers the computer's name with ::1 when it has no IPv6
       address of its own: only other addresses count. */
    int has6 = 0;
    if (getaddrinfo(me, NULL, &hints, &own) == 0) {
        for (struct addrinfo *a = own; a; a = a->ai_next)
            if (a->ai_family == AF_INET6 && !IN6_IS_ADDR_LOOPBACK(&((struct sockaddr_in6 *)a->ai_addr)->sin6_addr))
                has6 = 1;
    }
    if (own)
        freeaddrinfo(own);
    printf("getaddrinfo(localhost, NULL, AI_ADDRCONFIG) = %d: 127.0.0.1 %d time(s); ::1 %s\n", r, v4, (v6 > 0) == has6 ? "listed exactly when the computer has an IPv6 address" : has6 ? "missing though the computer has an IPv6 address" : "listed though the computer has no IPv6 address");
}

/* The computer's own addresses: only whether there are some, and of
   which families. */
static void gai_own(const char *node, int family)
{
    /* Which addresses, not compared (they are the host's), nor the
       computer's name. */
    struct addrinfo hints, *res = NULL;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = family;
    hints.ai_socktype = SOCK_STREAM;
    int r = getaddrinfo(node, "80", &hints, &res);
    int v4 = 0, v6 = 0, other = 0;
    for (struct addrinfo *a = res; a; a = a->ai_next) {
        if (a->ai_family == AF_INET)
            v4++;
        else if (a->ai_family == AF_INET6)
            v6++;
        if (a->ai_flags != 0 || a->ai_socktype != SOCK_STREAM || a->ai_protocol != 0)
            other++;
    }
    printf("getaddrinfo(%s, family %d) = %d: %s IPv4, %s IPv6, odd entries %d\n", node == me ? "the computer's name" : node[0] ? node : "\"\"", family, r, v4 ? "some" : "no", v6 ? "some" : "no", other);
    if (res)
        freeaddrinfo(res);
}

static void gni(const char *what, const void *sa, int len, int hostlen, int servlen, int flags)
{
    char host[NI_MAXHOST], serv[NI_MAXSERV];
    strcpy(host, "unset");
    strcpy(serv, "unset");
    WSASetLastError(1234);
    int r = getnameinfo((const struct sockaddr *)sa, len, hostlen ? host : NULL, hostlen, servlen ? serv : NULL, servlen, flags);
    int e = WSAGetLastError();
    printf("getnameinfo(%s, flags %#x) = %d", what, flags, r);
    if (r)
        printf(", error %d", e);
    else
        printf(", host [%s], service [%s]", strcmp(host, me) ? host : "the computer's name", serv);
    printf("\n");
}

static void hostent_show(const char *what, const struct hostent *h, int e)
{
    if (!h) {
        printf("%s: NULL, error %d\n", what, e);
        return;
    }
    printf("%s: name %s, type %d, length %d, aliases", what, strcmp(h->h_name, me) ? h->h_name : "(the computer's)", h->h_addrtype, h->h_length);
    for (int k = 0; h->h_aliases[k]; k++)
        printf(" %s", h->h_aliases[k]);
    int n = 0;
    while (h->h_addr_list[n])
        n++;
    /* How many addresses the computer has depends on the machine. */
    if (strcmp(h->h_name, me))
        printf(", %d address(es)", n);
    else
        printf(", %s", n ? "addresses" : "no address");
    if (n && h->h_addrtype == AF_INET && strcmp(h->h_name, me)) {
        char t[32];
        inet_ntop(AF_INET, h->h_addr_list[0], t, sizeof t);
        printf(", first %s", t);
    }
    printf("\n");
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    struct addrinfo *res = NULL;
    int r = getaddrinfo("127.0.0.1", NULL, NULL, &res);
    printf("before WSAStartup: %d\n", r);
    WSADATA w;
    WSAStartup(MAKEWORD(2, 2), &w);
    r = gethostname(me, sizeof me);
    printf("gethostname = %d, %s\n", r, me[0] ? "a name" : "empty");

    /* Numeric nodes. */
    gai("127.0.0.1", NULL, 0, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "80", 0, AF_UNSPEC, SOCK_STREAM, 0);
    gai("192.0.2.1", "8080", 0, AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    gai("255.255.255.255", NULL, 0, AF_UNSPEC, 0, 0);
    gai("0.0.0.0", NULL, 0, AF_UNSPEC, 0, 0);
    gai("::1", "80", 0, AF_UNSPEC, SOCK_STREAM, 0);
    gai("2001:db8::1", "443", 0, AF_INET6, SOCK_STREAM, IPPROTO_TCP);
    gai("::ffff:1.2.3.4", NULL, 0, AF_UNSPEC, 0, 0);
    gai("fe80::1%5", "80", 0, AF_UNSPEC, SOCK_STREAM, 0);
    gai("fe80::1%eth", "80", 0, AF_UNSPEC, SOCK_STREAM, 0);
    gai("::1", "80", 0, AF_INET, SOCK_STREAM, 0);
    gai("127.0.0.1", "80", 0, AF_INET6, SOCK_STREAM, 0);
    gai("127.0.0.1", "80", AI_V4MAPPED, AF_INET6, SOCK_STREAM, 0);
    gai("127.0.0.1", NULL, AI_CANONNAME, AF_UNSPEC, 0, 0);
    gai("127.1", NULL, AI_NUMERICHOST, AF_UNSPEC, 0, 0);
    gai("0x7f.1", NULL, AI_NUMERICHOST, AF_UNSPEC, 0, 0);
    gai("1.2.3.4.5", NULL, AI_NUMERICHOST, AF_UNSPEC, 0, 0);
    gai("name.invalid", NULL, AI_NUMERICHOST, AF_UNSPEC, 0, 0);
    gai("localhost", NULL, AI_NUMERICHOST, AF_UNSPEC, 0, 0);

    /* No node, and the empty one. */
    gai(NULL, "80", 0, AF_UNSPEC, SOCK_STREAM, 0);
    gai(NULL, "80", AI_PASSIVE, AF_UNSPEC, SOCK_STREAM, 0);
    gai(NULL, "80", AI_PASSIVE, AF_INET, SOCK_STREAM, 0);
    gai(NULL, "80", AI_PASSIVE, AF_INET6, 0, 0);
    gai(NULL, "0", AI_PASSIVE | AI_CANONNAME, AF_INET, 0, 0);
    gai(NULL, NULL, 0, AF_UNSPEC, 0, 0);
    gai(NULL, NULL, AI_PASSIVE, AF_INET, 0, 0);
    gai_own("", AF_UNSPEC);
    gai_own("", AF_INET);
    gai_own("", AF_INET6);
    gai_own(me, AF_INET);

    /* localhost. */
    gai("localhost", "80", 0, AF_UNSPEC, SOCK_STREAM, 0);
    gai("localhost", "80", 0, AF_INET, SOCK_STREAM, 0);
    gai("localhost", "80", 0, AF_INET6, SOCK_STREAM, 0);
    gai("localhost", "80", AI_CANONNAME, AF_UNSPEC, SOCK_STREAM, 0);
    gai("LocalHost.", NULL, AI_CANONNAME, AF_INET, 0, 0);
    addrconfig_localhost();
    /* A family the program names is answered whatever addresses the
       computer has: Windows lists ::1 with no IPv6 address. */
    gai("localhost", "80", AI_ADDRCONFIG, AF_INET, SOCK_STREAM, 0);
    gai("localhost", "80", AI_ADDRCONFIG, AF_INET6, SOCK_STREAM, 0);

    /* Services. */
    gai("127.0.0.1", "http", 0, AF_UNSPEC, SOCK_STREAM, 0);
    gai("127.0.0.1", "http", 0, AF_UNSPEC, SOCK_DGRAM, 0);
    gai("127.0.0.1", "domain", 0, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "domain", 0, AF_UNSPEC, SOCK_DGRAM, 0);
    gai("127.0.0.1", "HTTPS", 0, AF_UNSPEC, SOCK_STREAM, 0);
    gai("127.0.0.1", "www", 0, AF_UNSPEC, SOCK_STREAM, 0);
    gai("127.0.0.1", "nosuchservice", 0, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "http", AI_NUMERICSERV, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "80", AI_NUMERICSERV, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "65535", 0, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "65536", 0, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "-1", 0, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "", 0, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", " 80", 0, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "+80", 0, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "80 ", 0, AF_UNSPEC, 0, 0);
    gai("127.0.0.1", "0x50", 0, AF_UNSPEC, 0, 0);

    /* Hints. */
    gai("127.0.0.1", "80", 0, AF_UNSPEC, 0, IPPROTO_TCP);
    gai("127.0.0.1", "80", 0, AF_UNSPEC, 0, IPPROTO_UDP);
    gai("127.0.0.1", "80", 0, AF_UNSPEC, SOCK_RAW, 0);
    gai("127.0.0.1", "80", 0, AF_UNSPEC, SOCK_STREAM, IPPROTO_UDP);
    gai("127.0.0.1", "80", 0, AF_UNSPEC, SOCK_STREAM, 99);
    gai("127.0.0.1", "80", 0, AF_UNSPEC, 99, 0);
    gai("127.0.0.1", "80", 0, 99, 0, 0);
    gai("127.0.0.1", "80", 0, AF_UNSPEC, -1, 0);

    /* Names that cannot be. */
    gai("bad..name", NULL, 0, AF_UNSPEC, 0, 0);
    gai(".", NULL, 0, AF_UNSPEC, 0, 0);

    /* The wide and Ex forms. */
    {
        ADDRINFOW hw, *rw = NULL;
        memset(&hw, 0, sizeof hw);
        hw.ai_flags = AI_CANONNAME;
        hw.ai_family = AF_UNSPEC;
        hw.ai_socktype = SOCK_STREAM;
        r = GetAddrInfoW(L"127.0.0.1", L"80", &hw, &rw);
        printf("GetAddrInfoW(127.0.0.1, 80) = %d, canonical name %ls, family %d\n", r, rw && rw->ai_canonname ? rw->ai_canonname : L"(none)", rw ? rw->ai_family : -1);
        if (rw)
            FreeAddrInfoW(rw);
        rw = NULL;
        r = GetAddrInfoW(L"localhost", L"http", &hw, &rw);
        int n = 0;
        for (ADDRINFOW *x = rw; x; x = x->ai_next)
            n++;
        printf("GetAddrInfoW(localhost, http) = %d, %d entries\n", r, n);
        if (rw)
            FreeAddrInfoW(rw);
        ADDRINFOEXW he, *rx = NULL;
        memset(&he, 0, sizeof he);
        he.ai_family = AF_INET;
        r = GetAddrInfoExW(L"localhost", L"443", NS_DNS, NULL, &he, &rx, NULL, NULL, NULL, NULL);
        printf("GetAddrInfoExW(localhost, 443) = %d", r);
        for (ADDRINFOEXW *x = rx; x; x = x->ai_next) {
            const struct sockaddr_in *s = (const struct sockaddr_in *)x->ai_addr;
            char t[32];
            inet_ntop(AF_INET, &s->sin_addr, t, sizeof t);
            printf(", %s port %u", t, ntohs(s->sin_port));
        }
        printf("\n");
        if (rx)
            FreeAddrInfoExW(rx);
        r = GetAddrInfoExW(L"::1", NULL, NS_DNS, NULL, NULL, &rx, NULL, NULL, NULL, NULL);
        printf("GetAddrInfoExW(::1) = %d, family %d\n", r, rx ? rx->ai_family : -1);
        if (rx)
            FreeAddrInfoExW(rx);
    }

    /* getnameinfo. */
    {
        struct sockaddr_in a;
        memset(&a, 0, sizeof a);
        a.sin_family = AF_INET;
        a.sin_port = htons(80);
        a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
        gni("127.0.0.1:80", &a, sizeof a, NI_MAXHOST, NI_MAXSERV, 0);
        gni("127.0.0.1:80", &a, sizeof a, NI_MAXHOST, NI_MAXSERV, NI_NUMERICHOST);
        gni("127.0.0.1:80", &a, sizeof a, NI_MAXHOST, NI_MAXSERV, NI_NUMERICSERV);
        gni("127.0.0.1:80", &a, sizeof a, NI_MAXHOST, NI_MAXSERV, NI_NUMERICHOST | NI_NUMERICSERV);
        gni("127.0.0.1:80", &a, sizeof a, NI_MAXHOST, NI_MAXSERV, NI_NAMEREQD);
        gni("127.0.0.1:80", &a, sizeof a, NI_MAXHOST, NI_MAXSERV, NI_NOFQDN);
        gni("127.0.0.1:80", &a, sizeof a, NI_MAXHOST, NI_MAXSERV, NI_DGRAM);
        a.sin_port = htons(53);
        gni("127.0.0.1:53", &a, sizeof a, NI_MAXHOST, NI_MAXSERV, NI_NUMERICHOST | NI_DGRAM);
        a.sin_port = htons(12345);
        a.sin_addr.s_addr = inet_addr("192.0.2.33");
        gni("192.0.2.33:12345", &a, sizeof a, NI_MAXHOST, NI_MAXSERV, NI_NUMERICHOST);
        gni("192.0.2.33:12345 into 10 bytes", &a, sizeof a, 10, NI_MAXSERV, NI_NUMERICHOST);
        gni("192.0.2.33:12345 into 11 bytes", &a, sizeof a, 11, NI_MAXSERV, NI_NUMERICHOST);
        gni("service into 5 bytes", &a, sizeof a, NI_MAXHOST, 5, NI_NUMERICHOST);
        gni("service into 6 bytes", &a, sizeof a, NI_MAXHOST, 6, NI_NUMERICHOST);
        gni("no buffers", &a, sizeof a, 0, 0, 0);
        gni("host only", &a, sizeof a, NI_MAXHOST, 0, NI_NUMERICHOST);
        gni("short address", &a, sizeof a - 1, NI_MAXHOST, NI_MAXSERV, NI_NUMERICHOST);
        gni("null address", NULL, sizeof a, NI_MAXHOST, NI_MAXSERV, NI_NUMERICHOST);
        a.sin_family = 99;
        gni("family 99", &a, sizeof a, NI_MAXHOST, NI_MAXSERV, NI_NUMERICHOST);
        struct sockaddr_in6 b;
        memset(&b, 0, sizeof b);
        b.sin6_family = AF_INET6;
        b.sin6_port = htons(443);
        inet_pton(AF_INET6, "fe80::1", &b.sin6_addr);
        b.sin6_scope_id = 7;
        gni("[fe80::1%7]:443", &b, sizeof b, NI_MAXHOST, NI_MAXSERV, NI_NUMERICHOST);
        b.sin6_scope_id = 0;
        inet_pton(AF_INET6, "2001:db8::5", &b.sin6_addr);
        gni("[2001:db8::5]:443", &b, sizeof b, NI_MAXHOST, NI_MAXSERV, NI_NUMERICHOST);
        inet_pton(AF_INET6, "::1", &b.sin6_addr);
        gni("[::1]:443", &b, sizeof b, NI_MAXHOST, NI_MAXSERV, 0);
        gni("[::1]:443, 27 bytes", &b, sizeof b - 1, NI_MAXHOST, NI_MAXSERV, 0);
        WCHAR wh[64], ws[16];
        a.sin_family = AF_INET;
        r = GetNameInfoW((struct sockaddr *)&a, sizeof a, wh, 64, ws, 16, NI_NUMERICHOST | NI_NUMERICSERV);
        printf("GetNameInfoW = %d, [%ls], [%ls]\n", r, wh, ws);
    }

    /* The old calls. */
    {
        struct hostent *h = gethostbyname("127.0.0.1");
        int e = WSAGetLastError();
        hostent_show("gethostbyname(127.0.0.1)", h, e);
        h = gethostbyname("localhost");
        e = WSAGetLastError();
        hostent_show("gethostbyname(localhost)", h, e);
        h = gethostbyname(NULL);
        e = WSAGetLastError();
        hostent_show("gethostbyname(NULL)", h, e);
        h = gethostbyname("");
        e = WSAGetLastError();
        hostent_show("gethostbyname(\"\")", h, e);
        h = gethostbyname(me);
        e = WSAGetLastError();
        hostent_show("gethostbyname(the computer's name)", h, e);
        h = gethostbyname("bad..name");
        e = WSAGetLastError();
        hostent_show("gethostbyname(bad..name)", h, e);
        unsigned long lo = htonl(INADDR_LOOPBACK);
        h = gethostbyaddr((const char *)&lo, 4, AF_INET);
        e = WSAGetLastError();
        hostent_show("gethostbyaddr(127.0.0.1)", h, e);
        h = gethostbyaddr(NULL, 4, AF_INET);
        e = WSAGetLastError();
        hostent_show("gethostbyaddr(NULL)", h, e);
        char tiny[2];
        r = gethostname(tiny, 1);
        e = WSAGetLastError();
        printf("gethostname(1 byte) = %d, error %d\n", r, e);
        r = gethostname(NULL, 100);
        e = WSAGetLastError();
        printf("gethostname(NULL) = %d, error %d\n", r, e);
        char exact[256];
        size_t n = strlen(me);
        r = gethostname(exact, (int)n);
        e = WSAGetLastError();
        printf("gethostname(the name's length) = %d, error %d\n", r, r ? e : 0);
        r = gethostname(exact, (int)n + 1);
        printf("gethostname(the name's length + 1) = %d, same %d\n", r, !strcmp(exact, me));
    }
    WSACleanup();
    r = gethostname(me, sizeof me);
    int e = WSAGetLastError();
    printf("after WSACleanup: gethostname = %d, error %d\n", r, e);
    return 0;
}
