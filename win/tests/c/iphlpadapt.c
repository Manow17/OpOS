/* iphlpapi's adapter calls, for what does not depend on the host's
   adapters: GetAdaptersAddresses's errors and buffer-size rule, the
   loopback interface's entry (its fields, addresses, DNS servers and
   prefixes; the families and the flags that leave parts out), the record
   sizes of every entry; GetAdaptersInfo's and GetNetworkParams's errors
   and size rules, that GetAdaptersInfo leaves the loopback interface out,
   and that GetNetworkParams's host name is gethostname's. */
// libs: iphlpapi ws2_32
#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char *text(const SOCKADDR *sa)
{
    static char b[4][80];
    static int k;
    char *o = b[k++ & 3];
    if (!sa)
        return "(none)";
    if (sa->sa_family == AF_INET)
        inet_ntop(AF_INET, &((const SOCKADDR_IN *)sa)->sin_addr, o, 80);
    else if (sa->sa_family == AF_INET6) {
        inet_ntop(AF_INET6, &((const SOCKADDR_IN6 *)sa)->sin6_addr, o, 80);
        sprintf(o + strlen(o), "%%%lu", ((const SOCKADDR_IN6 *)sa)->sin6_scope_id);
    } else
        sprintf(o, "family %d", sa->sa_family);
    return o;
}

static IP_ADAPTER_ADDRESSES *gaa(ULONG family, ULONG flags)
{
    ULONG size = 0;
    ULONG r = GetAdaptersAddresses(family, flags, NULL, NULL, &size);
    if (r != ERROR_BUFFER_OVERFLOW) {
        printf("GetAdaptersAddresses(%lu, %#lx) sizing: %lu\n", family, flags, r);
        return NULL;
    }
    IP_ADAPTER_ADDRESSES *a = malloc(size);
    ULONG had = size;
    r = GetAdaptersAddresses(family, flags, NULL, a, &size);
    if (r) {
        printf("GetAdaptersAddresses(%lu, %#lx): %lu\n", family, flags, r);
        free(a);
        return NULL;
    }
    if (size != had)
        printf("GetAdaptersAddresses changed the size on success\n");
    return a;
}

static IP_ADAPTER_ADDRESSES *loopback(IP_ADAPTER_ADDRESSES *list)
{
    for (IP_ADAPTER_ADDRESSES *a = list; a; a = a->Next)
        if (a->IfType == IF_TYPE_SOFTWARE_LOOPBACK)
            return a;
    return NULL;
}

