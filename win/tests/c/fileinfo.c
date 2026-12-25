/* GetFileInformationByHandle, GetFileInformationByHandleEx and
   SetFileInformationByHandle: what a file, a directory, a pipe and a device
   tell, sizes of buffers, listing a directory through its handle, renaming,
   deleting and cutting a file through its handle, errors. */
#undef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

/* The classes older headers do not have. */
#define DISPOSITION_EX ((FILE_INFO_BY_HANDLE_CLASS)21)
#define RENAME_EX ((FILE_INFO_BY_HANDLE_CLASS)22)

#define DIR_NAME L"fileinfo dir"

/* A null pointer the compiler does not know to be one. */
static void *volatile nothing;

#define TRY(call)                                              \
    do {                                                       \
        SetLastError(777);                                     \
        BOOL ok_ = (call);                                     \
        DWORD error_ = GetLastError();                         \
        printf("%-78s %d, error %lu\n", #call, ok_, error_);   \
    } while (0)

static HANDLE open(const WCHAR *name, DWORD access, DWORD creation)
{
    return CreateFileW(name, access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, creation, FILE_FLAG_BACKUP_SEMANTICS, NULL);
}

static void create(const WCHAR *name, const char *text)
{
    HANDLE h = open(name, GENERIC_WRITE, CREATE_ALWAYS);
    DWORD n;
    WriteFile(h, text, (DWORD)strlen(text), &n, NULL);
    CloseHandle(h);
}

static void show(const char *what, HANDLE h)
{
    BY_HANDLE_FILE_INFORMATION i;
    BOOL ok;
    memset(&i, 0, sizeof i);
    SetLastError(777);
    ok = GetFileInformationByHandle(h, &i);
    printf("%s: %d, error %lu", what, ok, GetLastError());
    if (ok && i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY)
        printf(", a directory");
    else if (ok)
        printf(", attributes %lx, size %lu %lu, links %lu", i.dwFileAttributes & ~FILE_ATTRIBUTE_ARCHIVE, i.nFileSizeHigh, i.nFileSizeLow, i.nNumberOfLinks);
    printf("\n");
}

static void ask(void)
{
    static union {
        BYTE bytes[2000];
        FILE_STANDARD_INFO standard;
        FILE_NAME_INFO name;
        FILE_ID_INFO id;
    } u;
    static const DWORD sizes[] = {4, 8, 23, 24, 39, 40, 2000};
    static const FILE_INFO_BY_HANDLE_CLASS classes[] = {FileBasicInfo, FileStandardInfo, FileNameInfo, FileRenameInfo, FileDispositionInfo, FileEndOfFileInfo, FileAttributeTagInfo, FileIdInfo};
    BY_HANDLE_FILE_INFORMATION one, two;
    HANDLE f = open(L"one.txt", GENERIC_READ, OPEN_EXISTING), again = open(L"one.txt", 0, OPEN_EXISTING), other = open(L"two.txt", 0, OPEN_EXISTING);
    HANDLE dir = open(L".", FILE_READ_ATTRIBUTES, OPEN_EXISTING), device = CreateFileW(L"NUL", GENERIC_READ, 3, NULL, OPEN_EXISTING, 0, NULL), read, write, event = CreateEventW(NULL, FALSE, FALSE, NULL);
    DWORD serial = 0;
    size_t i, j;
    CreatePipe(&read, &write, NULL, 0);
    show("a file", f);
    show("without access", again);
    show("a directory", dir);
    show("a pipe", read);
    show("a device", device);
    show("an event", event);
    show("no handle", NULL);
    GetFileInformationByHandle(f, &one);
    GetFileInformationByHandle(again, &two);
    printf("the same file: %d\n", one.nFileIndexLow == two.nFileIndexLow && one.nFileIndexHigh == two.nFileIndexHigh && one.dwVolumeSerialNumber == two.dwVolumeSerialNumber);
    GetFileInformationByHandle(other, &two);
    printf("another file: %d\n", one.nFileIndexLow != two.nFileIndexLow || one.nFileIndexHigh != two.nFileIndexHigh);
    GetVolumeInformationW(NULL, NULL, 0, &serial, NULL, NULL, NULL, 0);
    printf("the volume's number: %d\n", serial == one.dwVolumeSerialNumber);
    for (i = 0; i < sizeof classes / sizeof *classes; i++) {
        printf("class %d:", classes[i]);
        for (j = 0; j < sizeof sizes / sizeof *sizes; j++) {
            BOOL ok;
            SetLastError(777);
            ok = GetFileInformationByHandleEx(f, classes[i], &u, sizes[j]);
            printf(" %lu bytes %d/%lu", sizes[j], ok, GetLastError());
        }
        printf("\n");
    }
    GetFileInformationByHandleEx(f, FileStandardInfo, &u, sizeof u);
    printf("size %ld, links %lu, to be deleted %d, directory %d\n", (long)u.standard.EndOfFile.QuadPart, u.standard.NumberOfLinks, u.standard.DeletePending, u.standard.Directory);
    GetFileInformationByHandleEx(f, FileNameInfo, &u, sizeof u);
    u.name.FileName[u.name.FileNameLength / 2] = 0;
    printf("name from the root: %d, %ls\n", u.name.FileName[0] == '\\', wcsrchr(u.name.FileName, '\\'));
    GetFileInformationByHandleEx(f, FileIdInfo, &u, sizeof u);
    printf("the same number: %d\n", memcmp(&u.id.FileId, &one.nFileIndexLow, 4) == 0);
    TRY(GetFileInformationByHandleEx(NULL, FileBasicInfo, &u, sizeof u));
    TRY(GetFileInformationByHandleEx(f, FileBasicInfo, nothing, 40));
    TRY(GetFileInformationByHandleEx(read, FileBasicInfo, &u, sizeof u));
    CloseHandle(f), CloseHandle(again), CloseHandle(other), CloseHandle(dir), CloseHandle(device), CloseHandle(read), CloseHandle(write), CloseHandle(event);
}

/* Lists the directory: how many entries, and which of ours. */
static void list(HANDLE dir, FILE_INFO_BY_HANDLE_CLASS first, DWORD size)
{
    static const WCHAR *const names[] = {L"one.txt", L"two.txt", L"a file with quite a long name.txt"};
    static union {
        BYTE bytes[4000];
        LARGE_INTEGER align;
    } b;
    int count = 0, aligned = 1, i, k;
    long sizes[3] = {-1, -1, -1};
    while (GetFileInformationByHandleEx(dir, first, &b, size)) {
        BYTE *at = b.bytes;
        for (;;) {
            FILE_ID_BOTH_DIR_INFO *both = (FILE_ID_BOTH_DIR_INFO *)at;
            FILE_FULL_DIR_INFO *full = (FILE_FULL_DIR_INFO *)at;
            BOOL is_full = first == FileFullDirectoryInfo;
            const WCHAR *name = is_full ? full->FileName : both->FileName;
            for (i = 0; i < 3; i++) {
                k = (int)wcslen(names[i]);
                if (both->FileNameLength == 2u * k && memcmp(name, names[i], 2u * k) == 0)
                    sizes[i] = (long)both->EndOfFile.QuadPart;
            }
            count++;
            aligned &= both->NextEntryOffset % 8 == 0;
            if (both->NextEntryOffset == 0)
                break;
            at += both->NextEntryOffset;
        }
    }
    printf("class %d, %lu bytes: error %lu, %d entries, aligned %d, sizes %ld %ld %ld\n", first, size, GetLastError(), count, aligned, sizes[0], sizes[1], sizes[2]);
}

static void listings(void)
{
    static union {
        BYTE bytes[1000];
        LARGE_INTEGER align;
    } b;
    HANDLE dir = open(L".", FILE_LIST_DIRECTORY, OPEN_EXISTING), f = open(L"one.txt", GENERIC_READ, OPEN_EXISTING);
    list(dir, FileIdBothDirectoryInfo, 4000);
    TRY(GetFileInformationByHandleEx(dir, FileIdBothDirectoryInfo, &b, sizeof b));
    TRY(GetFileInformationByHandleEx(dir, FileIdBothDirectoryRestartInfo, &b, sizeof b));
    TRY(GetFileInformationByHandleEx(f, FileIdBothDirectoryInfo, &b, sizeof b));
    TRY(GetFileInformationByHandleEx(dir, FileIdBothDirectoryInfo, &b, 50));
    CloseHandle(dir);
    dir = open(L".", FILE_LIST_DIRECTORY, OPEN_EXISTING);
    list(dir, FileFullDirectoryInfo, 300);
    CloseHandle(dir), CloseHandle(f);
}

static BOOL there(const WCHAR *name)
{
    return GetFileAttributesW(name) != INVALID_FILE_ATTRIBUTES;
}

static BOOL rename_to(HANDLE h, FILE_INFO_BY_HANDLE_CLASS class, BOOL replace, const WCHAR *name)
{
    struct {
        FILE_RENAME_INFO info;
        WCHAR more[50];
    } r;
    memset(&r, 0, sizeof r);
    r.info.ReplaceIfExists = (BOOLEAN)replace;
    r.info.FileNameLength = (DWORD)(2 * wcslen(name));
    memcpy(r.info.FileName, name, r.info.FileNameLength);
    return SetFileInformationByHandle(h, class, &r, sizeof r);
}

static void change(void)
{
    HANDLE f, reader;
    FILE_BASIC_INFO basic;
    FILE_END_OF_FILE_INFO end;
    FILE_DISPOSITION_INFO disposition = {TRUE};
    DWORD flags = 1;
    create(L"change.txt", "0123456789");
    f = open(L"change.txt", GENERIC_READ | GENERIC_WRITE | DELETE, OPEN_EXISTING);
    reader = open(L"change.txt", GENERIC_READ, OPEN_EXISTING);

    memset(&basic, 0, sizeof basic);
    basic.FileAttributes = FILE_ATTRIBUTE_READONLY;
    basic.LastWriteTime.QuadPart = 0x01D0000000000000;
    TRY(SetFileInformationByHandle(f, FileBasicInfo, &basic, sizeof basic));
    memset(&basic, 0, sizeof basic);
    TRY(GetFileInformationByHandleEx(f, FileBasicInfo, &basic, sizeof basic));
    printf("attributes %lx, written %lx\n", basic.FileAttributes, basic.LastWriteTime.HighPart);
    basic.FileAttributes = FILE_ATTRIBUTE_NORMAL;
    TRY(SetFileInformationByHandle(f, FileBasicInfo, &basic, sizeof basic));
    TRY(SetFileInformationByHandle(f, FileBasicInfo, &basic, sizeof basic - 1));

    end.EndOfFile.QuadPart = 4;
    TRY(SetFileInformationByHandle(f, FileEndOfFileInfo, &end, sizeof end));
    show("cut", f);
    TRY(SetFileInformationByHandle(reader, FileEndOfFileInfo, &end, sizeof end));
    TRY(SetFileInformationByHandle(f, FileEndOfFileInfo, &end, 7));
    TRY(SetFileInformationByHandle(f, FileEndOfFileInfo, nothing, sizeof end));
    TRY(SetFileInformationByHandle(NULL, FileEndOfFileInfo, &end, sizeof end));
    TRY(SetFileInformationByHandle(f, FileStandardInfo, &basic, sizeof basic));

    TRY(rename_to(f, FileRenameInfo, FALSE, L"renamed.txt"));
    printf("there: %d %d\n", there(L"change.txt"), there(L"renamed.txt"));
    TRY(rename_to(f, FileRenameInfo, FALSE, L"two.txt"));
    TRY(rename_to(f, FileRenameInfo, TRUE, L"two.txt"));
    TRY(rename_to(f, FileRenameInfo, FALSE, L"nope\\two.txt"));
    TRY(rename_to(f, RENAME_EX, FALSE, L"last.txt"));
    printf("there: %d %d %d\n", there(L"renamed.txt"), there(L"two.txt"), there(L"last.txt"));

    TRY(SetFileInformationByHandle(reader, FileDispositionInfo, &disposition, sizeof disposition));
    TRY(SetFileInformationByHandle(f, FileDispositionInfo, &disposition, sizeof disposition));
    disposition.DeleteFile = FALSE;
    TRY(SetFileInformationByHandle(f, FileDispositionInfo, &disposition, sizeof disposition));
    CloseHandle(reader);
    CloseHandle(f);
    printf("there: %d\n", there(L"last.txt"));
    f = open(L"last.txt", DELETE, OPEN_EXISTING);
    TRY(SetFileInformationByHandle(f, DISPOSITION_EX, &flags, sizeof flags));
    CloseHandle(f);
    printf("there: %d\n", there(L"last.txt"));
}

int main(void)
{
    CreateDirectoryW(DIR_NAME, NULL);
    SetCurrentDirectoryW(DIR_NAME);
    create(L"one.txt", "hello");
    create(L"two.txt", "");
    create(L"a file with quite a long name.txt", "abc");
    ask();
    listings();
    change();
    DeleteFileW(L"one.txt");
    DeleteFileW(L"two.txt");
    DeleteFileW(L"a file with quite a long name.txt");
    SetCurrentDirectoryW(L"..");
    TRY(RemoveDirectoryW(DIR_NAME));
    return 0;
}
