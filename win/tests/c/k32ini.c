// INI files: GetPrivateProfileString and its kin, and what the Write ones
// leave in the file.
#define _CRT_SECURE_NO_WARNINGS
#include <stdio.h>
#include <string.h>
#include <windows.h>

static char file[MAX_PATH + 20];

static void show(const char *b, DWORD n) {
    for (DWORD i = 0; i < n; i++) {
        unsigned char c = (unsigned char)b[i];
        if (c == 0) {
            printf("|");
        } else if (c < 32 || c > 126) {
            printf("{%x}", c);
        } else {
            printf("%c", c);
        }
    }
}

static void put(const char *s, DWORD n) {
    HANDLE h = CreateFileA(file, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD written;
    WriteFile(h, s, n, &written, NULL);
    CloseHandle(h);
}

static void dump(void) {
    char b[2000];
    DWORD n = 0;
    HANDLE h = CreateFileA(file, GENERIC_READ, 7, NULL, OPEN_EXISTING, 0, NULL);
    ReadFile(h, b, sizeof b, &n, NULL);
    CloseHandle(h);
    printf(" <");
    show(b, n);
    printf(">\n");
}

static const char *or_null(const char *s) {
    return s ? s : "NULL";
}

static void get(const char *section, const char *key, const char *def, DWORD size) {
    char b[600];
    memset(b, '#', sizeof b);
    SetLastError(5);
    DWORD n = GetPrivateProfileStringA(section, key, def, b, size, file);
    DWORD e = GetLastError();
    printf("[%s] %s, else '%s', %lu: %lu error %lu <", or_null(section), or_null(key), or_null(def), size, n, e);
    show(b, n + 3);
    printf(">\n");
}

static void put_entry(const char *section, const char *key, const char *value) {
    SetLastError(5);
    BOOL ok = WritePrivateProfileStringA(section, key, value, file);
    DWORD e = GetLastError();
    printf("[%s] %s = %s: %d error %lu", or_null(section), or_null(key), or_null(value), ok, e);
    dump();
}

static void reading(void) {
    static const char text[] =
        "; comment\r\n[a]\r\nk1=v1\r\n k2 = v two  \r\nK3=\"quoted \"\r\nk4='single'\r\nk5=\"half\r\nk6=\r\nnoeq\r\n;c=1\r\n"
        "k7=a=b\r\nk8=v ; c\r\nk1=second\r\n\r\n[ b ]\r\nx=1\r\n[A]\r\ny=2\r\n[c\r\nz=3\r\n[d]junk\r\nw=4\r\n  [e]\r\nq=5\nr=6\rt=7\r\n"
        "#h=9\r\n[last]\r\nend=no newline";
    static const char *const keys[] = {"k1", "K1", "k2", " k2 ", "k3", "k4", "k5", "k6", "noeq", ";c", "c", "k7", "k8", "y"};
    static const char *const pairs[][2] = {{"A", "k1"}, {"b", "x"}, {" b ", "x"}, {" a ", "k1"}, {"c", "z"}, {"d", "w"},
                                           {"e", "q"}, {"e", "r"}, {"e", "t"}, {"e", "#h"}, {"last", "end"}, {"no", "k1"}};
    put(text, sizeof text - 1);
    for (int i = 0; i < 14; i++) {
        get("a", keys[i], "def", 100);
    }
    for (int i = 0; i < 12; i++) {
        get(pairs[i][0], pairs[i][1], "def", 100);
    }
    get("a", NULL, "def", 300);
    get("e", NULL, "def", 300);
    get("no", NULL, "def", 300);
    get(NULL, NULL, "def", 300);
    for (DWORD size = 0; size < 4; size++) {
        get("a", "k1", "def", size);
    }
    get("a", NULL, "def", 3);
    get("a", NULL, "def", 8);
    get(NULL, NULL, "def", 6);
    get("a", "zz", "trail  ", 100);
    get("a", "zz", "  lead", 100);
    get("a", "zz", "\"q\"", 100);
    get("a", "zz", NULL, 100);
}

static void numbers(void) {
    static const char text[] = "[n]\r\na=12\r\nb=-5\r\nc=0x1F\r\nd=12abc\r\ne=abc\r\nf=\r\ng= 7\r\nh=+3\r\ni=4294967295\r\n"
                               "j=99999999999\r\nk=\"9\"\r\nl=010\r\nm=0x\r\nn=- 5\r\n";
    put(text, sizeof text - 1);
    for (char key[2] = "a"; key[0] < 'p'; key[0]++) {
        SetLastError(5);
        UINT v = GetPrivateProfileIntA("n", key, -7, file);
        DWORD e = GetLastError();
        printf("%s: %d error %lu\n", key, (int)v, e);
    }
}

static void writing(void) {
    DeleteFileA(file);
    get("a", "k", "def", 100);
    put_entry("s", "k", "v");
    put_entry("s", "k2", "v2");
    put_entry("s", "k", "new");
    put_entry("t", "x", "1");
    put_entry("s", "k3", "v3");
    put_entry("S", "K2", "up");
    put_entry("s", " sp ", "  a b ");
    put_entry("s", "q", "\"z\"");
    put_entry("s", "k", NULL);
    put_entry("s", "nokey", NULL);
    put_entry("nosec", "k", NULL);
    put_entry("t", NULL, NULL);
    put_entry("none", NULL, NULL);
    put_entry("e", "k", "");
    put_entry("s", NULL, "v");
    static const char text[] = "top=1\r\n[a]\r\nx=1\r\n\r\n; c\r\n\r\n[b]\r\ny=2";
    put(text, sizeof text - 1);
    put_entry("a", "n", "1");
    put_entry("b", "n", "1");
    put_entry("b", "y", "3");
    put_entry("a", "x", "9");
    put_entry("c", "n", "1");
    put("[a]\nx=1\n[b]\ny=2\n", 16);
    put_entry("a", "n", "1");
    put_entry("a", "x", "22");
    put_entry("c", "z", "1");
    put("[a]\r\nx=1\r\n\r\n\r\n", 14);
    put_entry("a", "n", "1");
    put_entry("b", "n", "1");
    put("\xff\xfe[\0a\0]\0\r\0\n\0k\0=\0v\0\r\0\n\0", 22);
    get("a", "k", "def", 100);
    put_entry("a", "m", "2");
    put("[a]\r\nk=\xe4\r\n", 10);
    get("a", "k", "def", 100);
}

static void sections(void) {
    char b[100];
    put("[a]\r\nk=v\r\nb = 2\r\n; c\r\n\r\n[z]\r\n", 29);
    memset(b, '#', sizeof b);
    DWORD n = GetPrivateProfileSectionA("a", b, 100, file);
    printf("section: %lu <", n);
    show(b, n + 2);
    memset(b, '#', sizeof b);
    n = GetPrivateProfileSectionNamesA(b, 100, file);
    printf("> names: %lu <", n);
    show(b, n + 2);
    printf(">\n");
    BOOL ok = WritePrivateProfileSectionA("a", "p=1\0q=2\0", file);
    printf("replaced %d", ok);
    dump();
    ok = WritePrivateProfileSectionA("new", "p=1\0", file);
    printf("added %d", ok);
    dump();
    ok = WritePrivateProfileSectionA("a", NULL, file);
    printf("removed %d", ok);
    dump();
}

static void wide(void) {
    WCHAR path[MAX_PATH + 20], b[20];
    MultiByteToWideChar(CP_ACP, 0, file, -1, path, MAX_PATH + 20);
    BOOL ok = WritePrivateProfileStringW(L"w", L"k", L"0x10", path);
    DWORD n = GetPrivateProfileStringW(L"w", L"k", L"", b, 20, path);
    UINT v = GetPrivateProfileIntW(L"w", L"k", 0, path);
    printf("W: %d %lu [%ls] %u\n", ok, n, b, v);
    SetLastError(5);
    ok = WritePrivateProfileStringA("a", "k", "v", "no\\such\\folder\\x.ini");
    DWORD e = GetLastError();
    printf("no folder: %d error %lu\n", ok, e);
    char c[20];
    SetLastError(5);
    n = GetPrivateProfileStringA("a", "k", "d", c, 20, "no\\such\\folder\\x.ini");
    e = GetLastError();
    printf("no folder: %lu [%s] error %lu\n", n, c, e);
}

int main(void) {
    char temp[MAX_PATH];
    GetTempPathA(MAX_PATH, temp);
    sprintf(file, "%sk32ini%lu.ini", temp, GetCurrentProcessId());
    reading();
    numbers();
    writing();
    sections();
    wide();
    DeleteFileA(file);
    return 0;
}
