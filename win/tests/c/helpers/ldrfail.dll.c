/* Refuses to initialise (DllMain returns FALSE), after its dependency
   ldrdep.dll was initialised. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib ldrdep.lib
#include "helper.h"

__declspec(dllimport) int ldrdep_value(void);

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    (void)reserved;
    say("  ldrfail: ");
    say(reason_name(reason));
    if (reason == DLL_PROCESS_ATTACH) {
        say_num(", ldrdep says ", ldrdep_value());
        return FALSE;
    }
    say("\n");
    return TRUE;
}

__declspec(dllexport) int ldrfail_value(void)
{
    return 1;
}
