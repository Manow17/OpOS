/* A process ends while its other threads allocate, free and wait for the
   heap, or all print to one stream: ExitProcess ends them wherever they are,
   and neither it nor the C runtime's process detach, which writes what the
   streams still hold, may wait for a lock that one of them held. The program
   starts itself many times. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

#define THREADS 3
#define AT_ONCE 4

static DWORD WINAPI hammer(void *unused)
{
    HANDLE heap = GetProcessHeap();
    (void)unused;
    for (;;)
        HeapFree(heap, 0, HeapAlloc(heap, 0, 64));
}

static DWORD WINAPI print(void *unused)
{
    (void)unused;
    for (;;)
        printf("%d", 1);
}

/* Starts the program `rounds` times AT_ONCE with the argument `mode`, its
   output going to `out`; returns how many did not end. */
static int run(const char *mode, int rounds, HANDLE out)
{
    char me[MAX_PATH], line[MAX_PATH + 16];
    int i, k, ended = 0, stuck = 0;
    GetModuleFileNameA(NULL, me, sizeof me);
    sprintf(line, "\"%s\" %s", me, mode);
    for (k = 0; k < rounds && !stuck; k++) {
        PROCESS_INFORMATION p[AT_ONCE];
        for (i = 0; i < AT_ONCE; i++) {
            STARTUPINFOA how = {sizeof how};
            how.dwFlags = STARTF_USESTDHANDLES;
            how.hStdOutput = how.hStdError = out;
            if (!CreateProcessA(me, line, NULL, NULL, TRUE, 0, NULL, NULL, &how, &p[i])) {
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
    printf("%s: %d ended, %d stuck\n", mode, ended, stuck);
    return stuck;
}

int main(int argc, char **argv)
{
    if (argc > 1) {
        int prints = argv[1][0] == 'p', i;
        for (i = 0; i < THREADS; i++)
            CloseHandle(CreateThread(NULL, 0, prints ? print : hammer, NULL, 0, NULL));
        Sleep(5);
        /* Not by way of `exit`, which writes the streams while the threads
           still run and would wait for its turn among them. */
        if (prints)
            ExitProcess(7);
        return 7;
    }
    SECURITY_ATTRIBUTES inherit = {sizeof inherit, NULL, TRUE};
    HANDLE nul = CreateFileA("NUL", GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, &inherit, OPEN_EXISTING, 0, NULL);
    int stuck = run("heap", 25, nul);
    stuck += run("print", 5, nul);
    CloseHandle(nul);
    return stuck;
}
