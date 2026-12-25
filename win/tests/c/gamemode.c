/* Game Mode as a program sees it (expandedresources.h, gamemode.dll): this
   one has no window and is no game. The calls, linked as games link them and
   found by name, bad pointers, the API set, and the user's switch.

   Two things differ from computer to computer and are not shown: how many
   processors a game would get for itself (Windows counts them for any
   program; none in OpOS), and whether the user has Game Mode on. */
// libs-msvc: kernel32 advapi32 windowsapp
// libs-mingw: advapi32 windowsapp
#include <windows.h>
#include <expandedresources.h>
#include <stdio.h>
#include <string.h>

typedef HRESULT(WINAPI *ask)(void *);

/* A call's 4 bytes at `offset` in a buffer whose other bytes must stay. */
static DWORD value(const char *name, ask f, int offset)
{
    unsigned char b[12];
    DWORD v;
    int i, others = 0;
    memset(b, 0xCC, sizeof b);
    HRESULT h = f(b + offset);
    memcpy(&v, b + offset, 4);
    for (i = 0; i < (int)sizeof b; i++)
        others += (i < offset || i >= offset + 4) && b[i] != 0xCC;
    printf("%s at offset %d: %08lx, other bytes written: %d\n", name, offset, (unsigned long)h, others);
    return v;
}

static void bad(const char *name, ask f, void *p)
{
#ifdef _MSC_VER /* (MinGW's C compiler has no __try.) */
    EXCEPTION_RECORD r = {0};
    __try {
        f(p);
        printf("%s returned\n", name);
    } __except (r = *GetExceptionInformation()->ExceptionRecord, EXCEPTION_EXECUTE_HANDLER) {
        printf("%s: exception %08lx", name, r.ExceptionCode);
        printf(", kind %d", (int)r.ExceptionInformation[0]);
        printf(", at the pointer: %d\n", r.ExceptionInformation[1] == (ULONG_PTR)p);
    }
#else
    (void)name, (void)f, (void)p;
#endif
}

static void calls(ask has, ask count)
{
    SYSTEM_INFO s;
    int offset;
    GetSystemInfo(&s);
    for (offset = 4; offset < 6; offset++) {
        printf("  a game: %lu\n", value("HasExpandedResources", has, offset));
        printf("  no more than there are: %d\n", value("GetExpandedResourceExclusiveCpuCount", count, offset) <= s.dwNumberOfProcessors);
    }
    bad("HasExpandedResources(NULL)", has, NULL);
    bad("GetExpandedResourceExclusiveCpuCount(NULL)", count, NULL);
    bad("HasExpandedResources(16)", has, (void *)16);
    bad("GetExpandedResourceExclusiveCpuCount(16)", count, (void *)16);
    printf("ReleaseExclusiveCpuSets: %08lx\n", (unsigned long)ReleaseExclusiveCpuSets());
    printf("and again: %08lx\n", (unsigned long)ReleaseExclusiveCpuSets());
}

/* As a game does, with every frame. */
static void often(void)
{
    int i, wrong = 0;
    for (i = 0; i < 1000; i++) {
        BOOL has = 5;
        wrong += HasExpandedResources(&has) != S_OK || has != FALSE;
    }
    printf("1000 times: %d wrong\n", wrong);
}

static DWORD WINAPI thread(void *unused)
{
    (void)unused;
    often();
    return 0;
}

static void library(const char *name)
{
    static const char *const names[] = {"HasExpandedResources", "GetExpandedResourceExclusiveCpuCount", "ReleaseExclusiveCpuSets", "hasexpandedresources"};
    char path[MAX_PATH] = "";
    int i;
    HMODULE m = LoadLibraryA(name);
    printf("%s: %s", name, m ? "loaded" : "not there");
    printf(", gamemode.dll itself: %d", m == GetModuleHandleA("gamemode.dll"));
    GetModuleFileNameA(m, path, sizeof path);
    const char *file = strrchr(path, '\\');
    printf(", file %s\n", file ? file + 1 : "?");
    if (!m)
        return;
    for (i = 0; i < 4; i++) {
        SetLastError(0);
        FARPROC p = GetProcAddress(m, names[i]);
        DWORD error = GetLastError();
        printf("  %s: %s, error %lu\n", names[i], p ? "found" : "none", error);
    }
    printf("  freed: %d\n", FreeLibrary(m));
}

/* Settings writes it. Missing means on. */
static void user_switch(void)
{
    DWORD on = 0, size = sizeof on, type = 0;
    LONG e = RegGetValueA(HKEY_CURRENT_USER, "Software\\Microsoft\\GameBar", "AutoGameModeEnabled", RRF_RT_ANY, &type, &on, &size);
    int good = e == ERROR_FILE_NOT_FOUND || (e == ERROR_SUCCESS && type == REG_DWORD && size == 4);
    printf("the switch is a DWORD or missing: %d\n", good);
}

int main(void)
{
    printf("gamemode.dll is here from the start: %d\n", GetModuleHandleA("gamemode.dll") != NULL);
    calls((ask)HasExpandedResources, (ask)GetExpandedResourceExclusiveCpuCount);
    often();
    HANDLE t = CreateThread(NULL, 0, thread, NULL, 0, NULL);
    printf("in another thread, ");
    fflush(stdout);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    library("gamemode.dll");
    library("GameMode");
    library("api-ms-win-gaming-expandedresources-l1-1-0.dll");
    library("api-ms-win-gaming-expandedresources-l1-1-0");
    user_switch();
    return 0;
}
