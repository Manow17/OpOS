/* The kernel32 functions that statically linked C++ programs import
   besides the exception functions (libstdc++'s `system_error` and
   winpthreads): LocalAlloc and LocalFree, FormatMessageA for system
   errors, GetProcessAffinityMask, OpenProcess for the process itself and
   GetThreadPriority. Compared with Windows. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static void text(const char *s)
{
    putchar('"');
    for (; *s; s++) {
        if (*s == '\r')
            fputs("\\r", stdout);
        else if (*s == '\n')
            fputs("\\n", stdout);
        else
            putchar(*s);
    }
    putchar('"');
}

static void local_memory(void)
{
    printf("local memory:\n");
    char *p = (char *)LocalAlloc(LMEM_FIXED | LMEM_ZEROINIT, 64);
    int zero = p != NULL;
    for (int i = 0; p && i < 64; i++)
        zero &= p[i] == 0;
    printf("  LocalAlloc(64, zeroed): %s, all zero: %s, size at least 64: %s\n", p ? "ok" : "null", zero ? "yes" : "no", p && LocalSize(p) >= 64 ? "yes" : "no");
    strcpy(p, "kept");
    char *q = (char *)LocalReAlloc(p, 4096, LMEM_ZEROINIT | LMEM_MOVEABLE);
    printf("  LocalReAlloc(4096): %s, contents %s, grown part zero: %s\n", q ? "ok" : "null", q && strcmp(q, "kept") == 0 ? "kept" : "lost", q && q[100] == 0 && q[4095] == 0 ? "yes" : "no");
    printf("  LocalFree: %s\n", LocalFree(q) == NULL ? "NULL" : "failed");
    printf("  LocalFree(NULL): %s\n", LocalFree(NULL) == NULL ? "NULL" : "failed");
}

static void messages(void)
{
    static const DWORD ids[] = {0, 1, 2, 3, 5, 6, 8, 13, 18, 32, 38, 50, 80, 87, 109, 120, 122, 123, 126, 127, 145, 183, 232, 234, 995, 997};
    const DWORD lang = MAKELANGID(LANG_ENGLISH, SUBLANG_ENGLISH_US);
    const DWORD flags = FORMAT_MESSAGE_FROM_SYSTEM | FORMAT_MESSAGE_IGNORE_INSERTS;
    char fixed[300];
    char *allocated = NULL;
    DWORD n;

    printf("FormatMessageA:\n");
    for (unsigned i = 0; i < sizeof ids / sizeof *ids; i++) {
        memset(fixed, 'x', sizeof fixed);
        n = FormatMessageA(flags, NULL, ids[i], lang, fixed, sizeof fixed, NULL);
        printf("  %lu: %lu ", ids[i], n);
        text(fixed);
        printf("\n");
    }
    n = FormatMessageA(flags | FORMAT_MESSAGE_ALLOCATE_BUFFER, NULL, 2, lang, (char *)&allocated, 0, NULL);
    printf("  allocated buffer: %lu ", n);
    if (allocated)
        text(allocated);
    printf(", freed with LocalFree: %s\n", allocated && LocalFree(allocated) == NULL ? "yes" : "no");
    {
        char tiny[10];
        SetLastError(0);
        n = FormatMessageA(flags, NULL, 2, lang, tiny, sizeof tiny, NULL);
        printf("  buffer too small: %lu, error %lu\n", n, GetLastError());
    }
    SetLastError(0);
    n = FormatMessageA(flags, NULL, 0x7FFFFFF, lang, fixed, sizeof fixed, NULL);
    printf("  no such message: %lu, error %lu\n", n, GetLastError());
}

static void process_and_thread(void)
{
    DWORD_PTR proc = 0, sys = 0;
    printf("process and thread:\n");
    BOOL ok = GetProcessAffinityMask(GetCurrentProcess(), &proc, &sys);
    printf("  GetProcessAffinityMask: %s, the process's mask is a non-empty subset of the system's: %s\n", ok ? "ok" : "failed", proc != 0 && (proc & ~sys) == 0 ? "yes" : "no");
    HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, GetCurrentProcessId());
    printf("  OpenProcess(own id): %s, its id is ours: %s\n", h ? "ok" : "null", h && GetProcessId(h) == GetCurrentProcessId() ? "yes" : "no");
    if (h)
        CloseHandle(h);
    SetLastError(0);
    h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, 0x7FFFFFF0);
    printf("  OpenProcess(no such id): %s, error %lu\n", h ? "handle" : "null", GetLastError());
    printf("  GetThreadPriority: %d\n", GetThreadPriority(GetCurrentThread()));
}

int main(void)
{
    local_memory();
    messages();
    process_and_thread();
    printf("done\n");
    return 0;
}
