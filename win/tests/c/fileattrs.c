/* GetFileAttributesExA/W, GetFullPathNameA and GetDriveType of roots,
   folders and files. Only paths the program makes itself, and their
   relation to the current directory, are printed. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

static unsigned long long ft(FILETIME t)
{
    return ((unsigned long long)t.dwHighDateTime << 32) | t.dwLowDateTime;
}

static void show(const char *what, const char *name, GET_FILEEX_INFO_LEVELS level)
{
    WIN32_FILE_ATTRIBUTE_DATA d;
    memset(&d, 0xCC, sizeof d);
    SetLastError(0xDEAD);
    BOOL ok = GetFileAttributesExA(name, level, &d);
    DWORD e = GetLastError();
    printf("  %s: %d, error %lu", what, ok, e);
    if (ok) {
        printf(", attributes %#lx", d.dwFileAttributes);
        /* (A directory's size depends on the file system: NTFS gives its
           index's.) */
        if (!(d.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY))
            printf(", size %lu:%lu", d.nFileSizeHigh, d.nFileSizeLow);
        printf(", created <= written %d, times set %d", ft(d.ftCreationTime) <= ft(d.ftLastWriteTime), ft(d.ftCreationTime) != 0 && ft(d.ftLastAccessTime) != 0 && ft(d.ftLastWriteTime) != 0);
    }
    else
        printf(", block untouched %d", d.dwFileAttributes == 0xCCCCCCCC);
    printf("\n");
}

static void full(const char *what, const char *name, DWORD size)
{
    char buf[MAX_PATH];
    char *part = (char *)1;
    memset(buf, 'x', sizeof buf);
    SetLastError(0xDEAD);
    DWORD n = GetFullPathNameA(name, size, buf, &part);
    DWORD e = GetLastError();
    printf("  %s: %lu, error %lu", what, n, e);
    if (n && n < size)
        printf(", [%s], file part %s", buf, part == NULL ? "NULL" : part == (char *)1 ? "untouched" : part);
    printf("\n");
}

/* b = a, then the text of b2, then c. */
static void make(wchar_t *b, const wchar_t *a, const wchar_t *b2, const wchar_t *c)
{
    wcscpy(b, a);
    wcscat(b, b2);
    wcscat(b, c);
}

/* GetDriveTypeW of `p` and the last error it leaves (1234 before). */
static void drive_type(const char *what, const wchar_t *p)
{
    SetLastError(1234);
    UINT t = GetDriveTypeW(p);
    printf("GetDriveTypeW %s: %u error %lu\n", what, t, GetLastError());
}

