/* CopyFile, CopyFileEx and MoveFileEx: what the copy keeps (data,
   attributes, the write time), the progress routine's calls and answers,
   cancelling, COPY_FILE_FAIL_IF_EXISTS, the flags taken, the errors, and
   moves within a volume with MOVEFILE_COPY_ALLOWED. Times the system
   makes itself ("now") are not printed, only how they relate to the
   source's. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static char stem[MAX_PATH];
static char src[MAX_PATH], dst[MAX_PATH], other[MAX_PATH], folder[MAX_PATH];

static unsigned long long u(FILETIME t)
{
    return ((unsigned long long)t.dwHighDateTime << 32) | t.dwLowDateTime;
}

static const unsigned long long CREATED = 0x01d0000011111111ULL, ACCESSED = 0x01d1000022222222ULL, WRITTEN = 0x01d2000033333333ULL;

static unsigned char pattern(unsigned long long i)
{
    return (unsigned char)(i * 7 + (i >> 16) + 3);
}

/* A file of `size` bytes of the pattern, with our times and `attr`. */
static void make(const char *name, DWORD size, DWORD attr)
{
    static unsigned char buf[1 << 16];
    SetFileAttributesA(name, 0);
    DeleteFileA(name);
    HANDLE h = CreateFileA(name, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    for (DWORD done = 0; done < size;) {
        DWORD c = size - done > sizeof buf ? sizeof buf : size - done, w;
        for (DWORD i = 0; i < c; i++)
            buf[i] = pattern(done + i);
        WriteFile(h, buf, c, &w, NULL);
        done += c;
    }
    FILETIME c, a, w;
    c.dwLowDateTime = (DWORD)CREATED, c.dwHighDateTime = (DWORD)(CREATED >> 32);
    a.dwLowDateTime = (DWORD)ACCESSED, a.dwHighDateTime = (DWORD)(ACCESSED >> 32);
    w.dwLowDateTime = (DWORD)WRITTEN, w.dwHighDateTime = (DWORD)(WRITTEN >> 32);
    SetFileTime(h, &c, &a, &w);
    CloseHandle(h);
    if (attr)
        SetFileAttributesA(name, attr);
}

/* What `name` is now: attributes, size, its data (the pattern, zeros or
   other) and its times against the source's. */
static void show(const char *what, const char *name)
{
    WIN32_FILE_ATTRIBUTE_DATA d;
    if (!GetFileAttributesExA(name, GetFileExInfoStandard, &d)) {
        printf("    %s: none, error %lu\n", what, GetLastError());
        return;
    }
    HANDLE h = CreateFileA(name, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    static unsigned char buf[1 << 16];
    unsigned long long at = 0;
    int same = 1, zeros = 1;
    DWORD got;
    while (ReadFile(h, buf, sizeof buf, &got, NULL) && got) {
        for (DWORD i = 0; i < got; i++) {
            same &= buf[i] == pattern(at + i);
            zeros &= buf[i] == 0;
        }
        at += got;
    }
    CloseHandle(h);
    unsigned long long w = u(d.ftLastWriteTime);
    printf("    %s: attributes %#lx, size %lu, data %s, written %s, created %s\n", what, d.dwFileAttributes, d.nFileSizeLow,
           at == 0 ? "none" : same ? "copied" : zeros ? "zeros" : "other",
           w == WRITTEN ? "as the source" : "anew", u(d.ftCreationTime) == CREATED ? "as the source" : "anew");
}

static void clear(const char *name)
{
    SetFileAttributesA(name, 0);
    DeleteFileA(name);
}

/* The progress routine: prints its call, answers `answer` at call `at`
   (or sets the cancel flag then, if `cancel` is set). */
static int calls, at;
static DWORD answer;
static BOOL *cancel;
static int verbose;

static DWORD CALLBACK progress(LARGE_INTEGER total, LARGE_INTEGER done, LARGE_INTEGER stotal, LARGE_INTEGER sdone, DWORD stream, DWORD reason, HANDLE s, HANDLE d, LPVOID data)
{
    calls++;
    LARGE_INTEGER size;
    size.QuadPart = -1;
    GetFileSizeEx(d, &size);
    if (verbose || calls == at)
        printf("    call %d: reason %lu, total %lld, done %lld, stream %lld/%lld, stream %lu, handles %lu %lu, data %p, destination's size %lld\n", calls, reason, total.QuadPart, done.QuadPart, sdone.QuadPart, stotal.QuadPart, stream, GetFileType(s), GetFileType(d), data, size.QuadPart);
    if (calls == at) {
        if (cancel) {
            *cancel = TRUE;
            return PROGRESS_CONTINUE;
        }
        return answer;
    }
    return PROGRESS_CONTINUE;
}

static void copy(const char *what, const char *a, const char *b, BOOL fail)
{
    SetLastError(0xDEAD);
    BOOL ok = CopyFileA(a, b, fail);
    DWORD e = GetLastError();
    printf("%s: %d, error %lu\n", what, ok, e);
}

static void copyex(const char *what, BOOL *flag, DWORD flags, int when, DWORD with, int set_flag)
{
    calls = 0;
    at = when;
    answer = with;
    cancel = set_flag ? flag : NULL;
    SetLastError(0xDEAD);
    BOOL ok = CopyFileExA(src, dst, progress, NULL, flag, flags);
    DWORD e = GetLastError();
    printf("%s: %d, error %lu, %d calls\n", what, ok, e, calls);
    show("destination", dst);
}

static void move(const char *what, const char *a, const char *b, DWORD flags)
{
    SetLastError(0xDEAD);
    BOOL ok = MoveFileExA(a, b, flags);
    DWORD e = GetLastError();
    printf("%s: %d, error %#lx\n", what, ok, e);
}

static void name(char *out, const char *suffix)
{
    snprintf(out, MAX_PATH, "%s.%s", stem, suffix);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    char build[MAX_PATH], path[MAX_PATH];
    /* Names of this build's own: copyfile-<build>. */
    GetModuleFileNameA(NULL, build, MAX_PATH);
    char *s = strrchr(build, '\\') ? strrchr(build, '\\') + 1 : build;
    snprintf(stem, sizeof stem, "%s", s);
    if (strrchr(stem, '.'))
        *strrchr(stem, '.') = 0;
    name(src, "src");
    name(dst, "dst");
    name(other, "other");
    name(folder, "dir");
    RemoveDirectoryA(folder);

    printf("== sizes and the progress routine\n");
    DWORD sizes[] = {0, 1, 65537, 1 << 20, (1 << 20) + 1, (3 << 20) - 5};
    verbose = 1;
    for (int i = 0; i < 6; i++) {
        make(src, sizes[i], 0);
        clear(dst);
        calls = 0;
        at = 0;
        cancel = NULL;
        SetLastError(0xDEAD);
        BOOL ok = CopyFileExA(src, dst, progress, (void *)(ULONG_PTR)0x1234, NULL, 0);
        DWORD e = GetLastError();
        printf("  %lu bytes: %d, error %lu, %d calls\n", sizes[i], ok, e, calls);
        show("destination", dst);
    }
    verbose = 0;

    printf("== attributes and times\n");
    make(src, 200000, FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN);
    clear(dst);
    copy("read-only hidden source", src, dst, FALSE);
    show("source", src);
    show("destination", dst);
    copy("again, onto the read-only copy", src, dst, FALSE);
    SetFileAttributesA(dst, FILE_ATTRIBUTE_HIDDEN);
    copy("hidden source onto a hidden file", src, dst, FALSE);
    show("destination", dst);
    make(src, 100, FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_ARCHIVE);
    clear(dst);
    copy("system source", src, dst, FALSE);
    show("destination", dst);
    make(src, 100, 0);
    make(dst, 5000, FILE_ATTRIBUTE_HIDDEN);
    copy("onto a hidden file", src, dst, FALSE);
    show("destination", dst);
    make(dst, 5000, FILE_ATTRIBUTE_SYSTEM);
    copy("onto a system file", src, dst, FALSE);
    make(dst, 5000, 0);
    copy("onto a larger file", src, dst, FALSE);
    show("destination", dst);
    copy("COPY_FILE_FAIL_IF_EXISTS (bFailIfExists)", src, dst, TRUE);
    show("destination", dst);
    clear(dst);
    SetLastError(0xDEAD);
    BOOL ok = CopyFileW(L"copyfile-no-such-file", L"copyfile-no-such-copy", FALSE);
    DWORD e = GetLastError();
    printf("CopyFileW of a missing file: %d, error %lu\n", ok, e);

    printf("== errors\n");
    copy("a missing source", "copyfile-no-such-file", dst, FALSE);
    snprintf(path, sizeof path, "copyfile-no-such-dir\\%s", dst);
    copy("into a missing folder", src, path, FALSE);
    copy("onto itself", src, src, FALSE);
    copy("onto itself, failing if it exists", src, src, TRUE);
    CreateDirectoryA(folder, NULL);
    copy("a folder", folder, dst, FALSE);
    copy("onto a folder", src, folder, FALSE);
    copy("onto a folder, failing if it exists", src, folder, TRUE);
    copy("an empty source", "", dst, FALSE);
    copy("an empty destination", src, "", FALSE);
    snprintf(path, sizeof path, "%s\\", dst);
    copy("a destination with a trailing backslash", src, path, FALSE);
    snprintf(path, sizeof path, "%s\\", src);
    copy("a source with a trailing backslash", path, dst, FALSE);
    copy("a wildcard destination", src, "copyfile-*.x", FALSE);
    HANDLE h = CreateFileA(src, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    copy("a source open without sharing", src, dst, FALSE);
    CloseHandle(h);
    h = CreateFileA(src, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    copy("a source open for reading, sharing reading", src, dst, FALSE);
    CloseHandle(h);
    h = CreateFileA(dst, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    copy("a destination open without sharing", src, dst, FALSE);
    CloseHandle(h);
    h = CreateFileA(dst, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_EXISTING, 0, NULL);
    copy("a destination open sharing everything", src, dst, FALSE);
    CloseHandle(h);
    clear(dst);
    ok = CopyFileA(src, dst, FALSE);
    e = GetLastError();
    printf("success onto nothing: %d, error %lu\n", ok, e);
    SetLastError(0xDEAD);
    ok = CopyFileA(src, dst, FALSE);
    e = GetLastError();
    printf("success onto a file: %d, error %lu\n", ok, e);

    printf("== flags\n");
    for (DWORD f = 2; f; f <<= 1) {
        clear(dst);
        SetLastError(0xDEAD);
        ok = CopyFileExA(src, dst, NULL, NULL, NULL, f);
        e = GetLastError();
        printf("  %#lx: %d, error %lu\n", f, ok, e);
    }
    make(dst, 10, 0);
    copyex("COPY_FILE_FAIL_IF_EXISTS onto a file", NULL, COPY_FILE_FAIL_IF_EXISTS, 0, 0, 0);

    printf("== answers and cancelling\n");
    make(src, 3 << 20, 0);
    BOOL flag = FALSE;
    clear(dst);
    copyex("PROGRESS_CANCEL at the first call", NULL, 0, 1, PROGRESS_CANCEL, 0);
    copyex("PROGRESS_STOP at the first call", NULL, 0, 1, PROGRESS_STOP, 0);
    copyex("PROGRESS_STOP at the first call onto a file", NULL, 0, 1, PROGRESS_STOP, 0);
    copyex("PROGRESS_QUIET at the first call", NULL, 0, 1, PROGRESS_QUIET, 0);
    copyex("PROGRESS_CANCEL at the second call", NULL, 0, 2, PROGRESS_CANCEL, 0);
    copyex("PROGRESS_STOP at the second call", NULL, 0, 2, PROGRESS_STOP, 0);
    copyex("PROGRESS_QUIET at the second call", NULL, 0, 2, PROGRESS_QUIET, 0);
    copyex("7 at the second call", NULL, 0, 2, 7, 0);
    make(dst, 10, 0);
    copyex("PROGRESS_CANCEL at the third call onto a file", NULL, 0, 3, PROGRESS_CANCEL, 0);
    copyex("the cancel flag set at the second call", &flag, 0, 2, 0, 1);
    flag = FALSE;
    copyex("the cancel flag set at the first call", &flag, 0, 1, 0, 1);
    copyex("the cancel flag set before", &flag, 0, 0, 0, 0);
    SetLastError(0xDEAD);
    ok = CopyFileExA(src, dst, NULL, NULL, &flag, 0);
    e = GetLastError();
    printf("the cancel flag set before, no routine: %d, error %lu\n", ok, e);
    show("destination", dst);
    flag = FALSE;
    copyex("the cancel flag clear", &flag, 0, 0, 0, 0);
    make(src, 100, FILE_ATTRIBUTE_READONLY);
    clear(dst);
    copyex("PROGRESS_STOP at the first call, read-only source", NULL, 0, 1, PROGRESS_STOP, 0);
    clear(dst);
    copyex("PROGRESS_CANCEL at the first call, read-only source", NULL, 0, 1, PROGRESS_CANCEL, 0);
    clear(src);

    printf("== MoveFileEx\n");
    make(src, 100, 0);
    make(other, 10, 0);
    clear(dst);
    move("MOVEFILE_COPY_ALLOWED", src, dst, MOVEFILE_COPY_ALLOWED);
    show("moved", dst);
    move("onto a file", dst, other, MOVEFILE_COPY_ALLOWED);
    move("onto a file, replacing it", dst, other, MOVEFILE_COPY_ALLOWED | MOVEFILE_REPLACE_EXISTING);
    show("moved", other);
    move("a missing file", dst, src, MOVEFILE_COPY_ALLOWED);
    move("to NULL", other, NULL, MOVEFILE_COPY_ALLOWED);
    move("to NULL, no flags", other, NULL, 0);
    move("MOVEFILE_DELAY_UNTIL_REBOOT with MOVEFILE_COPY_ALLOWED", other, dst, MOVEFILE_COPY_ALLOWED | MOVEFILE_DELAY_UNTIL_REBOOT);
    char folder2[MAX_PATH];
    name(folder2, "dir2");
    move("a folder", folder, folder2, MOVEFILE_COPY_ALLOWED);
    move("onto a folder", other, folder2, MOVEFILE_COPY_ALLOWED | MOVEFILE_REPLACE_EXISTING);
    make(dst, 10, FILE_ATTRIBUTE_READONLY);
    move("onto a read-only file", other, dst, MOVEFILE_REPLACE_EXISTING);
    move("a read-only file", dst, src, MOVEFILE_COPY_ALLOWED);
    show("moved", src);
    h = CreateFileA(other, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    move("a file open for reading", other, dst, MOVEFILE_COPY_ALLOWED);
    CloseHandle(h);

    clear(src);
    clear(dst);
    clear(other);
    RemoveDirectoryA(folder);
    RemoveDirectoryA(folder2);
    return 0;
}
