/* Imports ldrdep.dll and a DLL that does not exist: it can never load. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib ldrdep.lib ldrnodll.lib
#include "helper.h"

__declspec(dllimport) int ldrdep_value(void);
__declspec(dllimport) int ldrabsent_value(void);

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    (void)reserved;
    say("  ldrbaddll: ");
    say(reason_name(reason));
    say("\n");
    return TRUE;
}

__declspec(dllexport) int ldrbaddll_value(void)
{
    return ldrdep_value() + ldrabsent_value();
}
