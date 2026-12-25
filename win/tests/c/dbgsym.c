/* Symbols: a session's life, which export an address is in, names,
 * modules, C++ names as they were written. */
// libs: dbghelp
#include <windows.h>
#include <dbghelp.h>
#include <stdio.h>
#include <string.h>

#define EXPORT __declspec(dllexport)

EXPORT int first_export(int x);
EXPORT int second_export(int x);
EXPORT int third_export(int x);

static volatile int sink;

int first_export(int x)
{
    sink = x;
    return x * 3 + sink;
}

int second_export(int x)
{
    sink = x + 1;
    return x * 5 - sink;
}

int third_export(int x)
{
    sink = x + 2;
    return x / 7 + sink;
}

static union {
    SYMBOL_INFO info;
    char room[sizeof(SYMBOL_INFO) + 200];
} symbol;

static void look(const char *what, HANDLE process, DWORD64 address)
{
    DWORD64 beyond = 77;
    BOOL ok;
    DWORD e;
    memset(&symbol, 0, sizeof symbol);
    symbol.info.SizeOfStruct = sizeof(SYMBOL_INFO);
    symbol.info.MaxNameLen = 200;
    SetLastError(0);
    ok = SymFromAddr(process, address, &beyond, &symbol.info);
    e = GetLastError();
    printf("%s: %d", what, ok);
    if (ok) {
        printf(" %s and %lu, flags %lx, tag %lu\n", symbol.info.Name, (unsigned long)beyond, symbol.info.Flags, symbol.info.Tag);
    } else {
        printf(" error %lu\n", e);
    }
}

static BOOL CALLBACK count_module(PCSTR name, DWORD64 base, PVOID context)
{
    int *seen = context;
    (void)base;
    seen[0]++;
    if (_stricmp(name, "ntdll") == 0) {
        seen[1]++;
    }
    return TRUE;
}

static BOOL CALLBACK count_loaded(PCSTR name, DWORD64 base, ULONG size, PVOID context)
{
    int *seen = context;
    (void)base;
    seen[0]++;
    seen[1] += strrchr(name, '\\') != NULL && size != 0;
    return TRUE;
}

static BOOL CALLBACK list(PSYMBOL_INFO s, ULONG size, PVOID context)
{
    (void)size;
    ++*(int *)context;
    printf("  %s %d\n", s->Name, s->NameLen == strlen(s->Name));
    return *(int *)context < 2;
}

static void names(void)
{
    static const char *const DECORATED[] = {"?f@N@@YAHH@Z", "main", "?get@C@@QEBAHXZ", "??0C@@QEAA@XZ", "??1C@N@@UEAA@XZ", "?x@@3HA",
                                            "??4C@@QEAAAEAV0@AEBV0@@Z", "??2@YAPEAX_K@Z", "?a@?A0x12345678@@YAXXZ", "_foo@4", ".?AVC@@"};
    int i;
    char text[200];
    WCHAR wide[200];
    DWORD n;
    for (i = 0; i < (int)(sizeof DECORATED / sizeof *DECORATED); i++) {
        n = UnDecorateSymbolName(DECORATED[i], text, sizeof text, UNDNAME_NAME_ONLY);
        printf("%s = %s, %lu\n", DECORATED[i], text, n);
    }
    n = UnDecorateSymbolNameW(L"?f@N@@YAHH@Z", wide, 200, UNDNAME_NAME_ONLY);
    printf("wide: %ls, %lu\n", wide, n);
}

