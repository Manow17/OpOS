// The version of Windows (GetVersionEx, VerSetConditionMask,
// VerifyVersionInfo) and its folders. The version numbers themselves are the
// machine's: only questions with one answer on Windows 8 and later.
#define _CRT_SECURE_NO_WARNINGS
#include <stdio.h>
#include <string.h>
#include <windows.h>

static OSVERSIONINFOEXW want(DWORD major, DWORD minor, DWORD build) {
    OSVERSIONINFOEXW v;
    memset(&v, 0, sizeof v);
    v.dwOSVersionInfoSize = sizeof v;
    v.dwMajorVersion = major;
    v.dwMinorVersion = minor;
    v.dwBuildNumber = build;
    return v;
}

static void verify(const char *what, OSVERSIONINFOEXW v, DWORD types, DWORDLONG mask) {
    SetLastError(5);
    BOOL ok = VerifyVersionInfoW(&v, types, mask);
    DWORD e = GetLastError();
    printf("%s: %d error %lu\n", what, ok, ok ? 0 : e);
}

static void masks(void) {
    static const DWORD types[] = {0, VER_MINORVERSION, VER_MAJORVERSION, VER_BUILDNUMBER, VER_PLATFORMID,
                                  VER_SERVICEPACKMINOR, VER_SERVICEPACKMAJOR, VER_SUITENAME, VER_PRODUCT_TYPE,
                                  VER_MAJORVERSION | VER_MINORVERSION};
    for (int i = 0; i < 10; i++) {
        printf("type %02lx:", types[i]);
        for (BYTE c = 0; c < 8; c++) {
            printf(" %llx", VerSetConditionMask(0, types[i], c));
        }
        printf("\n");
    }
}

static void sizes(void) {
    union {
        OSVERSIONINFOEXW w;
        OSVERSIONINFOEXA a;
    } v;
    static const DWORD s[] = {0, 147, 148, 149, 156, 157, 275, 276, 277, 284, 285};
    for (int i = 0; i < 11; i++) {
        memset(&v, 0, sizeof v);
        v.a.dwOSVersionInfoSize = s[i];
        SetLastError(5);
        BOOL a = GetVersionExA((OSVERSIONINFOA *)&v.a);
        DWORD ea = GetLastError();
        memset(&v, 0, sizeof v);
        v.w.dwOSVersionInfoSize = s[i];
        SetLastError(5);
        BOOL w = GetVersionExW((OSVERSIONINFOW *)&v.w);
        DWORD ew = GetLastError();
        printf("size %lu: A %d error %lu, W %d error %lu\n", s[i], a, a ? 0 : ea, w, w ? 0 : ew);
    }
}

static void folder(const char *what, UINT(WINAPI *w)(LPWSTR, UINT), UINT(WINAPI *a)(LPSTR, UINT)) {
    WCHAR wide[MAX_PATH] = L"";
    char narrow[MAX_PATH] = "";
    UINT n = w(wide, MAX_PATH);
    UINT m = a(narrow, MAX_PATH);
    printf("%s: W %d A %d\n", what, n == wcslen(wide) && n > 3, m == strlen(narrow) && m == n);
    wcscpy(wide, L"keep");
    strcpy(narrow, "keep");
    printf("%s: ask %d %d, short %d %d", what, (int)(w(NULL, 0) - n), (int)(a(NULL, 0) - m), (int)(w(wide, n) - n),
           (int)(a(narrow, m) - m));
    printf(" buffer %ls %s", wide, narrow);
    printf(" exact %d\n", (int)(w(wide, n + 1) - n));
}

int main(void) {
    masks();
    DWORDLONG ge = VerSetConditionMask(0, VER_MAJORVERSION, VER_GREATER_EQUAL);
    DWORDLONG ge2 = VerSetConditionMask(ge, VER_MINORVERSION, VER_GREATER_EQUAL);
    DWORDLONG less = VerSetConditionMask(0, VER_MAJORVERSION, VER_LESS);
    DWORDLONG build = VerSetConditionMask(0, VER_BUILDNUMBER, VER_GREATER_EQUAL);
    verify("at least 5", want(5, 0, 0), VER_MAJORVERSION, ge);
    verify("at least 5.9", want(5, 9, 0), VER_MAJORVERSION | VER_MINORVERSION, ge2);
    verify("at least 6.2", want(6, 2, 0), VER_MAJORVERSION | VER_MINORVERSION, ge2);
    verify("at least 100", want(100, 0, 0), VER_MAJORVERSION, ge);
    verify("less than 100", want(100, 0, 0), VER_MAJORVERSION, less);
    verify("less than 5", want(5, 0, 0), VER_MAJORVERSION, less);
    verify("build 2600", want(0, 0, 2600), VER_BUILDNUMBER, build);
    verify("nothing asked", want(5, 0, 0), 0, ge);
    verify("no condition", want(5, 0, 0), VER_MAJORVERSION, 0);
    sizes();
    folder("system", GetSystemDirectoryW, GetSystemDirectoryA);
    folder("windows", GetWindowsDirectoryW, GetWindowsDirectoryA);
    folder("shared windows", GetSystemWindowsDirectoryW, GetSystemWindowsDirectoryA);
    return 0;
}
