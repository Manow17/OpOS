/* The target of ldrfwd.dll's forwarders; nothing imports it directly. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
#include "helper.h"

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    if (reason == DLL_PROCESS_ATTACH || reason == DLL_PROCESS_DETACH) {
        say("  ldrfwdt: ");
        say(reason_name(reason));
        say(reserved ? " (static)\n" : " (dynamic)\n");
    }
    return TRUE;
}

__declspec(dllexport) int target_value(void)
{
    return 7;
}

__declspec(dllexport) int target_other(void)
{
    return 8;
}
