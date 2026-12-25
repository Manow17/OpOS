/* Which API sets there are, asked by IsApiSetImplemented and by ntdll's
   ApiSetQueryApiSetPresence and ApiSetQueryApiSetPresenceEx. */
// libs: kernel32
#include <windows.h>
#include <winternl.h>
#include <stdio.h>

typedef LONG(NTAPI *ask)(PUNICODE_STRING, PBOOLEAN);
typedef LONG(NTAPI *ask_ex)(PUNICODE_STRING, PBOOLEAN, PBOOLEAN);

static void by_counted_name(void)
{
    static WCHAR names[][40] = {L"api-ms-win-core-file-l1-1-0", L"api-ms-win-core-file-l1-1-0.dll", L"API-MS-WIN-CORE-FILE-L1-1-0", L"api-ms-win-core-file-l9-9-9",
                                L"api-ms-win-core-file-l1-2", L"api-ms-win-none-l1-1-0", L"ext-ms-win-none-l1-1-0", L"kernel32", L""};
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    ask plain = (ask)(void *)GetProcAddress(ntdll, "ApiSetQueryApiSetPresence");
    ask_ex ex = (ask_ex)(void *)GetProcAddress(ntdll, "ApiSetQueryApiSetPresenceEx");
    int i;
    for (i = 0; i < 9; i++) {
        UNICODE_STRING name;
        BOOLEAN there = 7, known = 7, present = 7;
        LONG status, status_ex;
        name.Buffer = names[i];
        name.Length = (USHORT)(lstrlenW(names[i]) * 2);
        name.MaximumLength = name.Length;
        status = plain(&name, &there);
        status_ex = ex(&name, &known, &present);
        printf("[%ls] %lx %d, %lx %d %d\n", names[i], (unsigned long)status, there, (unsigned long)status_ex, known, present);
    }
}

int main(void)
{
    static const char *const names[] = {"api-ms-win-core-file-l1-1-0", "api-ms-win-core-file-l1-1-0.dll", "API-MS-WIN-CORE-FILE-L1-1-0", "api-ms-win-core-synch-l1-2-0",
                                        "api-ms-win-core-winrt-l1-1-0", "api-ms-win-core-file-l9-9-9", "api-ms-win-core-file-l1-1", "api-ms-win-core-file-", "api-ms-win-none-l1-1-0",
                                        "ext-ms-win-none-l1-1-0", "kernel32", "kernel32.dll", ""};
    HMODULE set = LoadLibraryA("api-ms-win-core-apiquery-l2-1-0.dll");
    BOOL(WINAPI *there)(PCSTR) = (BOOL(WINAPI *)(PCSTR))(void *)GetProcAddress(set, "IsApiSetImplemented");
    int i;
    if (!there) {
        printf("cannot ask\n");
        return 1;
    }
    for (i = 0; i < 13; i++)
        printf("[%s] %d\n", names[i], there(names[i]) != 0);
    by_counted_name();
    return 0;
}
