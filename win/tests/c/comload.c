/* ole32.dll loaded and freed by hand many times, with and without COM in
   use meanwhile: it takes a TLS slot, of which a process has 1088, and must
   give it back. (On Windows other DLLs keep it loaded.) */
#include <windows.h>
#include <stdio.h>

typedef HRESULT(WINAPI *initialize)(void *);
typedef void(WINAPI *uninitialize)(void);

static DWORD next_slot(void)
{
    DWORD slot = TlsAlloc();
    TlsFree(slot);
    return slot;
}

static void rounds(const char *what, int use)
{
    DWORD first = 0, last;
    int i, failed = 0;
    for (i = 0; i < 100; i++) {
        HMODULE dll = LoadLibraryA("ole32.dll");
        initialize in = (initialize)(void (*)(void))GetProcAddress(dll, "CoInitialize");
        uninitialize out = (uninitialize)(void (*)(void))GetProcAddress(dll, "CoUninitialize");
        if (!dll || !in || !out) {
            failed++;
            continue;
        }
        if (use) {
            failed += in(NULL) != S_OK;
            out();
        }
        FreeLibrary(dll);
        if (i == 0)
            first = next_slot();
    }
    last = next_slot();
    printf("%s: %d failed, TLS slots %s\n", what, failed, last < first + 50 ? "given back" : "used up");
}

int main(void)
{
    rounds("loaded and freed", 0);
    rounds("used too", 1);
    return 0;
}
