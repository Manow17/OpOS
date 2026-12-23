// GUIDs as text and back, ProgIDs, new GUIDs, the time.
// libs: ole32 advapi32
//
// Its own keys under HKEY_CURRENT_USER\Software\Classes go at the start and
// at the end.
#define COBJMACROS
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <objbase.h>
#include <stdio.h>
#include <string.h>

#define CLASS_A L"{6B1F0A52-0D3E-4B57-9C41-5E2D8A7710C1}"
#define CLASS_B L"{7B1F0A52-0D3E-4B57-9C41-5E2D8A7710C1}"
#define CLASS_C L"{8B1F0A52-0D3E-4B57-9C41-5E2D8A7710C1}"
#define ROOT L"Software\\Classes\\"
#define KEY_A ROOT L"CLSID\\" CLASS_A
#define KEY_B ROOT L"CLSID\\" CLASS_B
#define KEY_C ROOT L"CLSID\\" CLASS_C

static const GUID sample = {0x12345678, 0x9ABC, 0xDEF0, {0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF}};

static void ascii(const wchar_t *t)
{
    if (!t) {
        printf("(null)");
        return;
    }
    printf("\"");
    for (; *t; t++)
        printf(*t < 127 ? "%c" : "\\x%x", *t);
    printf("\"");
}

static void guid(const GUID *g)
{
    int i;
    printf("%08lx-%04x-%04x-", (unsigned long)g->Data1, g->Data2, g->Data3);
    for (i = 0; i < 8; i++)
        printf("%02x", g->Data4[i]);
}

static void unset(GUID *g)
{
    memset(g, 0xCC, sizeof *g);
}

static void from(const wchar_t *t)
{
    GUID g;
    HRESULT h;
    ascii(t);
    unset(&g);
    h = CLSIDFromString((LPOLESTR)t, &g);
    printf("\n  clsid %08lX ", (unsigned long)h);
    guid(&g);
    unset(&g);
    h = IIDFromString((LPOLESTR)t, &g);
    printf("\n  iid   %08lX ", (unsigned long)h);
    guid(&g);
    printf("\n");
}

static void prog(const char *what, const wchar_t *t)
{
    GUID g;
    HRESULT h;
    unset(&g);
    h = CLSIDFromProgID(t, &g);
    printf("%s: %08lX ", what, (unsigned long)h);
    guid(&g);
    unset(&g);
    h = CLSIDFromProgIDEx(t, &g);
    printf("\n  ex     %08lX ", (unsigned long)h);
    guid(&g);
    unset(&g);
    h = CLSIDFromString((LPOLESTR)t, &g);
    printf("\n  string %08lX ", (unsigned long)h);
    guid(&g);
    printf("\n");
}

static void name(const char *what)
{
    GUID g;
    LPOLESTR t = (LPOLESTR)&g;
    HRESULT h;
    IIDFromString(CLASS_A, &g);
    h = ProgIDFromCLSID(&g, &t);
    printf("%s: %08lX ", what, (unsigned long)h);
    ascii(t);
    printf("\n");
    CoTaskMemFree(t);
}

static void put(const wchar_t *path, const wchar_t *value, DWORD type)
{
    HKEY k;
    LONG e = RegCreateKeyExW(HKEY_CURRENT_USER, path, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &k, NULL);
    if (!e && value)
        e = RegSetValueExW(k, NULL, 0, type, (const BYTE *)value, type == REG_DWORD ? 4 : (DWORD)(2 * wcslen(value) + 2));
    if (e)
        printf("registry: %ld\n", e);
    RegCloseKey(k);
}

static void drop(const wchar_t *path)
{
    RegDeleteTreeW(HKEY_CURRENT_USER, path);
}

// "Software\Classes\OpOS.TestChain<n>" and what follows.
static wchar_t *chain(int n, const wchar_t *rest)
{
    static wchar_t t[100];
    size_t at;
    wcscpy(t, ROOT L"OpOS.TestChain");
    at = wcslen(t);
    t[at] = (wchar_t)(L'a' + n);
    wcscpy(t + at + 1, rest);
    return t;
}

static void clean(void)
{
    int i;
    drop(ROOT L"OpOS.TestName");
    drop(ROOT L"OpOS.TestName.1");
    drop(ROOT L"OpOS.TestName.2");
    drop(KEY_A);
    drop(KEY_B);
    drop(KEY_C);
    for (i = 0; i < 12; i++)
        drop(chain(i, L""));
}

