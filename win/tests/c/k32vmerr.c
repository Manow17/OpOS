/* VirtualProtect and VirtualFree on memory that is only reserved, free,
   or crosses a region's end, with the old protection a failure leaves; and
   the native statuses behind the errors. */
#include <windows.h>
#include <stdio.h>

typedef LONG(NTAPI *Protect)(HANDLE, void **, SIZE_T *, ULONG, ULONG *);
typedef LONG(NTAPI *Free)(HANDLE, void **, SIZE_T *, ULONG);

static Protect native_protect;
static Free native_free;

static void protect(const char *what, char *at, SIZE_T size, DWORD protection)
{
    DWORD old = 0x5555, e;
    ULONG native_old = 0x5555;
    void *base = at;
    SIZE_T n = size;
    LONG s;
    BOOL ok;
    s = native_protect(GetCurrentProcess(), &base, &n, protection, &native_old);
    printf("protect %s: %lx, base %+lld, size %llx, old %lx; ", what, s, (long long)((char *)base - at), (unsigned long long)n, native_old);
    if (s >= 0)
        VirtualProtect(base, n, native_old, &old);
    old = 0x5555;
    SetLastError(0x1234);
    ok = VirtualProtect(at, size, protection, &old);
    e = GetLastError();
    printf("VirtualProtect %d, old %lx, error %lx\n", ok, old, e);
    if (ok)
        VirtualProtect(at, size, old, &old);
}

static void release(const char *what, char *at, SIZE_T size, DWORD kind)
{
    void *base = at;
    SIZE_T n = size;
    LONG s = native_free(GetCurrentProcess(), &base, &n, kind);
    printf("free %s: %lx, base %+lld, size %llx\n", what, s, (long long)((char *)base - at), (unsigned long long)n);
}

static void virtual_free(const char *what, void *at, SIZE_T size, DWORD kind)
{
    DWORD e;
    BOOL ok;
    SetLastError(0x1234);
#ifdef _MSC_VER
#pragma warning(suppress : 6333 28160)
#endif
    ok = VirtualFree(at, size, kind);
    e = GetLastError();
    printf("VirtualFree %s: %d, error %lx\n", what, ok, e);
}

int main(void)
{
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    char *r, *freed, *view;
    HANDLE map;
    DWORD e;
    BOOL ok;
    native_protect = (Protect)(void (*)(void))GetProcAddress(ntdll, "NtProtectVirtualMemory");
    native_free = (Free)(void (*)(void))GetProcAddress(ntdll, "NtFreeVirtualMemory");

    /* 128 KiB reserved, the second 16 KiB of it committed. */
    r = VirtualAlloc(NULL, 0x20000, MEM_RESERVE, PAGE_READWRITE);
    VirtualAlloc(r + 0x4000, 0x4000, MEM_COMMIT, PAGE_READWRITE);
    protect("committed", r + 0x4000, 0x4000, PAGE_READONLY);
    protect("committed, inside", r + 0x4123, 0x1000, PAGE_READONLY);
    protect("reserved", r, 0x1000, PAGE_READONLY);
    protect("reserved to committed", r + 0x3000, 0x2000, PAGE_READONLY);
    protect("committed to reserved", r + 0x7000, 0x2000, PAGE_READONLY);
    protect("one byte over", r + 0x7000, 0x1001, PAGE_READONLY);
    protect("past the end", r + 0x1f000, 0x2000, PAGE_READONLY);
    protect("all and more", r, 0x30000, PAGE_READONLY);
    protect("size 0", r + 0x4000, 0, PAGE_READONLY);
    protect("a bad protection", r + 0x4000, 0x1000, 0);
    protect("a bad protection, reserved", r, 0x1000, 0x777);
    protect("null", NULL, 0x1000, PAGE_READONLY);
    protect("low", (char *)0x1000, 0x1000, PAGE_READONLY);
    protect("the kernel's", (char *)(ULONG_PTR)0xffff800000000000, 0x1000, PAGE_READONLY);
    protect("above the programs'", (char *)(ULONG_PTR)0x7fffffff0000, 0x1000, PAGE_READONLY);
    protect("a huge size", r + 0x4000, (SIZE_T)1 << 60, PAGE_READONLY);
    SetLastError(0x1234);
    ok = VirtualProtect(r + 0x4000, 0x1000, PAGE_READONLY, NULL);
    e = GetLastError();
    printf("no old: %d, error %lu\n", ok, e);

    release("decommit past the end", r, 0x30000, MEM_DECOMMIT);
    release("decommit, size 0 inside", r + 0x1000, 0, MEM_DECOMMIT);
    release("decommit reserved", r, 0x1000, MEM_DECOMMIT);
    release("decommit unaligned", r + 0x4fff, 2, MEM_DECOMMIT);
    release("release, size 0 inside", r + 0x1000, 0, MEM_RELEASE);
    release("release past the end", r, 0x30000, MEM_RELEASE);
    release("release the kernel's", (char *)(ULONG_PTR)0xffff800000000000, 0, MEM_RELEASE);
    virtual_free("release with a size", r, 0x20000, MEM_RELEASE);
    virtual_free("release inside", r + 0x10000, 0, MEM_RELEASE);
    virtual_free("no kind", r, 0, 0);
    virtual_free("both kinds", r, 0, MEM_RELEASE | MEM_DECOMMIT);
    virtual_free("decommit past the end", r, 0x30000, MEM_DECOMMIT);
    release("decommit all", r, 0, MEM_DECOMMIT);
    release("release", r, 0, MEM_RELEASE);

    freed = r;
    protect("freed", freed, 0x1000, PAGE_READONLY);
    protect("freed, a bad protection", freed, 0x1000, 0);
    release("release freed", freed, 0, MEM_RELEASE);
    release("decommit freed", freed, 0x1000, MEM_DECOMMIT);
    virtual_free("release freed", freed, 0, MEM_RELEASE);
    virtual_free("release null", NULL, 0, MEM_RELEASE);

    map = CreateFileMappingA(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 0x10000, NULL);
    view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 0);
    release("release a view", view, 0, MEM_RELEASE);
    release("decommit a view", view, 0x1000, MEM_DECOMMIT);
    virtual_free("release a view", view, 0, MEM_RELEASE);
    release("release the program", (char *)GetModuleHandleA(NULL), 0, MEM_RELEASE);
    UnmapViewOfFile(view);
    CloseHandle(map);
    return 0;
}
