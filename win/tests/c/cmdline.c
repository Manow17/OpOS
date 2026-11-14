/* GetCommandLineA converts the command line with the ANSI code page
   (1252): the program starts itself with characters that 1252 and Latin-1
   map differently, and the child prints the bytes it gets. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

int main(int argc, char **argv)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc > 1 && strcmp(argv[1], "child") == 0) {
        const char *a = strstr(GetCommandLineA(), " child");
        printf("GetCommandLineA after \"child\":");
        for (const unsigned char *p = (const unsigned char *)a + 6; a && *p; p++)
            printf(" %02x", *p);
        printf("\n");
        printf("argv:");
        for (int i = 2; i < argc; i++) {
            printf(" [");
            for (const unsigned char *p = (const unsigned char *)argv[i]; *p; p++)
                printf("%02x", *p);
            printf("]");
        }
        printf("\n");
        return 0;
    }
    wchar_t self[MAX_PATH], cmd[MAX_PATH + 64];
    GetModuleFileNameW(NULL, self, MAX_PATH);
    /* Euro sign, oe ligature, e acute, U+0080, U+0081, hiragana a, an emoji
       (a surrogate pair), then x. */
    static const wchar_t rest[] = L" child \x20ac \x0153 \x00e9 \x0080 \x0081 \x3042 \xd83d\xde00 x";
    wcscpy(cmd, L"\"");
    wcscat(cmd, self);
    wcscat(cmd, L"\"");
    wcscat(cmd, rest);
    STARTUPINFOW si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
    si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    PROCESS_INFORMATION pi;
    if (!CreateProcessW(self, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        printf("CreateProcess failed: %lu\n", GetLastError());
        return 1;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    return 0;
}
