/* ReadDirectoryChangesW: what is told of files made, written, renamed and
   deleted, with which filter, below which folder; what is remembered between
   two calls and what is lost; the ways to wait; the errors. How changes are
   put together in one answer is a matter of time, so they are printed as one
   list. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define QUIET 60
#define NAMES (FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME)

static DWORD buffer[1024];
static OVERLAPPED io;
static HANDLE folder;

static HANDLE watch_at(const char *path, DWORD flags)
{
    return CreateFileA(path, FILE_LIST_DIRECTORY, 7, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | flags, NULL);
}

static void ask(BOOL tree, DWORD filter, DWORD length)
{
    ResetEvent(io.hEvent);
    if (!ReadDirectoryChangesW(folder, buffer, length, tree, filter, NULL, &io, NULL)) {
        printf("  refused %lu\n", GetLastError());
    }
}

static void begin(BOOL tree, DWORD filter)
{
    folder = watch_at("k32n", FILE_FLAG_OVERLAPPED);
    ask(tree, filter, sizeof buffer);
}

/* Prints the entries of an answer; `last` keeps what was printed before. */
static void entries(DWORD length, char *last)
{
    static const char *const words[] = {"?", "added", "removed", "changed", "from", "to"};
    DWORD at = 0;
    char line[300];
    while (length != 0) {
        const FILE_NOTIFY_INFORMATION *e = (const FILE_NOTIFY_INFORMATION *)((const char *)buffer + at);
        sprintf(line, "%s %.*ls", words[e->Action <= 5 ? e->Action : 0], (int)(e->FileNameLength / 2), e->FileName);
        if (strcmp(line, last) != 0) { /* a change may be told more than once */
            printf(" [%s]", line);
            strcpy(last, line);
        }
        if (e->NextEntryOffset == 0) {
            break;
        }
        at += e->NextEntryOffset;
    }
}

/* Prints all that is told until nothing more comes. */
static void told(const char *what)
{
    char last[300] = "";
    DWORD n;
    printf("%s:", what);
    while (WaitForSingleObject(io.hEvent, QUIET) == WAIT_OBJECT_0) {
        if (!GetOverlappedResult(folder, &io, &n, FALSE)) {
            printf(" error %lu", GetLastError());
            break;
        }
        if (n == 0) {
            printf(" [look yourself]");
        }
        entries(n, last);
        ask(FALSE, FILE_NOTIFY_CHANGE_FILE_NAME, sizeof buffer);
    }
    printf("\n");
}

static void end(void)
{
    CancelIo(folder);
    CloseHandle(folder);
}

static HANDLE open_file(const char *name, DWORD how)
{
    return CreateFileA(name, GENERIC_READ | GENERIC_WRITE | DELETE, 7, NULL, how, FILE_ATTRIBUTE_NORMAL, NULL);
}

static void make(const char *name)
{
    CloseHandle(open_file(name, CREATE_ALWAYS));
}

static void names(void)
{
    begin(TRUE, NAMES);
    make("k32n\\One");
    told("made");
    CreateDirectoryA("k32n\\Sub", NULL);
    told("folder made");
    make("K32N\\sub\\Two");
    told("made in it");
    MoveFileA("k32n\\one", "k32n\\Other");
    told("renamed");
    MoveFileA("k32n\\other", "k32n\\OTHER");
    told("other case");
    MoveFileA("k32n\\other", "k32n\\sub\\Moved");
    told("moved");
    make("k32n\\target");
    MoveFileExA("k32n\\sub\\moved", "k32n\\TARGET", MOVEFILE_REPLACE_EXISTING);
    told("moved onto another");
    MoveFileA("k32n\\sub", "k32n\\Dir");
    told("folder renamed");
    MoveFileA("k32n\\target", "k32out");
    told("moved out");
    MoveFileA("k32out", "k32n\\In");
    told("moved in");
    DeleteFileA("k32n\\in");
    told("deleted");
    DeleteFileA("k32n\\dir\\two");
    RemoveDirectoryA("k32n\\dir");
    told("all deleted");
    printf("missing: %d\n", DeleteFileA("k32n\\nothing"));
    told("nothing done");
    end();

    CreateDirectoryA("k32n\\sub", NULL);
    begin(FALSE, FILE_NOTIFY_CHANGE_FILE_NAME);
    make("k32n\\sub\\deep");
    CreateDirectoryA("k32n\\more", NULL);
    make("k32n\\near");
    told("no tree, files only");
    DeleteFileA("k32n\\sub\\deep");
    DeleteFileA("k32n\\near");
    told("deleted");
    end();
    begin(FALSE, FILE_NOTIFY_CHANGE_DIR_NAME);
    make("k32n\\near");
    RemoveDirectoryA("k32n\\more");
    RemoveDirectoryA("k32n\\sub");
    DeleteFileA("k32n\\near");
    told("folders only");
    end();
}

