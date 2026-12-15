/* dnsapi's DnsQuery_A, _W and _UTF8 against a DNS server of the
   program's own on 127.0.0.1 port 53 (UDP and TCP, loopback only),
   named with DnsQuery's server list (the IP4_ARRAY in pExtra): the
   records each answer becomes (sections, types, names, TTLs, data, flags,
   lengths), CNAME chains, NXDOMAIN, NODATA, SERVFAIL, REFUSED, a
   truncated answer fetched again over TCP, and the errors for bad
   arguments; then localhost and numeric names, which Windows answers
   without a server. DnsRecordListFree and DnsFree free what came back.
   When port 53 of 127.0.0.1 is taken on the host the program says it is
   not compared. */
// libs: ws2_32 dnsapi
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <windns.h>
#include <stdio.h>
#include <string.h>
#include <ctype.h>
#include <stdlib.h>

static SOCKET udp, tcp;
static volatile LONG udp_queries, tcp_queries;

/* What the server answers for a question. */
struct rr {
    const char *name;
    int type;
    unsigned ttl;
    const char *data; /* text: address, name, "pref name", "a|b" for TXT */
};

static int put_name(unsigned char *b, int at, const char *name)
{
    while (*name) {
        const char *dot = strchr(name, '.');
        int l = dot ? (int)(dot - name) : (int)strlen(name);
        b[at++] = (unsigned char)l;
        memcpy(b + at, name, l);
        at += l;
        name += l;
        if (*name == '.')
            name++;
    }
    b[at++] = 0;
    return at;
}

static int put_rr(unsigned char *b, int at, const struct rr *r)
{
    at = put_name(b, at, r->name);
    b[at++] = 0;
    b[at++] = (unsigned char)r->type;
    b[at++] = 0;
    b[at++] = 1;
    b[at++] = (unsigned char)(r->ttl >> 24);
    b[at++] = (unsigned char)(r->ttl >> 16);
    b[at++] = (unsigned char)(r->ttl >> 8);
    b[at++] = (unsigned char)r->ttl;
    int len_at = at;
    at += 2;
    switch (r->type) {
    case DNS_TYPE_A:
        inet_pton(AF_INET, r->data, b + at);
        at += 4;
        break;
    case DNS_TYPE_AAAA:
        inet_pton(AF_INET6, r->data, b + at);
        at += 16;
        break;
    case DNS_TYPE_CNAME:
    case DNS_TYPE_PTR:
    case DNS_TYPE_NS:
        at = put_name(b, at, r->data);
        break;
    case DNS_TYPE_MX:
        b[at++] = 0;
        b[at++] = (unsigned char)atoi(r->data);
        at = put_name(b, at, strchr(r->data, ' ') + 1);
        break;
    case DNS_TYPE_TEXT: {
        const char *p = r->data;
        for (;;) {
            const char *bar = strchr(p, '|');
            int l = bar ? (int)(bar - p) : (int)strlen(p);
            b[at++] = (unsigned char)l;
            memcpy(b + at, p, l);
            at += l;
            if (!bar)
                break;
            p = bar + 1;
        }
        break;
    }
    case DNS_TYPE_SOA:
        at = put_name(b, at, "ns.opos.test");
        at = put_name(b, at, "admin.opos.test");
        for (int k = 0; k < 5; k++) {
            unsigned v = k == 4 ? 60 : 1000 + k;
            b[at++] = (unsigned char)(v >> 24);
            b[at++] = (unsigned char)(v >> 16);
            b[at++] = (unsigned char)(v >> 8);
            b[at++] = (unsigned char)v;
        }
        break;
    }
    int len = at - len_at - 2;
    b[len_at] = (unsigned char)(len >> 8);
    b[len_at + 1] = (unsigned char)len;
    return at;
}

static const struct rr SOA = {"opos.test", DNS_TYPE_SOA, 120, ""};

/* Builds the answer to the query q (n bytes) in b; returns its length.
   over_tcp: the whole answer; otherwise big answers are truncated. */
