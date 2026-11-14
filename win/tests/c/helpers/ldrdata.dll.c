/* For LoadLibraryEx's flags: imports ldrdep.dll and says when DllMain
   runs. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib ldrdep.lib
#include "helper.h"

__declspec(dllimport) int ldrdep_value(void);

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    (void)reserved;
    if (reason == DLL_PROCESS_ATTACH || reason == DLL_PROCESS_DETACH) {
        say("  ldrdata: ");
        say(reason_name(reason));
        say("\n");
    }
    return TRUE;
}

/* Needs no import: callable even when imports were not resolved. */
__declspec(dllexport) int ldrdata_value(void)
{
    return 11;
}

__declspec(dllexport) int ldrdata_dep(void)
{
    return ldrdep_value();
}
