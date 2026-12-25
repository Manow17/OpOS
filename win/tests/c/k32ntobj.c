/* The object manager through ntdll: its directories and links, the state of
   events, mutants, semaphores and timers, new LUIDs, the device family. */
// libs: ntdll
#include <windows.h>
#include <winternl.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

typedef LONG(NTAPI *query)(HANDLE, int, void *, ULONG, ULONG *);
typedef LONG(NTAPI *opener)(HANDLE *, ACCESS_MASK, OBJECT_ATTRIBUTES *);

#define FIND(p, name) (p = (void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), name))

static opener open_directory, open_link;
static LONG(NTAPI *list)(HANDLE, void *, ULONG, BOOLEAN, BOOLEAN, ULONG *, ULONG *);
static LONG(NTAPI *target)(HANDLE, UNICODE_STRING *, ULONG *);
static LONG(NTAPI *new_luid)(LUID *);
static void(NTAPI *family)(ULONGLONG *, DWORD *, DWORD *);

static LONG open_name(opener f, const WCHAR *name, HANDLE root, ACCESS_MASK access, HANDLE *h)
{
    UNICODE_STRING u;
    OBJECT_ATTRIBUTES oa;
    RtlInitUnicodeString(&u, name);
    InitializeObjectAttributes(&oa, &u, OBJ_CASE_INSENSITIVE, root, NULL);
    *h = NULL;
    return f(h, access, &oa);
}

static void opening(void)
{
    static const WCHAR *const names[] = {L"\\", L"\\BaseNamedObjects", L"\\basenamedobjects", L"\\Device", L"\\??", L"\\GLOBAL??", L"\\DosDevices",
                                         L"\\BaseNamedObjects\\", L"\\k32nowhere", L"\\k32nowhere\\x", L"BaseNamedObjects", L"", L"\\Device\\Null", L"\\??\\NUL"};
    HANDLE h, root;
    LONG r;
    int i;
    for (i = 0; i < 14; i++) {
        r = open_name(open_directory, names[i], NULL, 1, &h);
        printf("[%ls] as a directory %lx", names[i], (unsigned long)r);
        if (r >= 0)
            NtClose(h);
        r = open_name(open_link, names[i], NULL, 1, &h);
        printf(", as a link %lx\n", (unsigned long)r);
        if (r >= 0)
            NtClose(h);
    }
    printf("without rights %lx", (unsigned long)open_name(open_directory, L"\\", NULL, 0, &h));
    printf(", with too many %lx\n", (unsigned long)open_name(open_directory, L"\\", NULL, 0xF000F, &h));
    open_name(open_directory, L"\\", NULL, 3, &root);
    r = open_name(open_directory, L"Device", root, 1, &h);
    printf("from the root %lx", (unsigned long)r);
    NtClose(h);
    printf(", with a backslash %lx\n", (unsigned long)open_name(open_directory, L"\\Device", root, 1, &h));
    NtClose(root);
}

/* The kind that directory `d` tells for `name`, asked `single` or not. */
static void kind(const WCHAR *directory, const WCHAR *name, BOOLEAN single)
{
    static BYTE b[4096];
    HANDLE h;
    ULONG at = 0, length;
    BOOLEAN first = TRUE;
    LONG r = open_name(open_directory, directory, NULL, 1, &h);
    while (r >= 0) {
        UNICODE_STRING *u = (UNICODE_STRING *)(void *)b;
        r = list(h, b, sizeof b, single, first, &at, &length);
        first = FALSE;
        if (r < 0)
            break;
        for (; u->Buffer; u += 2)
            if (_wcsicmp(u[0].Buffer, name) == 0) {
                printf("[%ls] in [%ls]: %ls, %d %d\n", name, directory, u[1].Buffer, u[0].MaximumLength - u[0].Length, u[1].MaximumLength - u[1].Length);
                NtClose(h);
                return;
            }
    }
    printf("[%ls] in [%ls]: %lx\n", name, directory, (unsigned long)r);
    NtClose(h);
}

static void listing(void)
{
    HANDLE h, e = CreateEventW(NULL, TRUE, FALSE, L"Global\\k32ntobj event");
    BYTE b[64];
    ULONG at = 0, length = 7;
    LONG r;
    kind(L"\\", L"BaseNamedObjects", FALSE);
    kind(L"\\", L"Device", TRUE);
    kind(L"\\", L"GLOBAL??", FALSE);
    kind(L"\\", L"DosDevices", TRUE);
    kind(L"\\", L"k32nowhere", FALSE);
    kind(L"\\GLOBAL??", L"C:", FALSE);
    kind(L"\\GLOBAL??", L"NUL", TRUE);
    kind(L"\\Device", L"Null", FALSE);
    kind(L"\\BaseNamedObjects", L"Local", FALSE);
    kind(L"\\BaseNamedObjects", L"k32ntobj event", FALSE);
    kind(L"\\BaseNamedObjects", L"k32ntobj event", TRUE);
    CloseHandle(e);
    kind(L"\\BaseNamedObjects", L"k32ntobj event", FALSE);
    open_name(open_directory, L"\\", NULL, 1, &h);
    r = list(h, b, 32, TRUE, TRUE, &at, &length);
    printf("one in 32 bytes: %lx, %d", (unsigned long)r, length > 64);
    r = list(h, b, 32, FALSE, TRUE, &at, &length);
    printf(", many: %lx, %lu %lu", (unsigned long)r, at, length);
    at = 100000;
    r = list(h, b, sizeof b, FALSE, FALSE, &at, NULL);
    printf(", past the end: %lx\n", (unsigned long)r);
    NtClose(h);
    open_name(open_directory, L"\\", NULL, 2, &h);
    printf("without the right: %lx\n", (unsigned long)list(h, b, sizeof b, FALSE, TRUE, &at, NULL));
    NtClose(h);
}

