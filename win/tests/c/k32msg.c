/* FormatMessage from the system's texts and from a module's message table
   (k32msg.rc), with one as the other's second choice; HRESULTs made from
   Win32 errors; languages; memory it allocates; what it refuses. */
#include <windows.h>
#include <stdio.h>

static void print(const char *what, DWORD flags, const void *source, DWORD id, DWORD language, const DWORD_PTR *args)
{
    char b[400] = "@";
    DWORD n, e;
    SetLastError(0x1234);
    n = FormatMessageA(flags | FORMAT_MESSAGE_ARGUMENT_ARRAY, source, id, language, b, sizeof b, (va_list *)args);
    e = GetLastError();
    printf("%s %lx, flags %lx, language %lx: ", what, id, flags, language);
    if (n == 0) {
        printf("error %lu, buffer %s\n", e, b[0] == '@' ? "untouched" : "written");
        return;
    }
    if (n >= 2 && b[n - 1] == '\n' && b[n - 2] == '\r')
        b[n - 2] = 0;
    printf("[%s] %lu, error %lx\n", b, n, e);
}

static void system_texts(void)
{
    static const DWORD ids[] = {0, 1, 2, 3, 5, 6, 8, 87, 122, 126, 1400, 10048, 10054, 0x80070000, 0x80070005, 0x8007000e, 0x80070057, 0x800704c7, 0x80004001, 0x80004002, 0x80004005,
                                0x8000ffff, 0x80040154, 0x887a0004, 0x887a0005, 0x00070005, 0xc0070005, 0x10000002, 0x7ffffff};
    static const DWORD languages[] = {0, LANG_USER_DEFAULT, LANG_SYSTEM_DEFAULT, 0x409, 0x10409};
    const DWORD_PTR args[] = {(DWORD_PTR)"program.exe"};
    int i;
    for (i = 0; i < (int)(sizeof ids / sizeof *ids); i++)
        print("system", FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS, NULL, ids[i], 0, NULL);
    for (i = 0; i < (int)(sizeof languages / sizeof *languages); i++)
        print("system", FORMAT_MESSAGE_FROM_SYSTEM, NULL, 5, languages[i], NULL);
    print("system", FORMAT_MESSAGE_FROM_SYSTEM, NULL, 193, 0, args);
    print("system", FORMAT_MESSAGE_FROM_SYSTEM, NULL, 193, 0, NULL);
    print("system", FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS, NULL, 193, 0, NULL);
    print("system", FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_MAX_WIDTH_MASK, NULL, 2, 0, NULL);
    print("system", FORMAT_MESSAGE_FROM_SYSTEM | 20, NULL, 2, 0, NULL);
}

static void module_texts(void)
{
    static const DWORD both = FORMAT_MESSAGE_FROM_HMODULE | FORMAT_MESSAGE_FROM_SYSTEM;
    HMODULE me = GetModuleHandleA(NULL), kernel32 = GetModuleHandleA("kernel32.dll");
    const DWORD_PTR name[] = {(DWORD_PTR)"World"}, number[] = {42};
    print("module", FORMAT_MESSAGE_FROM_HMODULE, me, 100, 0, name);
    print("module", FORMAT_MESSAGE_FROM_HMODULE, NULL, 100, 0, name);
    print("module", FORMAT_MESSAGE_FROM_HMODULE, me, 101, 0, number);
    print("module", FORMAT_MESSAGE_FROM_HMODULE, me, 0xC0000001, 0, NULL);
    print("module", FORMAT_MESSAGE_FROM_HMODULE, me, 0xC0000001, 0x409, NULL);
    print("module", FORMAT_MESSAGE_FROM_HMODULE, me, 99, 0, NULL);
    print("module", FORMAT_MESSAGE_FROM_HMODULE, me, 102, 0, NULL);
    print("module", FORMAT_MESSAGE_FROM_HMODULE, me, 0xC0000002, 0, NULL);
    print("both", both, me, 100, 0, name);
    print("both", both, me, 5, 0, NULL);
    print("both", both, me, 0x7ffffff, 0, NULL);
    print("kernel32", FORMAT_MESSAGE_FROM_HMODULE, kernel32, 5, 0, NULL);
    print("string first", both | FORMAT_MESSAGE_FROM_STRING, "a string", 5, 0, NULL);
}

static void memory(void)
{
    char *a = (char *)1;
    wchar_t *w = (wchar_t *)1;
    DWORD n, e;
    n = FormatMessageA(FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_ALLOCATE_BUFFER, NULL, 5, 0, (char *)&a, 0, NULL);
    printf("A: %lu, size %u, flags %x, %s", n, (unsigned)LocalSize(a), LocalFlags(a), a);
    LocalFree(a);
    n = FormatMessageW(FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_ALLOCATE_BUFFER, NULL, 5, 0, (wchar_t *)&w, 0, NULL);
    printf("W: %lu, size %u, flags %x, %ls", n, (unsigned)LocalSize(w), LocalFlags(w), w);
    LocalFree(w);
    a = (char *)1;
    SetLastError(0x1234);
    n = FormatMessageA(FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_ALLOCATE_BUFFER, NULL, 0x7ffffff, 0, (char *)&a, 0, NULL);
    e = GetLastError();
    printf("no message: %lu, error %lu, %s\n", n, e, a ? "a pointer" : "null");
    a = (char *)1;
    n = FormatMessageA(FORMAT_MESSAGE_FROM_STRING | FORMAT_MESSAGE_ALLOCATE_BUFFER, "", 0, 0, (char *)&a, 0, NULL);
    e = GetLastError();
    printf("empty: %lu, error %lu, %s\n", n, e, a ? "a pointer" : "null");
}

int main(void)
{
    system_texts();
    module_texts();
    memory();
    print("no source", 0, NULL, 5, 0, NULL);
    print("no source", FORMAT_MESSAGE_IGNORE_INSERTS, NULL, 5, 0, NULL);
    print("unknown flags", FORMAT_MESSAGE_FROM_SYSTEM | 0x4000, NULL, 5, 0, NULL);
    return 0;
}
