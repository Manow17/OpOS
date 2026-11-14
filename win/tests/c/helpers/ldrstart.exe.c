/* Started by loader.c. Imports ldrinit.dll, which loads ldrtls.dll (static
   TLS) from its DllMain during start-up, and ldrfwd.dll's forwarder
   fwd_value, whose target ldrfwdt.dll nothing imports. */
// link: ldrinit.lib ldrfwd.lib
#include "helper.h"

__declspec(dllimport) int ldrinit_tls(void);
__declspec(dllimport) int fwd_value(void);

static DWORD WINAPI thread(LPVOID p)
{
    (void)p;
    say_num("  ldrstart: TLS on a new thread: ", ldrinit_tls());
    return 0;
}

int main(void)
{
    say("  ldrstart: main\n");
    say_num("  ldrstart: TLS on the main thread: ", ldrinit_tls());
    say_num("  ldrstart: fwd_value: ", fwd_value());
    HANDLE t = CreateThread(NULL, 0, thread, NULL, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    say("  ldrstart: end of main\n");
    return 3;
}
