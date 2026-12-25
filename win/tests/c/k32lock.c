/* Locks on parts of a file: which go together, what they hold up, how they are
 * waited for and cancelled, and when they go. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define ALL (~0ull)
static const char name[] = "k32lock.tmp";
static HANDLE a, b;

static HANDLE opened(DWORD access, DWORD flags)
{
    return CreateFileA(name, access, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, NULL, OPEN_ALWAYS, flags, NULL);
}

static OVERLAPPED at(unsigned long long offset)
{
    OVERLAPPED o;
    memset(&o, 0, sizeof o);
    o.Offset = (DWORD)offset;
    o.OffsetHigh = (DWORD)(offset >> 32);
    return o;
}

static void show(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    printf("%s: %d", what, ok);
    if (!ok)
        printf(" error %lu", e);
    printf("\n");
}

static BOOL lock(HANDLE h, DWORD flags, unsigned long long offset, unsigned long long length)
{
    OVERLAPPED o = at(offset);
    return LockFileEx(h, flags | LOCKFILE_FAIL_IMMEDIATELY, 0, (DWORD)length, (DWORD)(length >> 32), &o);
}

static BOOL unlock(HANDLE h, unsigned long long offset, unsigned long long length)
{
    OVERLAPPED o = at(offset);
    return UnlockFileEx(h, 0, (DWORD)length, (DWORD)(length >> 32), &o);
}

#define shared(h, offset, length) lock(h, 0, offset, length)
#define exclusive(h, offset, length) lock(h, LOCKFILE_EXCLUSIVE_LOCK, offset, length)

static void moved(const char *what, HANDLE h, int write, LONG offset, DWORD length)
{
    char buffer[100] = {0};
    DWORD n = 77, e, position;
    BOOL ok;
    SetFilePointer(h, offset, NULL, FILE_BEGIN);
    ok = write ? WriteFile(h, buffer, length, &n, NULL) : ReadFile(h, buffer, length, &n, NULL);
    e = GetLastError();
    position = SetFilePointer(h, 0, NULL, FILE_CURRENT);
    printf("%s: %d, %lu bytes, then at %lu", what, ok, n, position);
    if (!ok)
        printf(", error %lu", e);
    printf("\n");
}

#define reads(what, h, offset, length) moved(what, h, 0, offset, length)
#define writes(what, h, offset, length) moved(what, h, 1, offset, length)

static void which(void)
{
    show("exclusive", exclusive(a, 0, 10));
    show("again", exclusive(a, 0, 10));
    show("shared by another over a part", shared(b, 5, 10));
    show("beside it", exclusive(b, 10, 5));
    reads("read one's own", a, 0, 10);
    reads("read into the other's", a, 0, 20);
    reads("read another's", b, 0, 5);
    reads("read across its end", b, 8, 5);
    reads("read behind", b, 20, 5);
    reads("read nothing", b, 3, 0);
    writes("write one's own", a, 0, 10);
    writes("write into the other's", a, 5, 10);
    writes("write another's", b, 3, 1);
    writes("write nothing", b, 3, 0);
    show("unlock a part", unlock(a, 0, 9));
    show("unlock another's", unlock(a, 10, 5));
    show("unlock", unlock(a, 0, 10));
    show("unlock again", unlock(a, 0, 10));
    show("unlock the other", unlock(b, 10, 5));

    show("shared", shared(a, 0, 10));
    show("shared by another", shared(b, 5, 10));
    show("shared again", shared(a, 0, 10));
    show("exclusive over one's own", exclusive(a, 0, 10));
    writes("write under one's own", a, 0, 3);
    reads("read under another's", b, 0, 3);
    writes("write under another's", b, 0, 3);
    show("unlock one", unlock(a, 0, 10));
    show("unlock two", unlock(a, 0, 10));
    show("unlock three", unlock(a, 0, 10));
    unlock(b, 5, 10);

    show("exclusive", exclusive(a, 0, 10));
    show("shared over one's own exclusive", shared(a, 0, 10));
    show("unlock one", unlock(a, 0, 10));
    show("shared by another", shared(b, 0, 10));
    unlock(b, 0, 10);
    unlock(a, 0, 10);
}

static void edges(void)
{
    HANDLE end;
    show("no bytes", exclusive(a, 5, 0));
    show("around it", exclusive(b, 0, 10));
    reads("read across no bytes", b, 0, 10);
    writes("write across no bytes", b, 0, 10);
    show("unlock no bytes", unlock(a, 5, 0));
    exclusive(a, 0, 10);
    show("no bytes at the start", exclusive(b, 0, 0));
    show("no bytes inside", shared(b, 5, 0));
    show("no bytes at the end", exclusive(b, 10, 0));
    show("one's own no bytes inside", exclusive(a, 5, 0));
    show("shared", shared(a, 5, 0));
    unlock(a, 5, 0);
    unlock(b, 0, 0);
    unlock(b, 10, 0);
    unlock(a, 0, 10);

    show("the last byte", exclusive(a, ALL, 1));
    show("all others", exclusive(b, 0, ALL));
    show("over the end", exclusive(a, ALL, 2));
    unlock(a, ALL, 1);
    unlock(b, 0, ALL);

    show("behind the file", exclusive(a, 1000, 10));
    reads("read there", b, 1000, 5);
    writes("write there", b, 995, 10);
    SetFilePointer(b, 1005, NULL, FILE_BEGIN);
    show("longer", SetEndOfFile(b));
    SetFilePointer(b, 200, NULL, FILE_BEGIN);
    show("shorter", SetEndOfFile(b));
    unlock(a, 1000, 10);
    exclusive(a, 150, 100);
    end = opened(FILE_APPEND_DATA | SYNCHRONIZE, 0);
    writes("append", end, 0, 1);
    unlock(a, 150, 100);
    writes("append", end, 0, 1);
    CloseHandle(end);
}

static void rights(void)
{
    static const DWORD accesses[] = {0, FILE_READ_ATTRIBUTES, FILE_APPEND_DATA, FILE_WRITE_DATA, FILE_READ_DATA};
    OVERLAPPED o = at(0);
    HANDLE h, copy;
    int i;
    for (i = 0; i < 5; i++) {
        BOOL ok;
        DWORD e;
        h = opened(accesses[i] | SYNCHRONIZE, 0);
        ok = exclusive(h, 0, 1);
        e = ok ? 0 : GetLastError();
        printf("access %lx: %d error %lu\n", accesses[i], ok, e);
        CloseHandle(h);
    }
    show("free after closing", exclusive(b, 0, 1));
    unlock(b, 0, 1);
    DuplicateHandle(GetCurrentProcess(), a, GetCurrentProcess(), &copy, 0, FALSE, DUPLICATE_SAME_ACCESS);
    exclusive(a, 0, 10);
    writes("through a copy of the handle", copy, 0, 1);
    CloseHandle(copy);
    writes("another, the copy closed", b, 0, 1);
    unlock(a, 0, 10);
    h = CreateFileA("NUL", GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    show("NUL", exclusive(h, 0, 1));
    show("NUL, unlocked", unlock(h, 5, 1));
    CloseHandle(h);
    h = CreateFileA(".", GENERIC_READ, 7, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    show("a folder", exclusive(h, 0, 1));
    CloseHandle(h);
    show("no handle", exclusive((HANDLE)0x12344, 0, 1));
    show("reserved", LockFileEx(a, 0, 1, 1, 0, &o));
    show("LockFile", LockFile(a, 0, 0, 10, 0));
    show("LockFile by another", LockFile(b, 0, 0, 10, 0));
    show("UnlockFile", UnlockFile(a, 0, 0, 10, 0));
    show("UnlockFile again", UnlockFile(a, 0, 0, 10, 0));
}

static DWORD WINAPI unlocks(void *unused)
{
    (void)unused;
    Sleep(150);
    unlock(a, 0, 10);
    return 0;
}

/* Returns the error. */
static DWORD WINAPI waits(void *unused)
{
    OVERLAPPED o = at(0);
    (void)unused;
    return LockFileEx(b, LOCKFILE_EXCLUSIVE_LOCK, 0, 10, 0, &o) ? 0 : GetLastError();
}

