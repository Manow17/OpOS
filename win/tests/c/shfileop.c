/* SHFileOperation without its windows: copying, moving, renaming and
   deleting files and folders, one, several and by wildcards, what goes into
   a folder and what takes a name, and every error. */
// libs: shell32
#include <windows.h>
#include <shellapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define QUIET (FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_NOCONFIRMMKDIR)

static wchar_t root[MAX_PATH];

static void write_file(const wchar_t *path, const char *text)
{
    DWORD n;
    HANDLE h = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(h, text, (DWORD)strlen(text), &n, NULL);
    CloseHandle(h);
}

/* A list of whole paths from names parted by '|'; a name after '=' is taken
   as it is. */
static wchar_t *list(wchar_t *to, const wchar_t *names)
{
    wchar_t *p = to;
    while (names && *names) {
        if (*names == '=')
            names++;
        else {
            wcscpy(p, root);
            p += wcslen(p);
            *p++ = '\\';
        }
        while (*names && *names != '|')
            *p++ = *names++;
        *p++ = 0;
        if (*names)
            names++;
    }
    *p = 0;
    return to;
}

static int by_name(const void *a, const void *b)
{
    return _wcsicmp(((const WIN32_FIND_DATAW *)a)->cFileName, ((const WIN32_FIND_DATAW *)b)->cFileName);
}

/* The tree below `dir`, each file with its text. */
static void tree(const wchar_t *dir)
{
    WIN32_FIND_DATAW *all = malloc(64 * sizeof *all);
    wchar_t path[600];
    HANDLE h;
    int n = 0, i;
    swprintf(path, 600, L"%ls\\*", dir);
    h = FindFirstFileW(path, &all[0]);
    if (h != INVALID_HANDLE_VALUE) {
        do {
            if (wcscmp(all[n].cFileName, L".") && wcscmp(all[n].cFileName, L".."))
                n++;
        } while (n < 63 && FindNextFileW(h, &all[n]));
        FindClose(h);
    }
    qsort(all, n, sizeof *all, by_name);
    for (i = 0; i < n; i++) {
        swprintf(path, 600, L"%ls\\%ls", dir, all[i].cFileName);
        if (all[i].dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) {
            printf(" %ls(", all[i].cFileName);
            tree(path);
            printf(" )");
        } else {
            char text[20] = "";
            DWORD got = 0;
            h = CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
            ReadFile(h, text, 19, &got, NULL);
            CloseHandle(h);
            printf(" %ls=%s%s", all[i].cFileName, text, all[i].dwFileAttributes & FILE_ATTRIBUTE_READONLY ? "!" : "");
        }
    }
    free(all);
}

static void run(const char *what, UINT function, const wchar_t *from, const wchar_t *to, FILEOP_FLAGS flags)
{
    static wchar_t a[4000], b[4000];
    SHFILEOPSTRUCTW op;
    int r;
    DWORD e;
    memset(&op, 0, sizeof op);
    op.wFunc = function;
    op.pFrom = list(a, from);
    op.pTo = to ? list(b, to) : NULL;
    op.fFlags = QUIET | flags;
    op.fAnyOperationsAborted = 7;
    op.hNameMappings = (void *)(ULONG_PTR)9;
    SetLastError(77);
    r = SHFileOperationW(&op);
    e = GetLastError();
    printf("%s: %x, error %lu, aborted %d, mappings %d\n   ", what, r, e, op.fAnyOperationsAborted, op.hNameMappings != NULL);
    tree(root);
    printf("\n");
}

/* The files every part begins with. */
static void start(const char *part)
{
    static wchar_t all[MAX_PATH + 2];
    SHFILEOPSTRUCTW op;
    memset(&op, 0, sizeof op);
    memset(all, 0, sizeof all);
    wcscpy(all, root);
    op.wFunc = FO_DELETE;
    op.pFrom = all;
    op.fFlags = QUIET;
    SetCurrentDirectoryW(L"..");
    if (GetFileAttributesW(root) != INVALID_FILE_ATTRIBUTES)
        SHFileOperationW(&op);
    if (!part)
        return;
    CreateDirectoryW(root, NULL);
    SetCurrentDirectoryW(root);
    write_file(L"a.txt", "a");
    write_file(L"b.txt", "b");
    write_file(L"c.dat", "c");
    CreateDirectoryW(L"d", NULL);
    write_file(L"d\\x.txt", "x");
    CreateDirectoryW(L"d\\e", NULL);
    write_file(L"d\\e\\y.txt", "y");
    printf("== %s\n", part);
}

