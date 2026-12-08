/* Edge cases found in the Phase 4 review, each compared with Windows.
   The child modes run this program again ("edges child ..."). */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

static int child(const char *mode)
{
    if (strcmp(mode, "cmdlen") == 0)
        return (int)wcslen(GetCommandLineW());
    if (strcmp(mode, "env") == 0) {
        /* Started with entries that have no '=': they are not variables. */
        wchar_t b[16];
        DWORD foo = GetEnvironmentVariableW(L"FOO", b, 16);
        DWORD e1 = GetLastError();
        DWORD drive = GetEnvironmentVariableW(L"=X:", b, 16);
        DWORD e2 = GetLastError();
        DWORD bar = GetEnvironmentVariableW(L"BAR", b, 16);
        return (int)(foo * 100000 + (e1 == ERROR_ENVVAR_NOT_FOUND) * 10000 + drive * 1000 + (e2 == ERROR_ENVVAR_NOT_FOUND) * 100 + bar);
    }
    return 1;
}

/* Starts this program as "child <mode>" with `env` (wide) and `dir`;
   returns its exit code, or prints why it did not start. */
static void run_child(const char *what, const wchar_t *mode, const wchar_t *env, const wchar_t *dir)
{
    wchar_t path[MAX_PATH], cmd[MAX_PATH + 32];
    GetModuleFileNameW(NULL, path, MAX_PATH);
    wcscpy(cmd, L"\"");
    wcscat(cmd, path);
    wcscat(cmd, L"\" child ");
    wcscat(cmd, mode);
    STARTUPINFOW si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    PROCESS_INFORMATION pi;
    SetLastError(0);
    if (!CreateProcessW(path, cmd, NULL, NULL, FALSE, CREATE_UNICODE_ENVIRONMENT, (void *)env, dir, &si, &pi)) {
        printf("%s: CreateProcess failed, error %lu\n", what, GetLastError());
        return;
    }
    DWORD code = 0;
    WaitForSingleObject(pi.hProcess, INFINITE);
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    printf("%s: exit code %lu\n", what, code);
}

static void environment_and_directory(void)
{
    static const wchar_t env[] = L"FOO\0=X:\0BAR=1\0";
    run_child("environment entries without '='", L"env", env, NULL);
    run_child("a current directory that does not exist", L"cmdlen", NULL, L"opos_no_such_directory");
    run_child("a file as current directory", L"cmdlen", NULL, L"opos_edges_file.txt");
}