static void drive_types(void)
{
    wchar_t cur[MAX_PATH], b[MAX_PATH + 40];
    GetCurrentDirectoryW(MAX_PATH, cur);
    CreateDirectoryW(L"gdtsub", NULL);
    CreateDirectoryW(L"gdtsub\\inner", NULL);
    HANDLE h = CreateFileW(L"gdtsub\\file.txt", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    CloseHandle(h);
    /* A drive letter that is not there. */
    DWORD drives = GetLogicalDrives();
    wchar_t none = L'Z';
    while (none > L'D' && (drives & (1u << (none - L'A'))))
        none--;
    drive_type("NULL", NULL);
    drive_type("empty", L"");
    drive_type("\\", L"\\");
    drive_type("/", L"/");
    drive_type(".", L".");
    drive_type(".\\", L".\\");
    drive_type("folder", L"gdtsub");
    drive_type("folder\\", L"gdtsub\\");
    drive_type("folder/", L"gdtsub/");
    drive_type("FOLDER\\", L"GDTSUB\\");
    drive_type("folder.\\", L"gdtsub.\\");
    drive_type("folder\\inner\\", L"gdtsub\\inner\\");
    drive_type("folder\\inner\\..\\", L"gdtsub\\inner\\..\\");
    drive_type("file", L"gdtsub\\file.txt");
    drive_type("file\\", L"gdtsub\\file.txt\\");
    drive_type("missing\\", L"gdtsub\\none\\");
    drive_type("missing", L"gdtsub\\none");
    drive_type("pattern\\", L"gdt*\\");
    make(b, L"", cur, L"\\gdtsub\\");
    drive_type("full folder\\", b);
    make(b, L"", cur, L"\\gdtsub");
    drive_type("full folder", b);
    make(b, L"", cur, L"\\gdtsub\\\\");
    drive_type("full folder\\\\", b);
    make(b, L"", cur, L"\\gdtsub\\file.txt\\");
    drive_type("full file\\", b);
    make(b, L"?", L"", L":"); b[0] = cur[0];
    drive_type("X:", b);
    make(b, L"?", L"", L":\\"); b[0] = cur[0];
    drive_type("X:\\", b);
    make(b, L"?", L"", L":/"); b[0] = cur[0];
    drive_type("X:/", b);
    make(b, L"?", L"", L":\\.\\"); b[0] = cur[0];
    drive_type("X:\\.\\", b);
    make(b, L"?", L"", L":\\."); b[0] = cur[0];
    drive_type("X:\\.", b);
    make(b, L"?", L"", L":\\\\"); b[0] = cur[0];
    drive_type("X:\\\\", b);
    make(b, L"?", L"", L":nonexistent\\"); b[0] = cur[0];
    drive_type("X:relative\\", b);
    make(b, L"\\\\?\\?", L"", L":\\"); b[4] = cur[0];
    drive_type("\\\\?\\X:\\", b);
    make(b, L"\\\\.\\?", L"", L":\\"); b[4] = cur[0];
    drive_type("\\\\.\\X:\\", b);
    make(b, L"\\\\?\\?", L"", L":"); b[4] = cur[0];
    drive_type("\\\\?\\X:", b);
    make(b, L"?", L"", L":\\"); b[0] = none;
    drive_type("no such drive", b);
    make(b, L"?", L"", L":"); b[0] = none;
    drive_type("no such drive, no \\", b);
    drive_type("1:\\", L"1:\\");
    {
        static const char *as[] = {"gdtsub\\", "gdtsub", "gdtsub\\file.txt\\", "\\"};
        for (int i = 0; i < 4; i++) {
            SetLastError(1234);
            UINT t = GetDriveTypeA(as[i]);
            printf("GetDriveTypeA %s: %u error %lu\n", as[i], t, GetLastError());
        }
    }
    DeleteFileW(L"gdtsub\\file.txt");
    RemoveDirectoryW(L"gdtsub\\inner");
    RemoveDirectoryW(L"gdtsub");
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    char build[MAX_PATH], file[MAX_PATH], dir[MAX_PATH], ro[MAX_PATH], path[MAX_PATH * 2];
    /* Names of this build's own: fileattrs-<build>. */
    GetModuleFileNameA(NULL, build, MAX_PATH);
    char *stem = strrchr(build, '\\') ? strrchr(build, '\\') + 1 : build;
    if (strrchr(stem, '.'))
        *strrchr(stem, '.') = 0;
    snprintf(file, sizeof file, "%s.data", stem);
    snprintf(dir, sizeof dir, "%s.dir", stem);
    snprintf(ro, sizeof ro, "%s.ro", stem);
    HANDLE h = CreateFileA(file, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    static char data[70000];
    DWORD n;
    WriteFile(h, data, sizeof data, &n, NULL);
    CloseHandle(h);
    CreateDirectoryA(dir, NULL);
    h = CreateFileA(ro, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_READONLY, NULL);
    CloseHandle(h);

    printf("== GetFileAttributesExA\n");
    show("a file", file, GetFileExInfoStandard);
    show("a directory", dir, GetFileExInfoStandard);
    show("a read-only file", ro, GetFileExInfoStandard);
    show("the current directory", ".", GetFileExInfoStandard);
    show("a missing file", "fileattrs-no-such-file", GetFileExInfoStandard);
    show("in a missing directory", "fileattrs-no-such-dir\\x", GetFileExInfoStandard);
    snprintf(path, sizeof path, "%s\\", file);
    show("a file with a trailing backslash", path, GetFileExInfoStandard);
    snprintf(path, sizeof path, "%s\\", dir);
    show("a directory with a trailing backslash", path, GetFileExInfoStandard);
    show("an empty name", "", GetFileExInfoStandard);
    show("level 1", file, GetFileExMaxInfoLevel);

    printf("== SetFileAttributesA\n");
    BOOL ok;
    DWORD e;
    SetLastError(0xDEAD);
    ok = SetFileAttributesA(file, FILE_ATTRIBUTE_HIDDEN);
    e = GetLastError();
    printf("  hidden: %d, error %lu\n", ok, e);
    show("then", file, GetFileExInfoStandard);
    SetLastError(0xDEAD);
    ok = SetFileAttributesA(file, 0);
    e = GetLastError();
    printf("  none: %d, error %lu\n", ok, e);
    show("then", file, GetFileExInfoStandard);
    SetLastError(0xDEAD);
    ok = SetFileAttributesA(dir, FILE_ATTRIBUTE_READONLY);
    e = GetLastError();
    printf("  a directory read-only: %d, error %lu\n", ok, e);
    show("then", dir, GetFileExInfoStandard);
    SetFileAttributesA(dir, 0);
    SetLastError(0xDEAD);
    ok = SetFileAttributesA("fileattrs-no-such-file", 0);
    e = GetLastError();
    printf("  a missing file: %d, error %lu\n", ok, e);

    printf("== GetFileAttributesExW\n");
    wchar_t wfile[MAX_PATH];
    MultiByteToWideChar(CP_ACP, 0, file, -1, wfile, MAX_PATH);
    WIN32_FILE_ATTRIBUTE_DATA d;
    SetLastError(0xDEAD);
    ok = GetFileAttributesExW(wfile, GetFileExInfoStandard, &d);
    e = GetLastError();
    printf("  a file: %d, error %lu, attributes %#lx, size %lu\n", ok, e, d.dwFileAttributes, d.nFileSizeLow);
    SetLastError(0xDEAD);
    ok = GetFileAttributesExW(L"fileattrs-no-such-file", GetFileExInfoStandard, &d);
    e = GetLastError();
    printf("  a missing file: %d, error %lu\n", ok, e);

    printf("== GetFullPathNameA\n");
    full("C:\\a\\b\\..\\c.txt", "C:\\a\\b\\..\\c.txt", MAX_PATH);
    full("C:/a/./b/", "C:/a/./b/", MAX_PATH);
    full("C:\\a\\..\\..\\x", "C:\\a\\..\\..\\x", MAX_PATH);
    full("C:\\x\\name. . .", "C:\\x\\name. . .", MAX_PATH);
    full("C:\\x\\\xe9t\xe9.txt (1252)", "C:\\x\\\xe9t\xe9.txt", MAX_PATH);
    full("into 5 bytes", "C:\\a\\c.txt", 5);
    full("into exactly enough", "C:\\a\\c.txt", 10);
    full("into one more", "C:\\a\\c.txt", 11);
    full("an empty name", "", MAX_PATH);
    char cwd[MAX_PATH], got[MAX_PATH];
    GetCurrentDirectoryA(MAX_PATH, cwd);
    n = GetFullPathNameA(file, MAX_PATH, got, NULL);
    snprintf(path, sizeof path, "%s\\%s", cwd, file);
    printf("  a relative name: the current directory and it %d (length right %d)\n", strcmp(got, path) == 0, n == strlen(path));
    n = GetFullPathNameA("..", MAX_PATH, got, NULL);
    char *slash = strrchr(cwd, '\\');
    /* (A parent that is a drive's root keeps its backslash.) */
    DWORD parent = slash ? (DWORD)(slash - cwd) : 0;
    if (parent == 2)
        parent = 3;
    printf("  \"..\": the parent %d\n", slash && n == parent && strncmp(got, cwd, n) == 0);

    DeleteFileA(file);
    SetFileAttributesA(ro, FILE_ATTRIBUTE_NORMAL);
    DeleteFileA(ro);
    RemoveDirectoryA(dir);
    drive_types();
    return 0;
}
