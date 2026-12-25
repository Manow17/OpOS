/* What a handle of an event, a semaphore or a mutex lets its holder do: made
 * with DuplicateHandle, each with other rights. To release a mutex takes no
 * right, only to own it. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>

static HANDLE event, semaphore, mutex;

static HANDLE with(HANDLE h, DWORD access)
{
    HANDLE copy = NULL;
    if (!DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &copy, access, FALSE, 0))
        printf("no copy: %lu\n", GetLastError());
    return copy;
}

static void did(const char *what, BOOL ok)
{
    DWORD e = ok ? 0 : GetLastError();
    printf(" %s %lu", what, e);
}

static void waited(const char *what, DWORD r)
{
    DWORD e = r == WAIT_FAILED ? GetLastError() : 0;
    printf(" %s %lx %lu", what, r, e);
}

static void own_nothing(void)
{
    while (ReleaseMutex(mutex))
        ;
}

static void try_event(DWORD access)
{
    HANDLE h = with(event, access), both[2];
    printf("event %lx:", access);
    did("set", SetEvent(h));
    did("reset", ResetEvent(h));
    did("pulse", PulseEvent(h));
    SetEvent(event);
    waited("wait", WaitForSingleObject(h, 0));
    both[0] = event;
    both[1] = h;
    waited("wait for two", WaitForMultipleObjects(2, both, FALSE, 0));
    waited("signal", SignalObjectAndWait(h, event, 0, FALSE));
    printf("\n");
    CloseHandle(h);
}

static void try_semaphore(DWORD access)
{
    HANDLE h = with(semaphore, access);
    printf("semaphore %lx:", access);
    did("release", ReleaseSemaphore(h, 1, NULL));
    waited("wait", WaitForSingleObject(h, 0));
    waited("signal", SignalObjectAndWait(h, event, 0, FALSE));
    printf("\n");
    CloseHandle(h);
}

static void try_mutex(DWORD access)
{
    HANDLE h = with(mutex, access);
    printf("mutex %lx:", access);
    WaitForSingleObject(mutex, 0);
    did("release", ReleaseMutex(h));
    waited("wait", WaitForSingleObject(h, 0));
    own_nothing();
    WaitForSingleObject(mutex, 0);
    waited("signal", SignalObjectAndWait(h, event, 0, FALSE));
    own_nothing();
    printf("\n");
    CloseHandle(h);
}

/* A read that ends with an event needs the right to set it. */
static void read_with(DWORD access)
{
    WCHAR self[MAX_PATH];
    char byte[4];
    OVERLAPPED over = {0};
    HANDLE file;
    DWORD n = 0;
    BOOL ok;
    GetModuleFileNameW(NULL, self, MAX_PATH);
    file = CreateFileW(self, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, NULL);
    over.hEvent = with(event, access);
    ok = ReadFile(file, byte, 2, NULL, &over) || GetLastError() == ERROR_IO_PENDING;
    printf("read with event %lx: started %d", access, ok);
    if (ok) {
        ok = GetOverlappedResult(file, &over, &n, TRUE);
        printf(" %d %lu\n", ok, n);
    } else {
        printf(" error %lu\n", GetLastError());
    }
    CloseHandle(over.hEvent);
    CloseHandle(file);
}

int main(void)
{
    static const DWORD rights[] = {0, 1, 2, SYNCHRONIZE, SYNCHRONIZE | 2, READ_CONTROL, GENERIC_READ, GENERIC_WRITE, GENERIC_EXECUTE, GENERIC_ALL};
    HANDLE narrow, wide, none;
    int i;
    event = CreateEventW(NULL, TRUE, TRUE, NULL);
    semaphore = CreateSemaphoreW(NULL, 1, 1000, NULL);
    mutex = CreateMutexW(NULL, FALSE, NULL);
    for (i = 0; i < (int)(sizeof rights / sizeof *rights); i++) {
        try_event(rights[i]);
        try_semaphore(rights[i]);
        try_mutex(rights[i]);
    }

    /* A copy may have more rights than its source. */
    narrow = with(event, SYNCHRONIZE);
    wide = with(narrow, SYNCHRONIZE | EVENT_MODIFY_STATE);
    printf("wider:");
    did("set", SetEvent(wide));
    none = CreateEventExW(NULL, NULL, 0, 0);
    printf("\nmade without rights: %d", none != NULL);
    did("set", SetEvent(none));
    waited("wait", WaitForSingleObject(none, 0));
    printf("\n");
    CloseHandle(narrow);
    CloseHandle(wide);
    CloseHandle(none);

    /* By name, with the rights asked for. */
    wide = CreateEventW(NULL, TRUE, FALSE, L"k32rights");
    narrow = OpenEventW(SYNCHRONIZE, FALSE, L"k32rights");
    printf("opened:");
    did("set", SetEvent(narrow));
    waited("wait", WaitForSingleObject(narrow, 0));
    CloseHandle(narrow);
    narrow = OpenEventW(MAXIMUM_ALLOWED, FALSE, L"k32rights");
    did("with all, set", SetEvent(narrow));
    printf("\n");
    CloseHandle(narrow);
    CloseHandle(wide);
    read_with(SYNCHRONIZE);
    read_with(EVENT_MODIFY_STATE);
    return 0;
}
