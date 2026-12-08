/* For tpool.c (FreeLibraryWhenCallbackReturns): its process detach takes
   100 ms, then sets the flag the program gave it, so that the program sees
   whether the library was unloaded all the way before the pool counted the
   callback as over. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
#include <windows.h>

static volatile LONG *flag;

__declspec(dllexport) void tpfree_watch(volatile LONG *f)
{
    flag = f;
}

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    (void)reserved;
    if (reason == DLL_PROCESS_DETACH && flag) {
        Sleep(100);
        *flag = 1;
    }
    return TRUE;
}
