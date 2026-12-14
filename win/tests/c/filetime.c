/* SetFileTime, GetFileTime and CompareFileTime: the values that leave a
   time alone (NULL, 0), -1 and -2 (stop and resume the updates a handle's
   writes make), times refused, the access a handle needs, a time set
   kept by later writes through the same handle, folders, pipes and
   handles that are not files. Times the system makes itself ("now") are
   not printed, only whether they changed. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static unsigned long long u(FILETIME t)
{
    return ((unsigned long long)t.dwHighDateTime << 32) | t.dwLowDateTime;
}

static FILETIME f(unsigned long long v)
{
    FILETIME t;
    t.dwLowDateTime = (DWORD)v;
    t.dwHighDateTime = (DWORD)(v >> 32);
    return t;
}

static const unsigned long long T1 = 0x01d0000011111111ULL, T2 = 0x01d1000022222222ULL, T3 = 0x01d2000033333333ULL;

static void get(const char *what, HANDLE h)
{
    FILETIME c, a, w;
    memset(&c, 0xCC, sizeof c);
    memset(&a, 0xCC, sizeof a);
    memset(&w, 0xCC, sizeof w);
    SetLastError(0xDEAD);
    BOOL ok = GetFileTime(h, &c, &a, &w);
    DWORD e = GetLastError();
    /* (Windows updates the access time as a file is written, if the
       volume keeps access times: one of ours is printed, else "anew".) */
    unsigned long long acc = u(a);
    if (ok && acc != T1 && acc != T2 && acc != T3 && acc != 1 && acc != 0x7FFFFFFFFFFFFFFFULL && acc != 0x01d3000044444447ULL && acc != 0)
        printf("  get %s: %d, error %#lx, created %llx, accessed anew, written %llx\n", what, ok, e, u(c), u(w));
    else
        printf("  get %s: %d, error %#lx, created %llx, accessed %llx, written %llx\n", what, ok, e, u(c), acc, u(w));
}

static void set(const char *what, HANDLE h, const FILETIME *c, const FILETIME *a, const FILETIME *w)
{
    SetLastError(0xDEAD);
    BOOL ok = SetFileTime(h, c, a, w);
    DWORD e = GetLastError();
    printf("set %s: %d, error %#lx\n", what, ok, e);
}

