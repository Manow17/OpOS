/* iphlpapi's interface table and interface names, for what does not
   depend on the host's adapters: the loopback interface's row in
   GetIfTable2 and from GetIfEntry2 (by index, by LUID, both, neither,
   unknown ones), and the conversions between LUIDs, indexes, names,
   GUIDs and aliases, with their buffer rules and errors, and
   if_nametoindex and if_indextoname. */
// libs: iphlpapi ws2_32
#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>
#include <netioapi.h>
#include <stdio.h>
#include <string.h>

static void show_row(const MIB_IF_ROW2 *r)
{
    printf("  Index %lu Luid %#llx Type %lu Alias '%ls' Description '%ls'\n", r->InterfaceIndex, r->InterfaceLuid.Value, r->Type, r->Alias, r->Description);
    printf("  PhysicalAddressLength %lu Mtu %lu TunnelType %d MediaType %d PhysicalMediumType %d AccessType %d DirectionType %d\n", r->PhysicalAddressLength,
           r->Mtu, r->TunnelType, r->MediaType, r->PhysicalMediumType, r->AccessType, r->DirectionType);
    printf("  flags %d %d %d %d %d %d %d %d OperStatus %d AdminStatus %d MediaConnectState %d ConnectionType %d speeds %llu/%llu\n",
           r->InterfaceAndOperStatusFlags.HardwareInterface, r->InterfaceAndOperStatusFlags.FilterInterface,
           r->InterfaceAndOperStatusFlags.ConnectorPresent, r->InterfaceAndOperStatusFlags.NotAuthenticated,
           r->InterfaceAndOperStatusFlags.NotMediaConnected, r->InterfaceAndOperStatusFlags.Paused, r->InterfaceAndOperStatusFlags.LowPower,
           r->InterfaceAndOperStatusFlags.EndPointInterface, r->OperStatus, r->AdminStatus, r->MediaConnectState, r->ConnectionType,
           r->TransmitLinkSpeed, r->ReceiveLinkSpeed);
}

static void entry(const char *what, NET_IFINDEX index, ULONG64 luid)
{
    MIB_IF_ROW2 r;
    memset(&r, 0, sizeof r);
    r.InterfaceIndex = index;
    r.InterfaceLuid.Value = luid;
    DWORD e = GetIfEntry2(&r);
    printf("GetIfEntry2(%s): %lu", what, e);
    if (e == 0)
        printf(", index %lu type %lu alias '%ls'", r.InterfaceIndex, r.Type, r.Alias);
    printf("\n");
}

static void name_of(const char *what, ULONG64 v, SIZE_T len)
{
    NET_LUID luid;
    luid.Value = v;
    WCHAR name[64];
    for (int i = 0; i < 64; i++)
        name[i] = L'#';
    name[63] = 0;
    DWORD e = ConvertInterfaceLuidToNameW(&luid, name, len);
    printf("ConvertInterfaceLuidToNameW(%s, %u): %lu '%ls'\n", what, (unsigned)len, e, len ? name : L"");
    char a[64];
    memset(a, '#', 64);
    a[63] = 0;
    e = ConvertInterfaceLuidToNameA(&luid, a, len);
    printf("ConvertInterfaceLuidToNameA(%s, %u): %lu '%s'\n", what, (unsigned)len, e, len ? a : "");
}

