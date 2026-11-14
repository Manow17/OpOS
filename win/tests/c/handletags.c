/* Handle values: Windows ignores their low two bits (tag bits), and some
   kernel32 functions take the STD_*_HANDLE numbers for the standard
   handles. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static HANDLE tag(HANDLE h, int bits)
{
    return (HANDLE)((ULONG_PTR)h | (ULONG_PTR)bits);
}

static void result(const char *what, long long r)
{
    DWORD e = GetLastError();
    printf("  %s: %lld, error %lu\n", what, r, e);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    printf("== an event through tagged values\n");
    HANDLE ev = CreateEventA(NULL, TRUE, FALSE, NULL);
    for (int bits = 1; bits <= 3; bits++) {
        char what[64];
        ResetEvent(ev);
        SetLastError(0xDEAD);
        snprintf(what, sizeof what, "SetEvent(h|%d)", bits);
        result(what, SetEvent(tag(ev, bits)));
        SetLastError(0xDEAD);
        snprintf(what, sizeof what, "WaitForSingleObject(h|%d)", bits);
        result(what, WaitForSingleObject(tag(ev, bits), 0));
    }
    DWORD flags = 7;
    SetLastError(0xDEAD);
    result("GetHandleInformation(h|3)", GetHandleInformation(tag(ev, 3), &flags));
    printf("  flags %lu\n", flags);
    HANDLE dup = NULL;
    SetLastError(0xDEAD);
    result("DuplicateHandle(h|2)", DuplicateHandle(GetCurrentProcess(), tag(ev, 2), GetCurrentProcess(), &dup, 0, FALSE, DUPLICATE_SAME_ACCESS));
    printf("  the copy's tag bits: %d\n", (int)((ULONG_PTR)dup & 3));
    CloseHandle(dup);
    SetLastError(0xDEAD);
    result("CloseHandle(h|3)", CloseHandle(tag(ev, 3)));
    SetLastError(0xDEAD);
    result("CloseHandle(h) after that", CloseHandle(ev));

    printf("== a file through tagged values\n");
    HANDLE f = CreateFileA("handletags.tmp", GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    DWORD n = 0;
    SetLastError(0xDEAD);
    result("WriteFile(h|1)", WriteFile(tag(f, 1), "hello", 5, &n, NULL));
    SetLastError(0xDEAD);
    result("SetFilePointer(h|2)", SetFilePointer(tag(f, 2), 1, NULL, FILE_BEGIN));
    char buf[8] = {0};
    SetLastError(0xDEAD);
    result("ReadFile(h|3)", ReadFile(tag(f, 3), buf, 4, &n, NULL));
    printf("  read [%s]\n", buf);
    SetLastError(0xDEAD);
    result("GetFileType(h|3)", GetFileType(tag(f, 3)));
    CloseHandle(f);

    printf("== STD_*_HANDLE numbers as handles\n");
    SetLastError(0xDEAD);
    result("GetFileType(STD_OUTPUT_HANDLE)", GetFileType((HANDLE)(LONG_PTR)STD_OUTPUT_HANDLE));
    dup = NULL;
    SetLastError(0xDEAD);
    result("DuplicateHandle(STD_OUTPUT_HANDLE)", DuplicateHandle(GetCurrentProcess(), (HANDLE)(LONG_PTR)STD_OUTPUT_HANDLE, GetCurrentProcess(), &dup, 0, FALSE, DUPLICATE_SAME_ACCESS));
    if (dup) {
        static const char m[] = "  (written through the copy)\r\n";
        WriteFile(dup, m, sizeof m - 1, &n, NULL);
        CloseHandle(dup);
    }
    SetLastError(0xDEAD);
    result("WriteFile(STD_OUTPUT_HANDLE)", WriteFile((HANDLE)(LONG_PTR)STD_OUTPUT_HANDLE, "  (written directly)\r\n", 22, &n, NULL));
    SetLastError(0xDEAD);
    result("GetHandleInformation(STD_OUTPUT_HANDLE)", GetHandleInformation((HANDLE)(LONG_PTR)STD_OUTPUT_HANDLE, &flags));
    /* Last: this may close the real standard error. */
    SetLastError(0xDEAD);
    result("CloseHandle(STD_ERROR_HANDLE)", CloseHandle((HANDLE)(LONG_PTR)STD_ERROR_HANDLE));
    SetLastError(0xDEAD);
    result("then GetFileType of the real one", GetFileType(GetStdHandle(STD_ERROR_HANDLE)));
    return 0;
}
