// The languages of programs and threads (MUI), regions and ResolveLocaleName,
// where every PC whose Windows shows English answers alike.
#define _WIN32_WINNT 0x0A00
#include <stdio.h>
#include <string.h>
#include <windows.h>

typedef BOOL(WINAPI *Get)(DWORD, PULONG, PZZWSTR, PULONG);
typedef BOOL(WINAPI *Set)(DWORD, PCZZWSTR, PULONG);

static void list(const char *what, Get get, DWORD flags) {
    WCHAR b[200];
    ULONG count = 0, size = 0;
    memset(b, 0, sizeof b);
    SetLastError(0);
    BOOL ok = get(flags, &count, NULL, &size);
    DWORD e = GetLastError();
    printf("%s %lx: %d error %lu count %lu size %lu", what, flags, ok, e, count, size);
    if (ok) {
        ULONG less = size - 1;
        SetLastError(0);
        ok = get(flags, &count, b, &less);
        e = GetLastError();
        printf(", short %d error %lu size %lu", ok, e, less);
        ok = get(flags, &count, b, &size);
        printf(", %d <", ok);
        for (ULONG i = 0; i < size; i++) {
            printf("%c", b[i] ? (char)b[i] : '|');
        }
        printf(">");
    }
    printf("\n");
}

static void set(const char *what, Set f, DWORD flags, const WCHAR *names) {
    ULONG count = 0;
    BOOL ok = f(flags, names, &count);
    printf("%s: %d count %lu\n", what, ok, count);
}

static void resolve(const WCHAR *name) {
    WCHAR b[LOCALE_NAME_MAX_LENGTH] = L"#";
    SetLastError(0);
    int n = ResolveLocaleName(name, b, LOCALE_NAME_MAX_LENGTH);
    DWORD e = GetLastError();
    printf("resolve [%ls]: %d error %lu [%ls]\n", name, n, e, b);
}

static void regions(void) {
    WCHAR b[100];
    char a[10];
    for (GEOTYPE t = 0; t < 20; t++) {
        b[0] = 0;
        SetLastError(0);
        int n = GetGeoInfoW(244, t, b, 100, 0x0409);
        DWORD e = GetLastError();
        printf("United States %lu: %d error %lu [%ls]\n", t, n, e, b);
    }
    int ask = GetGeoInfoW(244, GEO_ISO2, NULL, 0, 0);
    SetLastError(0);
    int n = GetGeoInfoW(244, GEO_ISO2, b, 2, 0);
    DWORD e = GetLastError();
    printf("ask %d, short %d error %lu\n", ask, n, e);
    SetLastError(0);
    n = GetGeoInfoW(99999, GEO_ISO2, b, 100, 0);
    e = GetLastError();
    printf("no region: %d error %lu\n", n, e);
    n = GetGeoInfoA(244, GEO_ISO3, a, 10, 0);
    printf("A: %d [%s]\n", n, a);
    // The user's own region has a code of two letters.
    n = GetGeoInfoW(GetUserGeoID(GEOCLASS_NATION), GEO_ISO2, b, 100, 0);
    printf("own: %d, no such class: %ld\n", n, GetUserGeoID(3));
}

int main(void) {
    static const DWORD flags[] = {0, MUI_LANGUAGE_ID, MUI_LANGUAGE_NAME, 0xC, 0x1};
    for (int i = 0; i < 5; i++) {
        list("process", GetProcessPreferredUILanguages, flags[i]);
        list("thread", GetThreadPreferredUILanguages, flags[i] | MUI_THREAD_LANGUAGES);
    }
    list("user", GetUserPreferredUILanguages, MUI_MERGE_USER_FALLBACK);
    set("process", SetProcessPreferredUILanguages, MUI_LANGUAGE_NAME, L"de-DE\0en-US\0");
    set("thread", SetThreadPreferredUILanguages, MUI_LANGUAGE_NAME, L"fr-FR\0de-DE\0fr-FR\0");
    list("process", GetProcessPreferredUILanguages, MUI_LANGUAGE_NAME);
    list("process", GetProcessPreferredUILanguages, MUI_LANGUAGE_ID);
    list("thread", GetThreadPreferredUILanguages, MUI_THREAD_LANGUAGES | MUI_LANGUAGE_NAME);
    set("by number", SetThreadPreferredUILanguages, MUI_LANGUAGE_ID, L"0407\0");
    list("thread", GetThreadPreferredUILanguages, MUI_THREAD_LANGUAGES | MUI_LANGUAGE_NAME);
    set("back", SetThreadPreferredUILanguages, 0, NULL);
    set("back", SetProcessPreferredUILanguages, 0, L"\0");
    list("process", GetProcessPreferredUILanguages, MUI_LANGUAGE_NAME);
    list("thread", GetThreadPreferredUILanguages, MUI_THREAD_LANGUAGES | MUI_LANGUAGE_NAME);
    LANGID language = SetThreadUILanguage(0x0409);
    printf("thread language: %x %x\n", language, GetThreadUILanguage());
    regions();
    static const WCHAR *const names[] = {L"en-US", L"EN-us", L"en", L"en-XX", L"en-US-x", L"xx", L"xx-YY", L"", L"C", L"english",
                                         L"!x-sys-default-locale", L"en US", L"a.b"};
    for (int i = 0; i < 13; i++) {
        resolve(names[i]);
    }
    WCHAR b[5];
    SetLastError(0);
    int n = ResolveLocaleName(L"en-US", b, 5);
    DWORD e = GetLastError();
    printf("short: %d error %lu, ask %d\n", n, e, ResolveLocaleName(L"en-US", NULL, 0));
    return 0;
}