/* The ANSI functions given a NULL name fail as for an empty one. */
static void null_ansi_names(void)
{
    SetLastError(0);
    HANDLE h = CreateFileA(NULL, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    printf("CreateFileA(NULL): %s, error %lu\n", h == INVALID_HANDLE_VALUE ? "failed" : "opened", GetLastError());
    if (h != INVALID_HANDLE_VALUE)
        CloseHandle(h);
    SetLastError(0);
    DWORD a = GetFileAttributesA(NULL);
    printf("GetFileAttributesA(NULL): %lx, error %lu\n", a, GetLastError());
    SetLastError(0);
    BOOL ok = DeleteFileA(NULL);
    printf("DeleteFileA(NULL): %d, error %lu\n", ok, GetLastError());
    SetLastError(0);
    ok = CreateDirectoryA(NULL, NULL);
    printf("CreateDirectoryA(NULL): %d, error %lu\n", ok, GetLastError());
    SetLastError(0);
    ok = RemoveDirectoryA(NULL);
    printf("RemoveDirectoryA(NULL): %d, error %lu\n", ok, GetLastError());
    WIN32_FIND_DATAA d;
    SetLastError(0);
    h = FindFirstFileA(NULL, &d);
    printf("FindFirstFileA(NULL): %s, error %lu\n", h == INVALID_HANDLE_VALUE ? "failed" : "found", GetLastError());
    if (h != INVALID_HANDLE_VALUE)
        FindClose(h);
    SetLastError(0);
    ok = MoveFileExA(NULL, "opos_edges_nothing.txt", 0);
    printf("MoveFileExA(NULL, name): %d, error %lu\n", ok, GetLastError());
    SetLastError(0);
    ok = SetCurrentDirectoryA(NULL);
    printf("SetCurrentDirectoryA(NULL): %d, error %lu\n", ok, GetLastError());
}

/* A name whose UTF-16 units end in the bytes of "NUL" is a file. */
static void unicode_name(void)
{
    static const wchar_t name[] = L"\x304E\x3055\x304C.txt";
    HANDLE h = CreateFileW(name, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD n = 0;
    if (h != INVALID_HANDLE_VALUE) {
        WriteFile(h, "abc", 3, &n, NULL);
        CloseHandle(h);
    }
    BOOL there = GetFileAttributesW(name) != INVALID_FILE_ATTRIBUTES;
    DWORD size = 0;
    h = CreateFileW(name, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    if (h != INVALID_HANDLE_VALUE) {
        size = GetFileSize(h, NULL);
        CloseHandle(h);
    }
    printf("non-ASCII name: wrote %lu, exists %d, size %lu, deleted %d\n", n, there, size, DeleteFileW(name));
}

/* ReadFile/WriteFile with an OVERLAPPED on a handle opened without
   FILE_FLAG_OVERLAPPED: the offset in it is where the I/O happens. */
static void overlapped_offsets(void)
{
    const char *name = "opos_edges_file.txt";
    HANDLE h = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD n = 0;
    WriteFile(h, "0123456789", 10, &n, NULL);
    OVERLAPPED ov;
    memset(&ov, 0, sizeof ov);
    ov.Offset = 20;
    ov.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    BOOL ok = WriteFile(h, "XY", 2, &n, &ov);
    printf("write at 20: %d, %lu bytes, event %lu, internal %lx/%lu, size %lu\n", ok, n, WaitForSingleObject(ov.hEvent, 0), (DWORD)ov.Internal, (DWORD)ov.InternalHigh, GetFileSize(h, NULL));
    char buf[32];
    memset(buf, 0, sizeof buf);
    memset(&ov, 0, sizeof ov);
    ov.Offset = 5;
    ok = ReadFile(h, buf, 3, &n, &ov);
    printf("read 3 at 5: %d, %lu bytes [%s], internal %lx/%lu\n", ok, n, buf, (DWORD)ov.Internal, (DWORD)ov.InternalHigh);
    memset(buf, 0, sizeof buf);
    ok = ReadFile(h, buf, 2, &n, NULL);
    printf("then a plain read: %d, %lu bytes [%s]\n", ok, n, buf);
    memset(&ov, 0, sizeof ov);
    ov.Offset = 100;
    SetLastError(0);
    n = 77;
    ok = ReadFile(h, buf, 3, &n, &ov);
    printf("read past the end: %d, error %lu, %lu bytes, internal %lx\n", ok, GetLastError(), n, (DWORD)ov.Internal);
    CloseHandle(h);
}

/* CompareString: a prefix sorts first. */
static void compare_strings(void)
{
    static const char *pairs[][2] = {{"abc", "abcd"}, {"abcd", "abc"}, {"abc", "abc"}, {"", "a"}, {"a", ""}, {"file", "file1"}, {"ABC", "abcd"}};
    for (int i = 0; i < 7; i++) {
        int s = CompareStringA(LOCALE_USER_DEFAULT, 0, pairs[i][0], -1, pairs[i][1], -1);
        int c = CompareStringA(LOCALE_USER_DEFAULT, NORM_IGNORECASE, pairs[i][0], -1, pairs[i][1], -1);
        wchar_t a[8], b[8];
        MultiByteToWideChar(CP_ACP, 0, pairs[i][0], -1, a, 8);
        MultiByteToWideChar(CP_ACP, 0, pairs[i][1], -1, b, 8);
        int w = CompareStringW(LOCALE_USER_DEFAULT, 0, a, -1, b, -1);
        int x = CompareStringEx(LOCALE_NAME_USER_DEFAULT, 0, a, -1, b, -1, NULL, NULL, 0);
        printf("compare [%s] [%s]: %d, ignoring case %d, W %d, Ex %d\n", pairs[i][0], pairs[i][1], s, c, w, x);
    }
}

/* Linguistic order: hyphens weigh little in word sort and as symbols in
   string sort, accents after letters, Swedish and Spanish letters of their
   own, French accents from the end; and the sort keys themselves. */
static void linguistic(void)
{
    static const wchar_t *pairs[][2] = {{L"co-op", L"coop"}, {L"co-op", L"co op"}, {L"a-b", L"aa"}, {L"\x00e4", L"b"}, {L"\x00e4", L"z"},
                                        {L"\x00f1", L"o"}, {L"c\x00f4te", L"cot\x00e9"}, {L"\x00e6", L"ae"}, {L"\x00df", L"ss"},
                                        {L"A", L"a"}, {L"\x00c9", L"e"}, {L"\x0101", L"b"}};
    static const wchar_t *locs[] = {L"en-US", L"sv-SE", L"es-ES", L"fr-FR"};
    for (int i = 0; i < 12; i++) {
        printf("linguistic %d:", i);
        for (int l = 0; l < 4; l++) {
            int w = CompareStringEx(locs[l], 0, pairs[i][0], -1, pairs[i][1], -1, NULL, NULL, 0);
            int s = CompareStringEx(locs[l], SORT_STRINGSORT, pairs[i][0], -1, pairs[i][1], -1, NULL, NULL, 0);
            int c = CompareStringEx(locs[l], NORM_IGNORECASE | NORM_IGNORENONSPACE, pairs[i][0], -1, pairs[i][1], -1, NULL, NULL, 0);
            printf(" %d%d%d", w, s, c);
        }
        printf("\n");
    }
    static const wchar_t *keys[] = {L"co-op", L"\x00c9t\x00e9", L"Stra\x00df" L"e", L"'a"};
    for (int i = 0; i < 4; i++) {
        BYTE k[64];
        int n = LCMapStringEx(L"fr-FR", LCMAP_SORTKEY, keys[i], -1, (LPWSTR)k, sizeof k, NULL, NULL, 0);
        printf("sort key %d:", i);
        for (int j = 0; j < n; j++)
            printf(" %02X", k[j]);
        printf("\n");
    }
}

/* NORM_IGNORESYMBOLS leaves symbols and spaces out of sort keys as it
   does out of comparisons. */
static void ignore_symbols(void)
{
    static const wchar_t *s[] = {L"a-b", L"a b!", L"ab", L"-", L"x.y,z"};
    for (int i = 0; i < 5; i++) {
        BYTE k[64];
        int n = LCMapStringEx(L"en-US", LCMAP_SORTKEY | NORM_IGNORESYMBOLS, s[i], -1, (LPWSTR)k, sizeof k, NULL, NULL, 0);
        printf("ignoring symbols, key %d (%d):", i, n);
        for (int j = 0; j < n; j++)
            printf(" %02X", k[j]);
        n = LCMapStringW(LOCALE_USER_DEFAULT, LCMAP_SORTKEY | NORM_IGNORESYMBOLS, s[i], -1, (LPWSTR)k, sizeof k);
        int c = CompareStringEx(L"en-US", NORM_IGNORESYMBOLS, s[i], -1, L"ab", -1, NULL, NULL, 0);
        printf(" | W %d | compared with ab %d\n", n, c);
    }
}

/* CreateProcessW with a command line of `total` characters (this program,
   then "child cmdlen" and padding): whether it starts, and the length of
   the command line the child sees. */
static void long_command_line(size_t total)
{
    wchar_t path[MAX_PATH];
    GetModuleFileNameW(NULL, path, MAX_PATH);
    wchar_t *cmd = malloc((total + 1) * sizeof(wchar_t));
    wcscpy(cmd, L"\"");
    wcscat(cmd, path);
    wcscat(cmd, L"\" child cmdlen ");
    int n = (int)wcslen(cmd);
    for (size_t i = (size_t)n; i < total; i++)
        cmd[i] = L'x';
    cmd[total] = 0;
    STARTUPINFOW si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    PROCESS_INFORMATION pi;
    SetLastError(0);
    BOOL ok = CreateProcessW(path, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi);
    DWORD e = GetLastError();
    if (!ok) {
        printf("command line of %u characters: CreateProcess failed, error %lu\n", (unsigned)total, e);
    } else {
        DWORD code = 0;
        WaitForSingleObject(pi.hProcess, INFINITE);
        GetExitCodeProcess(pi.hProcess, &code);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
        printf("command line of %u characters: the child sees %lu\n", (unsigned)total, code);
    }
    free(cmd);
}

/* Whether `h` is still an open handle. */
static int is_open(HANDLE h)
{
    DWORD flags;
    return GetHandleInformation(h, &flags) != 0;
}

/* DuplicateHandle with DUPLICATE_CLOSE_SOURCE closes the source handle
   even when the call fails. */
static void duplicate_close_source(void)
{
    HANDLE me = GetCurrentProcess(), out = NULL;
    HANDLE e = CreateEventA(NULL, TRUE, FALSE, NULL);
    SetLastError(0);
    BOOL ok = DuplicateHandle(me, e, (HANDLE)(ULONG_PTR)0x7FF0, &out, 0, FALSE, DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE);
    DWORD err = GetLastError();
    int src = is_open(e);
    printf("close source, bad target process: %d, error %lu, source open %d\n", ok, err, src);
    if (src)
        CloseHandle(e);

    /* The source goes first: the copy gets its handle value. */
    e = CreateEventA(NULL, TRUE, FALSE, NULL);
    SetLastError(0);
    ok = DuplicateHandle(me, e, me, &out, 0, FALSE, DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE);
    err = GetLastError();
    printf("close source: %d, error %lu, same value %d, copy open %d\n", ok, err, out == e, ok && is_open(out));
    if (ok)
        CloseHandle(out);

    /* A handle protected from closing stays open. */
    e = CreateEventA(NULL, TRUE, FALSE, NULL);
    SetHandleInformation(e, HANDLE_FLAG_PROTECT_FROM_CLOSE, HANDLE_FLAG_PROTECT_FROM_CLOSE);
    SetLastError(0);
    ok = DuplicateHandle(me, e, me, &out, 0, FALSE, DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE);
    err = GetLastError();
    DWORD fs = 99, fc = 99;
    src = GetHandleInformation(e, &fs);
    int copy = ok && out != e && GetHandleInformation(out, &fc);
    printf("close a protected source: %d, error %lu, source open %d (flags %lu), copy open %d (flags %lu)\n", ok, err, src, fs, copy, fc);
    if (src) {
        SetHandleInformation(e, HANDLE_FLAG_PROTECT_FROM_CLOSE, 0);
        CloseHandle(e);
    }
    if (copy)
        CloseHandle(out);
}

int main(int argc, char **argv)
{
    if (argc > 2 && strcmp(argv[1], "child") == 0)
        return child(argv[2]);

    /* Unbuffered, so that a crash shows how far the program got. */
    setvbuf(stdout, NULL, _IONBF, 0);
    duplicate_close_source();
    null_ansi_names();
    unicode_name();
    overlapped_offsets();
    environment_and_directory();
    DeleteFileA("opos_edges_file.txt");
    compare_strings();
    linguistic();
    long_command_line(1000);
    long_command_line(32766);
    long_command_line(32767);
    long_command_line(40000);
    long_command_line(70000);
    ignore_symbols();
    return 0;
}
