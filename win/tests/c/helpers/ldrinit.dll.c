/* Loads ldrtls.dll from its own DllMain (so, when a program imports it,
   during process start-up). */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
#include "helper.h"

static HMODULE tls_dll;

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    if (reason == DLL_PROCESS_ATTACH) {
        say(reserved ? "  ldrinit: process attach (static), loading ldrtls.dll\n" : "  ldrinit: process attach (dynamic), loading ldrtls.dll\n");
        tls_dll = LoadLibraryA("ldrtls.dll");
        say(tls_dll ? "  ldrinit: ldrtls.dll loaded\n" : "  ldrinit: ldrtls.dll did not load\n");
    }
    return TRUE;
}

/* This thread's value of ldrtls.dll's TLS variable. */
__declspec(dllexport) int ldrinit_tls(void)
{
    int (*get)(void) = tls_dll ? (int (*)(void))GetProcAddress(tls_dll, "tls_get") : 0;
    return get ? get() : -2;
}
