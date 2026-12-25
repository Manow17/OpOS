/* The file that memory shows: of the program's image, of a mapped file, of
 * memory that is no file's, and what a short buffer gets. */
#define _WIN32_WINNT 0x0A00
#define PSAPI_VERSION 2
#include <windows.h>
#include <psapi.h>
#include <stdio.h>
#include <string.h>

/* The name without its volume's number and its folder. */
static void name_at(const char *what, HANDLE process, const void *at)
{
    static const WCHAR volume[] = L"\\Device\\HarddiskVolume";
    WCHAR wide[600];
    char narrow[600];
    DWORD e, n, m;
    SetLastError(0);
    n = GetMappedFileNameW(process, (void *)at, wide, 600);
    e = GetLastError();
    if (!n) {
        printf("%s: error %lu\n", what, e);
        return;
    }
    m = GetMappedFileNameA(process, (void *)at, narrow, 600);
    printf("%s: length right %d, bytes %d, on a volume %d, a program %d\n", what, n == wcslen(wide), m == n,
        !wcsncmp(wide, volume, sizeof volume / 2 - 1), !_stricmp(narrow + m - 4, ".exe"));
}

int main(void)
{
    char self[MAX_PATH], narrow[8];
    WCHAR wide[8];
    HANDLE file, map, memory;
    void *view, *shared, *own;
    DWORD e, n;
    int size;
    GetModuleFileNameA(NULL, self, MAX_PATH);
    file = CreateFileA(self, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    map = CreateFileMappingA(file, NULL, PAGE_READONLY, 0, 0, NULL);
    view = MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0);
    memory = CreateFileMappingA(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 4096, NULL);
    shared = MapViewOfFile(memory, FILE_MAP_READ, 0, 0, 0);
    own = VirtualAlloc(NULL, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    name_at("the image", GetCurrentProcess(), GetModuleHandleA(NULL));
    name_at("a view", GetCurrentProcess(), view);
    CloseHandle(map);
    CloseHandle(file);
    name_at("a view of a closed file", GetCurrentProcess(), view);
    name_at("shared memory", GetCurrentProcess(), shared);
    name_at("own memory", GetCurrentProcess(), own);
    name_at("the stack", GetCurrentProcess(), &size);
    name_at("nothing", GetCurrentProcess(), NULL);
    name_at("no process", (HANDLE)(ULONG_PTR)0x12340, view);
    for (size = 0; size < 7; size += 3) {
        SetLastError(0);
        wide[0] = 0;
        n = GetMappedFileNameW(GetCurrentProcess(), view, wide, size);
        e = GetLastError();
        printf("room for %d: %lu, error %lu, [%ls]\n", size, n, e, wide);
        SetLastError(0);
        narrow[0] = 0;
        n = GetMappedFileNameA(GetCurrentProcess(), view, narrow, size);
        e = GetLastError();
        printf("in bytes: %lu, error %lu, [%s]\n", n, e, narrow);
    }
    return 0;
}
