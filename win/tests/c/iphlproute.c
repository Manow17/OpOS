/* iphlpapi's routes, for what does not depend on the host's adapters:
   GetIpForwardTable2's errors and the loopback interface's routes (in
   the table's order, for both families and each), and GetBestRoute2 for
   loopback destinations, with and without an interface or a source, and
   its errors. */
// libs: iphlpapi ws2_32
#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>
#include <netioapi.h>
#include <stdio.h>
#include <string.h>

static const char *text(const SOCKADDR_INET *a)
{
    static char b[4][80];
    static int k;
    char *o = b[k++ & 3];
    if (a->si_family == AF_INET)
        inet_ntop(AF_INET, &a->Ipv4.sin_addr, o, 80);
    else if (a->si_family == AF_INET6) {
        inet_ntop(AF_INET6, &a->Ipv6.sin6_addr, o, 80);
        sprintf(o + strlen(o), "%%%lu", a->Ipv6.sin6_scope_id);
    } else
        sprintf(o, "family %d", a->si_family);
    return o;
}

static void table(ADDRESS_FAMILY family)
{
    MIB_IPFORWARD_TABLE2 *t = NULL;
    DWORD e = GetIpForwardTable2(family, &t);
    printf("== GetIpForwardTable2(%d): %lu\n", family, e);
    int v4 = 1, v6 = 0;
    for (ULONG i = 0; t && i < t->NumEntries; i++) {
        MIB_IPFORWARD_ROW2 *r = &t->Table[i];
        /* IPv4 rows come before IPv6 rows. */
        if (r->DestinationPrefix.Prefix.si_family == AF_INET6)
            v6 = 1;
        else if (v6)
            v4 = 0;
        if (r->InterfaceIndex != 1)
            continue;
        printf("  %s/%u via %s metric %lu protocol %d loopback %d autoconfigure %d publish %d immortal %d origin %d site prefix %u valid %#lx preferred %#lx\n",
               text(&r->DestinationPrefix.Prefix), r->DestinationPrefix.PrefixLength, text(&r->NextHop), r->Metric, r->Protocol, r->Loopback,
               r->AutoconfigureAddress, r->Publish, r->Immortal, r->Origin, r->SitePrefixLength, r->ValidLifetime, r->PreferredLifetime);
    }
    printf("IPv4 rows first: %s\n", v4 ? "yes" : "no");
    FreeMibTable(t);
}

static void best(const char *what, const char *dst, NET_IFINDEX index, int use_luid, const char *src)
{
    SOCKADDR_INET d, s, *sp = NULL;
    memset(&d, 0, sizeof d);
    memset(&s, 0, sizeof s);
    if (strchr(dst, ':')) {
        d.si_family = AF_INET6;
        inet_pton(AF_INET6, dst, &d.Ipv6.sin6_addr);
    } else {
        d.si_family = AF_INET;
        inet_pton(AF_INET, dst, &d.Ipv4.sin_addr);
    }
    if (src) {
        if (strchr(src, ':')) {
            s.si_family = AF_INET6;
            inet_pton(AF_INET6, src, &s.Ipv6.sin6_addr);
        } else {
            s.si_family = AF_INET;
            inet_pton(AF_INET, src, &s.Ipv4.sin_addr);
        }
        sp = &s;
    }
    NET_LUID luid, *lp = NULL;
    if (use_luid) {
        ConvertInterfaceIndexToLuid(1, &luid);
        lp = &luid;
    }
    MIB_IPFORWARD_ROW2 r;
    SOCKADDR_INET from;
    memset(&r, 0xCC, sizeof r);
    memset(&from, 0xCC, sizeof from);
    DWORD e = GetBestRoute2(lp, index, sp, &d, 0, &r, &from);
    printf("GetBestRoute2(%s): %lu", what, e);
    if (e == 0)
        printf(", route %s/%u on %lu via %s metric %lu, source %s", text(&r.DestinationPrefix.Prefix), r.DestinationPrefix.PrefixLength, r.InterfaceIndex,
               text(&r.NextHop), r.Metric, text(&from));
    printf("\n");
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    DWORD e = GetIpForwardTable2(AF_UNSPEC, NULL);
    printf("GetIpForwardTable2(NULL): %lu\n", e);
    MIB_IPFORWARD_TABLE2 *t = NULL;
    e = GetIpForwardTable2(99, &t);
    printf("GetIpForwardTable2(99): %lu\n", e);
    table(AF_UNSPEC);
    table(AF_INET);
    table(AF_INET6);

    printf("== GetBestRoute2\n");
    best("127.0.0.1", "127.0.0.1", 0, 0, NULL);
    best("127.1.2.3", "127.1.2.3", 0, 0, NULL);
    best("::1", "::1", 0, 0, NULL);
    best("127.0.0.1 on interface 1", "127.0.0.1", 1, 0, NULL);
    best("127.0.0.1 on interface 999999", "127.0.0.1", 999999, 0, NULL);
    best("127.0.0.1 on the loopback LUID", "127.0.0.1", 0, 1, NULL);
    best("127.0.0.1 from 127.0.0.1", "127.0.0.1", 0, 0, "127.0.0.1");
    best("127.0.0.1 from 192.0.2.77", "127.0.0.1", 0, 0, "192.0.2.77");
    best("::1 from ::1", "::1", 0, 0, "::1");
    best("255.255.255.255 on interface 1", "255.255.255.255", 1, 0, NULL);
    {
        SOCKADDR_INET d;
        MIB_IPFORWARD_ROW2 r;
        SOCKADDR_INET from;
        memset(&d, 0, sizeof d);
        d.si_family = AF_INET;
        d.Ipv4.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
        e = GetBestRoute2(NULL, 0, NULL, NULL, 0, &r, &from);
        printf("GetBestRoute2(no destination): %lu\n", e);
        e = GetBestRoute2(NULL, 0, NULL, &d, 0, NULL, &from);
        printf("GetBestRoute2(no row): %lu\n", e);
        e = GetBestRoute2(NULL, 0, NULL, &d, 0, &r, NULL);
        printf("GetBestRoute2(no source): %lu\n", e);
        d.si_family = 99;
        e = GetBestRoute2(NULL, 0, NULL, &d, 0, &r, &from);
        printf("GetBestRoute2(family 99): %lu\n", e);
    }
    return 0;
}
