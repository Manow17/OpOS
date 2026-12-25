/* A CONTEXT in one's own buffer: its room, its place, where its x87 and SSE
 * state are. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>

typedef BOOL (WINAPI *Initialize)(void *, DWORD, CONTEXT **, DWORD *);
typedef BOOL (WINAPI *GetMask)(CONTEXT *, DWORD64 *);
typedef BOOL (WINAPI *SetMask)(CONTEXT *, DWORD64);
typedef void *(WINAPI *Locate)(CONTEXT *, DWORD, DWORD *);
typedef DWORD64 (WINAPI *Enabled)(void);

int main(void)
{
    static char buffer[4096];
    HMODULE kernel = GetModuleHandleA("kernel32.dll");
    Initialize initialize = (Initialize)(void *)GetProcAddress(kernel, "InitializeContext");
    GetMask get = (GetMask)(void *)GetProcAddress(kernel, "GetXStateFeaturesMask");
    SetMask set = (SetMask)(void *)GetProcAddress(kernel, "SetXStateFeaturesMask");
    Locate locate = (Locate)(void *)GetProcAddress(kernel, "LocateXStateFeature");
    Enabled enabled = (Enabled)(void *)GetProcAddress(kernel, "GetEnabledXStateFeatures");
    CONTEXT *c = NULL;
    DWORD64 mask = 99;
    DWORD n = 0, e;
    char *at;
    BOOL ok;
    int i;
    printf("x87 and SSE are on %d\n", (enabled() & 3) == 3);
    SetLastError(0);
    ok = initialize(NULL, CONTEXT_FULL, NULL, &n);
    e = GetLastError();
    printf("asked for the size: %d, error %lu, %lu\n", ok, e, n);
    n = 100;
    ok = initialize(buffer, CONTEXT_FULL, &c, &n);
    e = GetLastError();
    printf("too short: %d, error %lu, %lu\n", ok, e, n);
    for (i = 0; i < 17; i += 8) {
        n = sizeof buffer - i;
        ok = initialize(buffer + i, CONTEXT_ALL, &c, &n);
        printf("at %d: %d, begins at %d, flags %lx, %lu\n", i, ok, (int)((char *)c - buffer), c->ContextFlags, n);
    }
    ok = get(c, &mask);
    printf("features %d, %llx\n", ok, mask);
    ok = set(c, 3);
    printf("set to these %d\n", ok);
    SetLastError(0);
    ok = set(c, 4);
    e = GetLastError();
    printf("set to AVX %d, error %lu\n", ok, e);
    for (i = 0; i < 3; i++) {
        n = 0;
        at = locate(c, i, &n);
        printf("feature %d: %d, %lu bytes\n", i, at ? (int)(at - (char *)c) : -1, n);
    }
    return 0;
}
