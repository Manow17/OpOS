/* A process ends while its other threads allocate, free and wait for the
   heap: ExitProcess ends them wherever they are, and must not wait for a
   lock that one of them held. The program starts itself many times. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

#define THREADS 3
#define AT_ONCE 4
#define ROUNDS 25

static DWORD WINAPI hammer(void *unused)
{
    HANDLE heap = GetProcessHeap();
    (void)unused;
    for (;;)
        HeapFree(heap, 0, HeapAlloc(heap, 0, 64));
}

int main(int argc, char **argv)
{
    char me[MAX_PATH], line[MAX_PATH + 8];
    int i, k, ended = 0, stuck = 0;
    (void)argv;
    if (argc > 1) {
        for (i = 0; i < THREADS; i++)
            CloseHandle(CreateThread(NULL, 0, hammer, NULL, 0, NULL));
        Sleep(5);
        return 7;
    }
    GetModuleFileNameA(NULL, me, sizeof me);
    sprintf(line, "\"%s\" x", me);
    for (k = 0; k < ROUNDS && !stuck; k++) {
        PROCESS_INFORMATION p[AT_ONCE];
        for (i = 0; i < AT_ONCE; i++) {
            STARTUPINFOA how = {sizeof how};
            if (!CreateProcessA(me, line, NULL, NULL, FALSE, 0, NULL, NULL, &how, &p[i])) {
                printf("cannot start: %lu\n", GetLastError());
                return 1;
            }
        }
        for (i = 0; i < AT_ONCE; i++) {
            DWORD code = 0;
            if (WaitForSingleObject(p[i].hProcess, 20000) != WAIT_OBJECT_0) {
                stuck++;
                TerminateProcess(p[i].hProcess, 1);
            }
            GetExitCodeProcess(p[i].hProcess, &code);
            ended += code == 7;
            CloseHandle(p[i].hThread);
            CloseHandle(p[i].hProcess);
        }
    }
    printf("%d ended, %d stuck\n", ended, stuck);
    return stuck;
}
