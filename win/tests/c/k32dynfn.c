/* Unwind data for code made at run time: tables, callbacks and growable
 * tables, and what looking up an address finds. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>

/* Neither toolchain's kernel32 library has all of these. */
typedef DWORD (NTAPI *Add)(void **table, RUNTIME_FUNCTION *functions, DWORD count, DWORD most, ULONG_PTR from, ULONG_PTR to);
typedef void (NTAPI *Grow)(void *table, DWORD count);
typedef void (NTAPI *Remove)(void *table);

static char *code;
static int asked;
static RUNTIME_FUNCTION by_callback;

static void set(RUNTIME_FUNCTION *f, DWORD begin, DWORD end)
{
    f->BeginAddress = begin;
    f->EndAddress = end;
    f->UnwindData = 0x800;
}

static PRUNTIME_FUNCTION CALLBACK callback(DWORD64 at, void *context)
{
    DWORD64 offset = at - (DWORD64)code;
    asked += context == &asked;
    return offset >= 0x100 && offset < 0x200 ? &by_callback : NULL;
}

/* The function found at `offset`: its number in `table`, `.` for none, `!`
 * for one that is not of the table. */
static void show(const char *what, const RUNTIME_FUNCTION *table, int count, const DWORD *offsets, int n)
{
    int i;
    printf("%s:", what);
    for (i = 0; i < n; i++) {
        DWORD64 base = 1;
        const RUNTIME_FUNCTION *f = RtlLookupFunctionEntry((DWORD64)code + offsets[i], &base, NULL);
        if (!f)
            printf(" .");
        else if (f >= table && f < table + count)
            printf(" %d%s", (int)(f - table), base == (DWORD64)code ? "" : "?");
        else
            printf(" !");
    }
    printf("\n");
}

static void tables(void)
{
    static const DWORD at[] = { 0, 0x10, 0x1F, 0x20, 0x45, 0x60, 0x70, 0x900 };
    static const DWORD other[] = { 0x545, 0x515, 0x530, 0x538 };
    static RUNTIME_FUNCTION sorted[3], unsorted[3];
    set(&sorted[0], 0x10, 0x20);
    set(&sorted[1], 0x40, 0x60);
    set(&sorted[2], 0x60, 0x70);
    set(&unsorted[0], 0x540, 0x560);
    set(&unsorted[1], 0x510, 0x520);
    set(&unsorted[2], 0x530, 0x538);
    show("nothing", sorted, 3, at, 8);
    printf("added %d\n", RtlAddFunctionTable(sorted, 3, (DWORD64)code));
    show("a table", sorted, 3, at, 8);
    printf("added %d\n", RtlAddFunctionTable(unsorted, 3, (DWORD64)code));
    show("an unsorted one", unsorted, 3, other, 4);
    show("the first still", sorted, 3, at, 8);
    printf("deleted %d\n", RtlDeleteFunctionTable(unsorted));
    show("gone", unsorted, 3, other, 4);
    printf("deleted %d\n", RtlDeleteFunctionTable(sorted));
    show("gone", sorted, 3, at, 8);
    printf("deleted %d\n", RtlDeleteFunctionTable(sorted));
}

static void callbacks(void)
{
    static const DWORD at[] = { 0x100, 0x1FF, 0x10 }, past[] = { 0x1000 };
    DWORD64 id = (DWORD64)code | 3;
    set(&by_callback, 0x100, 0x200);
    printf("installed %d\n", RtlInstallFunctionTableCallback(id, (DWORD64)code, 0x1000, callback, &asked, NULL));
    show("by a callback", &by_callback, 1, at, 3);
    printf("asked %d\n", asked);
    show("past its range", &by_callback, 1, past, 1);
    printf("asked %d\n", asked);
    printf("deleted %d\n", RtlDeleteFunctionTable((RUNTIME_FUNCTION *)id));
    show("gone", &by_callback, 1, at, 3);
    printf("without its mark %d\n", RtlInstallFunctionTableCallback((DWORD64)code, (DWORD64)code, 0x1000, callback, &asked, NULL));
}

static void growing(void)
{
    static const DWORD at[] = { 0x10, 0x45, 0x65 };
    static RUNTIME_FUNCTION list[3];
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    Add add = (Add)(void *)GetProcAddress(ntdll, "RtlAddGrowableFunctionTable");
    Grow grow = (Grow)(void *)GetProcAddress(ntdll, "RtlGrowFunctionTable");
    Remove take_away = (Remove)(void *)GetProcAddress(ntdll, "RtlDeleteGrowableFunctionTable");
    void *table = NULL;
    DWORD s;
    set(&list[0], 0x10, 0x20);
    set(&list[1], 0x40, 0x60);
    set(&list[2], 0x60, 0x70);
    s = add(&table, list, 1, 3, (ULONG_PTR)code, (ULONG_PTR)code + 0x1000);
    printf("growable %lx, a handle %d\n", s, table != NULL);
    show("with one", list, 3, at, 3);
    grow(table, 3);
    show("with three", list, 3, at, 3);
    take_away(table);
    show("gone", list, 3, at, 3);
}

int main(void)
{
    static RUNTIME_FUNCTION over[1];
    DWORD64 base = 0, image = (DWORD64)GetModuleHandleA(NULL);
    code = VirtualAlloc(NULL, 0x10000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
    tables();
    callbacks();
    growing();
    set(&over[0], 0, 0x1000000);
    printf("over the image %d", RtlAddFunctionTable(over, 1, image));
    printf(", the image's own wins %d\n", RtlLookupFunctionEntry((DWORD64)(void *)main, &base, NULL) != over);
    return 0;
}
