/* The locks of a file object that two processes have: this program starts
   itself as a child, which inherits the handle. A process's locks go with its
   last handle, though the other still has one: not with one of two handles,
   and not when a copy takes the closed one's place. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char name[] = "lockshare.tmp";
static HANDLE other; /* another file object, to ask with */

static void taken(const char *what)
{
    OVERLAPPED o;
    BOOL ok;
    memset(&o, 0, sizeof o);
    ok = LockFileEx(other, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 10, 0, &o);
    if (ok)
        UnlockFileEx(other, 0, 10, 0, &o);
    printf("%s: %s\n", what, ok ? "free" : "locked");
}

static HANDLE copy(HANDLE h, DWORD options)
{
    HANDLE c = NULL;
    if (!DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &c, 0, TRUE, DUPLICATE_SAME_ACCESS | options))
        printf("copy: error %lu\n", GetLastError());
    return c;
}

static HANDLE event_of(const char *text)
{
    return (HANDLE)(ULONG_PTR)strtoull(text, NULL, 16);
}

/* Holds the handle until it is told to go on; then locks, and ends. */
static int child(char **argv)
{
    HANDLE shared = event_of(argv[2]), go = event_of(argv[3]), done = event_of(argv[4]);
    SetEvent(done);
    WaitForSingleObject(go, 20000);
    LockFile(shared, 0, 0, 10, 0);
    SetEvent(done);
    WaitForSingleObject(go, 20000);
    return 0;
}

int main(int argc, char **argv)
{
    SECURITY_ATTRIBUTES inherit = {sizeof inherit, NULL, TRUE};
    STARTUPINFOA how = {sizeof how};
    PROCESS_INFORMATION p;
    HANDLE shared, second, go, done;
    char me[MAX_PATH], line[MAX_PATH + 100];
    DWORD everyone = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

    if (argc == 5)
        return child(argv);
    setvbuf(stdout, NULL, _IONBF, 0);
    shared = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, everyone, &inherit, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    other = CreateFileA(name, GENERIC_READ | GENERIC_WRITE | DELETE, everyone, NULL, OPEN_EXISTING, 0, NULL);
    go = CreateEventA(&inherit, FALSE, FALSE, NULL);
    done = CreateEventA(&inherit, FALSE, FALSE, NULL);
    printf("opened: %d %d\n", shared != INVALID_HANDLE_VALUE, other != INVALID_HANDLE_VALUE);

    printf("== one process\n");
    LockFile(shared, 0, 0, 10, 0);
    taken("with one handle");
    second = copy(shared, 0);
    CloseHandle(second);
    taken("one of two closed");
    second = copy(shared, 0);
    CloseHandle(shared);
    taken("the first of two closed");
    shared = copy(second, DUPLICATE_CLOSE_SOURCE);
    taken("moved to another handle");

    printf("== two processes\n");
    GetModuleFileNameA(NULL, me, sizeof me);
    sprintf(line, "\"%s\" child %llx %llx %llx", me, (unsigned long long)(ULONG_PTR)shared, (unsigned long long)(ULONG_PTR)go, (unsigned long long)(ULONG_PTR)done);
    if (!CreateProcessA(me, line, NULL, NULL, TRUE, 0, NULL, NULL, &how, &p)) {
        printf("no child: error %lu\n", GetLastError());
        return 1;
    }
    WaitForSingleObject(done, 20000);
    LockFile(shared, 0, 0, 10, 0);
    taken("the parent's");
    CloseHandle(shared);
    taken("the parent's last handle closed, the child still has one");
    SetEvent(go);
    WaitForSingleObject(done, 20000);
    taken("the child's");
    SetEvent(go);
    WaitForSingleObject(p.hProcess, 20000);
    taken("the child ended");
    CloseHandle(p.hThread);
    CloseHandle(p.hProcess);
    CloseHandle(other);
    return 0;
}
