/* NtQuerySystemInformation (the classes OpOS answers, with Windows's sizes
   and length rules), NtFlushInstructionCache / FlushInstructionCache,
   FlushProcessWriteBuffers, and GetLogicalProcessorInformationEx's
   processor group (its layout and length rules). Only values that do not
   depend on the machine are printed. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef LONG(NTAPI *QuerySystem)(ULONG, PVOID, ULONG, PULONG);
static QuerySystem query;

static LONG ask(ULONG cls, void *buf, ULONG len, ULONG *ret)
{
    *ret = 0xDEAD;
    memset(buf, 0xCC, len);
    return query(cls, buf, len, ret);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    query = (QuerySystem)GetProcAddress(GetModuleHandleA("ntdll.dll"), "NtQuerySystemInformation");
    if (!query) {
        printf("no NtQuerySystemInformation\n");
        return 1;
    }
    unsigned char b[512];
    ULONG ret;
    LONG s;

    printf("== SystemBasicInformation (0)\n");
    s = ask(0, b, 64, &ret);
    printf("  64 bytes: %#lx, length %lu\n", (unsigned long)s, ret);
    if (s == 0) {
        ULONG timer, page, gran;
        ULONGLONG lo, hi, mask;
        memcpy(&timer, b + 4, 4);
        memcpy(&page, b + 8, 4);
        memcpy(&gran, b + 24, 4);
        memcpy(&lo, b + 32, 8);
        memcpy(&hi, b + 40, 8);
        memcpy(&mask, b + 48, 8);
        signed char cpus = (signed char)b[56];
        printf("  timer resolution %lu, page %lu, granularity %lu, user range %#llx-%#llx\n", timer, page, gran, lo, hi);
        printf("  processors > 0: %d, mask has that many bits: %d\n", cpus > 0, cpus > 0 && (cpus >= 64 ? mask == ~0ull : mask == (1ull << cpus) - 1));
        SYSTEM_INFO si;
        GetSystemInfo(&si);
        printf("  agrees with GetSystemInfo: %d\n", si.dwNumberOfProcessors == (DWORD)cpus && si.dwPageSize == page && si.dwAllocationGranularity == gran);
    }
    s = ask(0, b, 63, &ret);
    printf("  63 bytes: %#lx, length %lu\n", (unsigned long)s, ret);
    s = ask(0, b, 65, &ret);
    printf("  65 bytes: %#lx, length %lu\n", (unsigned long)s, ret);

    printf("== SystemProcessorInformation (1)\n");
    s = ask(1, b, 12, &ret);
    printf("  12 bytes: %#lx, length %lu", (unsigned long)s, ret);
    if (s == 0) {
        USHORT arch, maxp;
        memcpy(&arch, b, 2);
        memcpy(&maxp, b + 6, 2);
        printf(", architecture %u, maximum processors > 0: %d", arch, maxp > 0);
    }
    printf("\n");
    s = ask(1, b, 11, &ret);
    printf("  11 bytes: %#lx, length %lu\n", (unsigned long)s, ret);

    printf("== SystemTimeOfDayInformation (3)\n");
    s = ask(3, b, 48, &ret);
    printf("  48 bytes: %#lx, length %lu", (unsigned long)s, ret);
    if (s == 0) {
        LONGLONG boot, now;
        FILETIME ft;
        memcpy(&boot, b, 8);
        memcpy(&now, b + 8, 8);
        GetSystemTimeAsFileTime(&ft);
        LONGLONG mine = ((LONGLONG)ft.dwHighDateTime << 32) | ft.dwLowDateTime;
        printf(", booted before now %d, now within 10 s of GetSystemTimeAsFileTime %d", boot > 0 && boot < now, now - mine < 100000000 && mine - now < 100000000);
    }
    printf("\n");
    s = ask(3, b, 32, &ret);
    printf("  32 bytes: %#lx, length %lu\n", (unsigned long)s, ret);
    s = ask(3, b, 64, &ret);
    printf("  64 bytes: %#lx, length %lu\n", (unsigned long)s, ret);

    printf("== SystemKernelDebuggerInformation (35)\n");
    s = ask(35, b, 2, &ret);
    printf("  2 bytes: %#lx, length %lu, enabled %u, not present %u\n", (unsigned long)s, ret, b[0], b[1]);
    s = ask(35, b, 1, &ret);
    printf("  1 byte: %#lx, length %lu\n", (unsigned long)s, ret);

    s = ask(35, b, 3, &ret);
    printf("  3 bytes: %#lx, length %lu\n", (unsigned long)s, ret);

    printf("== classes that do not exist\n");
    s = ask(5000, b, 64, &ret);
    printf("  5000: %#lx, length %lu\n", (unsigned long)s, ret);
    s = ask(0x7FFFFFFF, b, 64, &ret);
    printf("  0x7FFFFFFF: %#lx, length %lu\n", (unsigned long)s, ret);

    printf("== flushes\n");
    SetLastError(0xDEAD);
    BOOL ok = FlushInstructionCache(GetCurrentProcess(), NULL, 0);
    DWORD e = GetLastError();
    printf("  FlushInstructionCache: %d, error %lu\n", ok, e);
    SetLastError(0xDEAD);
    ok = FlushInstructionCache(GetCurrentProcess(), (void *)main, 64);
    e = GetLastError();
    printf("  FlushInstructionCache of some code: %d, error %lu\n", ok, e);
    SetLastError(0xDEAD);
    ok = FlushInstructionCache((HANDLE)0x1234, NULL, 0);
    e = GetLastError();
    printf("  FlushInstructionCache, bad handle: %d, error %lu\n", ok, e);
    SetLastError(0xDEAD);
    ok = FlushInstructionCache((HANDLE)0x1234, (void *)main, 64);
    e = GetLastError();
    printf("  FlushInstructionCache, bad handle, some code: %d, error %lu\n", ok, e);
    HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL);
    SetLastError(0xDEAD);
    ok = FlushInstructionCache(ev, (void *)main, 64);
    e = GetLastError();
    printf("  FlushInstructionCache, an event, some code: %d, error %lu\n", ok, e);
    SetLastError(0xDEAD);
    ok = FlushInstructionCache(ev, NULL, 0);
    e = GetLastError();
    printf("  FlushInstructionCache, an event: %d, error %lu\n", ok, e);
    CloseHandle(ev);
    FlushProcessWriteBuffers();
    printf("  FlushProcessWriteBuffers returned\n");

    printf("== GetLogicalProcessorInformationEx (RelationGroup)\n");
    SYSTEM_INFO si;
    GetSystemInfo(&si);
    static unsigned char lp[4096];
    DWORD len = 0;
    SetLastError(0xDEAD);
    ok = GetLogicalProcessorInformationEx(RelationGroup, NULL, &len);
    e = GetLastError();
    printf("  no buffer: %d, error %lu, length %lu\n", ok, e, len);
    DWORD need = len;
    len = need - 1;
    memset(lp, 0xCC, sizeof lp);
    SetLastError(0xDEAD);
    ok = GetLogicalProcessorInformationEx(RelationGroup, (PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)lp, &len);
    e = GetLastError();
    printf("  one byte short: %d, error %lu, length %lu, buffer untouched %s\n", ok, e, len, lp[0] == 0xCC ? "yes" : "no");
    SetLastError(0xDEAD);
    ok = GetLogicalProcessorInformationEx(RelationGroup, (PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)lp, NULL);
    e = GetLastError();
    printf("  no length: %d, error %lu\n", ok, e);
    len = 64;
    SetLastError(0xDEAD);
    ok = GetLogicalProcessorInformationEx((LOGICAL_PROCESSOR_RELATIONSHIP)77, (PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)lp, &len);
    e = GetLastError();
    printf("  relation 77: %d, error %lu, length %lu\n", ok, e, len);
    len = sizeof lp;
    SetLastError(0xDEAD);
    ok = GetLogicalProcessorInformationEx(RelationGroup, (PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)lp, &len);
    e = GetLastError();
    printf("  room enough: %d, error %lx, length %lu\n", ok, e, len);
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *g = (SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *)lp;
    printf("  relationship %d, size %lu, groups: maximum %u, active %u, group info at %u\n", (int)g->Relationship, g->Size, g->Group.MaximumGroupCount,
           g->Group.ActiveGroupCount, (unsigned)((unsigned char *)&g->Group.GroupInfo[0] - lp));
    int zero = 1;
    for (size_t i = 0; i < sizeof g->Group.Reserved; i++)
        zero &= g->Group.Reserved[i] == 0;
    for (size_t i = 0; i < sizeof g->Group.GroupInfo[0].Reserved; i++)
        zero &= g->Group.GroupInfo[0].Reserved[i] == 0;
    DWORD n = si.dwNumberOfProcessors;
    KAFFINITY all = n >= 64 ? ~(KAFFINITY)0 : ((KAFFINITY)1 << n) - 1;
    printf("  group 0: maximum and active processors as GetSystemInfo's count %s %s, mask all of them %s, reserved bytes zero %s\n",
           g->Group.GroupInfo[0].MaximumProcessorCount == n ? "yes" : "no", g->Group.GroupInfo[0].ActiveProcessorCount == n ? "yes" : "no",
           g->Group.GroupInfo[0].ActiveProcessorMask == all ? "yes" : "no", zero ? "yes" : "no");
    /* One package and one NUMA node holding every processor (the host has
       one of each). */
    static const struct {
        LOGICAL_PROCESSOR_RELATIONSHIP r;
        const char *name;
    } one[] = {{RelationProcessorPackage, "RelationProcessorPackage"}, {RelationNumaNode, "RelationNumaNode"}, {RelationNumaNodeEx, "RelationNumaNodeEx"}};
    for (int k = 0; k < 3; k++) {
        printf("== GetLogicalProcessorInformationEx (%s)\n", one[k].name);
        len = 0;
        SetLastError(0xDEAD);
        ok = GetLogicalProcessorInformationEx(one[k].r, NULL, &len);
        e = GetLastError();
        printf("  no buffer: %d, error %lu, length %lu\n", ok, e, len);
        len = sizeof lp;
        memset(lp, 0xCC, sizeof lp);
        SetLastError(0xDEAD);
        ok = GetLogicalProcessorInformationEx(one[k].r, (PSYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX)lp, &len);
        e = GetLastError();
        const GROUP_AFFINITY *mask = one[k].r == RelationProcessorPackage ? &g->Processor.GroupMask[0] : &g->NumaNode.GroupMask;
        WORD groups = one[k].r == RelationProcessorPackage ? g->Processor.GroupCount : g->NumaNode.GroupCount;
        printf("  room enough: %d, error %lx, length %lu, relationship %d, size %lu, groups %u, mask at %u\n", ok, e, len, (int)g->Relationship, g->Size,
               groups, (unsigned)((const unsigned char *)mask - lp));
        zero = 1;
        for (size_t i = 8; i < 30; i++)
            zero &= lp[i] == 0;
        for (size_t i = 42; i < 48; i++)
            zero &= lp[i] == 0;
        printf("  every processor: %s, group 0: %s, other bytes zero: %s\n", mask->Mask == all ? "yes" : "no", mask->Group == 0 ? "yes" : "no",
               zero ? "yes" : "no");
    }
    return 0;
}