static int answer(const unsigned char *q, int n, unsigned char *b, int over_tcp)
{
    int at = 12;
    char name[256] = "";
    int nl = 0;
    while (at < n && q[at]) {
        int l = q[at];
        if (nl)
            name[nl++] = '.';
        memcpy(name + nl, q + at + 1, l);
        nl += l;
        at += l + 1;
    }
    name[nl] = 0;
    at++;
    int qtype = (q[at] << 8) | q[at + 1];
    int qend = at + 4;
    memcpy(b, q, qend);
    b[2] = 0x81 | (q[2] & 0x01);
    b[3] = 0x80;
    b[6] = b[7] = b[8] = b[9] = b[10] = b[11] = 0;
    b[4] = 0;
    b[5] = 1;
    at = qend;
    int an = 0, ns = 0, rcode = 0;
    for (char *c = name; *c; c++)
        *c = (char)tolower((unsigned char)*c);
#define ADD(...) do { struct rr r_ = {__VA_ARGS__}; at = put_rr(b, at, &r_); an++; } while (0)
    if (!strcmp(name, "a.opos.test")) {
        if (qtype == DNS_TYPE_A)
            ADD("a.opos.test", DNS_TYPE_A, 300, "192.0.2.10");
    } else if (!strcmp(name, "multi.opos.test")) {
        if (qtype == DNS_TYPE_A) {
            ADD("multi.opos.test", DNS_TYPE_A, 200, "192.0.2.11");
            ADD("multi.opos.test", DNS_TYPE_A, 100, "192.0.2.12");
        }
    } else if (!strcmp(name, "six.opos.test")) {
        if (qtype == DNS_TYPE_AAAA)
            ADD("six.opos.test", DNS_TYPE_AAAA, 300, "2001:db8::6");
    } else if (!strcmp(name, "alias.opos.test")) {
        ADD("alias.opos.test", DNS_TYPE_CNAME, 400, "web.opos.test");
        if (qtype == DNS_TYPE_A)
            ADD("web.opos.test", DNS_TYPE_A, 50, "192.0.2.20");
    } else if (!strcmp(name, "mx.opos.test")) {
        if (qtype == DNS_TYPE_MX)
            ADD("mx.opos.test", DNS_TYPE_MX, 300, "10 mail.opos.test");
    } else if (!strcmp(name, "txt.opos.test")) {
        if (qtype == DNS_TYPE_TEXT)
            ADD("txt.opos.test", DNS_TYPE_TEXT, 300, "hello|world");
    } else if (!strcmp(name, "txt1.opos.test")) {
        if (qtype == DNS_TYPE_TEXT)
            ADD("txt1.opos.test", DNS_TYPE_TEXT, 300, "one");
    } else if (!strcmp(name, "txt3.opos.test")) {
        if (qtype == DNS_TYPE_TEXT) {
            ADD("txt3.opos.test", DNS_TYPE_TEXT, 300, "a|bb|");
            ADD("txt3.opos.test", DNS_TYPE_TEXT, 300, "second");
        }
    } else if (!strcmp(name, "10.2.0.192.in-addr.arpa")) {
        if (qtype == DNS_TYPE_PTR)
            ADD("10.2.0.192.in-addr.arpa", DNS_TYPE_PTR, 300, "a.opos.test");
    } else if (!strcmp(name, "big.opos.test")) {
        if (!over_tcp) {
            b[2] |= 0x02;
        } else {
            for (int k = 0; k < 40; k++) {
                char a[32];
                sprintf(a, "10.0.1.%d", k);
                ADD("big.opos.test", DNS_TYPE_A, 300, a);
            }
        }
    } else if (!strcmp(name, "fail.opos.test")) {
        rcode = 2;
    } else if (!strcmp(name, "refused.opos.test")) {
        rcode = 5;
    } else if (!strcmp(name, "empty.opos.test")) {
        at = put_rr(b, at, &SOA);
        ns++;
    } else {
        rcode = 3;
        at = put_rr(b, at, &SOA);
        ns++;
    }
    b[3] |= (unsigned char)rcode;
    b[6] = (unsigned char)(an >> 8);
    b[7] = (unsigned char)an;
    b[8] = (unsigned char)(ns >> 8);
    b[9] = (unsigned char)ns;
    return at;
}

