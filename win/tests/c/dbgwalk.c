/* The stack frame by frame, against CaptureStackBackTrace; functions the
 * program describes itself; the parts of an image. */
// libs: dbghelp
#include <windows.h>
#include <dbghelp.h>
#include <stdio.h>
#include <string.h>

static void *backs[62];
static int count;

static BOOL CALLBACK read_memory(HANDLE process, DWORD64 at, PVOID to, DWORD size, LPDWORD read)
{
    SIZE_T n = 0;
    BOOL ok = ReadProcessMemory(process, (const void *)(size_t)at, to, size, &n);
    *read = (DWORD)n;
    return ok;
}

__declspec(noinline) static void walk(BOOL own_functions, PREAD_PROCESS_MEMORY_ROUTINE64 read)
{
    HANDLE me = GetCurrentProcess();
    CONTEXT context;
    STACKFRAME64 f;
    int n, wrong = 0;
    RtlCaptureContext(&context);
    count = CaptureStackBackTrace(0, 62, backs, NULL);
    memset(&f, 0, sizeof f);
    if (own_functions) {
        f.AddrPC.Offset = context.Rip;
        f.AddrStack.Offset = context.Rsp;
        f.AddrFrame.Offset = context.Rbp;
        f.AddrPC.Mode = f.AddrStack.Mode = f.AddrFrame.Mode = AddrModeFlat;
    }
    for (n = 0; n < 100; n++) {
        DWORD64 pc = context.Rip, back = f.AddrReturn.Offset;
        BOOL ok = StackWalk64(IMAGE_FILE_MACHINE_AMD64, me, GetCurrentThread(), &f, &context, read, own_functions ? SymFunctionTableAccess64 : NULL,
                              own_functions ? SymGetModuleBase64 : NULL, NULL);
        if (!ok) {
            break;
        }
        if (n == 0) {
            printf("first: the registers' own %d, unchanged %d, mode %d, virtual %d\n", f.AddrPC.Offset == pc, context.Rip == pc, f.AddrPC.Mode, f.Virtual);
        } else {
            wrong += f.AddrPC.Offset != back || context.Rip != back || (n < count && backs[n] != (void *)(size_t)f.AddrPC.Offset);
        }
        wrong += f.AddrStack.Offset != context.Rsp;
    }
    printf("as many as the backtrace %d, wrong %d, end without a return address %d\n", n == count, wrong, f.AddrReturn.Offset == 0);
}

__declspec(noinline) static void middle(int depth, BOOL own_functions, PREAD_PROCESS_MEMORY_ROUTINE64 read)
{
    volatile char room[300];
    room[depth] = (char)depth;
    if (depth > 0) {
        middle(depth - 1, own_functions, read);
    } else {
        walk(own_functions, read);
    }
    room[0]++;
}

static RUNTIME_FUNCTION described;
static int asked;

static PVOID CALLBACK describe(HANDLE process, DWORD64 address, ULONG64 context)
{
    (void)process;
    asked += address == 0x5000 && context == 9;
    return address == 0x5000 ? &described : NULL;
}

static void images(void)
{
    BYTE *base = (BYTE *)GetModuleHandleA("kernel32");
    IMAGE_NT_HEADERS *nt = ImageNtHeader(base);
    PIMAGE_SECTION_HEADER section;
    static char junk[4096];
    ULONG size = 9;
    void *data;
    DWORD e;

    printf("headers %d\n", (BYTE *)nt == base + ((IMAGE_DOS_HEADER *)base)->e_lfanew);
    data = ImageDirectoryEntryToDataEx(base, TRUE, IMAGE_DIRECTORY_ENTRY_EXPORT, &size, &section);
    printf("exports %d %d, section %d\n", (BYTE *)data == base + nt->OptionalHeader.DataDirectory[0].VirtualAddress, size == nt->OptionalHeader.DataDirectory[0].Size,
           section != NULL);
    size = 9;
    SetLastError(0);
    data = ImageDirectoryEntryToDataEx(base, TRUE, 15, &size, NULL);
    e = GetLastError();
    printf("nothing there %d %lu %lu\n", data != NULL, size, e);
    SetLastError(0);
    data = ImageNtHeader(junk);
    e = GetLastError();
    printf("no image %d %lu\n", data != NULL, e);
    section = ImageRvaToSection(nt, base, nt->OptionalHeader.AddressOfEntryPoint);
    printf("code in %.8s, headers in %d\n", section ? (char *)section->Name : "none", ImageRvaToSection(nt, base, 0x10) != NULL);
}

int main(void)
{
    HANDLE me = GetCurrentProcess();
    STACKFRAME64 f;
    CONTEXT context;
    void *entry;
    DWORD e;
    BOOL ok;

    SymInitialize(me, NULL, TRUE);
    middle(3, TRUE, NULL);
    middle(5, FALSE, read_memory);
    memset(&f, 0, sizeof f);
    memset(&context, 0, sizeof context);
    ok = StackWalk64(0x1234, me, GetCurrentThread(), &f, &context, NULL, SymFunctionTableAccess64, SymGetModuleBase64, NULL);
    printf("another machine %d\n", ok);
    entry = SymFunctionTableAccess64(me, (DWORD64)(size_t)walk + 8);
    printf("a function's entry %d\n", entry != NULL);
    SetLastError(0);
    entry = SymFunctionTableAccess64(me, 0x5000);
    e = GetLastError();
    printf("none %d %lu\n", entry != NULL, e);
    ok = SymRegisterFunctionEntryCallback64(me, describe, 9);
    entry = SymFunctionTableAccess64(me, 0x5000);
    printf("described by the program %d, asked %d, found %d\n", ok, asked > 0, entry != NULL);
    SetLastError(0);
    ok = SymRegisterFunctionEntryCallback64((HANDLE)77, describe, 9);
    e = GetLastError();
    printf("no session %d %lu\n", ok, e);
    SymCleanup(me);
    images();
    return 0;
}
