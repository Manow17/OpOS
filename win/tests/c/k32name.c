// The computer's name, as facts about it and not itself, and
// ExpandEnvironmentStrings.
#define _WIN32_WINNT 0x0601
#include <stdio.h>
#include <string.h>
#include <windows.h>

static void computer(void) {
    WCHAR w[300], again[300];
    char a[300];
    DWORD n = 300;
    BOOL ok = GetComputerNameW(w, &n);
    DWORD length = (DWORD)wcslen(w);
    printf("W: %d %d\n", ok, n == length && n >= 1 && n <= MAX_COMPUTERNAME_LENGTH);
    n = 300;
    ok = GetComputerNameA(a, &n);
    printf("A: %d %d\n", ok, n == strlen(a) && n == length);
    int lower = 0;
    for (DWORD i = 0; i < length; i++) {
        lower += w[i] >= 'a' && w[i] <= 'z';
    }
    printf("small letters: %d\n", lower);
    for (int asked = 0; asked < 2; asked++) {
        n = asked ? length : 0;
        SetLastError(0);
        ok = GetComputerNameW(asked ? again : NULL, &n);
        DWORD e = GetLastError();
        printf("short W: %d error %lu, needs %d more\n", ok, e, (int)(n - length));
        n = asked ? length : 0;
        SetLastError(0);
        ok = GetComputerNameA(asked ? a : NULL, &n);
        e = GetLastError();
        printf("short A: %d error %lu, needs %d more\n", ok, e, (int)(n - length));
    }
    static const COMPUTER_NAME_FORMAT kinds[] = {ComputerNameNetBIOS, ComputerNameDnsHostname, ComputerNamePhysicalNetBIOS,
                                                 ComputerNamePhysicalDnsHostname};
    for (int i = 0; i < 4; i++) {
        n = 300;
        ok = GetComputerNameExW(kinds[i], again, &n);
        int same = _wcsnicmp(w, again, length) == 0;
        printf("kind %d: %d %d %d", kinds[i], ok, n == wcslen(again), same);
        DWORD need = 0;
        SetLastError(0);
        ok = GetComputerNameExW(kinds[i], NULL, &need);
        DWORD e = GetLastError();
        printf(", ask %d error %lu %d", ok, e, (int)(need - n));
        need = 0;
        SetLastError(0);
        ok = GetComputerNameExA(kinds[i], NULL, &need);
        e = GetLastError();
        printf(", A %d error %lu %d\n", ok, e, (int)(need - n));
    }
    n = 300;
    SetLastError(0);
    ok = GetComputerNameExW(ComputerNameMax, again, &n);
    DWORD e = GetLastError();
    printf("no such kind: %d error %lu %lu\n", ok, e, n);
}

static void expand(const char *s, DWORD size) {
    char a[60];
    WCHAR w[60], from[60];
    memset(a, '#', sizeof a);
    SetLastError(5);
    DWORD n = ExpandEnvironmentStringsA(s, a, size);
    DWORD e = GetLastError();
    a[59] = 0;
    MultiByteToWideChar(CP_ACP, 0, s, -1, from, 60);
    DWORD m = ExpandEnvironmentStringsW(from, w, size);
    printf("%s, %lu: A %lu error %lu", s, size, n, e);
    if (n <= size) {
        printf(" [%s]", a);
    }
    printf(" W %lu", m);
    if (m <= size) {
        printf(" [%ls]", w);
    }
    printf("\n");
}

int main(void) {
    computer();
    SetEnvironmentVariableA("K32X", "value");
    static const DWORD sizes[] = {0, 1, 7, 8, 9, 10, 60};
    for (int i = 0; i < 7; i++) {
        expand("a%K32X%b", sizes[i]);
    }
    expand("%none% 100% %K32X", 60);
    expand("%k32x%%K32X%", 60);
    expand("%%", 60);
    expand("", 60);
    return 0;
}
