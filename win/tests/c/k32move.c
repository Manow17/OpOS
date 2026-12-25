/* A file put in another's place (ReplaceFile), and folders modelled on others
 * (CreateDirectoryEx). */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define OLD "k32move.old"
#define NEW "k32move.new"
#define BACKUP "k32move.bak"
#define FOLDER "k32move.dir"

static void write_file(const char *name, const char *text)
{
    DWORD n;
    HANDLE h = CreateFileA(name, GENERIC_WRITE, 7, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(h, text, (DWORD)strlen(text), &n, NULL);
    CloseHandle(h);
}

static void show(const char *name)
{
    char text[20] = {0};
    DWORD n = 0;
    HANDLE h = CreateFileA(name, GENERIC_READ, 7, NULL, OPEN_EXISTING, 0, NULL);
    if (h == INVALID_HANDLE_VALUE) {
        printf(" -");
        return;
    }
    ReadFile(h, text, 19, &n, NULL);
    printf(" %s/%lx", text, GetFileAttributesA(name));
    CloseHandle(h);
}

static void files(void)
{
    static const char *const names[] = {OLD, NEW, BACKUP};
    int i;
    for (i = 0; i < 3; i++) {
        SetFileAttributesA(names[i], FILE_ATTRIBUTE_NORMAL);
        DeleteFileA(names[i]);
    }
    write_file(OLD, "old");
    write_file(NEW, "new");
}

/* Success leaves some last error or other. */
static void replace(const char *what, const char *old, const char *new, const char *backup)
{
    BOOL ok = ReplaceFileA(old, new, backup, 0, NULL, NULL);
    DWORD e = ok ? 0 : GetLastError();
    printf("%s: %d error %lu,", what, ok, e);
    show(OLD);
    show(NEW);
    show(BACKUP);
    printf("\n");
}

static void with_open(const char *what, const char *name, DWORD share, const char *backup)
{
    HANDLE h;
    files();
    if (!strcmp(name, BACKUP))
        write_file(BACKUP, "older");
    h = CreateFileA(name, GENERIC_READ, share, NULL, OPEN_EXISTING, 0, NULL);
    replace(what, OLD, NEW, backup);
    CloseHandle(h);
}

static void set_times(const char *name, DWORD high)
{
    FILETIME t = {0, high};
    HANDLE h = CreateFileA(name, GENERIC_WRITE, 7, NULL, OPEN_EXISTING, 0, NULL);
    SetFileTime(h, &t, &t, &t);
    CloseHandle(h);
}

static void times(void)
{
    FILETIME made = {0}, written = {0};
    HANDLE h;
    files();
    set_times(OLD, 0x1C00000);
    set_times(NEW, 0x1D00000);
    ReplaceFileA(OLD, NEW, NULL, 0, NULL, NULL);
    h = CreateFileA(OLD, GENERIC_READ, 7, NULL, OPEN_EXISTING, 0, NULL);
    GetFileTime(h, &made, NULL, &written);
    CloseHandle(h);
    printf("made %lx, written %lx\n", made.dwHighDateTime, written.dwHighDateTime);
}

static void wide(const char *what, const WCHAR *old, const WCHAR *new, const WCHAR *backup, DWORD flags, void *reserved)
{
    BOOL ok;
    DWORD e;
    files();
    ok = ReplaceFileW(old, new, backup, flags, NULL, reserved);
    e = ok ? 0 : GetLastError();
    printf("%s: %d error %lu\n", what, ok, e);
}

static void model(const char *what, const char *from, const char *name)
{
    BOOL ok;
    DWORD e;
    SetLastError(77);
    ok = CreateDirectoryExA(from, name, NULL);
    e = GetLastError();
    printf("%s: %d error %lu", what, ok, e);
    if (ok) {
        printf(", %lx", GetFileAttributesA(name));
        SetFileAttributesA(name, FILE_ATTRIBUTE_NORMAL);
        RemoveDirectoryA(name);
    }
    printf("\n");
}

int main(void)
{
    BOOL ok;
    DWORD e;

    files();
    replace("no backup", OLD, NEW, NULL);
    files();
    replace("a backup", OLD, NEW, BACKUP);
    files();
    write_file(BACKUP, "older");
    replace("an old backup", OLD, NEW, BACKUP);
    files();
    DeleteFileA(OLD);
    replace("nothing to replace", OLD, NEW, BACKUP);
    files();
    DeleteFileA(NEW);
    replace("nothing to put there", OLD, NEW, BACKUP);
    files();
    SetFileAttributesA(OLD, FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_ARCHIVE);
    SetFileAttributesA(NEW, FILE_ATTRIBUTE_SYSTEM);
    replace("attributes", OLD, NEW, BACKUP);
    files();
    SetFileAttributesA(OLD, FILE_ATTRIBUTE_READONLY);
    replace("a read-only old one", OLD, NEW, BACKUP);
    files();
    SetFileAttributesA(NEW, FILE_ATTRIBUTE_READONLY);
    replace("a read-only new one", OLD, NEW, BACKUP);
    files();
    replace("the same", OLD, OLD, NULL);
    replace("the old one as backup", OLD, NEW, OLD);
    CreateDirectoryA(FOLDER, NULL);
    replace("a folder replaced", FOLDER, NEW, NULL);
    replace("a folder put there", OLD, FOLDER, NULL);
    replace("a folder as backup", OLD, NEW, FOLDER);
    with_open("the old one open", OLD, FILE_SHARE_READ, NULL);
    with_open("the old one open, to be deleted", OLD, FILE_SHARE_READ | FILE_SHARE_DELETE, NULL);
    with_open("the same with a backup", OLD, FILE_SHARE_READ | FILE_SHARE_DELETE, BACKUP);
    with_open("the new one open", NEW, 7, BACKUP);
    with_open("the backup open", BACKUP, FILE_SHARE_READ, BACKUP);
    times();
    wide("no old name", NULL, L"" NEW, NULL, 0, NULL);
    wide("no new name", L"" OLD, NULL, NULL, 0, NULL);
    wide("an empty old name", L"", L"" NEW, NULL, 0, NULL);
    wide("an empty backup", L"" OLD, L"" NEW, L"", 0, NULL);
    wide("reserved", L"" OLD, L"" NEW, NULL, 0, &e);
    wide("flags 7", L"" OLD, L"" NEW, NULL, 7, NULL);
    wide("flags 8", L"" OLD, L"" NEW, NULL, 8, NULL);

    files();
    SetFileAttributesA(FOLDER, FILE_ATTRIBUTE_HIDDEN);
    model("like a hidden folder", FOLDER, "k32move.sub");
    model("one that is there", FOLDER, FOLDER);
    SetFileAttributesA(FOLDER, FILE_ATTRIBUTE_READONLY);
    model("like a read-only one", FOLDER, "k32move.sub");
    SetFileAttributesA(FOLDER, FILE_ATTRIBUTE_NORMAL);
    model("like nothing", "none", "k32move.sub");
    model("like a file", OLD, "k32move.sub");
    model("in no folder", FOLDER, "none\\k32move.sub");
    ok = CreateDirectoryExW(NULL, L"k32move.sub", NULL);
    e = GetLastError();
    printf("like NULL: %d error %lu\n", ok, e);
    ok = CreateDirectoryExW(L"" FOLDER, NULL, NULL);
    e = GetLastError();
    printf("no name: %d error %lu\n", ok, e);
    files();
    DeleteFileA(OLD);
    DeleteFileA(NEW);
    RemoveDirectoryA(FOLDER);
    return 0;
}
