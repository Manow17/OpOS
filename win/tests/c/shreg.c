/* The shell's registry shortcuts in a key of their own (SHGetValue,
   SHSetValue, SHDeleteKey, SHDeleteEmptyKey, SHDeleteValue), and IsOS for
   what every Windows since XP says. */
// libs: shlwapi advapi32 user32
#include <windows.h>
#include <shlwapi.h>
#include <stdio.h>
#include <string.h>

static wchar_t key[100];

static void get(const char *what, const wchar_t *name)
{
    static const DWORD sizes[] = {0, 8, 80};
    BYTE data[80];
    DWORD type, n, r, i, k;
    printf("%s:\n", what);
    for (i = 0; i < 3; i++) {
        type = 99;
        n = sizes[i];
        memset(data, 0x55, sizeof data);
        r = SHGetValueW(HKEY_CURRENT_USER, key, name, &type, data, &n);
        printf("  into %lu: %lu, type %lu, size %lu,", sizes[i], r, type, n);
        for (k = 0; k < 10; k++)
            printf(" %02x", data[k]);
        printf("\n");
    }
    r = SHGetValueW(HKEY_CURRENT_USER, key, name, NULL, NULL, NULL);
    printf("  is it there: %lu\n", r);
}

int main(void)
{
    static const int asked[] = {1, 3, 4, 7, 18, 30};
    static const DWORD seven = 7;
    wchar_t below[120];
    char narrow[100], text[20] = "";
    DWORD type = 99, n = sizeof text, i;
    HKEY k;
    LONG r;
    wsprintfW(key, L"Software\\OpOS-shreg-%lu", GetCurrentProcessId());
    wsprintfA(narrow, "Software\\OpOS-shreg-%lu", GetCurrentProcessId());
    wsprintfW(below, L"%s\\a\\b", key);

    printf("set, making keys: %ld\n", (long)SHSetValueW(HKEY_CURRENT_USER, below, L"v", REG_SZ, L"hello", 12));
    printf("set a number: %ld\n", (long)SHSetValueW(HKEY_CURRENT_USER, key, L"number", REG_DWORD, &seven, 4));
    printf("set a path: %ld\n", (long)SHSetValueW(HKEY_CURRENT_USER, key, L"path", REG_EXPAND_SZ, L"%SystemDrive%\\x", 32));
    printf("set the default: %ld\n", (long)SHSetValueW(HKEY_CURRENT_USER, key, NULL, REG_SZ, L"def", 8));
    printf("set, ANSI: %ld\n", (long)SHSetValueA(HKEY_CURRENT_USER, narrow, "ansi", REG_SZ, "abc", 4));
    get("a number", L"number");
    get("the default", NULL);
    get("written as ANSI", L"ansi");
    get("missing", L"missing");
    n = 80;
    {
        wchar_t path[40] = L"";
        r = SHGetValueW(HKEY_CURRENT_USER, key, L"path", &type, path, &n);
        printf("a path: %ld, type %lu, expanded: %d\n", r, type, path[1] == ':' && path[3] == 'x');
    }
    n = sizeof text;
    r = SHGetValueA(HKEY_CURRENT_USER, narrow, NULL, &type, text, &n);
    printf("ANSI: %ld, type %lu, size %lu, [%s]\n", r, type, n, text);
    printf("a missing key: %ld\n", (long)SHGetValueW(HKEY_CURRENT_USER, L"Software\\OpOS no such key", L"x", NULL, NULL, NULL));

    printf("delete a key with keys: %ld\n", (long)SHDeleteEmptyKeyW(HKEY_CURRENT_USER, key));
    printf("delete a key with a value: %ld\n", (long)SHDeleteEmptyKeyW(HKEY_CURRENT_USER, below));
    printf("delete the value: %ld", (long)SHDeleteValueW(HKEY_CURRENT_USER, below, L"v"));
    printf(" %ld\n", (long)SHDeleteValueW(HKEY_CURRENT_USER, below, L"v"));
    printf("delete the empty key: %ld", (long)SHDeleteEmptyKeyW(HKEY_CURRENT_USER, below));
    printf(" %ld\n", (long)SHDeleteEmptyKeyW(HKEY_CURRENT_USER, below));
    RegOpenKeyExW(HKEY_CURRENT_USER, key, 0, KEY_ALL_ACCESS, &k);
    printf("delete what is below: %ld", (long)SHDeleteKeyW(k, NULL));
    n = 9;
    r = RegQueryInfoKeyW(k, NULL, NULL, NULL, &n, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
    printf(", the key is there: %ld, keys: %lu\n", r, n);
    RegCloseKey(k);
    printf("delete the key: %ld", (long)SHDeleteKeyW(HKEY_CURRENT_USER, key));
    printf(" %ld\n", (long)SHDeleteKeyA(HKEY_CURRENT_USER, narrow));

    for (i = 0; i < sizeof asked / sizeof *asked; i++)
        printf("IsOS(%d): %d\n", asked[i], IsOS(asked[i]) != 0);
    return 0;
}
