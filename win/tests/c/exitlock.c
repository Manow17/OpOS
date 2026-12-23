/* A DLL's process detach wants a lock that a thread held when ExitProcess
   ended it. Nobody will let go of it: the process ends there and then, with
   the code it was ending with, not later and not never. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>

int main(int argc, char **argv)
{
    static const char *const modes[] = {"nothing", "try", "section", "exclusive", "shared", "readers", "address"};
    SECURITY_ATTRIBUTES inherit = {sizeof inherit, NULL, TRUE};
    char me[MAX_PATH], line[MAX_PATH + 48];
    HANDLE memory;
    LONG *seen;
    int i;
    if (argc > 2) {
        HMODULE dll = LoadLibraryA("exitheld.dll");
        void (*hold)(const char *, LONG *) = (void (*)(const char *, LONG *))GetProcAddress(dll, "hold");
        if (!hold)
            return 1;
        hold(argv[1], MapViewOfFile((HANDLE)(size_t)_strtoui64(argv[2], NULL, 16), FILE_MAP_WRITE, 0, 0, 0));
        ExitProcess(7);
    }
    memory = CreateFileMappingA(INVALID_HANDLE_VALUE, &inherit, PAGE_READWRITE, 0, 4096, NULL);
    seen = MapViewOfFile(memory, FILE_MAP_WRITE, 0, 0, 0);
    GetModuleFileNameA(NULL, me, sizeof me);
    for (i = 0; i < (int)(sizeof modes / sizeof *modes); i++) {
        STARTUPINFOA how = {sizeof how};
        PROCESS_INFORMATION p;
        DWORD code = 0, w;
        seen[0] = seen[1] = seen[2] = 0;
        sprintf(line, "\"%s\" %s %llx", me, modes[i], (unsigned long long)(size_t)memory);
        if (!CreateProcessA(me, line, NULL, NULL, TRUE, 0, NULL, NULL, &how, &p)) {
            printf("cannot start: %lu\n", GetLastError());
            return 1;
        }
        w = WaitForSingleObject(p.hProcess, 10000);
        if (w != WAIT_OBJECT_0)
            TerminateProcess(p.hProcess, 99);
        WaitForSingleObject(p.hProcess, 10000);
        GetExitCodeProcess(p.hProcess, &code);
        printf("%s: %s with %lu, detach begun %ld, done %ld, result %ld\n", modes[i], w == WAIT_OBJECT_0 ? "ended" : "stuck", code, seen[0], seen[1], seen[2]);
        CloseHandle(p.hThread);
        CloseHandle(p.hProcess);
    }
    return 0;
}