static DWORD WINAPI udp_server(LPVOID unused)
{
    (void)unused;
    unsigned char q[1500], b[4096];
    for (;;) {
        struct sockaddr_in from;
        int fl = sizeof from;
        int n = recvfrom(udp, (char *)q, sizeof q, 0, (struct sockaddr *)&from, &fl);
        if (n < 0) {
            if (WSAGetLastError() == WSAECONNRESET)
                continue;
            return 0;
        }
        if (n < 17)
            continue;
        InterlockedIncrement(&udp_queries);
        int len = answer(q, n, b, 0);
        sendto(udp, (const char *)b, len, 0, (struct sockaddr *)&from, fl);
    }
}

static DWORD WINAPI tcp_server(LPVOID unused)
{
    (void)unused;
    unsigned char q[1500], b[4096];
    for (;;) {
        SOCKET c = accept(tcp, NULL, NULL);
        if (c == INVALID_SOCKET)
            return 0;
        int got = 0, want = -1;
        while (want < 0 || got < want + 2) {
            int n = recv(c, (char *)q + got, sizeof q - got, 0);
            if (n <= 0)
                break;
            got += n;
            if (got >= 2)
                want = (q[0] << 8) | q[1];
        }
        if (want > 0 && got >= want + 2) {
            InterlockedIncrement(&tcp_queries);
            int len = answer(q + 2, want, b + 2, 1);
            b[0] = (unsigned char)(len >> 8);
            b[1] = (unsigned char)len;
            send(c, (const char *)b, len + 2, 0);
        }
        /* The client closes first (RFC 7766 6.2.1), so no connection of
           port 53 is left in TIME_WAIT for the next run's listener. */
        DWORD ms = 2000;
        setsockopt(c, SOL_SOCKET, SO_RCVTIMEO, (const char *)&ms, sizeof ms);
        while (recv(c, (char *)q, sizeof q, 0) > 0)
            ;
        closesocket(c);
    }
}

static void print_name_a(const char *s)
{
    printf("%s", s ? s : "(null)");
}

/* One record list (ANSI or UTF-8 strings; wide if `wide`). */
static void show(PDNS_RECORD r, int wide)
{
    for (; r; r = r->pNext) {
        printf("  section %lu charset %lu type %u len %u ttl %lu name ", r->Flags.S.Section, r->Flags.S.CharSet, r->wType, r->wDataLength, r->dwTtl);
        if (wide)
            printf("%ls", (const wchar_t *)r->pName);
        else
            print_name_a(r->pName);
        printf(": ");
        switch (r->wType) {
        case DNS_TYPE_A: {
            IN_ADDR a;
            a.s_addr = r->Data.A.IpAddress;
            char t[32];
            inet_ntop(AF_INET, &a, t, sizeof t);
            printf("%s", t);
            break;
        }
        case DNS_TYPE_AAAA: {
            char t[64];
            inet_ntop(AF_INET6, &r->Data.AAAA.Ip6Address, t, sizeof t);
            printf("%s", t);
            break;
        }
        case DNS_TYPE_CNAME:
        case DNS_TYPE_PTR:
        case DNS_TYPE_NS:
            if (wide)
                printf("%ls", (const wchar_t *)r->Data.PTR.pNameHost);
            else
                print_name_a(r->Data.PTR.pNameHost);
            break;
        case DNS_TYPE_MX:
            printf("%u ", r->Data.MX.wPreference);
            if (wide)
                printf("%ls", (const wchar_t *)r->Data.MX.pNameExchange);
            else
                print_name_a(r->Data.MX.pNameExchange);
            break;
        case DNS_TYPE_TEXT:
            printf("%lu strings:", r->Data.TXT.dwStringCount);
            for (DWORD k = 0; k < r->Data.TXT.dwStringCount; k++) {
                if (wide)
                    printf(" [%ls]", (const wchar_t *)r->Data.TXT.pStringArray[k]);
                else
                    printf(" [%s]", r->Data.TXT.pStringArray[k]);
            }
            break;
        case DNS_TYPE_SOA:
            if (wide)
                printf("%ls %ls", (const wchar_t *)r->Data.SOA.pNamePrimaryServer, (const wchar_t *)r->Data.SOA.pNameAdministrator);
            else
                printf("%s %s", r->Data.SOA.pNamePrimaryServer, r->Data.SOA.pNameAdministrator);
            printf(" %lu %lu %lu %lu %lu", r->Data.SOA.dwSerialNo, r->Data.SOA.dwRefresh, r->Data.SOA.dwRetry, r->Data.SOA.dwExpire, r->Data.SOA.dwDefaultTtl);
            break;
        default:
            printf("?");
        }
        printf("\n");
    }
}

