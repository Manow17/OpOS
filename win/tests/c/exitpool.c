/* A process ends while callbacks of the thread pool, of a timer queue and of
   a registered wait run: their threads are gone when the DLLs get
   DLL_PROCESS_DETACH, so waiting for the callbacks there (which many DLLs do
   to clean up) must not take for ever. exitpool.dll makes every such call. */
#include <windows.h>
#include <stdio.h>

int main(int argc, char **argv)
{
    char me[MAX_PATH], line[MAX_PATH + 8];
    STARTUPINFOA how = {sizeof how};
    PROCESS_INFORMATION p;
    DWORD code = 0;
    (void)argv;
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc > 1) {
        HMODULE dll = LoadLibraryA("exitpool.dll");
        void (*start)(void) = dll ? (void (*)(void))GetProcAddress(dll, "exitpool_start") : NULL;
        if (!start) {
            printf("  exitpool.dll not loaded\n");
            return 1;
        }
        start();
        printf("  every callback runs\n");
        ExitProcess(7);
    }
    GetModuleFileNameA(NULL, me, sizeof me);
    sprintf(line, "\"%s\" x", me);
    printf("a process that ends\n");
    if (!CreateProcessA(me, line, NULL, NULL, TRUE, 0, NULL, NULL, &how, &p)) {
        printf("cannot start: %lu\n", GetLastError());
        return 1;
    }
    if (WaitForSingleObject(p.hProcess, 10000) != WAIT_OBJECT_0) {
        printf("it hangs\n");
        TerminateProcess(p.hProcess, 1);
        WaitForSingleObject(p.hProcess, INFINITE);
    }
    GetExitCodeProcess(p.hProcess, &code);
    printf("its exit code: %lu\n", code);
    CloseHandle(p.hThread);
    CloseHandle(p.hProcess);
    return 0;
}
