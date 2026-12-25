/* The processors as kernel32 tells them: groups, nodes, cores and caches, and
 * the affinity of a thread. Prints facts that hold on any PC. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

static DWORD_PTR all;
static DWORD count;

static void say(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    if (ok)
        printf("%s: ok\n", what);
    else
        printf("%s: error %lu\n", what, (unsigned long)e);
}

static int bits(ULONG_PTR m)
{
    int n = 0;
    for (; m; m &= m - 1)
        n++;
    return n;
}

static void groups(void)
{
    GROUP_AFFINITY g;
    PROCESSOR_NUMBER p;
    USHORT n = 0, group = 9, node16 = 7;
    UCHAR node = 7;
    ULONG highest = 9;
    ULONGLONG mask = 5, bytes = 0;
    DWORD none;
    BOOL ok;

    printf("active: %d %d\n", GetActiveProcessorCount(0) == count, GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) == count);
    SetLastError(1);
    none = GetActiveProcessorCount(1);
    printf("group 1: %lu, error %lu\n", (unsigned long)none, (unsigned long)GetLastError());
    printf("maximum at least active: %d\n", GetMaximumProcessorCount(0) >= count);
    printf("groups: %d %d\n", GetActiveProcessorGroupCount(), GetMaximumProcessorGroupCount());

    ok = GetProcessGroupAffinity(GetCurrentProcess(), &n, &group);
    say("group affinity without room", ok);
    printf("needs %d\n", n);
    ok = GetProcessGroupAffinity(GetCurrentProcess(), &n, &group);
    say("group affinity", ok);
    printf("%d group, %d\n", n, group);

    say("highest node", GetNumaHighestNodeNumber(&highest));
    printf("a node past it: ");
    ok = GetNumaNodeProcessorMask((UCHAR)(highest + 1), &mask);
    say("mask", ok);
    printf("left alone: %d\n", mask == 5);
    ok = GetNumaNodeProcessorMask(0, &mask);
    say("mask of node 0", ok);
    printf("some processors: %d\n", mask != 0);
    ok = GetNumaNodeProcessorMaskEx(0, &g);
    say("mask of node 0, ex", ok);
    printf("the same: %d, group %d\n", g.Mask == mask, g.Group);
    ok = GetNumaProcessorNode(0, &node);
    say("node of processor 0", ok);
    printf("node %d\n", node);
    ok = GetNumaProcessorNode((UCHAR)200, &node);
    say("node of processor 200", ok);
    printf("node %d\n", node);
    memset(&p, 0, sizeof p);
    p.Number = 200;
    ok = GetNumaProcessorNodeEx(&p, &node16);
    say("node of processor 200, ex", ok);
    printf("node %d\n", node16);
    ok = GetNumaAvailableMemoryNodeEx(0, &bytes);
    say("memory of node 0", ok);
    printf("some: %d\n", bytes != 0);
}

/* Goes through the list for one relation, or all. */
static int walk(LOGICAL_PROCESSOR_RELATIONSHIP relation, ULONG_PTR *seen)
{
    DWORD size = 0, at;
    int entries = 0;
    BYTE *b;
    BOOL ok = GetLogicalProcessorInformationEx(relation, NULL, &size);

    if (ok || GetLastError() != ERROR_INSUFFICIENT_BUFFER)
        return -1;
    b = malloc(size);
    if (!GetLogicalProcessorInformationEx(relation, (void *)b, &size))
        return -2;
    *seen = 0;
    for (at = 0; at < size; entries++) {
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX *e = (void *)(b + at);
        if (relation != RelationAll && e->Relationship != relation)
            return -3;
        switch (e->Relationship) {
        case RelationProcessorCore:
        case RelationProcessorPackage:
            if (*seen & e->Processor.GroupMask[0].Mask && relation != RelationAll)
                return -4;
            if (e->Relationship == RelationProcessorCore && (bits(e->Processor.GroupMask[0].Mask) > 1) != (e->Processor.Flags == LTP_PC_SMT))
                return -5;
            *seen |= e->Processor.GroupMask[0].Mask;
            break;
        case RelationCache:
            if (e->Cache.Level < 1 || e->Cache.Level > 4 || !e->Cache.CacheSize || !e->Cache.LineSize || !e->Cache.GroupMask.Mask)
                return -6;
            *seen |= e->Cache.GroupMask.Mask;
            break;
        case RelationNumaNode:
            *seen |= e->NumaNode.GroupMask.Mask;
            break;
        case RelationGroup:
            *seen |= e->Group.GroupInfo[0].ActiveProcessorMask;
            break;
        default:
            break;
        }
        at += e->Size;
    }
    free(b);
    return entries;
}