static char servers_buf[sizeof(IP4_ARRAY)];
static PIP4_ARRAY servers = (PIP4_ARRAY)servers_buf;

static void query_a(const char *name, WORD type, DWORD options)
{
    PDNS_RECORD r = NULL;
    DNS_STATUS st = DnsQuery_A(name, type, options, servers, &r, NULL);
    printf("DnsQuery_A(%s, %u, %#lx) = %ld\n", name ? name : "NULL", type, options, st);
    show(r, 0);
    if (r)
        DnsRecordListFree(r, DnsFreeRecordList);
}

static void query_utf8(const char *name, WORD type)
{
    PDNS_RECORD r = NULL;
    DNS_STATUS st = DnsQuery_UTF8(name, type, DNS_QUERY_BYPASS_CACHE, servers, &r, NULL);
    printf("DnsQuery_UTF8(%s, %u) = %ld\n", name, type, st);
    show(r, 0);
    if (r)
        DnsFree(r, DnsFreeRecordList);
}

static void query_w(const wchar_t *name, WORD type)
{
    PDNS_RECORD r = NULL;
    DNS_STATUS st = DnsQuery_W(name, type, DNS_QUERY_BYPASS_CACHE, servers, &r, NULL);
    printf("DnsQuery_W(%ls, %u) = %ld\n", name, type, st);
    show(r, 1);
    if (r)
        DnsRecordListFree(r, DnsFreeRecordList);
}

/* No server list: what Windows answers itself. */
static void local_a(const char *name, WORD type)
{
    PDNS_RECORD r = NULL;
    DNS_STATUS st = DnsQuery_A(name, type, DNS_QUERY_STANDARD, NULL, &r, NULL);
    printf("local DnsQuery_A(%s, %u) = %ld\n", name, type, st);
    show(r, 0);
    if (r)
        DnsRecordListFree(r, DnsFreeRecordList);
}

/* The same for what depends on the machine (its name, its addresses):
   only the status, and the records' sections and types. */