static void luid_of(const WCHAR *name)
{
    NET_LUID luid;
    luid.Value = 0x1234;
    DWORD e = ConvertInterfaceNameToLuidW(name, &luid);
    printf("ConvertInterfaceNameToLuidW('%ls'): %lu luid %#llx\n", name, e, luid.Value);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);

    printf("== GetIfTable2\n");
    MIB_IF_TABLE2 *t = NULL;
    DWORD e = GetIfTable2(&t);
    printf("GetIfTable2: %lu\n", e);
    ULONG64 lo = 0;
    for (ULONG i = 0; t && i < t->NumEntries; i++)
        if (t->Table[i].Type == IF_TYPE_SOFTWARE_LOOPBACK) {
            show_row(&t->Table[i]);
            lo = t->Table[i].InterfaceLuid.Value;
        }
    FreeMibTable(t);
    t = NULL;
    e = GetIfTable2Ex(MibIfTableNormal, &t);
    printf("GetIfTable2Ex(normal): %lu, has rows: %s\n", e, t && t->NumEntries ? "yes" : "no");
    FreeMibTable(t);
    t = NULL;
    e = GetIfTable2Ex(MibIfTableRaw, &t);
    printf("GetIfTable2Ex(raw): %lu\n", e);
    FreeMibTable(t);
    t = NULL;
    e = GetIfTable2Ex((MIB_IF_TABLE_LEVEL)7, &t);
    printf("GetIfTable2Ex(7): %lu\n", e);

    printf("== GetIfEntry2\n");
    e = GetIfEntry2(NULL);
    printf("GetIfEntry2(NULL): %lu\n", e);
    entry("zeroed", 0, 0);
    entry("index 1", 1, 0);
    entry("index 999999", 999999, 0);
    entry("loopback's LUID, index 5", 5, lo);
    entry("unknown LUID", 0, 0x0006000063000000ull);
    {
        MIB_IF_ROW2 r;
        memset(&r, 0, sizeof r);
        r.InterfaceIndex = 1;
        /* Through GetProcAddress: MinGW's headers do not declare it. */
        typedef DWORD(WINAPI * entry2ex)(int, MIB_IF_ROW2 *);
        entry2ex f = (entry2ex)(void *)GetProcAddress(GetModuleHandleA("iphlpapi.dll"), "GetIfEntry2Ex");
        e = f ? f(0, &r) : 127;
        printf("GetIfEntry2Ex(normal, index 1): %lu\n", e);
        show_row(&r);
    }

    printf("== indexes and LUIDs\n");
    NET_LUID luid;
    luid.Value = 0x1234;
    e = ConvertInterfaceIndexToLuid(1, &luid);
    printf("ConvertInterfaceIndexToLuid(1): %lu luid %#llx (the loopback row's: %s)\n", e, luid.Value, luid.Value == lo ? "yes" : "no");
    luid.Value = 0x1234;
    e = ConvertInterfaceIndexToLuid(0, &luid);
    printf("ConvertInterfaceIndexToLuid(0): %lu luid %#llx\n", e, luid.Value);
    luid.Value = 0x1234;
    e = ConvertInterfaceIndexToLuid(999999, &luid);
    printf("ConvertInterfaceIndexToLuid(999999): %lu luid %#llx\n", e, luid.Value);
    e = ConvertInterfaceIndexToLuid(1, NULL);
    printf("ConvertInterfaceIndexToLuid(1, NULL): %lu\n", e);
    NET_IFINDEX index = 77;
    luid.Value = lo;
    e = ConvertInterfaceLuidToIndex(&luid, &index);
    printf("ConvertInterfaceLuidToIndex(loopback): %lu index %lu\n", e, index);
    index = 77;
    luid.Value = 0x0006000063000000ull;
    e = ConvertInterfaceLuidToIndex(&luid, &index);
    printf("ConvertInterfaceLuidToIndex(unknown): %lu index %lu\n", e, index);
    e = ConvertInterfaceLuidToIndex(NULL, &index);
    printf("ConvertInterfaceLuidToIndex(NULL): %lu\n", e);

    printf("== names\n");
    name_of("loopback", lo, 64);
    name_of("loopback", lo, 5);
    name_of("loopback", lo, 10);
    name_of("loopback", lo, 11);
    name_of("loopback", lo, 0);
    name_of("loopback 1", 0x0018000001000000ull, 64);
    name_of("ethernet 32768", 0x0006008000000000ull, 64);
    name_of("ethernet 99999", 0x000601869f000000ull, 64);
    name_of("tunnel 5", 0x0083000005000000ull, 64);
    name_of("type 39321", 0x9999000000000000ull, 64);
    name_of("other 3", 0x0001000003000000ull, 64);
    name_of("wireless 2", 0x0047000002000000ull, 64);
    name_of("ppp 4", 0x0017000004000000ull, 64);
    e = ConvertInterfaceLuidToNameW(NULL, NULL, 10);
    printf("ConvertInterfaceLuidToNameW(NULL): %lu\n", e);
    luid_of(L"loopback_0");
    luid_of(L"LOOPBACK_0");
    luid_of(L"loopback_7");
    luid_of(L"ethernet_99999");
    luid_of(L"iftype24_0");
    luid_of(L"other_3");
    luid_of(L"tunnel_12");
    luid_of(L"loopback_");
    luid_of(L"loopback_0x");
    luid_of(L"nonsense");
    luid_of(L"");
    {
        NET_LUID l;
        l.Value = 0x1234;
        e = ConvertInterfaceNameToLuidA("ethernet_4", &l);
        printf("ConvertInterfaceNameToLuidA('ethernet_4'): %lu luid %#llx\n", e, l.Value);
        e = ConvertInterfaceNameToLuidW(NULL, &l);
        printf("ConvertInterfaceNameToLuidW(NULL): %lu\n", e);
        e = ConvertInterfaceAliasToLuid(NULL, &l);
        printf("ConvertInterfaceAliasToLuid(NULL): %lu\n", e);
        e = ConvertInterfaceAliasToLuid(L"loop", NULL);
        printf("ConvertInterfaceAliasToLuid(, NULL): %lu\n", e);
    }

    printf("== GUIDs and aliases\n");
    GUID g;
    memset(&g, 0, sizeof g);
    luid.Value = lo;
    e = ConvertInterfaceLuidToGuid(&luid, &g);
    GUID zero;
    memset(&zero, 0, sizeof zero);
    printf("ConvertInterfaceLuidToGuid(loopback): %lu, a GUID: %s\n", e, memcmp(&g, &zero, sizeof g) ? "yes" : "no");
    NET_LUID back;
    back.Value = 0x1234;
    e = ConvertInterfaceGuidToLuid(&g, &back);
    printf("ConvertInterfaceGuidToLuid(that GUID): %lu, the loopback LUID: %s\n", e, back.Value == lo ? "yes" : "no");
    back.Value = 0x1234;
    e = ConvertInterfaceGuidToLuid(&zero, &back);
    printf("ConvertInterfaceGuidToLuid(zero): %lu luid %#llx\n", e, back.Value);
    luid.Value = 0x0006000063000000ull;
    e = ConvertInterfaceLuidToGuid(&luid, &g);
    printf("ConvertInterfaceLuidToGuid(unknown): %lu\n", e);
    WCHAR alias[64];
    luid.Value = lo;
    size_t lens[] = {64, 5, 27, 28};
    for (int i = 0; i < 4; i++) {
        for (int j = 0; j < 64; j++)
            alias[j] = L'#';
        alias[63] = 0;
        e = ConvertInterfaceLuidToAlias(&luid, alias, lens[i]);
        printf("ConvertInterfaceLuidToAlias(loopback, %u): %lu '%ls'\n", (unsigned)lens[i], e, e ? L"" : alias);
    }
    /* An alias names the first interface whose alias begins with it. */
    const WCHAR *aliases[] = {L"Loopback Pseudo-Interface 1", L"LOOPBACK pseudo-interface 1", L"Loopback", L"loop",
                              L"Loopback Pseudo-Interface 12", L"Loopback Pseudo-Interface 1 ", L"loopback_0", L"Software Loopback Interface 1"};
    for (int i = 0; i < 8; i++) {
        back.Value = 0x1234;
        e = ConvertInterfaceAliasToLuid(aliases[i], &back);
        printf("ConvertInterfaceAliasToLuid('%ls'): %lu, %s\n", aliases[i], e, back.Value == lo ? "the loopback LUID" : back.Value ? "another" : "0");
    }

    printf("== if_nametoindex, if_indextoname\n");
    const char *names[] = {"loopback_0", "Loopback Pseudo-Interface 1", "nonsense", ""};
    for (int i = 0; i < 4; i++) {
        SetLastError(55);
        NET_IFINDEX x = if_nametoindex(names[i]);
        DWORD le = GetLastError();
        printf("if_nametoindex('%s'): %lu, error %lu\n", names[i], x, le);
    }
    char buf[IF_NAMESIZE + 8];
    NET_IFINDEX idx[] = {1, 0, 999999};
    for (int i = 0; i < 3; i++) {
        memset(buf, '#', sizeof buf);
        SetLastError(55);
        char *p = if_indextoname(idx[i], buf);
        DWORD le = GetLastError();
        printf("if_indextoname(%lu): %s '%s', error %lu\n", idx[i], p == buf ? "the buffer" : p ? "another" : "NULL", p ? p : "", le);
    }
    return 0;
}