static void layout(void)
{
    static const struct {
        LOGICAL_PROCESSOR_RELATIONSHIP relation;
        const char *name;
    } relations[] = {
        {RelationProcessorCore, "cores"}, {RelationNumaNode, "nodes"}, {RelationCache, "caches"},
        {RelationProcessorPackage, "packages"}, {RelationGroup, "groups"}, {RelationAll, "all"},
    };
    ULONG_PTR seen = 0, machine;
    int sum = 0, i;
    DWORD size = 0, n;
    DWORD_PTR unused;
    SYSTEM_LOGICAL_PROCESSOR_INFORMATION *b;
    int kinds[4] = {0, 0, 0, 0};
    BOOL ok;

    GetProcessAffinityMask(GetCurrentProcess(), &unused, &machine);
    for (i = 0; i < 6; i++) {
        int found = walk(relations[i].relation, &seen);
        printf("%s: %s, every processor %d\n", relations[i].name, found > 0 ? "found" : "none", seen == machine);
        if (i < 5)
            sum += found;
        else
            printf("no fewer than one by one: %d\n", found >= sum);
    }
    SetLastError(1);
    ok = GetLogicalProcessorInformationEx((LOGICAL_PROCESSOR_RELATIONSHIP)77, NULL, &size);
    say("relation 77", ok);

    size = 0;
    ok = GetLogicalProcessorInformation(NULL, &size);
    say("plain, no room", ok);
    printf("whole entries: %d\n", size % sizeof *b == 0 && size != 0);
    b = malloc(size);
    ok = GetLogicalProcessorInformation(b, &size);
    say("plain", ok);
    for (n = 0; n < size / sizeof *b; n++)
        if (b[n].Relationship < 4)
            kinds[b[n].Relationship]++;
    printf("as many cores and caches: %d %d\n", kinds[0] == walk(RelationProcessorCore, &seen), kinds[2] == walk(RelationCache, &seen));
    printf("a node and a package: %d %d\n", kinds[1] > 0, kinds[3] > 0);
    free(b);
    ok = GetLogicalProcessorInformation(NULL, NULL);
    say("plain, no length", ok);
}

static void affinity(void)
{
    HANDLE me = GetCurrentThread();
    DWORD_PTR one = all & (0 - all), old;
    DWORD past = 1u << 31;
    GROUP_AFFINITY g, was;
    PROCESSOR_NUMBER p, before;
    DWORD ideal;
    BOOL ok;

    old = SetThreadAffinityMask(me, one);
    printf("first: had them all %d\n", old == all);
    old = SetThreadAffinityMask(me, all);
    printf("then: had the one %d\n", old == one);
    SetLastError(1);
    old = SetThreadAffinityMask(me, 0);
    printf("none: %d, error %lu\n", old == 0, (unsigned long)GetLastError());
    old = SetThreadAffinityMask((HANDLE)(ULONG_PTR)0x7770, one);
    printf("bad handle: %d, error %lu\n", old == 0, (unsigned long)GetLastError());

    memset(&g, 0, sizeof g);
    ok = GetThreadGroupAffinity(me, &was);
    say("group affinity", ok);
    printf("all %d, group %d\n", was.Mask == all, was.Group);
    g.Mask = one;
    ok = SetThreadGroupAffinity(me, &g, &was);
    say("to one", ok);
    printf("was all %d\n", was.Mask == all);
    g.Group = 1;
    ok = SetThreadGroupAffinity(me, &g, NULL);
    say("group 1", ok);
    g.Group = 0;
    g.Reserved[0] = 1;
    ok = SetThreadGroupAffinity(me, &g, NULL);
    say("reserved", ok);
    ok = GetThreadGroupAffinity(me, &was);
    printf("still one: %d\n", ok && was.Mask == one);
    SetThreadAffinityMask(me, all);

    ideal = SetThreadIdealProcessor(me, 0);
    printf("ideal: a processor before %d\n", ideal < count);
    printf("ideal: now %lu\n", (unsigned long)SetThreadIdealProcessor(me, MAXIMUM_PROCESSORS));
    SetLastError(1);
    ideal = SetThreadIdealProcessor(me, past);
    printf("ideal: %ld, error %lu\n", (long)ideal, (unsigned long)GetLastError());
    memset(&p, 0, sizeof p);
    ok = SetThreadIdealProcessorEx(me, &p, &before);
    say("ideal, ex", ok);
    printf("was %d in group %d\n", before.Number, before.Group);
    p.Number = 200;
    ok = SetThreadIdealProcessorEx(me, &p, NULL);
    say("ideal 200", ok);
    p.Number = 0;
    p.Group = 1;
    ok = SetThreadIdealProcessorEx(me, &p, NULL);
    say("ideal of group 1", ok);
    ok = GetThreadIdealProcessorEx(me, &p);
    say("ideal asked", ok);
    printf("is %d in group %d\n", p.Number, p.Group);

    GetCurrentProcessorNumberEx(&p);
    printf("runs on a processor: %d %d, group %d\n", GetCurrentProcessorNumber() < count, p.Number < count, p.Group);
}

int main(void)
{
    SYSTEM_INFO si;
    DWORD_PTR machine;

    GetSystemInfo(&si);
    count = si.dwNumberOfProcessors;
    GetProcessAffinityMask(GetCurrentProcess(), &all, &machine);
    groups();
    layout();
    affinity();
    return 0;
}