static void result(const char *what, HANDLE h, OVERLAPPED *o)
{
    DWORD n = 77, e;
    BOOL ok = GetOverlappedResult(h, o, &n, FALSE);
    e = ok ? 0 : GetLastError();
    printf("%s: %d error %lu, event %d\n", what, ok, e, WaitForSingleObject(o->hEvent, 0) == WAIT_OBJECT_0);
}

static void waiting(void)
{
    HANDLE thread, free_one = opened(GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED), other = opened(GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED), port;
    OVERLAPPED o = at(0), p = at(0), *done;
    ULONG_PTR key;
    DWORD n;

    exclusive(a, 0, 10);
    thread = CreateThread(NULL, 0, unlocks, NULL, 0, NULL);
    show("a lock that comes free", LockFileEx(b, LOCKFILE_EXCLUSIVE_LOCK, 0, 10, 0, &o));
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    show("taken", exclusive(a, 0, 10));
    unlock(b, 0, 10);

    o = at(0);
    o.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    p.hEvent = CreateEventA(NULL, TRUE, FALSE, NULL);
    show("overlapped, free", LockFileEx(free_one, 0, 0, 10, 0, &o));
    result("result", free_one, &o);
    unlock(free_one, 0, 10);
    ResetEvent(o.hEvent);
    exclusive(a, 0, 10);
    show("overlapped, taken, at once", LockFileEx(free_one, LOCKFILE_FAIL_IMMEDIATELY, 0, 10, 0, &o));
    show("overlapped, taken", LockFileEx(free_one, LOCKFILE_EXCLUSIVE_LOCK, 0, 10, 0, &o));
    result("result", free_one, &o);
    unlock(a, 0, 10);
    WaitForSingleObject(o.hEvent, 2000);
    result("result", free_one, &o);
    show("taken", exclusive(a, 0, 10));
    unlock(free_one, 0, 10);

    exclusive(a, 0, 10);
    LockFileEx(free_one, 0, 0, 10, 0, &o);
    show("cancel", CancelIo(free_one));
    WaitForSingleObject(o.hEvent, 2000);
    result("result", free_one, &o);
    unlock(a, 0, 10);

    /* Who waits does not hold up who need not. */
    shared(a, 0, 10);
    show("exclusive must wait", LockFileEx(free_one, LOCKFILE_EXCLUSIVE_LOCK, 0, 10, 0, &o));
    show("shared need not", LockFileEx(other, 0, 0, 10, 0, &p));
    unlock(a, 0, 10);
    result("still waiting", free_one, &o);
    unlock(other, 0, 10);
    WaitForSingleObject(o.hEvent, 2000);
    result("now", free_one, &o);
    show("closed with a lock", CloseHandle(free_one));
    show("free", exclusive(a, 0, 10));

    LockFileEx(other, 0, 0, 10, 0, &p);
    CloseHandle(other);
    WaitForSingleObject(p.hEvent, 2000);
    printf("closed while waiting: %lx\n", (unsigned long)p.Internal);

    thread = CreateThread(NULL, 0, waits, NULL, 0, NULL);
    Sleep(150);
    show("cancel a thread's wait", CancelSynchronousIo(thread));
    WaitForSingleObject(thread, INFINITE);
    GetExitCodeThread(thread, &n);
    printf("it got error %lu\n", n);
    show("cancel an ended thread's", CancelSynchronousIo(thread));
    CloseHandle(thread);
    show("cancel one's own", CancelSynchronousIo(GetCurrentThread()));
    show("cancel an event's", CancelSynchronousIo(p.hEvent));
    unlock(a, 0, 10);

    other = opened(GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED);
    port = CreateIoCompletionPort(other, NULL, 5, 1);
    p = at(0);
    show("with a port", LockFileEx(other, LOCKFILE_EXCLUSIVE_LOCK, 0, 10, 0, &p));
    show("told", GetQueuedCompletionStatus(port, &n, &key, &done, 100));
    show("refused", LockFileEx(other, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 10, 0, &p));
    show("told too", GetQueuedCompletionStatus(port, &n, &key, &done, 100));
    show("unlocked", UnlockFileEx(other, 0, 10, 0, &p));
    show("not told", GetQueuedCompletionStatus(port, &n, &key, &done, 100));
    CloseHandle(other);
    CloseHandle(port);
    CloseHandle(o.hEvent);
    CloseHandle(p.hEvent);
}

static void views(void)
{
    HANDLE mapping;
    char *view;
    exclusive(a, 0, 10);
    mapping = CreateFileMappingA(b, NULL, PAGE_READWRITE, 0, 0, NULL);
    view = mapping ? MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, 0) : NULL;
    if (view)
        view[0] = 'V';
    printf("a view of a locked file: %d\n", view != NULL);
    UnmapViewOfFile(view);
    CloseHandle(mapping);
    unlock(a, 0, 10);
}

int main(void)
{
    char data[200];
    DWORD n;
    memset(data, 'x', sizeof data);
    a = opened(GENERIC_READ | GENERIC_WRITE, 0);
    b = opened(GENERIC_READ | GENERIC_WRITE, 0);
    WriteFile(a, data, sizeof data, &n, NULL);
    which();
    edges();
    rights();
    waiting();
    views();
    CloseHandle(a);
    CloseHandle(b);
    DeleteFileA(name);
    return 0;
}
