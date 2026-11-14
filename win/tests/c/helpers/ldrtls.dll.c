/* Static TLS (__declspec(thread), with the C runtime's TLS directory) and
   a TLS callback; says when the callback and DllMain run. */
#include "helper.h"

__declspec(thread) int tls_value = 1234;
__declspec(thread) char tls_zeroed[5000];

static void NTAPI callback(PVOID h, DWORD reason, PVOID reserved)
{
    (void)h;
    (void)reserved;
    say("  ldrtls: TLS callback, ");
    say(reason_name(reason));
    say("\n");
}

#pragma comment(linker, "/INCLUDE:_tls_used")
#pragma comment(linker, "/INCLUDE:ldrtls_callback")
#pragma const_seg(".CRT$XLB")
const PIMAGE_TLS_CALLBACK ldrtls_callback = callback;
#pragma const_seg()

BOOL WINAPI DllMain(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    say("  ldrtls: DllMain, ");
    say(reason_name(reason));
    say(reserved && reason == DLL_PROCESS_ATTACH ? " (static)\n" : "\n");
    return TRUE;
}

/* The thread's value, or -1 if its zero-filled part is not zero. */
__declspec(dllexport) int tls_get(void)
{
    for (int i = 0; i < (int)sizeof tls_zeroed; i += 499)
        if (tls_zeroed[i])
            return -1;
    return tls_value;
}

__declspec(dllexport) void tls_set(int v)
{
    tls_value = v;
    tls_zeroed[4999] = 1;
}

__declspec(dllexport) void tls_clear_mark(void)
{
    tls_zeroed[4999] = 0;
}