static void copying(void)
{
    start("copy");
    run("a file to a new name", FO_COPY, L"a.txt", L"a2.txt", 0);
    run("a file into a folder", FO_COPY, L"a.txt", L"d", 0);
    run("a file onto a file", FO_COPY, L"b.txt", L"a2.txt", 0);
    run("a folder to a new name", FO_COPY, L"d", L"f", 0);
    write_file(L"d\\x.txt", "X");
    run("a folder into one that has it", FO_COPY, L"d", L"f", 0);
    run("and again", FO_COPY, L"d", L"f", 0);
    start("copy, several");
    run("two into a new folder", FO_COPY, L"a.txt|b.txt", L"n\\m", 0);
    run("by wildcard into a new folder", FO_COPY, L"*.txt", L"w", 0);
    run("all but the folders", FO_COPY, L"*", L"g", FOF_FILESONLY);
    run("each to its own", FO_COPY, L"a.txt|b.txt", L"1.txt|h\\2.txt", FOF_MULTIDESTFILES);
    run("two to a file", FO_COPY, L"a.txt|b.txt", L"c.dat", 0);
    run("one is missing", FO_COPY, L"a.txt|nope", L"k", 0);
    run("a wildcard for nothing", FO_COPY, L"nope*", L"kw", 0);
    start("copy, beside");
    run("beside itself", FO_COPY, L"a.txt", L"a.txt", FOF_RENAMEONCOLLISION);
    run("and again", FO_COPY, L"a.txt", L"a.txt", FOF_RENAMEONCOLLISION);
    start("copy, wrong");
    run("onto itself", FO_COPY, L"a.txt", L"a.txt", 0);
    run("a folder into itself", FO_COPY, L"d", L"d\\e\\z", 0);
    run("a missing file", FO_COPY, L"nope", L"k", 0);
    run("from a missing folder", FO_COPY, L"no\\nope", L"k", 0);
    run("to a bad name", FO_COPY, L"a.txt", L"a<b", 0);
    run("to a wildcard", FO_COPY, L"a.txt", L"w*", 0);
    run("to a folder's name that is new", FO_COPY, L"a.txt", L"ts\\", 0);
    run("below a file", FO_COPY, L"a.txt", L"b.txt\\x", 0);
    run("nothing", FO_COPY, L"", L"k", 0);
}

static void moving(void)
{
    HANDLE h;
    start("move");
    run("a file, making folders", FO_MOVE, L"a.txt", L"p\\q\\a.txt", 0);
    run("onto a file", FO_MOVE, L"b.txt", L"c.dat", 0);
    run("onto itself", FO_MOVE, L"c.dat", L"c.dat", 0);
    run("a folder into a folder", FO_MOVE, L"d", L"p", 0);
    run("a folder to a new name", FO_MOVE, L"p\\d", L"d", 0);
    run("by wildcard", FO_MOVE, L"d\\*", L"p", 0);
    run("a missing file", FO_MOVE, L"nope", L"k", 0);
    start("rename");
    run("a file", FO_RENAME, L"a.txt", L"r.txt", 0);
    run("a file, bare name", FO_RENAME, L"r.txt", L"=r2.txt", 0);
    run("a folder", FO_RENAME, L"d", L"dd", 0);
    run("its case", FO_RENAME, L"b.txt", L"B.txt", 0);
    run("to its own name", FO_RENAME, L"c.dat", L"c.dat", 0);
    run("to another folder", FO_RENAME, L"c.dat", L"dd\\c.dat", 0);
    run("two", FO_RENAME, L"c.dat|b.txt", L"z", 0);
    start("in use, read-only");
    h = CreateFileW(L"a.txt", GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    run("delete an open file", FO_DELETE, L"a.txt", NULL, 0);
    CloseHandle(h);
    SetFileAttributesW(L"b.txt", FILE_ATTRIBUTE_READONLY);
    run("onto a read-only file", FO_COPY, L"a.txt", L"b.txt", 0);
}

static void deleting(void)
{
    SHFILEOPSTRUCTW op;
    int r;
    DWORD e;
    start("delete");
    run("a file", FO_DELETE, L"a.txt", NULL, 0);
    run("one is missing", FO_DELETE, L"b.txt|nope", NULL, 0);
    SetFileAttributesW(L"d\\e\\y.txt", FILE_ATTRIBUTE_READONLY);
    run("a folder with a read-only file", FO_DELETE, L"d", NULL, 0);
    run("a missing file", FO_DELETE, L"nope", NULL, 0);
    run("in a missing folder", FO_DELETE, L"no\\nope", NULL, 0);
    run("a bad name", FO_DELETE, L"a<b", NULL, 0);
    run("a wildcard for nothing", FO_DELETE, L"nope*", NULL, 0);
    run("a relative name", FO_DELETE, L"=b.txt", NULL, 0);
    run("a wildcard", FO_DELETE, L"c.da?", NULL, 0);
    run("no such function", 9, L"a.txt", NULL, 0);
    memset(&op, 0, sizeof op);
    op.wFunc = FO_DELETE;
    op.fFlags = QUIET;
    op.fAnyOperationsAborted = 7;
    SetLastError(77);
    r = SHFileOperationW(&op);
    e = GetLastError();
    printf("no list: %d, error %lu, aborted %d\n", r, e, op.fAnyOperationsAborted);
}

int main(void)
{
    wchar_t self[MAX_PATH], *name;
    setvbuf(stdout, NULL, _IONBF, 0);
    GetModuleFileNameW(NULL, self, MAX_PATH);
    name = wcsrchr(self, '\\') + 1;
    if (wcsrchr(name, '.'))
        *wcsrchr(name, '.') = 0;
    /* A folder in a folder: `start` leaves the inner one before it goes. */
    GetCurrentDirectoryW(MAX_PATH, root);
    if (root[wcslen(root) - 1] == '\\')
        root[wcslen(root) - 1] = 0;
    wcscat(root, L"\\");
    wcscat(root, name);
    wcscat(root, L"-files");
    CreateDirectoryW(root, NULL);
    SetCurrentDirectoryW(root);
    copying();
    moving();
    deleting();
    start(NULL);
    printf("cleaned: %d\n", GetFileAttributesW(root) == INVALID_FILE_ATTRIBUTES);
    return 0;
}
