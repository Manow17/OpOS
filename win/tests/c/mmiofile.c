/* mmioOpen of ordinary files: every combination of the flags that parse
   a name, delete, look for, create and name files; errors; how access
   and sharing modes open them; a file given as an open handle; names of
   more than 127 characters and names outside the ANSI code page;
   renaming. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

/* This build's own names. */
static char here[MAX_PATH], file[MAX_PATH + 32], dir[MAX_PATH + 32], given[1024];

static void make(const char *name, const char *text)
{
    DWORD n;
    HANDLE f = CreateFileA(name, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(f, text, (DWORD)strlen(text), &n, NULL);
    CloseHandle(f);
}

static void contents(const char *name)
{
    char text[100];
    DWORD n = 0;
    HANDLE f = CreateFileA(name, GENERIC_READ, 7, NULL, OPEN_EXISTING, 0, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        printf("absent\n");
        return;
    }
    ReadFile(f, text, sizeof text, &n, NULL);
    CloseHandle(f);
    printf("%lu bytes '%.*s'\n", n, (int)n, text);
}

static const char *kind(HMMIO h)
{
    return h == NULL ? "0" : h == (HMMIO)TRUE ? "TRUE" : "open";
}

/* What became of the name in `given`: it stays, or it is a full path. */
static const char *name_now(const char *before)
{
    char full[MAX_PATH];
    if (strcmp(given, before) == 0)
        return "same name";
    if (GetFullPathNameA(before, MAX_PATH, full, NULL) != 0 && strcmp(given, full) == 0)
        return "full path";
    return strstr(given, ".tmp") ? "a temporary name" : "another name";
}

static HMMIO open_file(const char *what, const char *name, DWORD flags)
{
    MMIOINFO i;
    memset(&i, 0, sizeof i);
    i.wErrorRet = 99;
    memset(given, 0, sizeof given);
    strcpy(given, name);
    HMMIO h = mmioOpenA(given, &i, flags);
    printf("%s %#lx: %s, error %u, %s\n", what, flags, kind(h), i.wErrorRet, name_now(name));
    if (h == (HMMIO)TRUE)
        h = NULL;
    return h;
}

static void try_file(const char *what, const char *name, DWORD flags)
{
    HMMIO h = open_file(what, name, flags);
    if (h != NULL)
        mmioClose(h, 0);
}

static void questions(void)
{
    static const DWORD bit[] = {MMIO_PARSE, MMIO_DELETE, MMIO_EXIST, MMIO_CREATE, MMIO_GETTEMP};
    for (int there = 0; there < 2; there++)
        for (int k = 0; k < 32; k++) {
            DWORD flags = MMIO_READWRITE;
            for (int b = 0; b < 5; b++)
                if (k & 1 << b)
                    flags |= bit[b];
            if (there)
                make(file, "01");
            else
                DeleteFileA(file);
            try_file(there ? "a file" : "no file", file, flags);
            if (flags & MMIO_GETTEMP) {
                printf("  made: %d\n", GetFileAttributesA(given) != INVALID_FILE_ATTRIBUTES);
                DeleteFileA(given);
            }
            printf("  ");
            contents(file);
        }
}

static void errors(void)
{
    printf("== errors\n");
    make(file, "0123456789");
    try_file("no name", "", 0);
    try_file("no name", "", MMIO_PARSE);
    try_file("a folder", dir, 0);
    try_file("a folder", dir, MMIO_EXIST);
    try_file("a folder", dir, MMIO_DELETE);
    try_file("a folder", dir, MMIO_CREATE | MMIO_WRITE);
    try_file("no folder", "nowhere\\file", 0);
    try_file("no folder", "nowhere\\file", MMIO_CREATE | MMIO_WRITE);
    try_file("a wrong name", "a?b", 0);
    SetFileAttributesA(file, FILE_ATTRIBUTE_READONLY);
    try_file("read-only", file, MMIO_READ);
    try_file("read-only", file, MMIO_WRITE);
    try_file("read-only", file, MMIO_CREATE | MMIO_WRITE);
    SetFileAttributesA(file, 0);
    HANDLE f = CreateFileA(file, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    try_file("in use", file, MMIO_READ);
    try_file("in use", file, MMIO_EXIST);
    try_file("in use", file, MMIO_DELETE);
    try_file("in use", file, MMIO_CREATE | MMIO_WRITE);
    CloseHandle(f);
    contents(file);
    try_file("unknown flags", file, 0x40000);
    try_file("unknown flags", file, 0xCE8C);
}

#define SAY(call) do { long r_ = (long)(call); printf("  %s: %ld\n", #call, r_); } while (0)

static void access_modes(void)
{
    char t[8];
    printf("== access\n");
    for (DWORD mode = 0; mode < 4; mode++)
        for (DWORD create = 0; create < 2; create++) {
            make(file, "0123456789");
            HMMIO h = open_file("access", file, mode | (create ? MMIO_CREATE : 0));
            SAY(mmioRead(h, t, 2));
            SAY(mmioWrite(h, "ab", 2));
            SAY(mmioSeek(h, 0, SEEK_END));
            SAY(mmioSeek(h, 15, SEEK_SET));
            SAY(mmioWrite(h, "c", 1));
            SAY(mmioClose(h, 0));
            HANDLE f = CreateFileA(file, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
            printf("  %lu bytes\n", GetFileSize(f, NULL));
            CloseHandle(f);
        }
    printf("== sharing: another handle to read, write, delete; one that shares all, reading, writing, nothing\n");
    make(file, "0123456789");
    static const DWORD access[] = {GENERIC_READ, GENERIC_WRITE, DELETE};
    static const DWORD share[] = {7, FILE_SHARE_READ, FILE_SHARE_WRITE, 0};
    for (DWORD mode = 0; mode < 3; mode++)
        for (DWORD s = 0; s <= MMIO_SHAREMODE; s += 0x10) {
            HMMIO h = open_file("sharing", file, mode | s);
            printf(" ");
            for (int k = 0; k < 7; k++) {
                HANDLE f = CreateFileA(file, k < 3 ? access[k] : FILE_READ_DATA, k < 3 ? 7 : share[k - 3], NULL, OPEN_EXISTING, 0, NULL);
                printf(" %d", f != INVALID_HANDLE_VALUE);
                if (f != INVALID_HANDLE_VALUE)
                    CloseHandle(f);
            }
            printf("\n");
            mmioClose(h, 0);
        }
}

static void handles(void)
{
    char t[8];
    MMIOINFO i;
    printf("== an open handle\n");
    make(file, "0123456789");
    HANDLE f = CreateFileA(file, GENERIC_READ | GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
    SetFilePointer(f, 4, NULL, FILE_BEGIN);
    memset(&i, 0, sizeof i);
    i.adwInfo[0] = HandleToUlong(f);
    HMMIO h = mmioOpenA(NULL, &i, MMIO_READWRITE);
    printf("%s, error %u\n", kind(h), i.wErrorRet);
    SAY(mmioSeek(h, 0, SEEK_CUR));
    SAY(mmioRead(h, t, 2));
    printf("  '%.2s'\n", t);
    SAY(mmioSeek(h, 1, SEEK_SET));
    SAY(mmioWrite(h, "XY", 2));
    /* The procedure's messages work on their own. */
    SAY(mmioSendMessage(h, MMIOM_WRITEFLUSH, (LPARAM)"Z", 1));
    SAY(mmioSendMessage(h, MMIOM_SEEK, 3, SEEK_CUR));
    SAY(mmioSendMessage(h, MMIOM_SEEK, -3, SEEK_END));
    SAY(mmioSendMessage(h, MMIOM_SEEK, -3, SEEK_SET));
    SAY(mmioSendMessage(h, MMIOM_SEEK, 3, 3));
    SAY(mmioSendMessage(h, MMIOM_READ, (LPARAM)t, 0));
    SAY(mmioSendMessage(h, MMIOM_READ, (LPARAM)t, 8));
    SAY(mmioSendMessage(h, MMIOM_USER, 3, 3));
    SAY(mmioSeek(h, 0, SEEK_CUR));
    SAY(mmioClose(h, MMIO_FHOPEN));
    printf("  the handle still works: %d\n", GetFileType(f) == FILE_TYPE_DISK);
    h = mmioOpenA(NULL, &i, MMIO_EXIST);
    printf("%s, still works: %d\n", kind(h), GetFileType(f) == FILE_TYPE_DISK);
    h = mmioOpenA(NULL, &i, MMIO_READ);
    SAY(mmioClose(h, 0));
    /* Closed now: it can be opened with no sharing. */
    f = CreateFileA(file, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    printf("  closed: %d\n", f != INVALID_HANDLE_VALUE);
    CloseHandle(f);
    contents(file);

    printf("== a handle of nothing\n");
    i.adwInfo[0] = 0x7774;
    h = mmioOpenA(NULL, &i, MMIO_READWRITE);
    printf("%s, error %u\n", kind(h), i.wErrorRet);
    SAY(mmioSeek(h, 0, SEEK_CUR));
    SAY(mmioRead(h, t, 2));
    SAY(mmioWrite(h, t, 2));
    SAY(mmioClose(h, 0));
    SAY(mmioClose(h, 0));
    SAY(mmioClose(h, MMIO_FHOPEN));
}

static void names(void)
{
    printf("== long names\n");
    for (int n = 125; n < 131; n++) {
        char name[160];
        WCHAR wide[160];
        memset(name, 'x', sizeof name);
        memcpy(name, "C:\\", 3);
        name[n] = 0;
        for (int k = 0; k <= n; k++)
            wide[k] = (WCHAR)name[k];
        try_file("a name", name, MMIO_PARSE);
        MMIOINFO i;
        memset(&i, 0, sizeof i);
        HMMIO h = mmioOpenW(wide, &i, MMIO_PARSE);
        printf("  W: %s, error %u, %d characters\n", kind(h), i.wErrorRet, (int)wcslen(wide));
    }

    printf("== a name outside the ANSI code page\n");
    WCHAR wide[MAX_PATH + 40], other[MAX_PATH + 40], buffer[MAX_PATH + 200];
    int n = MultiByteToWideChar(CP_ACP, 0, file, -1, wide, MAX_PATH) - 1;
    wcscpy(wide + n, L"\x4E00.data");
    wcscpy(other, wide);
    other[n] = 0x4E01;
    char t[8];
    HMMIO h = mmioOpenW(wide, NULL, MMIO_CREATE | MMIO_READWRITE);
    SAY(mmioWrite(h, "wide", 4));
    SAY(mmioSeek(h, 0, SEEK_SET));
    SAY(mmioRead(h, t, 4));
    SAY(mmioClose(h, 0));
    SAY(GetFileAttributesW(wide) != INVALID_FILE_ATTRIBUTES);
    SAY(mmioRenameW(wide, other, NULL, 0));
    SAY(GetFileAttributesW(other) != INVALID_FILE_ATTRIBUTES);
    SAY(mmioOpenW(wide, NULL, MMIO_EXIST) != NULL);
    SAY(mmioOpenW(other, NULL, MMIO_EXIST) != NULL);
    memset(buffer, 0, sizeof buffer);
    wcscpy(buffer, L"\x4E00");
    SAY(mmioOpenW(buffer, NULL, MMIO_GETTEMP) != NULL);
    SAY(GetFileAttributesW(buffer) != INVALID_FILE_ATTRIBUTES);
    SAY(mmioOpenW(buffer, NULL, MMIO_DELETE) != NULL);
    SAY(mmioOpenW(other, NULL, MMIO_DELETE) != NULL);
    SAY(GetFileAttributesW(other) != INVALID_FILE_ATTRIBUTES);
}

static void renaming(void)
{
    char other[MAX_PATH + 40];
    snprintf(other, sizeof other, "%s.2", file);
    DeleteFileA(other);
    printf("== renaming\n");
    make(file, "one");
    SAY(mmioRenameA(file, other, NULL, 0));
    SAY(mmioRenameA(file, other, NULL, 0));
    make(file, "two");
    SAY(mmioRenameA(file, other, NULL, 0));
    SAY(mmioRenameA(file, "nowhere\\file", NULL, 0));
    SAY(mmioRenameA("nowhere\\file", file, NULL, 0));
    SAY(mmioRenameA("", other, NULL, 0));
    DeleteFileA(other);
    HANDLE f = CreateFileA(file, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    SAY(mmioRenameA(file, other, NULL, 0));
    CloseHandle(f);
    SAY(mmioRenameA(dir, other, NULL, 0));
    SAY(mmioRenameA(other, dir, NULL, 0));
    contents(file);
}

int main(void)
{
    char temp[MAX_PATH];
    GetTempPathA(sizeof temp, temp);
    CreateDirectoryA(temp, NULL); /* OpOS names one that nothing makes yet */
    setvbuf(stdout, NULL, _IONBF, 0);
    GetModuleFileNameA(NULL, here, MAX_PATH);
    char *stem = strrchr(here, '\\') ? strrchr(here, '\\') + 1 : here;
    if (strrchr(stem, '.'))
        *strrchr(stem, '.') = 0;
    snprintf(file, sizeof file, "%s.data", stem);
    snprintf(dir, sizeof dir, "%s.dir", stem);
    CreateDirectoryA(dir, NULL);
    questions();
    errors();
    access_modes();
    handles();
    names();
    renaming();
    DeleteFileA(file);
    RemoveDirectoryA(dir);
    return 0;
}
