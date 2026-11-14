/* A child's standard handles when CreateProcess is not given them
   (no STARTF_USESTDHANDLES): with bInheritHandles it gets the parent's.
   The program runs itself as the child, which reports what its standard
   handles are in its exit code: 256 * input + 16 * output + error, each a
   GetFileType value (0 unknown or invalid, 1 disk, 2 character, 3 pipe). */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static void run(const char *what, const char *args, BOOL inherit)
{
    char self[MAX_PATH], cmd[MAX_PATH + 64];
    GetModuleFileNameA(NULL, self, MAX_PATH);
    snprintf(cmd, sizeof cmd, "\"%s\" %s", self, args);
    STARTUPINFOA si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    PROCESS_INFORMATION pi;
    printf("== %s\n", what);
    if (!CreateProcessA(self, cmd, NULL, NULL, inherit, 0, NULL, NULL, &si, &pi)) {
        printf("  CreateProcess failed: %lu\n", GetLastError());
        return;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("  child's handles: input %lu, output %lu, error %lu\n", code >> 8, (code >> 4) & 15, code & 15);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
}

int main(int argc, char **argv)
{
    if (argc > 1 && strcmp(argv[1], "child") == 0) {
        HANDLE in = GetStdHandle(STD_INPUT_HANDLE);
        HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
        HANDLE err = GetStdHandle(STD_ERROR_HANDLE);
        if (argc > 2 && strcmp(argv[2], "write") == 0) {
            static const char m[] = "  child: this went to its standard output\r\n";
            DWORD n;
            WriteFile(out, m, sizeof m - 1, &n, NULL);
        }
        return (int)(GetFileType(in) * 256 + GetFileType(out) * 16 + GetFileType(err));
    }
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("this program: input %lu, output %lu, error %lu\n", GetFileType(GetStdHandle(STD_INPUT_HANDLE)), GetFileType(GetStdHandle(STD_OUTPUT_HANDLE)), GetFileType(GetStdHandle(STD_ERROR_HANDLE)));
    run("inherited handles, no STARTF_USESTDHANDLES", "child write", TRUE);
    run("no inherited handles, no STARTF_USESTDHANDLES", "child", FALSE);
    return 0;
}