static void texts(void)
{
    static const wchar_t *const bad[] = {
        NULL,
        L"",
        L"{12345678-9ABC-DEF0-0123-456789ABCDEF}",
        L"{12345678-9abc-dEf0-0123-456789abcdef}",
        L"12345678-9ABC-DEF0-0123-456789ABCDEF",
        L"{12345678-9ABC-DEF0-0123-456789ABCDEF",
        L"{12345678-9ABC-DEF0-0123-456789ABCDEF} ",
        L" {12345678-9ABC-DEF0-0123-456789ABCDEF}",
        L"{12345678-9ABC-DEF0-0123-456789ABCDEF}x",
        L"{12345678-9ABC-DEF0-0123456789ABCDEF}",
        L"{12345678-9ABC-DEF0-01-23456789ABCDEF}",
        L"{G2345678-9ABC-DEF0-0123-456789ABCDEF}",
        L"{1234567G-9ABC-DEF0-0123-456789ABCDEF}",
        L"{12345678x9ABC-DEF0-0123-456789ABCDEF}",
        L"{12345678-9ABG-DEF0-0123-456789ABCDEF}",
        L"{12345678-9ABCxDEF0-0123-456789ABCDEF}",
        L"{12345678-9ABC-DEFG-0123-456789ABCDEF}",
        L"{12345678-9ABC-DEF0x0123-456789ABCDEF}",
        L"{12345678-9ABC-DEF0-0G23-456789ABCDEF}",
        L"{12345678-9ABC-DEF0-01G3-456789ABCDEF}",
        L"{12345678-9ABC-DEF0-0123x456789ABCDEF}",
        L"{12345678-9ABC-DEF0-0123-4G6789ABCDEF}",
        L"{12345678-9ABC-DEF0-0123-456789ABxDEF}",
        L"{12345678-9ABC-DEF0-0123-456789ABCDEG}",
        L"{12345678-9ABC-DEF0-0123-456789ABCDEF)",
        L"(12345678-9ABC-DEF0-0123-456789ABCDEF)",
        L"{12345678-9ABC-DEF0-0123-456789ABCDE}",
        L"{+2345678-9ABC-DEF0-0123-456789ABCDEF}",
        L"{\xFF11"
        L"2345678-9ABC-DEF0-0123-456789ABCDEF}",
        L"{123456789ABCDEF00123456789ABCDEF}",
        L"{}",
        L"{",
        L"OpOS.NoSuchName",
    };
    static const int rooms[] = {-1, 0, 1, 38, 39, 40, 63};
    wchar_t b[64];
    LPOLESTR t = NULL;
    HRESULT h;
    GUID g;
    unsigned i, j, n;
    printf("-- GUIDs as text\n");
    for (i = 0; i < sizeof rooms / sizeof *rooms; i++) {
        for (j = 0; j < 64; j++)
            b[j] = L'-';
        n = StringFromGUID2(&sample, b, rooms[i]);
        printf("room %d: %u ", rooms[i], n);
        for (j = 0; j < 41; j++)
            printf("%c", b[j] ? (char)b[j] : '.');
        printf("\n");
    }
    n = StringFromGUID2(&sample, NULL, 39);
    printf("to nowhere: %u\n", n);
    h = StringFromCLSID(&sample, &t);
    printf("StringFromCLSID: %08lX ", (unsigned long)h);
    ascii(t);
    printf("\n");
    CoTaskMemFree(t);
    h = StringFromIID(&sample, &t);
    printf("StringFromIID: %08lX ", (unsigned long)h);
    ascii(t);
    printf("\n");
    CoTaskMemFree(t);
    h = StringFromCLSID(&sample, NULL);
    printf("to nowhere: %08lX\n", (unsigned long)h);
    h = StringFromIID(&sample, NULL);
    printf("to nowhere: %08lX\n", (unsigned long)h);
    printf("-- and back\n");
    for (i = 0; i < sizeof bad / sizeof *bad; i++)
        from(bad[i]);
    h = CLSIDFromString((LPOLESTR)CLASS_A, NULL);
    printf("to nowhere: %08lX\n", (unsigned long)h);
    h = IIDFromString((LPOLESTR)CLASS_A, NULL);
    printf("to nowhere: %08lX\n", (unsigned long)h);
    for (i = n = 0; i < 1000; i++) {
        GUID back;
        CoCreateGuid(&g);
        StringFromGUID2(&g, b, 64);
        CLSIDFromString(b, &back);
        n += memcmp(&g, &back, sizeof g) != 0;
    }
    printf("1000 new ones there and back: %u wrong\n", n);
}

