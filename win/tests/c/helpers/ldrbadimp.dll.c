/* Imports ldrdep.dll and a kernel32 function that does not exist: it can
   never load. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib ldrdep.lib ldrmiss.lib
#include "helper.h"

__declspec(dllimport) int ldrdep_value(void);
__declspec(dllimport) int WINAPI OposNoSuchFunction(void);

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    (void)reserved;
    say("  ldrbadimp: ");
    say(reason_name(reason));
    say("\n");
    return TRUE;
}

__declspec(dllexport) int ldrbadimp_value(void)
{
    return ldrdep_value() + OposNoSuchFunction();
}
