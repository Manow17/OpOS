/* ldralt.dll's dependency. Shipped as ldraltdep.bin, so that the loader
   finds it only where ldrpaths.c copies it. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
// ship-as: ldraltdep.bin
#include "helper.h"

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    (void)reserved;
    if (reason == DLL_PROCESS_ATTACH || reason == DLL_PROCESS_DETACH) {
        say("  ldraltdep: ");
        say(reason_name(reason));
        say("\n");
    }
    return TRUE;
}

__declspec(dllexport) int ldraltdep_value(void)
{
    return 21;
}
