/* Keeps every processor busy while others play (xtask/src/sound/long.rs):
   for each one a thread of ordinary priority and one of the highest an
   ordinary program can ask for, 15, which never wait.

     hogs 25     for 25 seconds

   Says "hogs: running" when all of them have been let go, and "hogs: done"
   when they have ended, with how many of the high ones never ran. */
// opos only: it takes the whole PC
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

#define MOST 64

static volatile LONG stop;
/* Each has a cache line of its own. */
static struct { volatile unsigned long long rounds, unused[7]; } worked[MOST];

static DWORD WINAPI hog(void *which)
{
    while (!stop)
        worked[(ULONG_PTR)which].rounds++;
    return 0;
}

static int fail(const char *what)
{
    printf("hogs: FAILED %s: error %lu\n", what, GetLastError());
    return 1;
}

int main(int argc, char **argv)
{
    HANDLE threads[MOST];
    SYSTEM_INFO si;
    int seconds = argc > 1 ? atoi(argv[1]) : 0;
    int i, n, never = 0;
    if (seconds < 1) {
        printf("usage: hogs seconds\n");
        return 1;
    }
    /* This thread has it too, or it would not see the end. */
    if (!SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL))
        return fail("SetThreadPriority");
    GetSystemInfo(&si);
    n = si.dwNumberOfProcessors < MOST / 2 ? (int)si.dwNumberOfProcessors : MOST / 2;
    for (i = 0; i < 2 * n; i++) {
        threads[i] = CreateThread(NULL, 0, hog, (void *)(ULONG_PTR)i, CREATE_SUSPENDED, NULL);
        if (threads[i] == NULL || !SetThreadPriority(threads[i], i < n ? THREAD_PRIORITY_NORMAL : THREAD_PRIORITY_TIME_CRITICAL))
            return fail("making a thread");
    }
    for (i = 0; i < 2 * n; i++)
        ResumeThread(threads[i]);
    printf("hogs: running, %d and %d threads for %d s\n", n, n, seconds);
    fflush(stdout);
    Sleep((DWORD)seconds * 1000);
    stop = 1;
    WaitForMultipleObjects((DWORD)(2 * n), threads, TRUE, INFINITE);
    for (i = n; i < 2 * n; i++)
        never += worked[i].rounds == 0;
    printf("hogs: done, never_ran=%d\n", never);
    return 0;
}
