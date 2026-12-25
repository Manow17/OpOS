/* Which API sets there are, asked by IsApiSetImplemented. */
// libs: kernel32
#include <windows.h>
#include <stdio.h>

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
    return 0;
}