static void set_time(int which)
{
    FILETIME t = {0, 0x01D00000};
    HANDLE f = CreateFileA("k32n\\f", FILE_WRITE_ATTRIBUTES, 7, NULL, OPEN_EXISTING, 0, NULL);
    SetFileTime(f, which == 0 ? &t : NULL, which == 1 ? &t : NULL, which == 2 ? &t : NULL);
    CloseHandle(f);
}

/* What filter `filter` tells of what is done to a file. */
static void contents(const char *title, DWORD filter)
{
    DWORD n;
    HANDLE f;
    make("k32n\\f");
    SetFileAttributesA("k32n\\f", FILE_ATTRIBUTE_NORMAL);
    printf("-- %s\n", title);
    begin(FALSE, filter);
    f = open_file("k32n\\f", OPEN_EXISTING);
    WriteFile(f, "twelve bytes", 12, &n, NULL);
    CloseHandle(f);
    told("written");
    f = open_file("k32n\\f", OPEN_EXISTING);
    WriteFile(f, "twelve", 6, &n, NULL);
    FlushFileBuffers(f);
    told("flushed, same size");
    CloseHandle(f);
    told("closed after that");
    f = open_file("k32n\\f", OPEN_EXISTING);
    SetFilePointer(f, 4, NULL, FILE_BEGIN);
    SetEndOfFile(f);
    told("cut");
    CloseHandle(f);
    told("closed after that");
    f = open_file("k32n\\f", OPEN_EXISTING);
    ReadFile(f, buffer, 4, &n, NULL);
    CloseHandle(f);
    SetFileAttributesA("k32n\\f", FILE_ATTRIBUTE_HIDDEN);
    told("hidden");
    SetFileAttributesA("k32n\\f", FILE_ATTRIBUTE_HIDDEN);
    told("hidden again");
    SetFileAttributesA("k32n\\f", FILE_ATTRIBUTE_NORMAL);
    told("normal");
    set_time(0);
    told("creation time");
    set_time(2);
    told("write time");
    make("k32n\\f");
    told("made anew");
    end();
    DeleteFileA("k32n\\f");
}

/* A file is marked for archiving when it is cut, even to the size it has. */
static void archive(void)
{
    HANDLE f;
    make("k32n\\f");
    SetFileAttributesA("k32n\\f", FILE_ATTRIBUTE_NORMAL);
    f = open_file("k32n\\f", OPEN_EXISTING);
    SetEndOfFile(f);
    printf("archive: %lx\n", GetFileAttributesA("k32n\\f"));
    CloseHandle(f);
    DeleteFileA("k32n\\f");
}

static void memory(void)
{
    DWORD n = 0, i;
    char name[20], last[300] = "";
    folder = watch_at("k32n", FILE_FLAG_OVERLAPPED);
    make("k32n\\before");
    ask(FALSE, NAMES, 64);
    make("k32n\\a");
    GetOverlappedResult(folder, &io, &n, TRUE);
    printf("first: %lu", n);
    entries(n, last);
    make("k32n\\b");
    make("k32n\\c");
    ask(TRUE, FILE_NOTIFY_CHANGE_SIZE, sizeof buffer);
    GetOverlappedResult(folder, &io, &n, TRUE);
    printf("\nremembered: %lu", n);
    entries(n, last);
    for (i = 0; i < 6; i++) {
        sprintf(name, "k32n\\name%lu", i);
        make(name);
    }
    ask(FALSE, NAMES, sizeof buffer);
    printf("\nmore than 64 bytes: %d", GetOverlappedResult(folder, &io, &n, TRUE));
    printf(" %lu status %lx\n", n, (DWORD)io.Internal);
    DeleteFileA("k32n\\a");
    DeleteFileA("k32n\\b");
    ask(FALSE, NAMES, 20);
    printf("no room: %d", GetOverlappedResult(folder, &io, &n, TRUE));
    printf(" %lu status %lx\n", n, (DWORD)io.Internal);
    ask(FALSE, NAMES, sizeof buffer);
    printf("forgotten: %lx\n", WaitForSingleObject(io.hEvent, QUIET));
    CancelIo(folder);
    printf("cancelled: %d", GetOverlappedResult(folder, &io, &n, TRUE));
    printf(" %lu\n", GetLastError());
    CloseHandle(folder);
    DeleteFileA("k32n\\before");
    DeleteFileA("k32n\\c");
    for (i = 0; i < 6; i++) {
        sprintf(name, "k32n\\name%lu", i);
        DeleteFileA(name);
    }
}

static DWORD WINAPI maker(void *name)
{
    Sleep(50);
    make(name);
    return 0;
}

static int routine_ran;

static void CALLBACK routine(DWORD error, DWORD length, OVERLAPPED *o)
{
    char last[300] = "";
    printf("routine: %lu, %lu bytes, %d", error, length, o == &io);
    entries(length, last);
    printf("\n");
    routine_ran = 1;
}

