/* Memory that is to stay or may go: VirtualLock, MEM_RESET, MEM_TOP_DOWN,
   DiscardVirtualMemory, OfferVirtualMemory, PrefetchVirtualMemory, large pages,
   GetWriteWatch of memory that is not watched, memory resource notifications,
   QueryWorkingSetEx, IsBadReadPtr and its kin, GlobalMemoryStatus. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <psapi.h>
#include <stdio.h>
#include <string.h>

#define PAGE 0x1000

/* Sixteen pages with memory and sixteen without. */
static char *base;

static void say(const char *what, BOOL ok)
{
    DWORD error = GetLastError();
    printf("%s: %d", what, ok != 0);
    if (!ok) {
        printf(" %lu", error);
    }
    printf("\n");
}

static void locks(void)
{
    DWORD old;
    say("lock", VirtualLock(base, PAGE));
    say("lock again", VirtualLock(base, PAGE));
    say("unlock", VirtualUnlock(base, PAGE));
    say("unlock again", VirtualUnlock(base, PAGE));
    say("across two pages", VirtualLock(base + PAGE - 1, 2));
    say("unlock three", VirtualUnlock(base, 3 * PAGE));
    say("unlock the two", VirtualUnlock(base, 2 * PAGE));
    say("nothing", VirtualLock(base, 0));
    say("reserved", VirtualLock(base + 16 * PAGE, PAGE));
    say("partly reserved", VirtualLock(base + 15 * PAGE, 2 * PAGE));
    say("null", VirtualLock(NULL, PAGE));
    say("the kernel's", VirtualLock((void *)(ULONG_PTR)0xffff800000000000, PAGE));
    say("unlock reserved", VirtualUnlock(base + 16 * PAGE, PAGE));
    VirtualLock(base, PAGE);
    VirtualProtect(base, PAGE, PAGE_READONLY, &old);
    say("unlock after VirtualProtect", VirtualUnlock(base, PAGE));
    say("lock read-only", VirtualLock(base, PAGE));
    VirtualUnlock(base, PAGE);
    VirtualProtect(base, PAGE, PAGE_NOACCESS, &old);
    say("lock without access", VirtualLock(base, PAGE));
    VirtualProtect(base, PAGE, PAGE_READWRITE, &old);
    VirtualLock(base, PAGE);
    VirtualFree(base, PAGE, MEM_DECOMMIT);
    VirtualAlloc(base, PAGE, MEM_COMMIT, PAGE_READWRITE);
    say("unlock after decommit", VirtualUnlock(base, PAGE));
}