static void names(void)
{
    static wchar_t longest[400];
    GUID g;
    LPOLESTR t;
    HRESULT h;
    int i;
    printf("-- ProgIDs\n");
    h = CLSIDFromProgID(NULL, &g);
    printf("null: %08lX\n", (unsigned long)h);
    h = CLSIDFromProgID(L"OpOS.TestName", NULL);
    printf("to nowhere: %08lX\n", (unsigned long)h);
    h = CLSIDFromProgIDEx(NULL, &g);
    printf("null: %08lX\n", (unsigned long)h);
    h = CLSIDFromProgIDEx(L"OpOS.TestName", NULL);
    printf("to nowhere: %08lX\n", (unsigned long)h);
    h = ProgIDFromCLSID(NULL, &t);
    printf("null: %08lX\n", (unsigned long)h);
    h = ProgIDFromCLSID(&sample, NULL);
    printf("to nowhere: %08lX\n", (unsigned long)h);
    prog("empty", L"");
    prog("none", L"OpOS.TestName");
    prog("a CLSID", CLASS_A);
    put(ROOT L"OpOS.TestName", L"A test", REG_SZ);
    prog("no CLSID key", L"OpOS.TestName");
#define CLSID_KEY ROOT L"OpOS.TestName\\CLSID"
#define CURVER ROOT L"OpOS.TestName\\CurVer"
    put(CLSID_KEY, NULL, 0);
    prog("CLSID without a value", L"OpOS.TestName");
    put(CLSID_KEY, L"", REG_SZ);
    prog("CLSID empty", L"OpOS.TestName");
    put(CLSID_KEY, L"garbage", REG_SZ);
    prog("CLSID garbage", L"OpOS.TestName");
    put(CLSID_KEY, CLASS_A L" ", REG_SZ);
    prog("CLSID and a space", L"OpOS.TestName");
    put(CLSID_KEY, CLASS_A, REG_EXPAND_SZ);
    prog("CLSID to expand", L"OpOS.TestName");
    put(CLSID_KEY, CLASS_A, REG_DWORD);
    prog("CLSID a number", L"OpOS.TestName");
    put(CLSID_KEY, CLASS_A, REG_SZ);
    prog("CLSID", L"OpOS.TestName");
    prog("lower case", L"opos.testname");
    prog("a space after", L"OpOS.TestName ");
    prog("a path", L"OpOS.TestName\\CLSID");
    put(CURVER, L"OpOS.TestName.1", REG_SZ);
    put(ROOT L"OpOS.TestName.1\\CLSID", CLASS_B, REG_SZ);
    prog("CLSID and CurVer", L"OpOS.TestName");
    put(CLSID_KEY, L"garbage", REG_SZ);
    prog("CLSID garbage and CurVer", L"OpOS.TestName");
    put(CLSID_KEY, CLASS_A, REG_DWORD);
    prog("CLSID a number and CurVer", L"OpOS.TestName");
    drop(CLSID_KEY);
    prog("CurVer", L"OpOS.TestName");
    put(CURVER, L"OpOS.TestName.2", REG_SZ);
    prog("CurVer to none", L"OpOS.TestName");
    put(CURVER, L"OpOS.TestName", REG_SZ);
    prog("CurVer in a circle", L"OpOS.TestName");
    put(CURVER, L"OpOS.TestName.1", REG_EXPAND_SZ);
    prog("CurVer to expand", L"OpOS.TestName");
    for (i = 0; i < 11; i++) {
        put(chain(i, L"\\CLSID"), CLASS_C, REG_SZ);
        h = CLSIDFromProgID(L"OpOS.TestChaina", &g);
        printf("%d steps: %08lX %08lx\n", i, (unsigned long)h, (unsigned long)g.Data1);
        drop(chain(i, L"\\CLSID"));
        {
            wchar_t next[40];
            wcscpy(next, chain(i + 1, L"") + wcslen(ROOT));
            put(chain(i, L"\\CurVer"), next, REG_SZ);
        }
    }
    printf("-- names of a class\n");
    name("no class");
    put(KEY_A, L"A test", REG_SZ);
    name("no name");
    put(KEY_A L"\\VersionIndependentProgID", L"OpOS.TestName", REG_SZ);
    name("only the one without a version");
    put(KEY_A L"\\ProgID", NULL, 0);
    name("no value");
    put(KEY_A L"\\ProgID", L"", REG_SZ);
    name("empty");
    put(KEY_A L"\\ProgID", CLASS_A, REG_DWORD);
    name("a number");
    put(KEY_A L"\\ProgID", L"%OpOSTest%.%NoSuchThing%", REG_EXPAND_SZ);
    SetEnvironmentVariableW(L"OpOSTest", L"Expanded");
    name("to expand");
    for (i = 0; i < 399; i++)
        longest[i] = (wchar_t)(L'a' + i % 26);
    put(KEY_A L"\\ProgID", longest, REG_SZ);
    name("long");
    put(KEY_A L"\\ProgID", L"OpOS.One", REG_SZ);
    name("a name");
    printf("-- TreatAs\n");
    put(CLSID_KEY, CLASS_A, REG_SZ);
#define BOTH(what)               \
    prog(what, L"OpOS.TestName"); \
    name(what)
    put(KEY_A L"\\TreatAs", CLASS_B, REG_SZ);
    BOTH("to none");
    put(KEY_B, L"Another test", REG_SZ);
    BOTH("to one without a name");
    put(KEY_B L"\\ProgID", L"", REG_SZ);
    BOTH("to one with an empty name");
    put(KEY_B L"\\ProgID", CLASS_A, REG_DWORD);
    BOTH("to one with a number");
    put(KEY_B L"\\ProgID", L"OpOS.Two", REG_SZ);
    BOTH("to one with a name");
    put(KEY_B L"\\TreatAs", CLASS_C, REG_SZ);
    put(KEY_C L"\\ProgID", L"OpOS.Three", REG_SZ);
    BOTH("two steps");
    put(KEY_A L"\\TreatAs", CLASS_B, REG_EXPAND_SZ);
    BOTH("to expand");
    put(KEY_A L"\\TreatAs", L"garbage", REG_SZ);
    BOTH("garbage");
    put(KEY_A L"\\TreatAs", L"", REG_SZ);
    BOTH("empty");
    put(KEY_A L"\\TreatAs", CLASS_A, REG_SZ);
    BOTH("itself");
    put(KEY_A L"\\TreatAs", CLASS_B, REG_SZ);
    put(KEY_B L"\\TreatAs", CLASS_A, REG_SZ);
    BOTH("a circle");
}