static void waits(void)
{
    char last[300] = "";
    DWORD n = 77;
    ULONG_PTR key = 0;
    OVERLAPPED *o = NULL;
    OVERLAPPED second = {0};
    static DWORD other[256];
    BOOL ok;
    HANDLE port, t = CreateThread(NULL, 0, maker, (void *)"k32n\\x", 0, NULL);
    folder = watch_at("k32n", 0);
    ok = ReadDirectoryChangesW(folder, buffer, sizeof buffer, FALSE, NAMES, &n, NULL, NULL);
    printf("waiting call: %d %lu", ok, n);
    entries(n, last);
    printf("\n");
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    CloseHandle(folder);

    folder = watch_at("k32n", FILE_FLAG_OVERLAPPED);
    ok = ReadDirectoryChangesW(folder, buffer, sizeof buffer, FALSE, NAMES, NULL, &io, routine);
    printf("with a routine: %d\n", ok);
    DeleteFileA("k32n\\x");
    while (!routine_ran) {
        SleepEx(1000, TRUE);
    }
    CloseHandle(folder);

    folder = watch_at("k32n", FILE_FLAG_OVERLAPPED);
    port = CreateIoCompletionPort(folder, NULL, 5, 1);
    ask(FALSE, NAMES, sizeof buffer);
    make("k32n\\y");
    ok = GetQueuedCompletionStatus(port, &n, &key, &o, 5000);
    printf("port: %d %lu key %lu %d\n", ok, n, (DWORD)key, o == &io);
    ask(FALSE, NAMES, sizeof buffer);
    CloseHandle(folder);
    n = 77;
    ok = GetQueuedCompletionStatus(port, &n, &key, &o, 5000);
    printf("closed: %d %lu key %lu status %lx\n", ok, n, (DWORD)key, (DWORD)io.Internal);
    CloseHandle(port);

    folder = watch_at("k32n", FILE_FLAG_OVERLAPPED);
    second.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    ask(FALSE, NAMES, sizeof buffer);
    ReadDirectoryChangesW(folder, other, sizeof other, FALSE, NAMES, NULL, &second, NULL);
    make("k32n\\z");
    printf("two calls: %lx", WaitForSingleObject(io.hEvent, 5000));
    printf(" %lx", WaitForSingleObject(second.hEvent, QUIET));
    DeleteFileA("k32n\\z");
    printf(" %lx\n", WaitForSingleObject(second.hEvent, 5000));
    CloseHandle(folder);
    CloseHandle(second.hEvent);
    DeleteFileA("k32n\\y");
}

static void refused(const char *what, HANDLE h, void *to, DWORD length, DWORD filter)
{
    BOOL ok;
    DWORD error;
    SetLastError(0);
    ok = ReadDirectoryChangesW(h, to, length, FALSE, filter, NULL, &io, NULL);
    error = GetLastError();
    printf("%s: %d", what, ok);
    if (ok) {
        CancelIo(h);
    } else {
        printf(" %lu", error);
    }
    printf("\n");
}

static void errors(void)
{
    DWORD n;
    HANDLE h = watch_at("k32n", FILE_FLAG_OVERLAPPED);
    refused("no buffer", h, NULL, 100, NAMES);
    refused("no filter", h, buffer, 100, 0);
    refused("filter 1000", h, buffer, 100, 0x1000);
    refused("filter fff", h, buffer, 100, 0xFFF);
    CloseHandle(h);
    h = CreateFileA("k32n", FILE_READ_ATTRIBUTES, 7, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED, NULL);
    refused("no right", h, buffer, 100, NAMES);
    CloseHandle(h);
    make("k32n\\f");
    h = CreateFileA("k32n\\f", GENERIC_READ, 7, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    refused("a file", h, buffer, 100, NAMES);
    CloseHandle(h);
    DeleteFileA("k32n\\f");
    refused("no handle", (HANDLE)(ULONG_PTR)0x12344, buffer, 100, NAMES);
    refused("an event", io.hEvent, buffer, 100, NAMES);

    begin(FALSE, NAMES);
    printf("removed: %d", RemoveDirectoryA("k32n"));
    printf(" %d", GetOverlappedResult(folder, &io, &n, TRUE));
    printf(" %lu\n", GetLastError());
    refused("after that", folder, buffer, 100, NAMES);
    CloseHandle(folder);
}

int main(void)
{
    io.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    CreateDirectoryA("k32n", NULL);
    names();
    contents("attributes", FILE_NOTIFY_CHANGE_ATTRIBUTES);
    contents("size", FILE_NOTIFY_CHANGE_SIZE);
    contents("last write", FILE_NOTIFY_CHANGE_LAST_WRITE);
    contents("creation", FILE_NOTIFY_CHANGE_CREATION);
    archive();
    memory();
    waits();
    errors();
    return 0;
}