static void quota(void)
{
    char *much = VirtualAlloc(NULL, 4 << 20, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
    say("lock 4 MiB", VirtualLock(much, 4 << 20));
    say("larger working set", SetProcessWorkingSetSize(GetCurrentProcess(), 16 << 20, 32 << 20));
    say("lock 4 MiB", VirtualLock(much, 4 << 20));
    say("unlock", VirtualUnlock(much, 4 << 20));
    VirtualFree(much, 0, MEM_RELEASE);
}

static void allocate(const char *what, void *address, SIZE_T size, DWORD kind)
{
    char *p;
    DWORD error;
    SetLastError(0);
    p = VirtualAlloc(address, size, kind, PAGE_READWRITE);
    error = GetLastError();
    printf("%s: ", what);
    if (p == NULL) {
        printf("error %lu\n", error);
    } else if (address != NULL) {
        printf("at %ld\n", (long)(p - base));
    } else {
        printf("made\n");
        VirtualFree(p, 0, MEM_RELEASE);
    }
}

static void kinds(void)
{
    char *high, *higher;
    strcpy(base, "kept");
    allocate("reset", base, PAGE, MEM_RESET);
    allocate("undo", base, PAGE, MEM_RESET_UNDO);
    printf("%s\n", base);
    allocate("reset inside a page", base + 5, PAGE, MEM_RESET);
    allocate("reset around a page", base + 5, 2 * PAGE, MEM_RESET);
    allocate("reset reserved", base + 16 * PAGE, PAGE, MEM_RESET);
    allocate("reset nothing", base, 0, MEM_RESET);
    allocate("reset null", NULL, PAGE, MEM_RESET);
    allocate("reset and commit", base, PAGE, MEM_RESET | MEM_COMMIT);
    allocate("commit from the top", base + 16 * PAGE, PAGE, MEM_COMMIT | MEM_TOP_DOWN);
    VirtualFree(base + 16 * PAGE, PAGE, MEM_DECOMMIT);
    allocate("only from the top", NULL, PAGE, MEM_TOP_DOWN);
    allocate("large pages", NULL, GetLargePageMinimum(), MEM_LARGE_PAGES | MEM_RESERVE | MEM_COMMIT);
    allocate("a part of a large page", NULL, PAGE, MEM_LARGE_PAGES | MEM_RESERVE | MEM_COMMIT);
    printf("large page: %lx\n", (DWORD)GetLargePageMinimum());
    high = VirtualAlloc(NULL, 3 * PAGE, MEM_RESERVE | MEM_COMMIT | MEM_TOP_DOWN, PAGE_READWRITE);
    higher = VirtualAlloc(NULL, 3 * PAGE, MEM_RESERVE | MEM_TOP_DOWN, PAGE_READWRITE);
    high[0] = high[3 * PAGE - 1] = 1;
    printf("from the top: high %d %d, aligned %d\n", (ULONG_PTR)high >> 40 == 0x7F, (ULONG_PTR)higher >> 40 == 0x7F, ((ULONG_PTR)high & 0xFFFF) == 0);
    VirtualFree(high, 0, MEM_RELEASE);
    VirtualFree(higher, 0, MEM_RELEASE);
}

static void give_away(void)
{
    WIN32_MEMORY_RANGE_ENTRY range = {base, PAGE};
    PVOID found[4];
    ULONG_PTR count = 4;
    DWORD unit = 0, old;
    UINT r;
    DWORD error;
    say("prefetch", PrefetchVirtualMemory(GetCurrentProcess(), 1, &range, 0));
    say("prefetch nothing", PrefetchVirtualMemory(GetCurrentProcess(), 0, &range, 0));
    printf("offer %lu", OfferVirtualMemory(base + PAGE, PAGE, VmOfferPriorityNormal));
    printf(", reclaim %lu", ReclaimVirtualMemory(base + PAGE, PAGE));
    printf(", offer inside a page %lu, priority 9 %lu\n", OfferVirtualMemory(base + 1, PAGE, VmOfferPriorityNormal), OfferVirtualMemory(base + PAGE, PAGE, (OFFER_PRIORITY)9));
    printf("discard %lu, inside a page %lu, reserved %lu", DiscardVirtualMemory(base, PAGE), DiscardVirtualMemory(base + 1, PAGE), DiscardVirtualMemory(base + 20 * PAGE, PAGE));
    VirtualProtect(base, PAGE, PAGE_READONLY, &old);
    printf(", read-only %lu\n", DiscardVirtualMemory(base, PAGE));
    VirtualProtect(base, PAGE, PAGE_READWRITE, &old);
    SetLastError(0);
    r = GetWriteWatch(0, base, PAGE, found, &count, &unit);
    error = GetLastError();
    printf("write watch %d %lu", (int)r, error);
    SetLastError(0);
    r = ResetWriteWatch(base, PAGE);
    error = GetLastError();
    printf(", reset %d %lu\n", (int)r, error);
}

static void conditions(void)
{
    HANDLE low = CreateMemoryResourceNotification(LowMemoryResourceNotification);
    HANDLE high = CreateMemoryResourceNotification(HighMemoryResourceNotification);
    BOOL is_low = 7, is_high = 7;
    say("ask for low", QueryMemoryResourceNotification(low, &is_low));
    say("ask for high", QueryMemoryResourceNotification(high, &is_high));
    printf("low %d %lx, high %d %lx\n", is_low, WaitForSingleObject(low, 0), is_high, WaitForSingleObject(high, 0));
    say("nowhere to put it", QueryMemoryResourceNotification(low, NULL));
    say("no handle", QueryMemoryResourceNotification((HANDLE)(ULONG_PTR)0x12344, &is_low));
    say("a third kind", CreateMemoryResourceNotification((MEMORY_RESOURCE_NOTIFICATION_TYPE)2) != NULL);
    CloseHandle(low);
    CloseHandle(high);
}

static void working_set(void)
{
    PSAPI_WORKING_SET_EX_INFORMATION e[3];
    memset(e, 0, sizeof e);
    base[2 * PAGE] = 1;
    VirtualLock(base + 2 * PAGE, PAGE);
    e[0].VirtualAddress = base + 2 * PAGE;
    e[1].VirtualAddress = base + 20 * PAGE;
    e[2].VirtualAddress = (void *)(ULONG_PTR)working_set;
    say("working set", K32QueryWorkingSetEx(GetCurrentProcess(), e, sizeof e));
    printf("data: valid %d protection %x shared %d locked %d\n", (int)e[0].VirtualAttributes.Valid, (int)e[0].VirtualAttributes.Win32Protection, (int)e[0].VirtualAttributes.Shared, (int)e[0].VirtualAttributes.Locked);
    printf("reserved: valid %d, code: valid %d protection %x\n", (int)e[1].VirtualAttributes.Valid, (int)e[2].VirtualAttributes.Valid, (int)e[2].VirtualAttributes.Win32Protection);
    say("five bytes", K32QueryWorkingSetEx(GetCurrentProcess(), e, 5));
    VirtualUnlock(base + 2 * PAGE, PAGE);
}

static void pointers(void)
{
    char *p = base + 14 * PAGE; /* two pages, then nothing */
    DWORD old;
    memset(p, 'a', 2 * PAGE);
    printf("read: null %d, no bytes %d, good %d, past the end %d, all there is %d\n", IsBadReadPtr(NULL, 1), IsBadReadPtr(NULL, 0), IsBadReadPtr(p, 2 * PAGE), IsBadReadPtr(p, 2 * PAGE + 1), IsBadReadPtr(p, (UINT_PTR)-1));
    printf("string: no end %d, long enough %d, null %d, null of no length %d\n", IsBadStringPtrA(p, 3 * PAGE), IsBadStringPtrA(p, 2 * PAGE), IsBadStringPtrA(NULL, 5), IsBadStringPtrA(NULL, 0));
    p[2 * PAGE - 1] = 0;
    printf("string that ends %d, wide one that does not %d\n", IsBadStringPtrA(p, 3 * PAGE), IsBadStringPtrW((LPCWSTR)p, 3 * PAGE));
    VirtualProtect(p, PAGE, PAGE_READONLY, &old);
    printf("read-only: read %d, write %d\n", IsBadReadPtr(p, 1), IsBadWritePtr(p, 1));
    VirtualProtect(p, PAGE, PAGE_NOACCESS, &old);
    printf("no access: read %d, write %d, next page %d\n", IsBadReadPtr(p, 1), IsBadWritePtr(p, 1), IsBadWritePtr(p + PAGE, 1));
    printf("code %d, null %d\n", IsBadCodePtr((FARPROC)(ULONG_PTR)pointers), IsBadCodePtr(NULL));
    VirtualProtect(p, PAGE, PAGE_READWRITE, &old);
}

static void status(void)
{
    MEMORYSTATUS m;
    MEMORYSTATUSEX x;
    ULONGLONG installed = 0;
    memset(&m, 0, sizeof m);
    x.dwLength = sizeof x;
    GlobalMemoryStatus(&m);
    GlobalMemoryStatusEx(&x);
    printf("status: %lu bytes, same memory %d, same address space %d\n", m.dwLength, m.dwTotalPhys == x.ullTotalPhys, m.dwTotalVirtual == x.ullTotalVirtual);
    say("installed memory", GetPhysicallyInstalledSystemMemory(&installed));
    printf("at least what there is %d\n", installed >= x.ullTotalPhys / 1024);
    say("nowhere to put it", GetPhysicallyInstalledSystemMemory(NULL));
    printf("SetHandleCount: %u\n", SetHandleCount(77));
}

int main(void)
{
    base = VirtualAlloc(NULL, 32 * PAGE, MEM_RESERVE, PAGE_READWRITE);
    VirtualAlloc(base, 16 * PAGE, MEM_COMMIT, PAGE_READWRITE);
    locks();
    quota();
    kinds();
    give_away();
    conditions();
    working_set();
    pointers();
    status();
    return 0;
}