static void rest(void)
{
    FILETIME now, then;
    ULARGE_INTEGER a, b;
    GUID g, last;
    HRESULT h;
    int i, good = 0;
    printf("-- new GUIDs, the time\n");
    h = CoCreateGuid(NULL);
    printf("to nowhere: %08lX\n", (unsigned long)h);
    memset(&last, 0, sizeof last);
    for (i = 0; i < 100; i++) {
        h = CoCreateGuid(&g);
        good += h == S_OK && g.Data3 >> 12 == 4 && g.Data4[0] >> 6 == 2 && memcmp(&g, &last, sizeof g) != 0;
        last = g;
    }
    printf("random ones: %d\n", good);
    h = CoFileTimeNow(NULL);
    printf("to nowhere: %08lX\n", (unsigned long)h);
    h = CoFileTimeNow(&now);
    GetSystemTimeAsFileTime(&then);
    a.LowPart = now.dwLowDateTime;
    a.HighPart = now.dwHighDateTime;
    b.LowPart = then.dwLowDateTime;
    b.HighPart = then.dwHighDateTime;
    printf("CoFileTimeNow: %08lX, within a second %d\n", (unsigned long)h, b.QuadPart + 10000000 - a.QuadPart < 20000000);
}

int main(void)
{
    // The names are one program's at a time, until it ends.
    WaitForSingleObject(CreateMutexA(NULL, FALSE, "OpOS.TestNames"), INFINITE);
    clean();
    texts();
    names();
    clean();
    rest();
    return 0;
}
