/* The registry API (advapi32 Reg*), ANSI and wide: keys, values of every
 * type, sizes and error codes, enumeration order, deleted keys, volatile
 * keys, access rights and the predefined handles.
 *
 * Everything happens below HKEY_CURRENT_USER\Software\OpOS-RegTest, which
 * is deleted at the start and at the end. Nothing else is written; other
 * keys are only opened for reading, and their contents are not printed. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#ifdef _MSC_VER
#pragma comment(lib, "advapi32.lib")
#endif

#define ROOT "Software\\OpOS-RegTest"

static void r(const char *what, LONG e)
{
    printf("%-46s %ld\n", what, e);
}

/* A wide name: ASCII as is, anything else as \uXXXX. */
static void wname(const WCHAR *s, DWORD n)
{
    DWORD i;
    for (i = 0; i < n; i++) {
        if (s[i] >= 0x20 && s[i] < 0x7F)
            putchar((char)s[i]);
        else
            printf("\\u%04X", (unsigned)s[i]);
    }
}

static void hex(const BYTE *b, DWORD n)
{
    DWORD i;
    for (i = 0; i < n; i++)
        printf("%02X", b[i]);
}

static HKEY create(HKEY parent, const char *name)
{
    HKEY k = NULL;
    DWORD disp = 0;
    LONG e = RegCreateKeyExA(parent, name, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &k, &disp);
    printf("create %-39s %ld disposition %lu\n", name, e, disp);
    return k;
}

static void info(HKEY k, const char *what)
{
    DWORD sub = 0, maxsub = 0, maxcls = 0, vals = 0, maxname = 0, maxdata = 0;
    LONG e = RegQueryInfoKeyA(k, NULL, NULL, NULL, &sub, &maxsub, &maxcls, &vals, &maxname, &maxdata, NULL, NULL);
    printf("info %-20s %ld: subkeys %lu (longest %lu, class %lu), values %lu (longest name %lu, data %lu)\n", what, e, sub, maxsub, maxcls, vals, maxname, maxdata);
}

/* Lists the subkeys in the order they enumerate. A subkey named skip is
   left out of the list and only counted: where Windows enumerates volatile
   keys among the saved ones differs between its builds (after the saved
   ones on the builds this test was first compared on, sorted in with them
   on build 26300.10251). */
static void list_keys_but(HKEY k, const WCHAR *skip)
{
    WCHAR name[300];
    DWORD i, n;
    LONG e;
    int skipped = 0;
    printf("subkeys:");
    for (i = 0;; i++) {
        n = 300;
        e = RegEnumKeyExW(k, i, name, &n, NULL, NULL, NULL, NULL);
        if (e != ERROR_SUCCESS)
            break;
        if (skip && lstrcmpW(name, skip) == 0) {
            skipped++;
            continue;
        }
        printf(" ");
        wname(name, n);
    }
    printf(" (end %ld)", e);
    if (skip)
        printf(", and the left-out one %d times", skipped);
    printf("\n");
}

static void list_keys(HKEY k)
{
    list_keys_but(k, NULL);
}

static void list_values(HKEY k)
{
    char name[300];
    BYTE data[256];
    DWORD i, n, type, size;
    LONG e;
    for (i = 0;; i++) {
        n = sizeof name;
        size = sizeof data;
        e = RegEnumValueA(k, i, name, &n, NULL, &type, data, &size);
        if (e != ERROR_SUCCESS)
            break;
        printf("  value %lu \"%s\" (%lu) type %lu size %lu: ", i, name, n, type, size);
        hex(data, size < 24 ? size : 24);
        printf("\n");
    }
    printf("  end of values %ld\n", e);
}

/* Query with a buffer of `room` bytes pre-filled with 'X'; prints the
 * result, the size and the first `show` bytes of the buffer. */
static void qa(HKEY t, const char *name, DWORD room, DWORD show)
{
    BYTE buf[128];
    DWORD size = room, type = 0;
    LONG e;
    memset(buf, 'X', sizeof buf);
    e = RegQueryValueExA(t, name, NULL, &type, room ? buf : NULL, &size);
    printf("  A %-6s room %3lu: %ld size %lu: ", name, room, e, size);
    hex(buf, show);
    printf("\n");
}

static void qw(HKEY t, const WCHAR *name, DWORD room, DWORD show)
{
    BYTE buf[128];
    DWORD size = room, type = 0;
    LONG e;
    memset(buf, 'X', sizeof buf);
    e = RegQueryValueExW(t, name, NULL, &type, room ? buf : NULL, &size);
    printf("  W ");
    wname(name, (DWORD)wcslen(name));
    printf(" room %3lu: %ld size %lu: ", room, e, size);
    hex(buf, show);
    printf("\n");
}

