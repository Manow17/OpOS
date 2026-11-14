/* LoadLibraryEx's flags and where the loader looks for a DLL: data files,
   DONT_RESOLVE_DLL_REFERENCES, LOAD_WITH_ALTERED_SEARCH_PATH, the
   LOAD_LIBRARY_SEARCH_* flags with AddDllDirectory, SetDllDirectory,
   relative paths, and SetDefaultDllDirectories. Uses the helpers of
   win/tests/c/helpers; each build works in a directory of its own
   (paths-<build>), next to the program. No paths are printed. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static char exe_dir[MAX_PATH]; /* with a trailing backslash */
static char work[MAX_PATH];    /* exe_dir + "paths-<build>" */

static void copy_file(const char *from, const char *to)
{
    HANDLE in = CreateFileA(from, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    HANDLE out = CreateFileA(to, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    static char buf[65536];
    DWORD n, w;
    while (in != INVALID_HANDLE_VALUE && out != INVALID_HANDLE_VALUE && ReadFile(in, buf, sizeof buf, &n, NULL) && n)
        WriteFile(out, buf, n, &w, NULL);
    if (in == INVALID_HANDLE_VALUE || out == INVALID_HANDLE_VALUE)
        printf("  cannot copy %s\n", from);
    CloseHandle(in);
    CloseHandle(out);
}

static HMODULE loadex(const char *what, const char *name, DWORD flags)
{
    SetLastError(0xDEAD);
    HMODULE h = LoadLibraryExA(name, NULL, flags);
    DWORD e = GetLastError();
    printf("  %s: %s, error %lu\n", what, h ? "loaded" : "NULL", e);
    return h;
}

static void loaded(const char *name)
{
    printf("  %s loaded: %s\n", name, GetModuleHandleA(name) ? "yes" : "no");
}

static void free_it(HMODULE h)
{
    if (h) {
        SetLastError(0xDEAD);
        BOOL ok = FreeLibrary(h);
        DWORD e = GetLastError();
        printf("  FreeLibrary: %d, error %lu\n", ok, e);
    }
}

static void path_of(HMODULE h, const char *tail)
{
    char p[MAX_PATH];
    DWORD n = GetModuleFileNameA(h, p, MAX_PATH);
    size_t t = strlen(tail);
    printf("  module path ends with %s: %d\n", tail, n >= t && _stricmp(p + n - t, tail) == 0);
}

static void data_files(void)
{
    printf("== LOAD_LIBRARY_AS_DATAFILE\n");
    HMODULE h = loadex("as a data file", "ldrdata.dll", LOAD_LIBRARY_AS_DATAFILE);
    if (h) {
        unsigned char *p = (unsigned char *)((ULONG_PTR)h & ~(ULONG_PTR)3);
        printf("  handle & 3: %d, starts with MZ: %d\n", (int)((ULONG_PTR)h & 3), p[0] == 'M' && p[1] == 'Z');
        loaded("ldrdata.dll");
        loaded("ldrdep.dll");
        SetLastError(0xDEAD);
        FARPROC f = GetProcAddress(h, "ldrdata_value");
        DWORD e = GetLastError();
        printf("  GetProcAddress: %s, error %lu\n", f ? "found" : "NULL", e);
        free_it(h);
    }
    printf("== LOAD_LIBRARY_AS_IMAGE_RESOURCE\n");
    h = loadex("as an image resource", "ldrdata.dll", LOAD_LIBRARY_AS_IMAGE_RESOURCE);
    if (h)
        printf("  handle & 3: %d\n", (int)((ULONG_PTR)h & 3));
    free_it(h);
    h = loadex("as a data file and an image resource", "ldrdata.dll", LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE);
    if (h)
        printf("  handle & 3: %d\n", (int)((ULONG_PTR)h & 3));
    free_it(h);
    h = loadex("as an exclusive data file", "ldrdata.dll", LOAD_LIBRARY_AS_DATAFILE_EXCLUSIVE);
    if (h)
        printf("  handle & 3: %d\n", (int)((ULONG_PTR)h & 3));
    free_it(h);
    loadex("a data file that is not there", "ldrnosuch.dll", LOAD_LIBRARY_AS_DATAFILE);
    printf("== a data file already loaded as a module\n");
    HMODULE m = loadex("normally", "ldrdep.dll", 0);
    h = loadex("as a data file", "ldrdep.dll", LOAD_LIBRARY_AS_DATAFILE);
    printf("  the same handle: %d\n", h == m);
    free_it(h);
    loaded("ldrdep.dll");
    free_it(m);
    loaded("ldrdep.dll");
}

static void dont_resolve(void)
{
    printf("== DONT_RESOLVE_DLL_REFERENCES\n");
    HMODULE h = loadex("not resolved", "ldrdata.dll", DONT_RESOLVE_DLL_REFERENCES);
    loaded("ldrdata.dll");
    loaded("ldrdep.dll");
    int (*f)(void) = h ? (int (*)(void))GetProcAddress(h, "ldrdata_value") : NULL;
    printf("  ldrdata_value: %d\n", f ? f() : -1);
    HMODULE again = loadex("then normally", "ldrdata.dll", 0);
    printf("  the same handle: %d\n", again == h);
    loaded("ldrdep.dll");
    free_it(again);
    free_it(h);
    loaded("ldrdata.dll");
}

static void bad_flags(void)
{
    printf("== flags that are refused\n");
    loadex("an unknown flag", "ldrdep.dll", 0x80000000);
    loadex("altered search path with a search flag", "ldrdep.dll", LOAD_WITH_ALTERED_SEARCH_PATH | LOAD_LIBRARY_SEARCH_SYSTEM32);
    loadex("DLL load dir with a name only", "ldrdep.dll", LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR);
    loaded("ldrdep.dll");
}

static void search_flags(void)
{
    char alt[MAX_PATH];
    snprintf(alt, sizeof alt, "%s\\ldralt.dll", work);
    printf("== a DLL whose dependency is only next to it\n");
    loadex("full path, no flags", alt, 0);
    loaded("ldraltdep.dll");
    HMODULE h = loadex("LOAD_WITH_ALTERED_SEARCH_PATH", alt, LOAD_WITH_ALTERED_SEARCH_PATH);
    free_it(h);
    h = loadex("LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR", alt, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR);
    free_it(h);
    h = loadex("DLL_LOAD_DIR | SYSTEM32", alt, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
    free_it(h);
    h = loadex("LOAD_LIBRARY_SEARCH_SYSTEM32 only", alt, LOAD_LIBRARY_SEARCH_SYSTEM32);
    free_it(h);

    printf("== application directory and System32\n");
    h = loadex("ldrdep.dll, APPLICATION_DIR", "ldrdep.dll", LOAD_LIBRARY_SEARCH_APPLICATION_DIR);
    free_it(h);
    h = loadex("ldrdep.dll, SYSTEM32", "ldrdep.dll", LOAD_LIBRARY_SEARCH_SYSTEM32);
    free_it(h);
    h = loadex("kernel32.dll, SYSTEM32", "kernel32.dll", LOAD_LIBRARY_SEARCH_SYSTEM32);
    printf("  kernel32's handle: %d\n", h == GetModuleHandleA("kernel32.dll"));
    free_it(h);

    printf("== AddDllDirectory\n");
    wchar_t wwork[MAX_PATH];
    MultiByteToWideChar(CP_ACP, 0, work, -1, wwork, MAX_PATH);
    SetLastError(0xDEAD);
    DLL_DIRECTORY_COOKIE c = AddDllDirectory(L"relative\\dir");
    DWORD e = GetLastError();
    printf("  AddDllDirectory(relative): %s, error %lu\n", c ? "added" : "NULL", e);
    SetLastError(0xDEAD);
    c = AddDllDirectory(wwork);
    e = GetLastError();
    printf("  AddDllDirectory: %s, error %lu\n", c ? "added" : "NULL", e);
    loadex("ldralt.dll, no flags", "ldralt.dll", 0);
    h = loadex("ldralt.dll, USER_DIRS", "ldralt.dll", LOAD_LIBRARY_SEARCH_USER_DIRS);
    free_it(h);
    h = loadex("ldralt.dll, DEFAULT_DIRS", "ldralt.dll", LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
    free_it(h);
    h = loadex("ldrdep.dll, USER_DIRS", "ldrdep.dll", LOAD_LIBRARY_SEARCH_USER_DIRS);
    free_it(h);
    SetLastError(0xDEAD);
    BOOL ok = RemoveDllDirectory(c);
    e = GetLastError();
    printf("  RemoveDllDirectory: %d, error %lu\n", ok, e);
    /* (USER_DIRS alone, with no directory left, made Windows's loader
       overflow its stack once in a while.) */
    loadex("ldralt.dll, USER_DIRS | SYSTEM32", "ldralt.dll", LOAD_LIBRARY_SEARCH_USER_DIRS | LOAD_LIBRARY_SEARCH_SYSTEM32);

    printf("== SetDllDirectory\n");
    SetLastError(0xDEAD);
    ok = SetDllDirectoryA(work);
    e = GetLastError();
    printf("  SetDllDirectory: %d, error %lu\n", ok, e);
    char got[MAX_PATH];
    DWORD n = GetDllDirectoryA(MAX_PATH, got);
    printf("  GetDllDirectoryA: %d more characters than given, the same text %d\n", (int)n - (int)strlen(work), strcmp(got, work) == 0);
    wchar_t wgot[MAX_PATH];
    n = GetDllDirectoryW(MAX_PATH, wgot);
    printf("  GetDllDirectoryW: %d more characters than given, the same text %d\n", (int)n - (int)wcslen(wwork), wcscmp(wgot, wwork) == 0);
    SetLastError(0xDEAD);
    n = GetDllDirectoryA(5, got);
    e = GetLastError();
    printf("  GetDllDirectoryA into 5 characters: %d more than given, error %lu\n", (int)n - (int)strlen(work), e);
    h = loadex("ldralt.dll", "ldralt.dll", 0);
    free_it(h);
    SetDllDirectoryA(NULL);
    n = GetDllDirectoryA(MAX_PATH, got);
    printf("  after SetDllDirectory(NULL): %lu\n", n);
    loadex("ldralt.dll", "ldralt.dll", 0);
}

static void relative_paths(void)
{
    char inner[MAX_PATH], name[MAX_PATH];
    snprintf(inner, sizeof inner, "%s\\inner", work);
    const char *sub = work + strlen(exe_dir); /* "paths-<build>" */
    printf("== relative paths\n");
    snprintf(name, sizeof name, "%s\\ldrrel.dll", sub);
    HMODULE h = loadex("dir\\ldrrel.dll from the program's directory", name, 0);
    path_of(h, "\\ldrrel.dll");
    printf("  found by name: %d\n", GetModuleHandleA("ldrrel.dll") == h);
    free_it(h);
    snprintf(name, sizeof name, "%s/ldrrel.dll", sub);
    h = loadex("dir/ldrrel.dll (a slash)", name, 0);
    free_it(h);
    SetCurrentDirectoryA(inner);
    snprintf(name, sizeof name, "%s\\ldrrel.dll", sub);
    h = loadex("dir\\ldrrel.dll from elsewhere", name, 0);
    free_it(h);
    h = loadex("..\\ldrrel.dll", "..\\ldrrel.dll", 0);
    free_it(h);
    loadex(".\\ldrrel.dll from elsewhere", ".\\ldrrel.dll", 0);
    SetCurrentDirectoryA(work);
    h = loadex(".\\ldrrel.dll", ".\\ldrrel.dll", 0);
    free_it(h);
    h = loadex("ldrrel.dll (the current directory)", "ldrrel.dll", 0);
    free_it(h);
    h = loadex("ldralt.dll (the current directory)", "ldralt.dll", 0);
    free_it(h);
    h = loadex("ldralt.dll, APPLICATION_DIR", "ldralt.dll", LOAD_LIBRARY_SEARCH_APPLICATION_DIR);
    free_it(h);
    SetCurrentDirectoryA(exe_dir);

    printf("== a system DLL by its full path\n");
    char k32[MAX_PATH];
    GetModuleFileNameA(GetModuleHandleA("kernel32.dll"), k32, MAX_PATH);
    h = loadex("kernel32.dll", k32, 0);
    printf("  kernel32's handle: %d\n", h == GetModuleHandleA("kernel32.dll"));
    free_it(h);

    printf("== SetDefaultDllDirectories\n");
    SetLastError(0xDEAD);
    BOOL ok = SetDefaultDllDirectories(0);
    DWORD e = GetLastError();
    printf("  SetDefaultDllDirectories(0): %d, error %lu\n", ok, e);
    SetLastError(0xDEAD);
    ok = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
    e = GetLastError();
    printf("  SetDefaultDllDirectories(DEFAULT_DIRS): %d, error %lu\n", ok, e);
    SetCurrentDirectoryA(work);
    loadex("ldrrel.dll (only in the current directory)", "ldrrel.dll", 0);
    h = loadex("ldrdep.dll (the program's directory)", "ldrdep.dll", 0);
    free_it(h);
    SetCurrentDirectoryA(exe_dir);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    DWORD n = GetModuleFileNameA(NULL, exe_dir, MAX_PATH);
    char *stem = exe_dir + n;
    while (stem > exe_dir && stem[-1] != '\\')
        stem--;
    /* "ldrpaths-<build>.exe" -> "paths-<build>" */
    char build[64];
    snprintf(build, sizeof build, "%s", strchr(stem, '-') ? strchr(stem, '-') + 1 : "x");
    if (strrchr(build, '.'))
        *strrchr(build, '.') = 0;
    *stem = 0;
    snprintf(work, sizeof work, "%spaths-%s", exe_dir, build);
    char inner[MAX_PATH], from[MAX_PATH], to[MAX_PATH];
    snprintf(inner, sizeof inner, "%s\\inner", work);
    CreateDirectoryA(work, NULL);
    CreateDirectoryA(inner, NULL);
    const char *files[][2] = {{"ldralt.bin", "ldralt.dll"}, {"ldraltdep.bin", "ldraltdep.dll"}, {"ldrrel.bin", "ldrrel.dll"}};
    for (int i = 0; i < 3; i++) {
        snprintf(from, sizeof from, "%s%s", exe_dir, files[i][0]);
        snprintf(to, sizeof to, "%s\\%s", work, files[i][1]);
        copy_file(from, to);
    }

    data_files();
    dont_resolve();
    bad_flags();
    search_flags();
    relative_paths();
    printf("== end\n");
    return 0;
}
