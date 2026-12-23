/* A DLL whose process detach takes locks that a thread held when the
   process ended it (exitlock.c). */
#include <windows.h>
#include <string.h>

static CRITICAL_SECTION section;
static SRWLOCK written = SRWLOCK_INIT, read = SRWLOCK_INIT;
static HANDLE ready;
static char mode[16];
/* Shared with the program that waits for this one: what the detach did. */
static LONG *seen;

static DWORD WINAPI holder(void *unused)
{
    (void)unused;
    EnterCriticalSection(&section);
    AcquireSRWLockExclusive(&written);
    AcquireSRWLockShared(&read);
    SetEvent(ready);
    Sleep(INFINITE);
    return 0;
}

__declspec(dllexport) void hold(const char *how, LONG *report)
{
    strcpy(mode, how);
    seen = report;
    InitializeCriticalSection(&section);
    ready = CreateEventA(NULL, FALSE, FALSE, NULL);
    CloseHandle(CreateThread(NULL, 0, holder, NULL, 0, NULL));
    WaitForSingleObject(ready, INFINITE);
}

BOOL WINAPI DllMain(HINSTANCE self, DWORD reason, void *ending)
{
    DWORD began;
    LONG zero = 0;
    (void)self;
    if (reason != DLL_PROCESS_DETACH || !ending || !seen)
        return TRUE;
    seen[0] = 1;
    if (!strcmp(mode, "try"))
        seen[2] = TryEnterCriticalSection(&section) + 2 * TryAcquireSRWLockExclusive(&written) + 4 * TryAcquireSRWLockShared(&read);
    if (!strcmp(mode, "section"))
        EnterCriticalSection(&section);
    if (!strcmp(mode, "exclusive"))
        AcquireSRWLockExclusive(&written);
    if (!strcmp(mode, "shared"))
        AcquireSRWLockShared(&written);
    if (!strcmp(mode, "readers"))
        AcquireSRWLockExclusive(&read);
    if (!strcmp(mode, "address")) {
        /* Another wait lasts as long as it was told to. */
        began = GetTickCount();
        WaitOnAddress(&zero, &(LONG){0}, sizeof zero, 100);
        seen[2] = GetTickCount() - began >= 80;
    }
    seen[1] = 1;
    return TRUE;
}
// link: synchronization.lib
