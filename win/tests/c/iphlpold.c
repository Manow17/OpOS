/* IP Helper's older questions, asked of the loopback interface and of what is
   not there. Nothing here changes the network. */
// libs: iphlpapi ws2_32
#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>
#include <netioapi.h>
#include <stdio.h>
#include <string.h>

static void entry(void)
{
    MIB_IFROW row;
    DWORD r, i, n = 0;
    memset(&row, 0x55, sizeof row);
    row.dwIndex = 1;
    r = GetIfEntry(&row);
    for (i = 0; i < sizeof row.wszName / 2 && row.wszName[i]; i++)
        n++;
    printf("entry 1: %lu, name %d, type %lu, mtu %lu, speed %lu, address of %lu, admin %lu, state %lu\n", r, n != 0, row.dwType, row.dwMtu, row.dwSpeed, row.dwPhysAddrLen,
           row.dwAdminStatus, row.dwOperStatus);
    printf("  description of %lu: %.*s, %d\n", row.dwDescrLen, (int)row.dwDescrLen, (char *)row.bDescr, row.bDescr[row.dwDescrLen ? row.dwDescrLen - 1 : 0]);
    row.dwIndex = 0;
    printf("entry 0: %lu\n", GetIfEntry(&row));
    row.dwIndex = 0x7FFF0000;
    printf("entry of none: %lu\n", GetIfEntry(&row));
    printf("no entry: %lu\n", GetIfEntry(NULL));
}

static void masks(void)
{
    static const ULONG lengths[] = {0, 1, 8, 23, 31, 32, 33, 255};
    ULONG mask, r;
    int i;
    for (i = 0; i < 8; i++) {
        mask = 0x55555555;
        r = ConvertLengthToIpv4Mask(lengths[i], &mask);
        printf("mask of %lu: %lu, %08lx\n", lengths[i], r, ntohl(mask));
    }
}

static void addresses(ADDRESS_FAMILY family)
{
    MIB_UNICASTIPADDRESS_TABLE *t = NULL;
    ULONG i, k, r = GetUnicastIpAddressTable(family, &t);
    printf("addresses of family %d: %lu, %d\n", family, r, t != NULL);
    if (r || !t)
        return;
    for (i = 0; i < t->NumEntries; i++) {
        MIB_UNICASTIPADDRESS_ROW *a = &t->Table[i];
        const BYTE *b = a->Address.si_family == AF_INET ? (BYTE *)&a->Address.Ipv4.sin_addr : (BYTE *)&a->Address.Ipv6.sin6_addr;
        if (a->InterfaceIndex != 1)
            continue;
        printf("  family %d, ", a->Address.si_family);
        for (k = 0; k < (a->Address.si_family == AF_INET ? 4u : 16u); k++)
            printf("%d.", b[k]);
        printf(" luid type %d, origins %d %d, lifetimes %lx %lx, prefix %d, skip %d, state %d, scope %lu\n", (int)a->InterfaceLuid.Info.IfType, a->PrefixOrigin, a->SuffixOrigin,
               a->ValidLifetime, a->PreferredLifetime, a->OnLinkPrefixLength, a->SkipAsSource, a->DadState, a->ScopeId.Value);
    }
    FreeMibTable(t);
}

static void changes(void)
{
    OVERLAPPED o = {0};
    HANDLE h = NULL;
    DWORD r, e;
    BOOL ok;
    o.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    r = NotifyAddrChange(&h, &o);
    printf("watching: %lu, a handle %d, told %lu\n", r, h != NULL, WaitForSingleObject(o.hEvent, 0));
    SetLastError(77);
    ok = CancelIPChangeNotify(&o);
    e = GetLastError();
    printf("cancelled: %d, %lu, told %lu\n", ok, ok ? 0 : e, WaitForSingleObject(o.hEvent, 2000));
    SetLastError(77);
    ok = CancelIPChangeNotify(&o);
    e = GetLastError();
    printf("again: %d, %lu\n", ok, e);
    SetLastError(77);
    ok = CancelIPChangeNotify(NULL);
    e = GetLastError();
    printf("nothing cancelled: %d, %lu\n", ok, e);
    CloseHandle(o.hEvent);
}

int main(void)
{
    MIB_TCPSTATS s;
    IP_ADAPTER_INDEX_MAP none;
    DWORD index = 77, r, n;

    entry();
    masks();
    addresses(AF_INET);
    addresses(AF_INET6);
    addresses(AF_UNSPEC);
    addresses(99);
    printf("no table: %lu\n", GetUnicastIpAddressTable(AF_INET, NULL));
    changes();

    r = GetBestInterface(htonl(INADDR_LOOPBACK), &index);
    printf("to oneself: %lu, by %lu\n", r, index);
    r = GetBestInterface(htonl(0x7F010203), &index);
    printf("to 127.1.2.3: %lu, by %lu\n", r, index);
    printf("to oneself, by nothing: %lu\n", GetBestInterface(htonl(INADDR_LOOPBACK), NULL));

    n = 0;
    r = GetInterfaceInfo(NULL, &n);
    printf("interfaces: %d\n", r == ERROR_INSUFFICIENT_BUFFER ? n >= sizeof(IP_INTERFACE_INFO) : r == ERROR_NO_DATA);
    printf("without a size: %lu\n", GetInterfaceInfo(NULL, NULL));

    memset(&none, 0, sizeof none);
    none.Index = 0x7FFF0000;
    printf("released: none %lu, nothing %lu\n", IpReleaseAddress(&none), IpReleaseAddress(NULL));
    printf("renewed: none %lu, nothing %lu\n", IpRenewAddress(&none), IpRenewAddress(NULL));

    r = GetTcpStatisticsEx(&s, AF_INET);
    printf("statistics: %lu, algorithm %lu\n", r, s.dwRtoAlgorithm);
    printf("of version 6: %lu, of none %lu, to nothing %lu\n", GetTcpStatisticsEx(&s, AF_INET6), GetTcpStatisticsEx(&s, 99), GetTcpStatisticsEx(NULL, AF_INET));

    printf("compartment %lu\n", (unsigned long)GetCurrentThreadCompartmentId());
    printf("set to 1: %lu\n", SetCurrentThreadCompartmentId(1));
    printf("set to 0: %lu\n", SetCurrentThreadCompartmentId(0));
    printf("compartment %lu\n", (unsigned long)GetCurrentThreadCompartmentId());
    printf("set to 7777: %lu\n", SetCurrentThreadCompartmentId(7777));
    return 0;
}
