/* GetTempPathW and GetTempPathA: TMP, then TEMP, then USERPROFILE, then
   the Windows directory (SystemRoot here); the full path with a backslash at the end; the
   length returned (without the terminator when it fits, the size needed
   with it when it does not) and what a buffer too small is left with.
   The system's own value is not printed, only how it is formed. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

static void show_w(const char *what)
{
    WCHAR buf[MAX_PATH + 2];
    wmemset(buf, L'#', MAX_PATH + 2);
    SetLastError(1234);
    DWORD r = GetTempPathW(MAX_PATH + 1, buf);
    DWORD e = GetLastError();
    printf("%s: W %lu, error %lu, '", what, r, e);
    for (DWORD i = 0; i < r && i < MAX_PATH; i++)
        putchar(buf[i] < 128 ? (int)buf[i] : '?');
    printf("', NUL after: %s\n", r <= MAX_PATH && buf[r] == 0 ? "yes" : "no");
}

static void show_a(const char *what)
{
    char buf[MAX_PATH + 2];
    memset(buf, '#', sizeof buf);
    SetLastError(1234);
    DWORD r = GetTempPathA(MAX_PATH + 1, buf);
    DWORD e = GetLastError();
    printf("%s: A %lu, error %lu, '%.*s', NUL after: %s\n", what, r, e, (int)(r <= MAX_PATH ? r : 0), buf, r <= MAX_PATH && buf[r] == 0 ? "yes" : "no");
}

/* Every buffer size around the length: what is returned and written. */
static void sizes(const char *what)
{
    printf("sizes, %s:\n", what);
    WCHAR full[MAX_PATH + 1];
    DWORD len = GetTempPathW(MAX_PATH + 1, full);
    for (DWORD n = len - 2; n <= len + 2; n++) {
        WCHAR buf[MAX_PATH + 4];
        wmemset(buf, L'#', MAX_PATH + 4);
        SetLastError(1234);
        DWORD r = GetTempPathW(n, buf);
        DWORD e = GetLastError();
        printf("W, size len%+ld: %lu (len%+ld), error %lu, '", (long)n - (long)len, r, (long)r - (long)len, e);
        for (DWORD i = 0; i <= len + 1; i++)
            putchar(buf[i] == L'#' ? '#' : buf[i] == 0 ? '0' : 'c');
        printf("'\n");
    }
    for (DWORD n = len - 2; n <= len + 2; n++) {
        char buf[MAX_PATH + 4];
        memset(buf, '#', sizeof buf);
        SetLastError(1234);
        DWORD r = GetTempPathA(n, buf);
        DWORD e = GetLastError();
        printf("A, size len%+ld: %lu (len%+ld), error %lu, '", (long)n - (long)len, r, (long)r - (long)len, e);
        for (DWORD i = 0; i <= len + 1; i++)
            putchar(buf[i] == '#' ? '#' : buf[i] == 0 ? '0' : 'c');
        printf("'\n");
    }
    SetLastError(1234);
    DWORD r = GetTempPathW(0, NULL);
    DWORD e = GetLastError();
    printf("W, no buffer: len%+ld, error %lu\n", (long)r - (long)len, e);
    SetLastError(1234);
    r = GetTempPathA(0, NULL);
    e = GetLastError();
    printf("A, no buffer: len%+ld, error %lu\n", (long)r - (long)len, e);
}

int main(void)
{
    /* The system's: a full path ending in a backslash, the same both ways. */
    WCHAR w[MAX_PATH + 1];
    char a[MAX_PATH + 1];
    DWORD rw = GetTempPathW(MAX_PATH + 1, w);
    DWORD ra = GetTempPathA(MAX_PATH + 1, a);
    printf("system's: lengths agree: %s, ends in a backslash: %s, drive: %s, length is wcslen: %s\n", rw == ra ? "yes" : "no",
           rw && w[rw - 1] == L'\\' ? "yes" : "no", rw > 2 && w[1] == L':' && w[2] == L'\\' ? "yes" : "no", wcslen(w) == rw ? "yes" : "no");

    SetEnvironmentVariableA("TMP", "C:\\opos-tmp");
    SetEnvironmentVariableA("TEMP", "C:\\opos-temp\\");
    SetEnvironmentVariableA("USERPROFILE", "C:\\opos-user");
    show_w("TMP set");
    show_a("TMP set");
    sizes("no backslash at the end");
    SetEnvironmentVariableA("TMP", NULL);
    show_w("TEMP only");
    show_a("TEMP only");
    sizes("a backslash at the end");
    SetEnvironmentVariableA("TEMP", NULL);
    show_w("USERPROFILE only");
    show_a("USERPROFILE only");
    SetEnvironmentVariableA("TMP", "C:/opos/./x/../forward");
    show_w("slashes and dots");
    SetEnvironmentVariableA("TMP", "C:\\opos-tmp\\\\");
    show_w("two backslashes");
    SetEnvironmentVariableA("TMP", "rel\\dir");
    WCHAR expect[MAX_PATH + 1], got[MAX_PATH + 1];
    GetFullPathNameW(L"rel\\dir\\", MAX_PATH + 1, expect, NULL);
    GetTempPathW(MAX_PATH + 1, got);
    printf("relative: the full path: %s\n", wcscmp(expect, got) == 0 ? "yes" : "no");
    SetEnvironmentVariableA("TMP", "");
    SetEnvironmentVariableA("TEMP", "C:\\opos-temp");
    show_w("TMP empty");
    SetEnvironmentVariableA("TMP", NULL);
    SetEnvironmentVariableA("TEMP", NULL);
    SetEnvironmentVariableA("USERPROFILE", NULL);
    rw = GetTempPathW(MAX_PATH + 1, w);
    WCHAR windows[MAX_PATH + 1];
    DWORD wl = GetEnvironmentVariableW(L"SystemRoot", windows, MAX_PATH + 1);
    printf("none set: the Windows directory: %s\n", rw == wl + 1 && wcsncmp(w, windows, wl) == 0 && w[wl] == L'\\' ? "yes" : "no");
    return 0;
}
