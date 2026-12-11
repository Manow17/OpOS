/* _get_narrow_winmain_command_line and _get_wide_winmain_command_line:
   the command line a WinMain gets (the start-up code of MSVC's /MD GUI
   programs asks the UCRT for it). The program starts itself with command
   lines that end the program's name in different ways, and the child
   prints what is left. */
// toolchains: md mingw-ucrt
#include <windows.h>
#include <stdio.h>
#include <string.h>

char *__cdecl _get_narrow_winmain_command_line(void);
wchar_t *__cdecl _get_wide_winmain_command_line(void);

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    if (GetEnvironmentVariableA("WMCMDLINE_CHILD", NULL, 0)) {
        const char *a = _get_narrow_winmain_command_line();
        const wchar_t *w = _get_wide_winmain_command_line();
        printf("[");
        for (const unsigned char *p = (const unsigned char *)a; *p; p++)
            printf(*p < 32 || *p > 126 ? "\\x%02x" : "%c", *p);
        printf("] wide [");
        for (const wchar_t *p = w; *p; p++)
            printf(*p < 32 || *p > 126 ? "\\u%04x" : "%c", *p);
        printf("] the same pointer again: %d\n", a == _get_narrow_winmain_command_line());
        return 0;
    }
    char self[MAX_PATH];
    GetModuleFileNameA(NULL, self, MAX_PATH);
    static const char *const lines[] = {
        "prog.exe   a b ",
        "\"prog.exe\"  x",
        "\"prog.exe\"x y",
        "pr\"og e\"xe q",
        "prog.exe\ttab",
        "prog.exe",
        "\"prog.exe",
        "prog.exe\x01 ctl",
        " prog.exe lead",
        "prog.exe\t \t mix\t",
        "prog.exe \x01x",
        "\"C:\\a b\\prog.exe\" \"quoted arg\" \xe9",
    };
    SetEnvironmentVariableA("WMCMDLINE_CHILD", "1");
    for (int i = 0; i < (int)(sizeof lines / sizeof *lines); i++) {
        char cmd[200];
        strcpy(cmd, lines[i]);
        STARTUPINFOA si;
        memset(&si, 0, sizeof si);
        si.cb = sizeof si;
        si.dwFlags = STARTF_USESTDHANDLES;
        si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
        si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
        PROCESS_INFORMATION pi;
        printf("%2d: ", i);
        if (!CreateProcessA(self, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
            printf("CreateProcess failed: %lu\n", GetLastError());
            return 1;
        }
        WaitForSingleObject(pi.hProcess, INFINITE);
        CloseHandle(pi.hProcess);
        CloseHandle(pi.hThread);
    }
    return 0;
}