/* The write time by name: the value if it is one of ours, else "new". */
static void written(const char *what, const char *name)
{
    WIN32_FILE_ATTRIBUTE_DATA d;
    if (!GetFileAttributesExA(name, GetFileExInfoStandard, &d)) {
        printf("  %s: GetFileAttributesExA failed, %lu\n", what, GetLastError());
        return;
    }
    unsigned long long w = u(d.ftLastWriteTime);
    if (w == T1 || w == T2 || w == T3)
        printf("  %s: created %llx, written %llx\n", what, u(d.ftCreationTime), w);
    else
        printf("  %s: created %llx, written anew\n", what, u(d.ftCreationTime));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    char build[MAX_PATH], file[MAX_PATH], dir[MAX_PATH];
    /* Names of this build's own: filetime-<build>. */
    GetModuleFileNameA(NULL, build, MAX_PATH);
    char *stem = strrchr(build, '\\') ? strrchr(build, '\\') + 1 : build;
    if (strrchr(stem, '.'))
        *strrchr(stem, '.') = 0;
    snprintf(file, sizeof file, "%s.data", stem);
    snprintf(dir, sizeof dir, "%s.dir", stem);
    SetFileAttributesA(file, 0);
    DeleteFileA(file);
    RemoveDirectoryA(dir);

    FILETIME t1 = f(T1), t2 = f(T2), t3 = f(T3);
    FILETIME zero = f(0), m1 = f(~0ULL), m2 = f(~1ULL), m3 = f(~2ULL), neg = f(0x8000000000000000ULL);
    FILETIME one = f(1), big = f(0x7FFFFFFFFFFFFFFFULL), odd = f(0x01d3000044444447ULL);
    DWORD n;

    printf("== values\n");
    HANDLE h = CreateFileA(file, GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    set("all three", h, &t1, &t2, &t3);
    get("all three", h);
    set("NULLs", h, NULL, NULL, NULL);
    get("NULLs", h);
    set("zeros", h, &zero, &zero, &zero);
    get("zeros", h);
    set("1", h, &one, &one, &one);
    get("1", h);
    set("the largest", h, &big, &big, &big);
    get("the largest", h);
    set("negative creation time", h, &neg, NULL, NULL);
    get("negative creation time", h);
    set("negative with valid others", h, &t1, &t2, &neg);
    get("negative with valid others", h);
    set("odd units", h, &odd, &odd, &odd);
    get("odd units", h);
    set("-2 write time", h, NULL, NULL, &m2);
    get("-2", h);
    set("-3 write time", h, NULL, NULL, &m3);
    get("-3", h);
    set("-3 access time", h, NULL, &m3, NULL);
    set("only the write time", h, NULL, NULL, &t3);
    get("only the write time", h);
    printf("CompareFileTime: %ld %ld %ld %ld\n", CompareFileTime(&t1, &t2), CompareFileTime(&t2, &t2), CompareFileTime(&t3, &t2), CompareFileTime(&neg, &t1));

    printf("== a time set is kept by this handle's writes\n");
    WriteFile(h, "abc", 3, &n, NULL);
    SetEndOfFile(h);
    get("after a write", h);
    CloseHandle(h);
    written("after closing", file);
    h = CreateFileA(file, GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    WriteFile(h, "abc", 3, &n, NULL);
    CloseHandle(h);
    written("written through another handle", file);

    printf("== -1 and -2\n");
    h = CreateFileA(file, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    set("times", h, &t1, &t2, &t3);
    CloseHandle(h);
    h = CreateFileA(file, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    set("-1 write time", h, NULL, NULL, &m1);
    get("-1", h);
    WriteFile(h, "abcdef", 6, &n, NULL);
    CloseHandle(h);
    written("written after -1", file);
    h = CreateFileA(file, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    set("times", h, &t1, &t2, &t3);
    CloseHandle(h);
    h = CreateFileA(file, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    set("-1", h, NULL, NULL, &m1);
    set("-2", h, NULL, NULL, &m2);
    WriteFile(h, "abcdefgh", 8, &n, NULL);
    CloseHandle(h);
    written("written after -1 then -2", file);
    h = CreateFileA(file, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    set("times", h, &t1, &t2, &t3);
    CloseHandle(h);
    h = CreateFileA(file, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    set("-1 then a time", h, NULL, NULL, &m1);
    set("a time", h, NULL, NULL, &t2);
    SetFilePointer(h, 0, NULL, FILE_END);
    WriteFile(h, "x", 1, &n, NULL);
    CloseHandle(h);
    written("written after -1 and a time", file);

    printf("== access\n");
    h = CreateFileA(file, FILE_WRITE_ATTRIBUTES, 0, NULL, OPEN_EXISTING, 0, NULL);
    set("times", h, &t1, &t2, &t3);
    CloseHandle(h);
    h = CreateFileA(file, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    set("through a read handle", h, &t1, &t2, &t3);
    get("through a read handle", h);
    CloseHandle(h);
    h = CreateFileA(file, FILE_WRITE_ATTRIBUTES, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    set("through a FILE_WRITE_ATTRIBUTES handle", h, &t1, &t2, &t3);
    get("through a FILE_WRITE_ATTRIBUTES handle", h);
    CloseHandle(h);
    h = CreateFileA(file, SYNCHRONIZE, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    get("through a SYNCHRONIZE handle", h);
    set("through a SYNCHRONIZE handle", h, &t1, NULL, NULL);
    CloseHandle(h);
    h = CreateFileA(file, GENERIC_WRITE, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    get("through a write handle", h);
    CloseHandle(h);
    SetFileAttributesA(file, FILE_ATTRIBUTE_READONLY);
    h = CreateFileA(file, FILE_WRITE_ATTRIBUTES, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    set("a read-only file", h, &t2, &t2, &t2);
    get("a read-only file", h);
    CloseHandle(h);
    SetFileAttributesA(file, 0);

    printf("== other handles\n");
    set("INVALID_HANDLE_VALUE", INVALID_HANDLE_VALUE, &t1, NULL, NULL);
    get("INVALID_HANDLE_VALUE", INVALID_HANDLE_VALUE);
    set("NULL", NULL, &t1, NULL, NULL);
    get("a bad handle", (HANDLE)(ULONG_PTR)0x1234);
    HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL);
    set("an event", ev, &t1, NULL, NULL);
    get("an event", ev);
    CloseHandle(ev);
    HANDLE r, w;
    CreatePipe(&r, &w, NULL, 0);
    set("a pipe's write end", w, &t1, NULL, NULL);
    get("a pipe's read end", r);
    CloseHandle(r);
    CloseHandle(w);
    CreateDirectoryA(dir, NULL);
    h = CreateFileA(dir, FILE_WRITE_ATTRIBUTES | FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    set("a folder", h, &t1, &t2, &t3);
    get("a folder", h);
    CloseHandle(h);
    written("the folder by name", dir);

    DeleteFileA(file);
    RemoveDirectoryA(dir);
    return 0;
}
