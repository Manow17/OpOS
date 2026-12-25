/* The rarer heap functions: HeapSetInformation and HeapQueryInformation,
   HeapWalk, HeapLock, HeapCompact, GetProcessHeaps. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>

static void set(const char *what, HANDLE heap, int class, const void *data, SIZE_T length)
{
    BOOL ok;
    DWORD error;
    SetLastError(0);
    ok = HeapSetInformation(heap, (HEAP_INFORMATION_CLASS)class, (void *)data, length);
    error = GetLastError();
    printf("set %s: %d %lu\n", what, ok, error);
}

static void query(const char *what, HANDLE heap, int class, SIZE_T length)
{
    ULONG value = 99;
    SIZE_T needed = 77;
    BOOL ok;
    DWORD error;
    SetLastError(0);
    ok = HeapQueryInformation(heap, (HEAP_INFORMATION_CLASS)class, &value, length, &needed);
    error = GetLastError();
    printf("query %s: %d %lu value %lu needed %lu\n", what, ok, error, value, (DWORD)needed);
}

static void information(void)
{
    static const ULONG modes[] = {0, 1, 3, 4};
    static const DWORD optimize[] = {1, 0}, newer[] = {3, 0};
    ULONG low = 2;
    int i;
    char title[20];
    HANDLE grows = HeapCreate(0, 0, 0), fixed = HeapCreate(0, 0, 0x20000), unlocked = HeapCreate(HEAP_NO_SERIALIZE, 0, 0);
    query("new", grows, 0, 4);
    for (i = 0; i < 4; i++) {
        sprintf(title, "mode %lu", modes[i]);
        set(title, grows, 0, &modes[i], 4);
    }
    set("three bytes", grows, 0, &low, 3);
    set("mode 2", grows, 0, &low, 4);
    query("after that", grows, 0, 4);
    set("mode 2 again", grows, 0, &low, 4);
    set("mode 0 after that", grows, 0, &modes[0], 4);
    set("fixed size", fixed, 0, &low, 4);
    query("fixed size", fixed, 0, 4);
    set("no lock", unlocked, 0, &low, 4);
    query("process heap", GetProcessHeap(), 0, 4);
    query("three bytes", grows, 0, 3);
    set("end when damaged", NULL, 1, NULL, 0);
    query("end when damaged", grows, 1, 4);
    set("optimize", grows, 3, optimize, 8);
    set("optimize all", NULL, 3, optimize, 8);
    set("optimize, version 3", grows, 3, newer, 8);
    set("optimize, four bytes", grows, 3, optimize, 4);
    query("class 3", grows, 3, 4);
    printf("destroyed %d %d %d\n", HeapDestroy(grows), HeapDestroy(fixed), HeapDestroy(unlocked));
}

static void walk(void)
{
    enum { COUNT = 6 };
    static const SIZE_T sizes[COUNT] = {1, 100, 3000, 40, 2000000, 700};
    void *blocks[COUNT];
    PROCESS_HEAP_ENTRY e = {0};
    int i, seen = 0, regions = 0, free_blocks = 0, in_region = 1, first_is_region = 0, steps = 0;
    DWORD error;
    HANDLE heap = HeapCreate(0, 0, 0);
    for (i = 0; i < COUNT; i++) {
        blocks[i] = HeapAlloc(heap, 0, sizes[i]);
    }
    HeapFree(heap, 0, blocks[1]);
    HeapLock(heap);
    SetLastError(0);
    while (HeapWalk(heap, &e)) {
        if (steps++ == 0) {
            first_is_region = (e.wFlags & PROCESS_HEAP_REGION) != 0;
        }
        if (e.wFlags & PROCESS_HEAP_REGION) {
            regions++;
            in_region &= e.Region.lpFirstBlock < e.Region.lpLastBlock && e.Region.dwCommittedSize != 0;
        } else if (e.wFlags & PROCESS_HEAP_ENTRY_BUSY) {
            for (i = 0; i < COUNT; i++) {
                if (e.lpData == blocks[i]) {
                    seen |= 1 << i;
                    printf("block %d: %lu bytes\n", i, e.cbData);
                }
            }
        } else if (!(e.wFlags & PROCESS_HEAP_UNCOMMITTED_RANGE)) {
            free_blocks++;
        }
    }
    error = GetLastError();
    HeapUnlock(heap);
    printf("walk: seen %x, regions %d, a region first %d, well formed %d, free blocks %d, end %lu\n", seen, regions > 0, first_is_region, in_region, free_blocks > 0, error);
    printf("compact %d, still valid %d\n", HeapCompact(heap, 0) > 0, HeapValidate(heap, 0, NULL));
    HeapDestroy(heap);
}

static DWORD WINAPI use(void *heap)
{
    HeapFree(heap, 0, HeapAlloc(heap, 0, 10));
    return 0;
}

static void lock(void)
{
    HANDLE thread, heap = HeapCreate(0, 0, 0);
    printf("lock %d %d\n", HeapLock(heap), HeapLock(heap));
    HeapFree(heap, 0, HeapAlloc(heap, 0, 5));
    thread = CreateThread(NULL, 0, use, heap, 0, NULL);
    printf("another thread waits: %lx\n", WaitForSingleObject(thread, 50));
    printf("unlock %d", HeapUnlock(heap));
    printf(", still waits: %lx\n", WaitForSingleObject(thread, 50));
    printf("unlock %d", HeapUnlock(heap));
    printf(", done: %lx\n", WaitForSingleObject(thread, 5000));
    CloseHandle(thread);
    printf("unlock what is not locked: %d\n", HeapUnlock(heap));
    printf("and the heap works: %d\n", HeapFree(heap, 0, HeapAlloc(heap, 0, 5)));
    HeapDestroy(heap);
}

static void list(void)
{
    HANDLE heaps[64], ours = HeapCreate(0, 0, 0), one = NULL;
    DWORD i, before, after, found = 0;
    before = GetProcessHeaps(64, heaps);
    for (i = 0; i < before; i++) {
        found += heaps[i] == ours;
    }
    printf("heaps: the process heap first %d, ours %lu time\n", heaps[0] == GetProcessHeap(), found);
    printf("asked for none: %d, for one: %d", GetProcessHeaps(0, NULL) == before, GetProcessHeaps(1, &one) == before);
    printf(" %d\n", one == GetProcessHeap());
    HeapDestroy(ours);
    after = GetProcessHeaps(64, heaps);
    printf("one less when it is gone: %d\n", after == before - 1);
}

int main(void)
{
    information();
    walk();
    lock();
    list();
    return 0;
}