static void ga(HKEY t, const char *name, DWORD flags, DWORD room, DWORD show)
{
    BYTE buf[256];
    DWORD size = room, type = 0;
    LONG e;
    memset(buf, 'X', sizeof buf);
    e = RegGetValueA(t, NULL, name, flags, &type, room ? buf : NULL, &size);
    printf("  get A %-6s room %3lu: %ld type %lu size %lu: ", name, room, e, type, size);
    hex(buf, show);
    printf("\n");
}

static void gw(HKEY t, const WCHAR *name, DWORD flags, DWORD room, DWORD show)
{
    BYTE buf[256];
    DWORD size = room, type = 0;
    LONG e;
    memset(buf, 'X', sizeof buf);
    e = RegGetValueW(t, NULL, name, flags, &type, room ? buf : NULL, &size);
    printf("  get W ");
    wname(name, (DWORD)wcslen(name));
    printf(" room %3lu: %ld type %lu size %lu: ", room, e, type, size);
    hex(buf, show);
    printf("\n");
}

/* How sizes and buffers behave at the edges: strings without a NUL, ANSI
 * conversion, expansion that shrinks or grows, short enumeration buffers. */
static void quirks(HKEY t)
{
    static const WCHAR grow[] = L"%OPOS_LONG%";
    static const WCHAR multi_nonul[] = {'a', 0, 'b'};
    char name[16];
    WCHAR wname_buf[16];
    BYTE data[64];
    DWORD n, size, type, k, i;
    LONG e, x;

    printf("quirks:\n");
    for (k = 0; k <= 10; k += 2)
        qw(t, L"NoNul", k == 0 ? 0 : k - 2 + 6, 10);
    qw(t, L"NoNul", 7, 10);
    qa(t, "NoNul", 0, 0);
    for (k = 2; k <= 6; k++)
        qa(t, "NoNul", k, 6);
    for (k = 4; k <= 14; k += 2)
        qa(t, "Text", k, 14);
    qa(t, "Wide", 10, 20);
    qa(t, "Wide", 20, 20);
    r("set MultiNoNul (W)", RegSetValueExW(t, L"MultiNoNul", 0, REG_MULTI_SZ, (const BYTE *)multi_nonul, sizeof multi_nonul));
    qw(t, L"MultiNoNul", 64, 12);
    qw(t, L"MultiNoNul", 8, 12);
    gw(t, L"MultiNoNul", RRF_RT_ANY, 64, 12);
    r("set Odd (W, 5 bytes)", RegSetValueExW(t, L"Odd", 0, REG_SZ, (const BYTE *)L"ab", 5));
    qw(t, L"Odd", 64, 10);
    gw(t, L"Odd", RRF_RT_ANY, 64, 10);
    r("set EmptySz (W, 0 bytes)", RegSetValueExW(t, L"EmptySz", 0, REG_SZ, NULL, 0));
    qw(t, L"EmptySz", 0, 0);
    qw(t, L"EmptySz", 64, 4);
    qa(t, "EmptySz", 64, 4);
    gw(t, L"EmptySz", RRF_RT_ANY, 64, 4);
    r("delete EmptySz", RegDeleteValueA(t, "EmptySz"));
    r("delete Odd", RegDeleteValueA(t, "Odd"));
    r("delete MultiNoNul", RegDeleteValueA(t, "MultiNoNul"));

    gw(t, L"Text", RRF_RT_ANY, 0, 0);
    gw(t, L"Text", RRF_RT_ANY, 12, 14);
    gw(t, L"Text", RRF_RT_ANY, 10, 14);
    gw(t, L"NoNul", RRF_RT_ANY, 0, 0);
    gw(t, L"NoNul", RRF_RT_ANY, 8, 10);
    ga(t, "Text", RRF_RT_ANY, 0, 0);
    ga(t, "Text", RRF_RT_ANY, 6, 8);
    ga(t, "Text", RRF_RT_ANY, 5, 8);
    ga(t, "NoNul", RRF_RT_ANY, 0, 0);
    ga(t, "NoNul", RRF_RT_ANY, 4, 6);
    gw(t, L"Path", RRF_RT_ANY, 0, 0);
    gw(t, L"Path", RRF_RT_ANY, 26, 40);
    gw(t, L"Path", RRF_RT_ANY, 30, 40);
    gw(t, L"Path", RRF_RT_ANY, 24, 40);
    ga(t, "Path", RRF_RT_ANY, 64, 24);
    ga(t, "Path", RRF_RT_ANY, 13, 24);
    ga(t, "Path", RRF_RT_ANY, 12, 24);

    SetEnvironmentVariableW(L"OPOS_LONG", L"0123456789abcdefghijklmnopqrstuvwxyzABCD");
    r("set Grow (W)", RegSetValueExW(t, L"Grow", 0, REG_EXPAND_SZ, (const BYTE *)grow, sizeof grow));
    gw(t, L"Grow", RRF_RT_ANY, 0, 0);
    gw(t, L"Grow", RRF_RT_ANY, 200, 84);
    gw(t, L"Grow", RRF_RT_ANY, 82, 84);
    gw(t, L"Grow", RRF_RT_ANY, 80, 84);
    gw(t, L"Grow", RRF_RT_ANY, 30, 32);
    gw(t, L"Grow", RRF_RT_ANY, 24, 26);
    ga(t, "Grow", RRF_RT_ANY, 0, 0);
    ga(t, "Grow", RRF_RT_ANY, 100, 44);
    ga(t, "Grow", RRF_RT_ANY, 41, 44);
    ga(t, "Grow", RRF_RT_ANY, 20, 22);
    gw(t, L"Grow", RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND, 0, 0);
    r("delete Grow", RegDeleteValueA(t, "Grow"));

    /* Enumeration: what a short buffer leaves behind. Value 1 is "Wide". */
    for (i = 0; i < 4; i++) {
        static const DWORD names[] = {4, 5, 16, 16};
        static const DWORD rooms[] = {64, 64, 2, 0};
        memset(name, '#', sizeof name);
        memset(data, '#', sizeof data);
        n = names[i];
        size = rooms[i];
        type = 99;
        e = RegEnumValueA(t, 1, name, &n, NULL, &type, rooms[i] ? data : NULL, &size);
        printf("  enum A name room %lu data room %lu: %ld count %lu type %lu size %lu name ", names[i], rooms[i], e, n, type, size);
        hex((BYTE *)name, 6);
        printf(" data ");
        hex(data, 4);
        printf("\n");
        for (x = 0; x < 16; x++)
            wname_buf[x] = '#';
        memset(data, '#', sizeof data);
        n = names[i];
        size = rooms[i] * 2;
        type = 99;
        e = RegEnumValueW(t, 1, wname_buf, &n, NULL, &type, rooms[i] ? data : NULL, &size);
        printf("  enum W name room %lu data room %lu: %ld count %lu type %lu size %lu name ", names[i], rooms[i] * 2, e, n, type, size);
        hex((BYTE *)wname_buf, 12);
        printf(" data ");
        hex(data, 4);
        printf("\n");
    }
    {
        HKEY s = create(t, "Sub");
        RegCloseKey(s);
        memset(name, '#', sizeof name);
        n = 2;
        e = RegEnumKeyExA(t, 0, name, &n, NULL, NULL, NULL, NULL);
        printf("  enum key A, 2-byte name buffer: %ld count %lu name %02X%02X%02X\n", e, n, (BYTE)name[0], (BYTE)name[1], (BYTE)name[2]);
        n = 3;
        e = RegEnumKeyExA(t, 0, name, &n, NULL, NULL, NULL, NULL);
        printf("  enum key A, 3-byte name buffer: %ld count %lu name %02X%02X%02X%02X\n", e, n, (BYTE)name[0], (BYTE)name[1], (BYTE)name[2], (BYTE)name[3]);
        r("  delete Sub", RegDeleteKeyA(t, "Sub"));
    }
}

