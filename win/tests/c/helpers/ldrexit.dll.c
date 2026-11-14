/* Watches a thread that spins in ldrexit_spin: at DLL_PROCESS_DETACH (the
   program's ExitProcess) it says whether that thread still runs. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
#include "helper.h"

static volatile LONG64 counter;
static HANDLE watched;

__declspec(dllexport) DWORD WINAPI ldrexit_spin(LPVOID p)
{
    (void)p;
    for (;;)
        counter++;
}

__declspec(dllexport) void ldrexit_watch(HANDLE thread)
{
    watched = thread;
}

/* Spins until the counter moves (the thread runs). */
__declspec(dllexport) void ldrexit_wait_running(void)
{
    LONG64 c = counter;
    while (counter == c)
        Sleep(1);
}

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    if (reason == DLL_PROCESS_DETACH && watched) {
        say(reserved ? "  ldrexit: process detach (process exit)\n" : "  ldrexit: process detach (FreeLibrary)\n");
        LONG64 before = counter;
        Sleep(50);
        say(counter == before ? "  ldrexit: the other thread has stopped\n" : "  ldrexit: the other thread still runs\n");
        say(WaitForSingleObject(watched, 0) == WAIT_OBJECT_0 ? "  ldrexit: it is signaled\n" : "  ldrexit: it is not signaled\n");
        DWORD code = 0;
        GetExitCodeThread(watched, &code);
        say_num("  ldrexit: its exit code: ", code);
    }
    return TRUE;
}
