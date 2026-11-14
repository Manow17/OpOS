/* A DLL without dependencies, for relative paths. Shipped as ldrrel.bin;
   ldrpaths.c copies it into a directory of its own. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
// ship-as: ldrrel.bin
#include "helper.h"

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    (void)reserved;
    if (reason == DLL_PROCESS_ATTACH || reason == DLL_PROCESS_DETACH) {
        say("  ldrrel: ");
        say(reason_name(reason));
        say("\n");
    }
    return TRUE;
}

__declspec(dllexport) int ldrrel_value(void)
{
    return 3;
}