static void values(HKEY t)
{
    static const WCHAR wsz[] = L"wide text";
    static const char multi[] = "one\0two\0\0";
    static const BYTE bin[10] = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10};
    static const WCHAR expand[] = L"%OPOS_REGTEST%\\bin";
    DWORD dw = 42, type, size;
    ULONGLONG qw = 0x1122334455667788ULL;
    BYTE buf[64];
    WCHAR wbuf[64];
    char abuf[64];
    LONG e;

    r("set REG_SZ (A)", RegSetValueExA(t, "Text", 0, REG_SZ, (const BYTE *)"hello", 6));
    r("set REG_SZ (W)", RegSetValueExW(t, L"Wide", 0, REG_SZ, (const BYTE *)wsz, sizeof wsz));
    r("set REG_DWORD", RegSetValueExA(t, "Number", 0, REG_DWORD, (const BYTE *)&dw, 4));
    r("set REG_QWORD", RegSetValueExA(t, "Big number", 0, REG_QWORD, (const BYTE *)&qw, 8));
    r("set REG_BINARY", RegSetValueExA(t, "Bytes", 0, REG_BINARY, bin, sizeof bin));
    r("set REG_BINARY (4 bytes)", RegSetValueExA(t, "Four", 0, REG_BINARY, bin, 4));
    r("set REG_MULTI_SZ (A)", RegSetValueExA(t, "Multi", 0, REG_MULTI_SZ, (const BYTE *)multi, sizeof multi));
    r("set REG_EXPAND_SZ (W)", RegSetValueExW(t, L"Path", 0, REG_EXPAND_SZ, (const BYTE *)expand, sizeof expand));
    r("set REG_SZ without NUL (W)", RegSetValueExW(t, L"NoNul", 0, REG_SZ, (const BYTE *)L"abc", 6));
    r("set REG_SZ Latin-1 (A)", RegSetValueExA(t, "Latin", 0, REG_SZ, (const BYTE *)"Gr\xFC\xDF" "e", 6));
    r("set empty REG_BINARY", RegSetValueExA(t, "Empty", 0, REG_BINARY, NULL, 0));
    r("set default value", RegSetValueExA(t, NULL, 0, REG_SZ, (const BYTE *)"default", 8));
    r("replace Number (same place)", RegSetValueExA(t, "NUMBER", 0, REG_DWORD, (const BYTE *)&dw, 4));
    list_values(t);

    /* Sizes: without a buffer, too small, exact. */
    size = 0;
    e = RegQueryValueExA(t, "Text", NULL, &type, NULL, &size);
    printf("query Text, no buffer: %ld type %lu size %lu\n", e, type, size);
    size = 3;
    e = RegQueryValueExA(t, "Text", NULL, &type, buf, &size);
    printf("query Text, 3 bytes: %ld size %lu\n", e, size);
    size = sizeof buf;
    memset(buf, 'X', sizeof buf);
    e = RegQueryValueExA(t, "Text", NULL, &type, buf, &size);
    printf("query Text: %ld size %lu \"%s\" next %c\n", e, size, (char *)buf, buf[size]);
    size = 0;
    e = RegQueryValueExW(t, L"Text", NULL, &type, NULL, &size);
    printf("query Text (W), no buffer: %ld size %lu\n", e, size);
    size = sizeof wbuf;
    e = RegQueryValueExW(t, L"Wide", NULL, &type, (BYTE *)wbuf, &size);
    printf("query Wide (W): %ld size %lu: ", e, size);
    wname(wbuf, size / 2);
    printf("\n");
    size = sizeof abuf;
    e = RegQueryValueExA(t, "Wide", NULL, &type, (BYTE *)abuf, &size);
    printf("query Wide (A): %ld size %lu \"%s\"\n", e, size, abuf);
    size = 0;
    e = RegQueryValueExA(t, "Wide", NULL, &type, NULL, &size);
    printf("query Wide (A), no buffer: %ld size %lu\n", e, size);
    size = 4;
    e = RegQueryValueExA(t, "Wide", NULL, &type, (BYTE *)abuf, &size);
    printf("query Wide (A), 4 bytes: %ld size %lu\n", e, size);
    size = sizeof buf;
    e = RegQueryValueExA(t, "Latin", NULL, &type, buf, &size);
    printf("query Latin (A): %ld size %lu: ", e, size);
    hex(buf, size);
    size = sizeof wbuf;
    e = RegQueryValueExW(t, L"Latin", NULL, &type, (BYTE *)wbuf, &size);
    printf("; (W): %ld size %lu: ", e, size);
    wname(wbuf, size / 2);
    printf("\n");
    size = sizeof buf;
    e = RegQueryValueExA(t, "Multi", NULL, &type, buf, &size);
    printf("query Multi (A): %ld type %lu size %lu: ", e, type, size);
    hex(buf, size);
    size = sizeof buf;
    e = RegQueryValueExW(t, L"Multi", NULL, &type, buf, &size);
    printf("; (W) size %lu\n", size);
    size = sizeof wbuf;
    memset(wbuf, 0x58, sizeof wbuf);
    e = RegQueryValueExW(t, L"NoNul", NULL, &type, (BYTE *)wbuf, &size);
    printf("query NoNul (W): %ld size %lu next %04X\n", e, size, (unsigned)wbuf[size / 2]);
    size = sizeof buf;
    e = RegQueryValueExA(t, NULL, NULL, &type, buf, &size);
    printf("query default: %ld type %lu \"%s\"\n", e, type, (char *)buf);
    size = sizeof buf;
    e = RegQueryValueExA(t, "Empty", NULL, &type, buf, &size);
    printf("query Empty: %ld type %lu size %lu\n", e, type, size);
    size = sizeof buf;
    r("query a missing value", RegQueryValueExA(t, "Missing", NULL, &type, buf, &size));
    r("query with data but no size", RegQueryValueExA(t, "Text", NULL, &type, buf, NULL));
    r("query with only the name", RegQueryValueExA(t, "Text", NULL, NULL, NULL, NULL));

    /* RegGetValue: types, expansion, termination, zero on failure. */
    SetEnvironmentVariableW(L"OPOS_REGTEST", L"C:\\Tools");
    size = sizeof wbuf;
    e = RegGetValueW(t, NULL, L"Path", RRF_RT_REG_SZ, &type, wbuf, &size);
    printf("get Path expanded: %ld type %lu size %lu: ", e, type, size);
    wname(wbuf, size / 2);
    printf("\n");
    size = sizeof wbuf;
    e = RegGetValueW(t, NULL, L"Path", RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND, &type, wbuf, &size);
    printf("get Path raw: %ld type %lu size %lu\n", e, type, size);
    size = 0;
    e = RegGetValueA(t, NULL, "Path", RRF_RT_ANY, &type, NULL, &size);
    printf("get Path (A), no buffer: %ld type %lu size %lu\n", e, type, size);
    size = sizeof wbuf;
    r("get Path asking for REG_EXPAND_SZ", RegGetValueW(t, NULL, L"Path", RRF_RT_REG_EXPAND_SZ, &type, wbuf, &size));
    size = sizeof buf;
    e = RegGetValueA(t, NULL, "Number", RRF_RT_DWORD, &type, buf, &size);
    printf("get Number as DWORD: %ld type %lu size %lu\n", e, type, size);
    size = sizeof buf;
    e = RegGetValueA(t, NULL, "Four", RRF_RT_DWORD, &type, buf, &size);
    printf("get Four as DWORD: %ld type %lu size %lu\n", e, type, size);
    size = sizeof buf;
    r("get Bytes as DWORD", RegGetValueA(t, NULL, "Bytes", RRF_RT_DWORD, &type, buf, &size));
    size = sizeof buf;
    r("get Number as string", RegGetValueA(t, NULL, "Number", RRF_RT_REG_SZ, &type, buf, &size));
    size = sizeof buf;
    e = RegGetValueA(t, NULL, "Big number", RRF_RT_QWORD, &type, buf, &size);
    printf("get Big number as QWORD: %ld type %lu size %lu\n", e, type, size);
    size = sizeof wbuf;
    e = RegGetValueW(t, NULL, L"NoNul", RRF_RT_REG_SZ, &type, wbuf, &size);
    printf("get NoNul: %ld size %lu last %04X\n", e, size, (unsigned)wbuf[size / 2 - 1]);
    size = 6;
    e = RegGetValueW(t, NULL, L"NoNul", RRF_RT_REG_SZ, &type, wbuf, &size);
    printf("get NoNul, 6 bytes: %ld size %lu\n", e, size);
    size = 4;
    memset(buf, 0x77, sizeof buf);
    e = RegGetValueA(t, NULL, "Text", RRF_RT_REG_SZ | RRF_ZEROONFAILURE, &type, buf, &size);
    printf("get Text, 4 bytes, zero on failure: %ld size %lu bytes %02X%02X%02X%02X%02X\n", e, size, buf[0], buf[1], buf[2], buf[3], buf[4]);
    size = sizeof buf;
    r("get with no type flags", RegGetValueA(t, NULL, "Text", 0, &type, buf, &size));
    size = sizeof buf;
    r("get a missing value", RegGetValueA(t, NULL, "Missing", RRF_RT_ANY, &type, buf, &size));
    size = sizeof buf;
    e = RegGetValueA(HKEY_CURRENT_USER, ROOT "\\Values", "Text", RRF_RT_REG_SZ, &type, buf, &size);
    printf("get through a subkey path: %ld \"%s\"\n", e, (char *)buf);

    /* Enumeration with short buffers. */
    {
        char name[4];
        DWORD n = sizeof name;
        size = sizeof buf;
        e = RegEnumValueA(t, 0, name, &n, NULL, &type, buf, &size);
        printf("enum value 0, 4-character name buffer: %ld\n", e);
        n = sizeof abuf;
        size = 2;
        e = RegEnumValueA(t, 1, abuf, &n, NULL, &type, buf, &size);
        printf("enum value 1, 2-byte data buffer: %ld name \"%s\" size %lu\n", e, abuf, size);
        n = sizeof abuf;
        size = 0;
        e = RegEnumValueA(t, 1, abuf, &n, NULL, &type, NULL, &size);
        printf("enum value 1, no data buffer: %ld size %lu\n", e, size);
        r("enum value past the end", RegEnumValueA(t, 99, abuf, &n, NULL, &type, NULL, NULL));
    }

    quirks(t);

    /* Deleting values. */
    r("delete value Bytes", RegDeleteValueA(t, "bytes"));
    r("delete value Bytes again", RegDeleteValueA(t, "Bytes"));
    r("delete the default value", RegDeleteValueW(t, NULL));
    list_values(t);
    info(t, "Values");
    {
        DWORD i, n;
        char name[64];
        for (;;) {
            n = sizeof name;
            if (RegEnumValueA(t, 0, name, &n, NULL, NULL, NULL, NULL) != ERROR_SUCCESS)
                break;
            RegDeleteValueA(t, name);
        }
        (void)i;
    }
    info(t, "Values (emptied)");
}

