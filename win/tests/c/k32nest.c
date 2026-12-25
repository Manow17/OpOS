/* Jobs in jobs: a process put into one empty job after another, whose
   handles are closed at once, until the nesting is refused; and that the
   process ends well inside all of them. (How many it takes depends on the
   jobs the test itself was started in.) */
#include <windows.h>
#include <stdio.h>

int main(void)
{
    DWORD e = 0;
    BOOL in = FALSE;
    int n;
    for (n = 0; n < 5000; n++) {
        HANDLE j = CreateJobObjectW(NULL, NULL);
        BOOL ok = AssignProcessToJobObject(j, GetCurrentProcess());
        if (!ok)
            e = GetLastError();
        CloseHandle(j);
        if (!ok)
            break;
    }
    printf("deep enough %d, at most a hundred %d, error %lu\n", n > 80, n <= 100, e);
    printf("in a job %d", IsProcessInJob(GetCurrentProcess(), NULL, &in));
    printf(" %d\n", in);
    return 0;
}
