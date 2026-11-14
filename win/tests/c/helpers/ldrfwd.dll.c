/* Forwards two exports to ldrfwdt.dll (one by name, one by ordinal) and
   does not import it. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
#include "helper.h"

#pragma comment(linker, "/export:fwd_value=ldrfwdt.target_value")
#pragma comment(linker, "/export:fwd_other=ldrfwdt.#2")

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    if (reason == DLL_PROCESS_ATTACH || reason == DLL_PROCESS_DETACH) {
        say("  ldrfwd: ");
        say(reason_name(reason));
        say(reserved ? " (static)\n" : " (dynamic)\n");
    }
    return TRUE;
}

__declspec(dllexport) int ldrfwd_own(void)
{
    return 5;
}