static void show_loopback(ULONG family, ULONG flags)
{
    printf("== loopback, family %lu, flags %#lx\n", family, flags);
    IP_ADAPTER_ADDRESSES *list = gaa(family, flags);
    IP_ADAPTER_ADDRESSES *a = loopback(list);
    if (!a) {
        printf("no loopback entry\n");
        free(list);
        return;
    }
    int lengths = 1;
    for (IP_ADAPTER_ADDRESSES *x = list; x; x = x->Next) {
        lengths &= x->Length == sizeof(IP_ADAPTER_ADDRESSES);
        for (IP_ADAPTER_UNICAST_ADDRESS *u = x->FirstUnicastAddress; u; u = u->Next)
            lengths &= u->Length == sizeof(IP_ADAPTER_UNICAST_ADDRESS);
    }
    printf("every entry and address of the expected length: %s\n", lengths ? "yes" : "no");
    printf("Length %lu IfIndex %lu, AdapterName a GUID: %s\n", a->Length, a->IfIndex,
           strlen(a->AdapterName) == 38 && a->AdapterName[0] == '{' && a->AdapterName[37] == '}' ? "yes" : "no");
    printf("DnsSuffix '%ls' Description '%ls' FriendlyName '%ls'\n", a->DnsSuffix, a->Description, a->FriendlyName);
    printf("PhysicalAddressLength %lu Flags %#lx Mtu %lu IfType %lu OperStatus %d Ipv6IfIndex %lu\n", a->PhysicalAddressLength, a->Flags, a->Mtu,
           a->IfType, a->OperStatus, a->Ipv6IfIndex);
    printf("ZoneIndices");
    for (int i = 0; i < 16; i++)
        printf(" %lu", a->ZoneIndices[i]);
    printf("\n");
    printf("speeds %llu/%llu Luid %#llx metrics %lu/%lu ConnectionType %d TunnelType %d\n", a->TransmitLinkSpeed, a->ReceiveLinkSpeed, a->Luid.Value,
           a->Ipv4Metric, a->Ipv6Metric, a->ConnectionType, a->TunnelType);
    printf("Dhcpv4Server %s Dhcpv6Server %s\n", a->Dhcpv4Server.lpSockaddr ? text(a->Dhcpv4Server.lpSockaddr) : "(none)",
           a->Dhcpv6Server.lpSockaddr ? text(a->Dhcpv6Server.lpSockaddr) : "(none)");
    for (IP_ADAPTER_UNICAST_ADDRESS *u = a->FirstUnicastAddress; u; u = u->Next)
        printf("  unicast %s (sockaddr %d) flags %#lx origins %d/%d dad %d valid %#lx preferred %#lx prefix %u\n", text(u->Address.lpSockaddr),
               u->Address.iSockaddrLength, u->Flags, u->PrefixOrigin, u->SuffixOrigin, u->DadState, u->ValidLifetime, u->PreferredLifetime,
               u->OnLinkPrefixLength);
    for (IP_ADAPTER_ANYCAST_ADDRESS *u = a->FirstAnycastAddress; u; u = u->Next)
        printf("  anycast %s\n", text(u->Address.lpSockaddr));
    for (IP_ADAPTER_DNS_SERVER_ADDRESS *u = a->FirstDnsServerAddress; u; u = u->Next)
        printf("  DNS server %s (length %lu)\n", text(u->Address.lpSockaddr), u->Length);
    for (IP_ADAPTER_PREFIX *u = a->FirstPrefix; u; u = u->Next)
        printf("  prefix %s/%lu (length %lu)\n", text(u->Address.lpSockaddr), u->PrefixLength, u->Length);
    for (IP_ADAPTER_GATEWAY_ADDRESS *u = a->FirstGatewayAddress; u; u = u->Next)
        printf("  gateway %s\n", text(u->Address.lpSockaddr));
    for (IP_ADAPTER_WINS_SERVER_ADDRESS *u = a->FirstWinsServerAddress; u; u = u->Next)
        printf("  WINS server %s\n", text(u->Address.lpSockaddr));
    free(list);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WSADATA wsa;
    WSAStartup(MAKEWORD(2, 2), &wsa);

    printf("== GetAdaptersAddresses's errors\n");
    ULONG size = 0, r;
    r = GetAdaptersAddresses(AF_UNSPEC, 0, NULL, NULL, NULL);
    printf("no size: %lu\n", r);
    size = 1234;
    r = GetAdaptersAddresses(99, 0, NULL, NULL, &size);
    printf("family 99: %lu, size %lu\n", r, size);
    size = 0;
    r = GetAdaptersAddresses(AF_UNSPEC, 0, NULL, NULL, &size);
    printf("no buffer: %lu, size given: %s\n", r, size > sizeof(IP_ADAPTER_ADDRESSES) ? "yes" : "no");
    ULONG need = size;
    char tiny[16];
    size = sizeof tiny;
    r = GetAdaptersAddresses(AF_UNSPEC, 0, NULL, (IP_ADAPTER_ADDRESSES *)tiny, &size);
    printf("16 bytes: %lu, same size asked: %s\n", r, size == need ? "yes" : "no");
    size = 0;
    r = GetAdaptersAddresses(AF_INET, 0, (void *)1, NULL, &size);
    printf("reserved not null: %lu\n", r);

    show_loopback(AF_UNSPEC, GAA_FLAG_INCLUDE_PREFIX | GAA_FLAG_INCLUDE_GATEWAYS);
    show_loopback(AF_INET, GAA_FLAG_INCLUDE_PREFIX);
    show_loopback(AF_INET6, GAA_FLAG_INCLUDE_PREFIX);
    show_loopback(AF_UNSPEC, GAA_FLAG_SKIP_UNICAST | GAA_FLAG_SKIP_DNS_SERVER | GAA_FLAG_SKIP_FRIENDLY_NAME | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST);

    printf("== GetAdaptersInfo\n");
    r = GetAdaptersInfo(NULL, NULL);
    printf("no size: %lu\n", r);
    size = 0;
    r = GetAdaptersInfo(NULL, &size);
    printf("no buffer: %lu, a whole number of entries: %s\n", r, size && size % sizeof(IP_ADAPTER_INFO) == 0 ? "yes" : "no");
    need = size;
    size = 10;
    r = GetAdaptersInfo((IP_ADAPTER_INFO *)tiny, &size);
    printf("10 bytes: %lu, same size asked: %s\n", r, size == need ? "yes" : "no");
    IP_ADAPTER_INFO *ai = malloc(need);
    size = need;
    r = GetAdaptersInfo(ai, &size);
    int loop = 0, n = 0;
    for (IP_ADAPTER_INFO *a = r ? NULL : ai; a; a = a->Next, n++)
        if (a->Type == MIB_IF_TYPE_LOOPBACK || !strcmp(a->IpAddressList.IpAddress.String, "127.0.0.1"))
            loop = 1;
    printf("filled: %lu, entries as sized: %s, loopback listed: %s\n", r, n * sizeof(IP_ADAPTER_INFO) == need ? "yes" : "no", loop ? "yes" : "no");
    free(ai);

    printf("== GetNetworkParams\n");
    r = GetNetworkParams(NULL, NULL);
    printf("no size: %lu\n", r);
    size = 0;
    r = GetNetworkParams(NULL, &size);
    printf("no buffer: %lu, FIXED_INFO and 48 bytes a server more: %s\n", r,
           size >= sizeof(FIXED_INFO) && (size - sizeof(FIXED_INFO)) % sizeof(IP_ADDR_STRING) == 0 ? "yes" : "no");
    need = size;
    FIXED_INFO short_one;
    size = sizeof short_one - 1;
    r = GetNetworkParams(&short_one, &size);
    printf("a byte short: %lu, same size asked: %s\n", r, size == need ? "yes" : "no");
    FIXED_INFO *fi = malloc(need);
    size = need;
    r = GetNetworkParams(fi, &size);
    char me[256] = "";
    gethostname(me, sizeof me);
    printf("filled: %lu, host name gethostname's: %s, ScopeId '%s', EnableRouting %u EnableProxy %u\n", r, !strcmp(fi->HostName, me) ? "yes" : "no",
           fi->ScopeId, fi->EnableRouting, fi->EnableProxy);
    free(fi);
    return 0;
}