static void links(void)
{
    WCHAR b[200];
    UNICODE_STRING u = {0, sizeof b, b};
    HANDLE h;
    ULONG length = 0;
    LONG r;
    open_name(open_link, L"\\??\\NUL", NULL, 1, &h);
    r = target(h, &u, &length);
    printf("NUL is %lx [%ls] %u %lu", (unsigned long)r, b, u.Length, length);
    u.MaximumLength = 10;
    r = target(h, &u, &length);
    printf(", in 10 bytes %lx %u %lu", (unsigned long)r, u.Length, length);
    u.MaximumLength = 24;
    r = target(h, &u, NULL);
    printf(", without its length %lx %u\n", (unsigned long)r, u.Length);
    NtClose(h);
    u.MaximumLength = sizeof b;
    r = open_name(open_link, L"\\??\\C:", NULL, 1, &h);
    printf("C: %lx", (unsigned long)r);
    r = target(h, &u, &length);
    printf(" %lx %d\n", (unsigned long)r, _wcsnicmp(b, L"\\Device\\HarddiskVolume", 22) == 0);
    NtClose(h);
}

static void state(const char *what, query f, HANDLE h, ULONG size)
{
    LONG b[4] = {0};
    LONGLONG left;
    ULONG length = 0;
    LONG r = f(h, 0, b, size, &length);
    memcpy(&left, b, sizeof left);
    printf("%s: %lx %lu", what, (unsigned long)r, length);
    if (size == 8)
        printf(", %ld %lx", b[0], b[1]);
    else
        printf(", %d %d", left > 0, (BYTE)b[2]);
    printf("\n");
}

static void states(void)
{
    query event, mutant, semaphore, timer;
    HANDLE e = CreateEventW(NULL, TRUE, TRUE, NULL), a = CreateEventW(NULL, FALSE, FALSE, NULL);
    HANDLE m = CreateMutexW(NULL, FALSE, NULL), s = CreateSemaphoreW(NULL, 2, 5, NULL), t = CreateWaitableTimerW(NULL, TRUE, NULL), weak;
    LARGE_INTEGER due;
    LONG b[4];
    ULONG length = 7;
    LONG r;
    FIND(event, "NtQueryEvent");
    FIND(mutant, "NtQueryMutant");
    FIND(semaphore, "NtQuerySemaphore");
    FIND(timer, "NtQueryTimer");
    state("a set event", event, e, 8);
    state("an automatic one", event, a, 8);
    state("a free mutant", mutant, m, 8);
    WaitForSingleObject(m, 0);
    WaitForSingleObject(m, 0);
    state("owned twice", mutant, m, 8);
    state("a semaphore", semaphore, s, 8);
    state("a timer", timer, t, 16);
    due.QuadPart = -36000000000LL;
    SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE);
    state("set", timer, t, 16);
    due.QuadPart = 0;
    SetWaitableTimer(t, &due, 0, NULL, NULL, FALSE);
    WaitForSingleObject(t, 5000);
    state("fired", timer, t, 16);
    r = event(e, 0, b, 7, &length);
    printf("too short %lx %lu", (unsigned long)r, length);
    r = event(e, 0, b, 16, &length);
    printf(", too long %lx %lu", (unsigned long)r, length);
    printf(", another class %lx", (unsigned long)event(e, 1, b, 8, NULL));
    printf(", another type %lx", (unsigned long)event(m, 0, b, 8, NULL));
    DuplicateHandle(GetCurrentProcess(), e, GetCurrentProcess(), &weak, SYNCHRONIZE, FALSE, 0);
    printf(", without the right %lx", (unsigned long)event(weak, 0, b, 8, NULL));
    printf(", no length %lx\n", (unsigned long)event(e, 0, b, 8, NULL));
    CloseHandle(weak);
    CloseHandle(e);
    CloseHandle(a);
    CloseHandle(m);
    CloseHandle(s);
    CloseHandle(t);
}

int main(void)
{
    LUID one = {0, 0}, two = {0, 0};
    ULONGLONG version = 0;
    DWORD kind_of = 0, form = 7;
    LONG r;
    FIND(open_directory, "NtOpenDirectoryObject");
    FIND(open_link, "NtOpenSymbolicLinkObject");
    FIND(list, "NtQueryDirectoryObject");
    FIND(target, "NtQuerySymbolicLinkObject");
    FIND(new_luid, "NtAllocateLocallyUniqueId");
    FIND(family, "RtlGetDeviceFamilyInfoEnum");
    opening();
    listing();
    links();
    states();
    r = new_luid(&one);
    new_luid(&two);
    printf("a LUID %lx, another %d\n", (unsigned long)r, two.LowPart > one.LowPart);
    family(&version, &kind_of, &form);
    printf("version %d, family %lu, form %lu\n", (int)(version >> 48), kind_of, form);
    family(NULL, NULL, NULL);
    return 0;
}