/* Empty REG_EXPAND_SZ data. */
static void expand_edges(HKEY t)
{
    r("set empty REG_EXPAND_SZ", RegSetValueExW(t, L"e0", 0, REG_EXPAND_SZ, (const BYTE *)L"", 0));
    gw(t, L"e0", RRF_RT_ANY, 0, 0);
    gw(t, L"e0", RRF_RT_ANY, 16, 4);
    ga(t, "e0", RRF_RT_ANY, 0, 0);
    ga(t, "e0", RRF_RT_ANY, 16, 2);
    /* Odd lengths: half a character at the end (with and without a
       variable to expand). */
    r("set 7-byte REG_EXPAND_SZ", RegSetValueExW(t, L"e7", 0, REG_EXPAND_SZ, (const BYTE *)L"abcd", 7));
    gw(t, L"e7", RRF_RT_ANY, 0, 0);
    gw(t, L"e7", RRF_RT_ANY, 64, 12);
    gw(t, L"e7", RRF_RT_ANY | RRF_NOEXPAND, 64, 12);
    ga(t, "e7", RRF_RT_ANY, 64, 8);
    qw(t, L"e7", 64, 10);
    qw(t, L"e7", 7, 10);
    qw(t, L"e7", 0, 0);
    qa(t, "e7", 64, 8);
    qa(t, "e7", 0, 0);
    r("set 7-byte REG_SZ", RegSetValueExW(t, L"s7", 0, REG_SZ, (const BYTE *)L"abcd", 7));
    qw(t, L"s7", 64, 10);
    gw(t, L"s7", RRF_RT_ANY, 64, 12);
    qa(t, "s7", 64, 8);
    r("set 13-byte REG_EXPAND_SZ", RegSetValueExW(t, L"v13", 0, REG_EXPAND_SZ, (const BYTE *)L"%OS%xyz", 13));
    gw(t, L"v13", RRF_RT_ANY, 0, 0);
    gw(t, L"v13", RRF_RT_ANY, 64, 30);
    gw(t, L"v13", RRF_RT_ANY | RRF_NOEXPAND, 64, 16);
    ga(t, "v13", RRF_RT_ANY, 64, 16);
}

