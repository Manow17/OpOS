/* A dependency of other helpers: says when it is attached and detached. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
#include "helper.h"

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    if (reason == DLL_PROCESS_ATTACH || reason == DLL_PROCESS_DETACH) {
        say("  ldrdep: ");
        say(reason_name(reason));
        say(reserved ? " (static)\n" : " (dynamic)\n");
    }
    return TRUE;
}

__declspec(dllexport) int ldrdep_value(void)
{
    return 42;
}
