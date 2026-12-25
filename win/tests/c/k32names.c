/* Other names of a file: the long, the short and the final path. On folders
 * and files made here; the volume has short names or not. */
#define _WIN32_WINNT 0x0A00
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdio.h>
#include <wchar.h>

static WCHAR here[400];

static void long_path(const WCHAR *path, DWORD size)
{
    WCHAR out[600] = L"#";
    DWORD n, e;
    SetLastError(77);
    n = GetLongPathNameW(path, out, size);
    e = GetLastError();
    printf("long [%ls] %lu: %lu [%ls] error %lu\n", path ? path : L"(null)", size, n, out, e);
}

static void short_path(const WCHAR *path, DWORD size)
{
    WCHAR out[600] = L"#";
    DWORD n, e;
    SetLastError(77);
    n = GetShortPathNameW(path, out, size);
    e = GetLastError();
    printf("short [%ls] %lu: %lu [%ls] error %lu\n", path ? path : L"(null)", size, n, out, e);
}

/* `path` without the volume's number or GUID and this folder. */
static const WCHAR *shown(WCHAR *path)
{
    size_t n = wcslen(here);
    WCHAR *at = wcsstr(path, L"Volume");
    if (at) {
        WCHAR *end = wcschr(at, L'\\');
        if (end)
            wmemmove(at + 6, end, wcslen(end) + 1);
    }
    at = wcsstr(path, here);
    if (at)
        wmemmove(at, at + n, wcslen(at + n) + 1);
    return path;
}

static void final_path(const char *what, HANDLE file, DWORD flags)
{
    WCHAR out[600] = L"#";
    DWORD n, e, m;
    n = GetFinalPathNameByHandleW(file, out, 600, flags);
    e = GetLastError();
    printf("final %s, %lx: %d ", what, flags, n == wcslen(out));
    if (!n) {
        printf("error %lu\n", e);
        return;
    }
    printf("[%ls]\n", shown(out));
    wcscpy(out, L"#");
    m = GetFinalPathNameByHandleW(file, out, n, flags);
    e = GetLastError();
    printf("  one short: %ld more [%ls] error %lu\n", (long)(m - n), out, e);
    m = GetFinalPathNameByHandleW(file, out, n + 1, flags);
    printf("  just enough: %d\n", m == n);
}

int main(void)
{
    static const WCHAR *const made[] = {L"K32Dir\\MiXed.Txt", L"K32Dir\\A.B.C", L"K32Dir\\Ab.Text", L"K32Dir\\Abcdefghi", L"K32Dir\\.Dot", L"K32Dir\\A B.X", L"K32Dir\\+[,].=;"};
    static const WCHAR *const paths[] = {
        NULL, L"", L"k32dir", L"K32DIR\\MIXED.TXT", L"k32dir\\", L"k32dir\\\\mixed.txt", L"k32dir/mixed.txt", L".\\k32dir\\mixed.txt", L"k32dir\\..\\k32dir", L"k32dir\\none",
        L"none\\none", L"c:\\", L"c:", L"k32dir\\m*", L"k32dir\\mixed.txt\\", L"..", L".", L"k32dir\\mixed.txt\\x", L"a|b", L"NUL",
        L"k32dir\\a.b.c", L"k32dir\\ab.text", L"k32dir\\abcdefghi", L"k32dir\\.dot", L"k32dir\\a b.x", L"k32dir\\+[,].=;", L"k32dir\\mixed.txt."};
    WCHAR both[100] = L"k32dir\\MIXED.TXT";
    char out[600];
    HANDLE file, read_end, write_end;
    DWORD n, m, i;

    CreateDirectoryW(L"K32Dir", NULL);
    for (i = 0; i < sizeof made / sizeof *made; i++)
        CloseHandle(CreateFileW(made[i], GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));
    for (i = 0; i < sizeof paths / sizeof *paths; i++)
        long_path(paths[i], 600);
    for (i = 0; i < 20; i++)
        short_path(paths[i], 600);
    for (i = 0; i < 9; i++)
        long_path(L"k32dir", i);
    for (i = 5; i < 8; i++)
        short_path(L"k32dir", i);
    n = GetLongPathNameW(both, both, 100);
    printf("in place: %lu [%ls]\n", n, both);
    n = GetLongPathNameA("k32dir", out, 600);
    printf("A: %lu [%s], ", n, out);
    n = GetLongPathNameA("k32dir", out, 3);
    printf("%lu, ", n);
    n = GetShortPathNameA("k32dir", out, 600);
    printf("%lu [%s]\n", n, out);

    /* The folder this runs in, below its volume and without the separator. */
    GetCurrentDirectoryW(400, here);
    file = CreateFileW(L".", 0, 7, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    n = GetFinalPathNameByHandleW(file, here, 400, VOLUME_NAME_NONE);
    CloseHandle(file);
    if (n == 1)
        here[0] = 0;
    file = CreateFileW(L"k32DIR\\mixed.TXT", 0, 7, NULL, OPEN_EXISTING, 0, NULL);
    for (i = 0; i <= 12; i++)
        final_path("file", file, i);
    n = GetFinalPathNameByHandleA(file, out, 600, 0);
    m = GetFinalPathNameByHandleA(file, out, n, 0);
    printf("A: %d, one short %ld more\n", n == strlen(out), (long)(m - n));
    CloseHandle(file);
    file = CreateFileW(L"C:\\", 0, 7, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    here[0] = L'|';
    for (i = 0; i <= 4; i++)
        final_path("root", file, i);
    CloseHandle(file);
    file = CreateFileW(L"NUL", 0, 7, NULL, OPEN_EXISTING, 0, NULL);
    final_path("NUL", file, 0);
    CloseHandle(file);
    CreatePipe(&read_end, &write_end, NULL, 0);
    final_path("a pipe", read_end, 0);
    final_path("nothing", (HANDLE)0x12344, 0);
    for (i = 0; i < sizeof made / sizeof *made; i++)
        DeleteFileW(made[i]);
    RemoveDirectoryW(L"K32Dir");
    return 0;
}
