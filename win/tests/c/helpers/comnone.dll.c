/* Registered as a COM server, but it has no DllGetClassObject. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
#include "helper.h"

BOOL WINAPI DllEntry(HINSTANCE module, DWORD reason, LPVOID reserved)
{
    (void)module;
    (void)reserved;
    if (reason == DLL_PROCESS_ATTACH || reason == DLL_PROCESS_DETACH) {
        say("  none: ");
        say(reason_name(reason));
        say("\n");
    }
    return TRUE;
}