int main(void)
{
    HANDLE me = GetCurrentProcess();
    DWORD64 base, own = (DWORD64)(size_t)GetModuleHandleA(NULL);
    IMAGEHLP_MODULE64 module;
    IMAGEHLP_LINE64 line;
    char path[MAX_PATH];
    WCHAR wide[MAX_PATH];
    DWORD e, beyond;
    int seen[2] = {0, 0};
    BOOL ok;

    printf("options %lx, ", SymGetOptions());
    printf("set %lx\n", SymSetOptions(SYMOPT_UNDNAME | SYMOPT_FAIL_CRITICAL_ERRORS));
    SetLastError(0);
    ok = SymCleanup(me);
    e = GetLastError();
    printf("no session: %d %lu\n", ok, e);
    look("no session", me, (DWORD64)(size_t)first_export);
    ok = SymInitialize(me, "C:\\nowhere", FALSE);
    printf("begun %d, ", ok);
    ok = SymGetSearchPath(me, path, sizeof path);
    printf("path %d %s, ", ok, path);
    ok = SymSetSearchPathW(me, L"C:\\else");
    printf("changed %d, ", ok);
    ok = SymGetSearchPathW(me, wide, MAX_PATH);
    printf("path %d %ls\n", ok, wide);
    look("no modules", me, (DWORD64)(size_t)first_export);
    printf("no base %d\n", SymGetModuleBase64(me, own) == 0);
    ok = SymRefreshModuleList(me);
    printf("modules %d, ", ok != 0);
    ok = SymEnumerateModules64(me, count_module, seen);
    printf("listed %d, more than two %d, ntdll %d\n", ok, seen[0] > 2, seen[1]);
    seen[0] = seen[1] = 0;
    ok = EnumerateLoadedModules64(me, count_loaded, seen);
    printf("loaded %d, more than two %d, all with paths %d\n", ok, seen[0] > 2, seen[0] == seen[1]);
    base = SymGetModuleBase64(me, (DWORD64)(size_t)first_export);
    printf("base %d\n", base == own);

    look("first", me, (DWORD64)(size_t)first_export);
    look("second", me, (DWORD64)(size_t)second_export + 2);
    look("third", me, (DWORD64)(size_t)third_export);
    look("nowhere", me, 0x1000);
    symbol.info.SizeOfStruct = 5;
    SetLastError(0);
    ok = SymFromAddr(me, (DWORD64)(size_t)first_export, NULL, &symbol.info);
    e = GetLastError();
    printf("wrong structure: %d %lu\n", ok, e);
    symbol.info.SizeOfStruct = sizeof(SYMBOL_INFO);
    ok = SymFromName(me, "second_export", &symbol.info);
    printf("by name: %d %d\n", ok, symbol.info.Address == (DWORD64)(size_t)second_export);
    ok = SymFromName(me, "kernel32!CreateFileW", &symbol.info);
    printf("with its module: %d %d\n", ok, symbol.info.Address == (DWORD64)(size_t)GetProcAddress(GetModuleHandleA("kernel32"), "CreateFileW"));
    SetLastError(0);
    ok = SymFromName(me, "no_such_name", &symbol.info);
    e = GetLastError();
    printf("no such name: %d %lu\n", ok, e);
    seen[0] = 0;
    ok = SymEnumSymbols(me, own, "*ir*_export", list, seen);
    printf("listed %d %d\n", ok, seen[0]);

    memset(&line, 0, sizeof line);
    line.SizeOfStruct = sizeof line;
    SetLastError(0);
    ok = SymGetLineFromAddr64(me, (DWORD64)(size_t)GetProcAddress(GetModuleHandleA("kernel32"), "CreateFileW"), &beyond, &line);
    e = GetLastError();
    printf("line: %d %lu\n", ok, e);
    memset(&module, 0, sizeof module);
    module.SizeOfStruct = sizeof module;
    ok = SymGetModuleInfo64(me, (DWORD64)(size_t)GetModuleHandleA("kernel32") + 5, &module);
    printf("module: %d %d, type %d, image %d, size %d, symbols %d, machine %lx\n", ok, _stricmp(module.ModuleName, "kernel32"), module.SymType,
           _stricmp(strrchr(module.ImageName, '\\'), "\\kernel32.dll"), module.ImageSize != 0, module.NumSyms > 100, module.MachineType);
    module.SizeOfStruct = 7;
    SetLastError(0);
    ok = SymGetModuleInfo64(me, own, &module);
    e = GetLastError();
    printf("wrong structure: %d %lu\n", ok, e);
    module.SizeOfStruct = sizeof module;
    SetLastError(0);
    ok = SymGetModuleInfo64(me, 0x1000, &module);
    e = GetLastError();
    printf("nowhere: %d %lu\n", ok, e);

    SetLastError(0);
    base = SymLoadModuleEx(me, NULL, "C:\\Windows\\System32\\version.dll", NULL, 0x10000000, 0, NULL, 0);
    e = GetLastError();
    printf("a file: %lx %lu, ", (unsigned long)base, e);
    ok = SymUnloadModule64(me, 0x10000000);
    printf("gone %d, ", ok);
    SetLastError(0);
    ok = SymUnloadModule64(me, 0x10000000);
    e = GetLastError();
    printf("again %d %lu\n", ok, e);
    ok = SymInitialize(me, NULL, TRUE);
    printf("twice with modules %d, ", ok);
    ok = SymInitialize(me, NULL, FALSE);
    printf("without %d, ", ok);
    ok = SymCleanup(me);
    printf("ended %d ", ok);
    ok = SymCleanup(me);
    printf("%d ", ok);
    SetLastError(0);
    ok = SymCleanup(me);
    e = GetLastError();
    printf("%d %lu\n", ok, e);
    names();
    printf("patterns %d %d %d %d\n", SymMatchString("CreateFileW", "Create*", FALSE), SymMatchString("abc", "A?C", FALSE), SymMatchString("abc", "A?C", TRUE),
           SymMatchString("abc", "ab", FALSE));
    return 0;
}
