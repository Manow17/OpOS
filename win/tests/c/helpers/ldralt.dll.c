/* Imports ldraltdep.dll, which lives only in the directory ldrpaths.c
   copies them both to: loads only when that directory is searched. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib ldraltdep.lib
// ship-as: ldralt.bin
#include "helper.h"

__declspec(dllimport) int ldraltdep_value(void);

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    (void)reserved;
    if (reason == DLL_PROCESS_ATTACH || reason == DLL_PROCESS_DETACH) {
        say("  ldralt: ");
        say(reason_name(reason));
        say("\n");
    }
    return TRUE;
}

__declspec(dllexport) int ldralt_value(void)
{
    return ldraltdep_value() + 1;
}
