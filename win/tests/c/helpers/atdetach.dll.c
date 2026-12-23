/* Calls a function of the program when the process ends (DLL_PROCESS_DETACH):
   the other threads are gone by then, wherever they were. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
#include <windows.h>

static void (*call)(void);

__declspec(dllexport) void atdetach_call(void (*what)(void))
{
    call = what;
}

BOOL WINAPI DllEntry(HINSTANCE module, DWORD reason, LPVOID at_exit)
{
    (void)module;
    if (reason == DLL_PROCESS_DETACH && at_exit && call)
        call();
    return TRUE;
}
