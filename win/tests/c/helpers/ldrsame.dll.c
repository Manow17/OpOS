/* A program's own version.dll, as a mod puts one beside a game: it answers
   one call itself and passes the other on to the system's version.dll,
   which it loads by its full path. Shipped as ldrsame.bin; ldrsame.c
   copies it into a directory of its own. */
// link: /NODEFAULTLIB /ENTRY:DllEntry kernel32.lib
// ship-as: ldrsame.bin
#include "helper.h"

#pragma comment(linker, "/export:GetFileVersionInfoSizeA=same_size")

typedef DWORD(WINAPI *Size)(const char *, DWORD *);

/* The system's version.dll, with one more reference. */
__declspec(dllexport) HMODULE same_system(void)
{
    char path[MAX_PATH];
    UINT n = GetSystemDirectoryA(path, MAX_PATH - 16);
    lstrcpyA(path + n, "\\version.dll");
    return LoadLibraryExA(path, NULL, LOAD_WITH_ALTERED_SEARCH_PATH);
}

__declspec(dllexport) DWORD WINAPI same_size(const char *file, DWORD *zero)
{
    static int depth;
    if (depth) {
        say("  the mod called itself\n");
        return 0;
    }
    depth++;
    HMODULE system = same_system();
    Size size = system ? (Size)GetProcAddress(system, "GetFileVersionInfoSizeA") : NULL;
    DWORD n = size ? size(file, zero) : 0;
    if (system)
        FreeLibrary(system);
    depth--;
    return n;
}

BOOL WINAPI DllEntry(HINSTANCE h, DWORD reason, LPVOID reserved)
{
    (void)h;
    (void)reserved;
    if (reason == DLL_PROCESS_ATTACH || reason == DLL_PROCESS_DETACH) {
        say("  the program's version.dll: ");
        say(reason_name(reason));
        say("\n");
    }
    return TRUE;
}