static void local_quiet(const char *name, WORD type)
{
    PDNS_RECORD r = NULL;
    DNS_STATUS st = DnsQuery_A(name, type, DNS_QUERY_STANDARD, NULL, &r, NULL);
    printf("local DnsQuery_A(%s, %u) = %ld:", name, type, st);
    for (PDNS_RECORD x = r; x; x = x->pNext)
        printf(" (section %lu type %u)", x->Flags.S.Section, x->wType);
    printf("\n");
    if (r)
        DnsRecordListFree(r, DnsFreeRecordList);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WSADATA w;
    WSAStartup(MAKEWORD(2, 2), &w);
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_port = htons(53);
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    udp = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    tcp = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (bind(udp, (struct sockaddr *)&a, sizeof a) != 0 || bind(tcp, (struct sockaddr *)&a, sizeof a) != 0 || listen(tcp, 5) != 0) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: port 53 of 127.0.0.1 is taken (error %d)\n", WSAGetLastError());
        return 0;
    }
    CreateThread(NULL, 0, udp_server, NULL, 0, NULL);
    CreateThread(NULL, 0, tcp_server, NULL, 0, NULL);
    servers->AddrCount = 1;
    servers->AddrArray[0] = htonl(INADDR_LOOPBACK);

    query_a("a.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    query_a("A.Opos.Test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    query_a("a.opos.test.", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    query_a("multi.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    query_a("six.opos.test", DNS_TYPE_AAAA, DNS_QUERY_BYPASS_CACHE);
    query_a("alias.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    query_a("alias.opos.test", DNS_TYPE_CNAME, DNS_QUERY_BYPASS_CACHE);
    query_a("alias.opos.test", DNS_TYPE_AAAA, DNS_QUERY_BYPASS_CACHE);
    query_a("mx.opos.test", DNS_TYPE_MX, DNS_QUERY_BYPASS_CACHE);
    query_a("txt.opos.test", DNS_TYPE_TEXT, DNS_QUERY_BYPASS_CACHE);
    query_a("10.2.0.192.in-addr.arpa", DNS_TYPE_PTR, DNS_QUERY_BYPASS_CACHE);
    query_a("missing.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    query_a("empty.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    query_a("fail.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    query_a("refused.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    LONG tcp_before = tcp_queries;
    query_a("big.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    printf("big: %ld query over TCP\n", tcp_queries - tcp_before);
    query_a("big.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE | DNS_QUERY_ACCEPT_TRUNCATED_RESPONSE);
    query_utf8("alias.opos.test", DNS_TYPE_A);
    query_w(L"alias.opos.test", DNS_TYPE_A);
    query_w(L"txt.opos.test", DNS_TYPE_TEXT);
    query_a("txt1.opos.test", DNS_TYPE_TEXT, DNS_QUERY_BYPASS_CACHE);
    query_a("txt3.opos.test", DNS_TYPE_TEXT, DNS_QUERY_BYPASS_CACHE);
    query_utf8("txt1.opos.test", DNS_TYPE_TEXT);
    query_utf8("txt3.opos.test", DNS_TYPE_TEXT);
    query_w(L"txt1.opos.test", DNS_TYPE_TEXT);
    query_w(L"txt3.opos.test", DNS_TYPE_TEXT);
    query_w(L"mx.opos.test", DNS_TYPE_MX);
    query_w(L"six.opos.test", DNS_TYPE_AAAA);
    query_a("a.opos.test", DNS_TYPE_AAAA, DNS_QUERY_BYPASS_CACHE);
    query_a("a.opos.test", DNS_TYPE_MX, DNS_QUERY_BYPASS_CACHE);
    query_w(L"empty.opos.test", DNS_TYPE_A);

    /* Arguments. */
    PDNS_RECORD r = NULL;
    DNS_STATUS st = DnsQuery_A("a.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE, servers, NULL, NULL);
    printf("no result pointer: %ld\n", st);
    query_a(NULL, DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    query_a("a..opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    query_a("xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx.opos.test", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE);
    (void)r;

    /* What Windows answers without a server. */
    local_a("localhost", DNS_TYPE_A);
    local_a("localhost", DNS_TYPE_AAAA);
    local_a("LOCALHOST.", DNS_TYPE_A);
    local_a("127.0.0.1", DNS_TYPE_A);
    local_a("192.0.2.33", DNS_TYPE_A);
    local_a("::1", DNS_TYPE_AAAA);
    local_a("2001:db8::33", DNS_TYPE_AAAA);
    local_a("192.0.2.33", DNS_TYPE_AAAA);
    local_quiet("1.0.0.127.in-addr.arpa", DNS_TYPE_PTR);
    {
        /* The empty name is the computer's own: its addresses. */
        PDNS_RECORD x = NULL;
        DNS_STATUS e = DnsQuery_A("", DNS_TYPE_A, DNS_QUERY_BYPASS_CACHE, NULL, &x, NULL);
        printf("DnsQuery_A(\"\") = %ld, %s\n", e, x && x->wType == DNS_TYPE_A && x->Flags.S.Section == 0 ? "the computer's addresses" : "something else");
        if (x)
            DnsRecordListFree(x, DnsFreeRecordList);
    }

    printf("queries over UDP: %s\n", udp_queries > 0 ? "some" : "none");
    closesocket(udp);
    closesocket(tcp);
    WSACleanup();
    return 0;
}
