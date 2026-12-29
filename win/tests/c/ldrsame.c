/* Two DLLs of one name: a program's own version.dll and the system's, which
   the own one loads by its full path (what a mod's dxgi.dll beside a game
   does). Both are loaded in either order, and either is freed first; each
   case runs in a process of its own. Uses helpers/ldrsame.dll.c; each build
   works in a directory of its own (same-<build>), next to the program. No
   paths are printed. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef DWORD(WINAPI *Size)(const char *, DWORD *);
typedef HMODULE (*System)(void);

static char program[MAX_PATH];
static char dir[MAX_PATH];         /* where the own version.dll is */
static char own_path[MAX_PATH];    /* the own version.dll */
static char system_path[MAX_PATH]; /* the system's */

static HMODULE own, sys;

static const char *which(HMODULE h)
{
    return !h ? "none" : h == own ? "the program's" : h == sys ? "the system's" : "another";
}

static void file_of(const char *what, HMODULE h, const char *path)
{
    char got[MAX_PATH] = "";
    GetModuleFileNameA(h, got, MAX_PATH);
    printf("  the file of %s is its own: %d\n", what, _stricmp(got, path) == 0);
}

static void size_of(const char *what, HMODULE h)
{
    DWORD zero = 1;
    Size size = (Size)GetProcAddress(h, "GetFileVersionInfoSizeA");
    DWORD n = size ? size(system_path, &zero) : 0;
    printf("  %s finds a version: %d\n", what, n != 0);
}

static void names(void)
{
    printf("  by its bare name: %s\n", which(GetModuleHandleA("version.dll")));
    printf("  by the program's full path: %s\n", which(GetModuleHandleA(own_path)));
    printf("  by the system's full path: %s\n", which(GetModuleHandleA(system_path)));
}

static void load_own(void)
{
    /* By its bare name, from the DLL directory, which comes before the
       system's; with the system's loaded already, by its full path. */
    own = LoadLibraryA(sys ? own_path : "version.dll");
    printf("  the program's: %s\n", own ? "loaded" : "NULL");
}

static void one_case(const char *order, const char *freed)
{
    SetDllDirectoryA(dir);
    if (strcmp(order, "own") == 0) {
        load_own();
        names();
        size_of("the program's, before the system's is loaded,", own);
        System load = (System)GetProcAddress(own, "same_system");
        sys = load ? load() : NULL;
        printf("  the system's: %s\n", sys ? "loaded" : "NULL");
    } else {
        sys = LoadLibraryA(system_path);
        printf("  the system's: %s\n", sys ? "loaded" : "NULL");
        names();
        load_own();
    }
    printf("  two DLLs: %d\n", own && sys && own != sys);
    if (!own || !sys || own == sys)
        return;
    names();
    file_of("the program's", own, own_path);
    file_of("the system's", sys, system_path);
    size_of("the program's", own);
    size_of("the system's", sys);
    if (strcmp(freed, "own") == 0) {
        printf("  FreeLibrary(the program's): %d\n", FreeLibrary(own));
        own = NULL;
        names();
        file_of("the system's", sys, system_path);
        size_of("the system's", sys);
    } else {
        printf("  FreeLibrary(the system's): %d\n", FreeLibrary(sys));
        printf("  by the program's full path: %s\n", which(GetModuleHandleA(own_path)));
        file_of("the program's", own, own_path);
        size_of("the program's", own);
    }
}

static void run_case(const char *order, const char *freed)
{
    printf("== %s first, %s freed\n", strcmp(order, "own") ? "the system's" : "the program's", strcmp(freed, "own") ? "the system's" : "the program's");
    char line[2 * MAX_PATH];
    snprintf(line, sizeof line, "\"%s\" %s %s", program, order, freed);
    STARTUPINFOA si = {sizeof si};
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
    si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(program, line, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        printf("  cannot start: error %lu\n", GetLastError());
        return;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 0;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("  exit code %lx\n", code);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
}

int main(int argc, char **argv)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    GetModuleFileNameA(NULL, program, MAX_PATH);
    snprintf(dir, sizeof dir, "%s", program);
    char *stem = strrchr(dir, '\\') + 1;
    /* "ldrsame-<build>.exe" -> "same-<build>" */
    char build[64];
    snprintf(build, sizeof build, "%s", strchr(stem, '-') ? strchr(stem, '-') + 1 : "x");
    if (strrchr(build, '.'))
        *strrchr(build, '.') = 0;
    *stem = 0;
    char helper[MAX_PATH];
    snprintf(helper, sizeof helper, "%sldrsame.bin", dir);
    snprintf(stem, sizeof dir - (size_t)(stem - dir), "same-%s", build);
    snprintf(own_path, sizeof own_path, "%s\\version.dll", dir);
    GetSystemDirectoryA(system_path, MAX_PATH - 16);
    strcat(system_path, "\\version.dll");
    if (argc == 3) {
        one_case(argv[1], argv[2]);
        return 0;
    }
    CreateDirectoryA(dir, NULL);
    if (!CopyFileA(helper, own_path, FALSE))
        printf("cannot copy the helper: error %lu\n", GetLastError());
    run_case("own", "own");
    run_case("own", "system");
    run_case("system", "own");
    run_case("system", "system");
    printf("== end\n");
    return 0;
}