static void big_value(HKEY t)
{
    static BYTE data[100000], back[100000];
    DWORD i, size = sizeof back, type;
    unsigned sum = 0;
    LONG e;
    for (i = 0; i < sizeof data; i++)
        data[i] = (BYTE)(i * 7 + (i >> 8));
    r("set a 100000-byte value", RegSetValueExA(t, "Large", 0, REG_BINARY, data, sizeof data));
    e = RegQueryValueExA(t, "Large", NULL, &type, back, &size);
    for (i = 0; i < size; i++)
        sum = sum * 31 + back[i];
    printf("query it: %ld size %lu same %d checksum %08X\n", e, size, memcmp(data, back, sizeof data) == 0, sum);
    info(t, "Large");
}

static void keys(HKEY root)
{
    static const char *names[] = {"zeta", "Alpha", "beta", "ALPHA2", "_under", "Mixed Case", "a b", "\xC4rger", "1st", "~tilde"};
    HKEY k, c, h, v;
    DWORD i, n, disp;
    WCHAR wname_buf[8];
    char cls[32];
    LONG e;

    k = create(root, "Keys");
    for (i = 0; i < sizeof names / sizeof names[0]; i++) {
        c = create(k, names[i]);
        RegCloseKey(c);
    }
    list_keys(k);
    info(k, "Keys");
    n = 3;
    e = RegEnumKeyExW(k, 0, wname_buf, &n, NULL, NULL, NULL, NULL);
    printf("enum key 0, 3-character buffer: %ld count %lu\n", e, n);
    n = 8;
    r("enum key past the end", RegEnumKeyExW(k, 99, wname_buf, &n, NULL, NULL, NULL, NULL));
    {
        char a[16];
        n = sizeof a;
        e = RegEnumKeyExA(k, 0, a, &n, NULL, NULL, NULL, NULL);
        printf("enum key 0 (A): %ld \"%s\" count %lu\n", e, a, n);
        n = sizeof a;
        e = RegEnumKeyA(k, 1, a, n);
        printf("RegEnumKeyA 1: %ld \"%s\"\n", e, a);
    }

    /* Class names. */
    c = NULL;
    e = RegCreateKeyExA(k, "With class", 0, "MyClass", 0, KEY_ALL_ACCESS, NULL, &c, &disp);
    printf("create with a class: %ld disposition %lu\n", e, disp);
    n = sizeof cls;
    e = RegQueryInfoKeyA(c, cls, &n, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
    printf("its class: %ld \"%s\" length %lu\n", e, cls, n);
    n = 3;
    e = RegQueryInfoKeyA(c, cls, &n, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
    printf("its class, 3-byte buffer: %ld\n", e);
    {
        char a[32];
        DWORD an = sizeof a;
        FILETIME ft = {0, 0};
        n = sizeof cls;
        for (i = 0;; i++) {
            an = sizeof a;
            n = sizeof cls;
            e = RegEnumKeyExA(k, i, a, &an, NULL, cls, &n, &ft);
            if (e != ERROR_SUCCESS || strcmp(a, "With class") == 0)
                break;
        }
        printf("enum finds it: %ld \"%s\" class \"%s\" (%lu) time set %d\n", e, a, cls, n, ft.dwHighDateTime != 0);
    }
    RegCloseKey(c);
    info(k, "Keys + class");

    /* Paths: nested creation, case, separators. */
    c = create(root, "Deep\\one\\two\\three");
    RegCloseKey(c);
    e = RegOpenKeyExA(root, "DEEP\\ONE\\TWO", 0, KEY_READ, &h);
    r("open DEEP\\ONE\\TWO", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(h);
    h = (HKEY)1;
    r("open a missing key", RegOpenKeyExA(root, "Deep\\nope", 0, KEY_READ, &h));
    printf("handle after failure is NULL: %d\n", h == NULL);
    r("open below a missing key", RegOpenKeyExA(root, "Nope\\Deeper", 0, KEY_READ, &h));
    r("open with a leading backslash", RegOpenKeyExA(root, "\\Deep", 0, KEY_READ, &h));
    e = RegOpenKeyExA(root, "Deep\\", 0, KEY_READ, &h);
    r("open with a trailing backslash", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(h);
    e = RegOpenKeyExA(root, "Deep\\\\one", 0, KEY_READ, &h);
    r("open with a double backslash", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(h);
    {
        char long_name[300];
        memset(long_name, 'n', 255);
        long_name[255] = 0;
        e = RegCreateKeyExA(root, long_name, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &h, &disp);
        r("create a 255-character name", e);
        if (e == ERROR_SUCCESS) {
            RegCloseKey(h);
            r("delete it", RegDeleteKeyA(root, long_name));
        }
        long_name[255] = 'n';
        long_name[256] = 0;
        e = RegCreateKeyExA(root, long_name, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &h, &disp);
        r("create a 256-character name", e);
        if (e == ERROR_SUCCESS) {
            info(root, "with 256 characters");
            RegCloseKey(h);
            r("delete it", RegDeleteKeyA(root, long_name));
        }
        long_name[256] = 'n';
        long_name[257] = 0;
        r("create a 257-character name", RegCreateKeyExA(root, long_name, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &h, &disp));
        r("open a 257-character name", RegOpenKeyExA(root, long_name, 0, KEY_READ, &h));
        memset(long_name, 'v', 299);
        long_name[299] = 0;
        r("set a 299-character value name", RegSetValueExA(root, long_name, 0, REG_SZ, (const BYTE *)"", 1));
        r("delete it", RegDeleteValueA(root, long_name));
    }

    /* Deleting keys; handles to deleted keys. */
    r("delete Deep (has subkeys)", RegDeleteKeyA(root, "Deep"));
    e = RegOpenKeyExA(root, "Deep\\one\\two\\three", 0, KEY_ALL_ACCESS, &h);
    r("open three", e);
    r("delete three through its parent", RegDeleteKeyA(root, "Deep\\one\\two\\three"));
    r("set a value on the deleted key", RegSetValueExA(h, "x", 0, REG_SZ, (const BYTE *)"x", 2));
    r("query info of the deleted key", RegQueryInfoKeyA(h, NULL, NULL, NULL, &n, NULL, NULL, NULL, NULL, NULL, NULL, NULL));
    r("create below the deleted key", RegCreateKeyExA(h, "child", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &c, &disp));
    c = create(root, "Deep\\one\\two\\three");
    r("the old handle after re-creating", RegSetValueExA(h, "x", 0, REG_SZ, (const BYTE *)"x", 2));
    r("close the deleted key's handle", RegCloseKey(h));
    r("delete the new one with RegDeleteKeyEx", RegDeleteKeyExA(root, "Deep\\one\\two\\three", KEY_WOW64_64KEY, 0));
    RegCloseKey(c);
    r("delete a missing key", RegDeleteKeyA(root, "Deep\\one\\two\\three"));
    r("RegDeleteTree on Deep", RegDeleteTreeA(root, "Deep"));
    r("open Deep after", RegOpenKeyExA(root, "Deep", 0, KEY_READ, &h));

    /* Volatile keys. */
    e = RegCreateKeyExA(root, "Volatile", 0, NULL, REG_OPTION_VOLATILE, KEY_ALL_ACCESS, NULL, &v, &disp);
    printf("create a volatile key: %ld disposition %lu\n", e, disp);
    r("a saved key below it", RegCreateKeyExA(v, "saved", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &c, &disp));
    e = RegCreateKeyExA(v, "volatile too", 0, NULL, REG_OPTION_VOLATILE, KEY_ALL_ACCESS, NULL, &c, &disp);
    r("a volatile key below it", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(c);
    RegCloseKey(v);
    e = RegCreateKeyExA(k, "aaa volatile", 0, NULL, REG_OPTION_VOLATILE, KEY_ALL_ACCESS, NULL, &c, &disp);
    r("a volatile key among saved ones", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(c);
    list_keys_but(k, L"aaa volatile");

    /* Deleting the longest subkey keeps the "longest" figures; the last
     * one going resets them. */
    r("delete Mixed Case", RegDeleteKeyA(k, "Mixed Case"));
    info(k, "Keys - Mixed Case");
    r("RegDeleteTree of Keys' contents", RegDeleteTreeA(k, NULL));
    info(k, "Keys (emptied)");
    r("Keys itself is still there", RegOpenKeyExA(root, "Keys", 0, KEY_READ, &h));
    RegCloseKey(h);
    RegCloseKey(k);
}

static void access(HKEY root)
{
    HKEY k;
    DWORD size, type, n;
    BYTE buf[16];
    char name[16];
    r("open with KEY_READ", RegOpenKeyExA(root, "Values", 0, KEY_READ, &k));
    r("  set a value", RegSetValueExA(k, "x", 0, REG_SZ, (const BYTE *)"x", 2));
    r("  delete a value", RegDeleteValueA(k, "x"));
    size = sizeof buf;
    r("  query a value", RegQueryValueExA(k, "Large", NULL, &type, NULL, &size));
    RegCloseKey(k);
    r("open with KEY_SET_VALUE", RegOpenKeyExA(root, "Values", 0, KEY_SET_VALUE, &k));
    size = sizeof buf;
    r("  query a value", RegQueryValueExA(k, "Large", NULL, &type, buf, &size));
    n = sizeof name;
    r("  enumerate values", RegEnumValueA(k, 0, name, &n, NULL, NULL, NULL, NULL));
    n = sizeof name;
    r("  enumerate subkeys", RegEnumKeyExA(k, 0, name, &n, NULL, NULL, NULL, NULL));
    r("  set a value", RegSetValueExA(k, "x", 0, REG_SZ, (const BYTE *)"x", 2));
    r("  delete it", RegDeleteValueA(k, "x"));
    RegCloseKey(k);
}

static void predefined(void)
{
    HKEY k;
    LONG e;
    e = RegOpenKeyExA(HKEY_LOCAL_MACHINE, "SOFTWARE", 0, KEY_READ, &k);
    r("open HKLM\\SOFTWARE", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(k);
    e = RegOpenKeyExA(HKEY_LOCAL_MACHINE, "system", 0, KEY_READ, &k);
    r("open HKLM\\system", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(k);
    e = RegOpenKeyExA(HKEY_USERS, ".DEFAULT", 0, KEY_READ, &k);
    r("open HKU\\.DEFAULT", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(k);
    e = RegOpenKeyExW(HKEY_CLASSES_ROOT, NULL, 0, KEY_READ, &k);
    r("open HKCR", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(k);
    e = RegOpenKeyExW(HKEY_CURRENT_CONFIG, L"", 0, KEY_READ, &k);
    r("open HKCC", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(k);
    /* Zero-extended predefined handles (as some languages declare them). */
    e = RegOpenKeyExA((HKEY)(ULONG_PTR)0x80000002u, "SOFTWARE", 0, KEY_READ, &k);
    r("open zero-extended HKLM\\SOFTWARE", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(k);
    e = RegOpenKeyExW((HKEY)(ULONG_PTR)0x80000001u, L"Software", 0, KEY_READ, &k);
    r("open zero-extended HKCU\\Software", e);
    if (e == ERROR_SUCCESS)
        RegCloseKey(k);
    r("open HKLM\\No such key", RegOpenKeyExA(HKEY_LOCAL_MACHINE, "No such key", 0, KEY_READ, &k));
    r("close HKEY_CURRENT_USER", RegCloseKey(HKEY_CURRENT_USER));
    r("close NULL", RegCloseKey(NULL));
    r("open with a NULL result pointer", RegOpenKeyExA(HKEY_CURRENT_USER, "Software", 0, KEY_READ, NULL));
    k = NULL;
    e = RegOpenKeyA(HKEY_CURRENT_USER, NULL, &k);
    printf("RegOpenKeyA(HKCU, NULL): %ld same handle %d\n", e, k == HKEY_CURRENT_USER);
}

int main(void)
{
    HKEY root, t;
    DWORD disp = 0;
    LONG e;

    RegDeleteTreeA(HKEY_CURRENT_USER, ROOT);
    e = RegCreateKeyExA(HKEY_CURRENT_USER, ROOT, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &root, &disp);
    printf("create the test key: %ld disposition %lu\n", e, disp);
    if (e != ERROR_SUCCESS)
        return 1;
    e = RegCreateKeyExA(HKEY_CURRENT_USER, ROOT, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &t, &disp);
    printf("create it again: %ld disposition %lu\n", e, disp);
    RegCloseKey(t);
    info(root, "new key");

    t = create(root, "Values");
    values(t);
    expand_edges(t);
    RegCloseKey(t);
    /* A key of its own: once a key has had values, whether the longest
       value name counts the deleted ones differs between Windows builds
       (it does on 26300.10251). */
    t = create(root, "Big");
    big_value(t);
    RegCloseKey(t);
    keys(root);
    access(root);
    predefined();
    r("flush", RegFlushKey(root));

    RegCloseKey(root);
    r("delete the test key", RegDeleteTreeA(HKEY_CURRENT_USER, ROOT));
    r("open it after", RegOpenKeyExA(HKEY_CURRENT_USER, ROOT, 0, KEY_READ, &root));
    return 0;
}
