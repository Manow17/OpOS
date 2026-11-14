/* SetFilePointer: what the last error is after it, and whether a move it
   refuses happens anyway (a position past 4 GiB without a high part is
   checked first, as on Windows). */
#include <windows.h>
#include <stdio.h>
#include <string.h>
static HANDLE f;
static void at(const char *w)
{
    LARGE_INTEGER z = {0}, p;
    SetFilePointerEx(f, z, &p, FILE_CURRENT);
    printf("  %s: position now %lld\n", w, p.QuadPart);
}
int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    char name[MAX_PATH];
    GetModuleFileNameA(NULL, name, MAX_PATH);
    strcpy(strrchr(name, '.'), ".tmp");
    f = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    LONG hi;
    DWORD r, e;
    SetLastError(0xDEAD); r = SetFilePointer(f, 10, NULL, FILE_BEGIN); e = GetLastError();
    printf("NULL high, to 10: %lu error %lu\n", r, e); at("");
    SetLastError(0xDEAD); hi = 0; r = SetFilePointer(f, 20, &hi, FILE_BEGIN); e = GetLastError();
    printf("high 0, to 20: %lu high %ld error %lu\n", r, hi, e); at("");
    SetLastError(0xDEAD); hi = 1; r = SetFilePointer(f, -1, &hi, FILE_BEGIN); e = GetLastError();
    printf("to 0x1FFFFFFFF: %lu high %ld error %lu\n", r, hi, e); at("");
    SetFilePointer(f, 30, NULL, FILE_BEGIN);
    SetLastError(0xDEAD); r = SetFilePointer(f, -40, NULL, FILE_CURRENT); e = GetLastError();
    printf("NULL high, 30 - 40: %lu error %lu\n", r, e); at("");
    SetFilePointer(f, 30, NULL, FILE_BEGIN);
    SetLastError(0xDEAD); hi = 1; r = SetFilePointer(f, 5, &hi, FILE_BEGIN); e = GetLastError();
    printf("high 1 low 5: %lu high %ld error %lu\n", r, hi, e); at("");
    SetFilePointer(f, 30, NULL, FILE_BEGIN);
    SetLastError(0xDEAD); r = SetFilePointer(f, 0x7FFFFFFF, NULL, FILE_CURRENT); e = GetLastError();
    printf("NULL high, 30 + 0x7FFFFFFF: %lu error %lu\n", r, e); at("");
    SetFilePointer(f, 30, NULL, FILE_BEGIN);
    SetLastError(0xDEAD); r = SetFilePointer(f, 0x7FFFFFFF, NULL, FILE_CURRENT); r = SetFilePointer(f, 0x7FFFFFFF, NULL, FILE_CURRENT); e = GetLastError();
    printf("NULL high, again + 0x7FFFFFFF: %lu error %lu\n", r, e); at("");
    SetLastError(0xDEAD); r = SetFilePointer(f, 0, NULL, 7); e = GetLastError();
    printf("method 7: %lu error %lu\n", r, e);
    SetLastError(0xDEAD); r = SetFilePointer((HANDLE)0x1234, 0, NULL, FILE_BEGIN); e = GetLastError();
    printf("bad handle: %lu error %lu\n", r, e);
    CloseHandle(f);
    return 0;
}
