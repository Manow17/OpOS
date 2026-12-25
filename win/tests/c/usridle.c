/* WaitForInputIdle: a program that starts another waits until that one
   waits for its first message, as launchers do. The program starts itself;
   its windows are message-only ones. */
// libs: user32
// subsystem: windows
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int child(const char *how)
{
    MSG m;
    Sleep(300);
    if (!strcmp(how, "ends"))
        return 3;
    CreateWindowExA(0, "STATIC", "", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
    SetTimer(NULL, 0, 300, NULL);
    GetMessageA(&m, NULL, 0, 0);
    return 4;
}

static void start(const char *how)
{
    char exe[MAX_PATH], cmd[MAX_PATH + 32];
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    DWORD t = GetTickCount(), r, code;
    GetModuleFileNameA(NULL, exe, MAX_PATH);
    sprintf(cmd, "\"%s\" %s", exe, how);
    if (!CreateProcessA(exe, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
        printf("%s: error %lu\n", how, GetLastError());
        return;
    }
    r = WaitForInputIdle(pi.hProcess, 0);
    printf("%s: at once %ld", how, (long)r);
    r = WaitForInputIdle(pi.hProcess, 20000);
    printf(", waited %ld, long enough %d", (long)r, GetTickCount() - t >= 250);
    WaitForSingleObject(pi.hProcess, INFINITE);
    GetExitCodeProcess(pi.hProcess, &code);
    printf(", ended with %lu", code);
    SetLastError(77);
    r = WaitForInputIdle(pi.hProcess, 100);
    printf(", afterwards %ld, error %lu\n", (long)r, GetLastError());
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
}

int WINAPI WinMain(HINSTANCE me, HINSTANCE before, char *args, int show)
{
    if (__argc > 1)
        return child(__argv[1]);
    start("idles");
    start("ends");
    return 0;
}
