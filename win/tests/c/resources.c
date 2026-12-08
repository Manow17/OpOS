/* Resources (resources.rc): FindResource and FindResourceEx with numbers,
   names and "#n", the language each chooses, LoadResource, SizeofResource,
   LockResource, FreeResource, the enumerations, string tables (LoadString)
   and version information (GetFileVersionInfo, VerQueryValue), with their
   errors; in the program itself, in a DLL (resdll.dll, a helper), and in a
   copy of the program loaded as a data file and as an image resource;
   copies named as loaded modules in a directory of their own (data files
   and version information of those files, GetModuleHandle with paths).
   Addresses are printed as offsets from the module's base; no paths. */
// libs: user32 version
#include <windows.h>
#include <stdio.h>
#include <string.h>

static HMODULE me;
static char path[MAX_PATH];  /* the program */
static char copy[MAX_PATH];  /* a copy of it, loaded as data */
static char text[MAX_PATH];  /* a file that is no image */

static char *base_of(HMODULE h)
{
    return (char *)((ULONG_PTR)h & ~(ULONG_PTR)3);
}

/* What a lookup found: the data (the language it holds) or the error. */
static void found(const char *what, HMODULE h, HRSRC r, DWORD e)
{
    if (!r) {
        printf("  %s: NULL, error %lu\n", what, e);
        return;
    }
    HGLOBAL g = LoadResource(h, r);
    DWORD n = SizeofResource(h, r);
    printf("  %s: \"%s\", %lu bytes\n", what, (const char *)LockResource(g), n);
}

static void languages(void)
{
    static const int ids[] = {300, 301, 302, 304, 306, 307, 309, 310, 311, 312, 313, 314, 315};
    static const WORD langs[] = {0x0000, 0x0400, 0x0800, 0x0409, 0x0809, 0x0009, 0x0407, 0x0007, 0x0C07, 0x040C, 0x0411, 0x0412, 0x007F, 0x0401, 0x0801, 0x0001};
    printf("== languages\n");
    for (int i = 0; i < (int)(sizeof ids / sizeof ids[0]); i++) {
        char what[64];
        SetLastError(0xDEAD);
        HRSRC r = FindResourceA(NULL, MAKEINTRESOURCEA(ids[i]), (LPCSTR)RT_RCDATA);
        DWORD e = GetLastError();
        sprintf(what, "%d FindResourceA", ids[i]);
        found(what, NULL, r, e);
        SetLastError(0xDEAD);
        r = FindResourceW(NULL, MAKEINTRESOURCEW(ids[i]), (LPCWSTR)RT_RCDATA);
        e = GetLastError();
        sprintf(what, "%d FindResourceW", ids[i]);
        found(what, NULL, r, e);
        for (int k = 0; k < (int)(sizeof langs / sizeof langs[0]); k++) {
            SetLastError(0xDEAD);
            r = FindResourceExA(NULL, (LPCSTR)RT_RCDATA, MAKEINTRESOURCEA(ids[i]), langs[k]);
            e = GetLastError();
            sprintf(what, "%d language %04X", ids[i], langs[k]);
            found(what, NULL, r, e);
        }
    }
}

static void find_a(const char *what, const char *type, const char *name)
{
    SetLastError(0xDEAD);
    HRSRC r = FindResourceA(NULL, name, type);
    DWORD e = GetLastError();
    found(what, NULL, r, e);
}

static void names(void)
{
    static const char *ns[] = {"MyName", "MYNAME", "myname", "#300", "#0300", "#300x", "# 300", "#\t300", "#+300", "#++300", "#-300", "#",
                               "#0", "#0x12C", "#65536", "#70000", "#4294967596", "x#300", "", "MyNam", "MyNameX"};
    static const char *ts[] = {"MyType", "MYTYPE", "mytype", "#10", "#010", "NoType", "#0", "#65546"};
    printf("== names\n");
    for (int i = 0; i < (int)(sizeof ns / sizeof ns[0]); i++) {
        char what[64];
        sprintf(what, "name '%s'", ns[i]);
        find_a(what, (LPCSTR)RT_RCDATA, ns[i]);
    }
    for (int i = 0; i < (int)(sizeof ts / sizeof ts[0]); i++) {
        char what[64];
        sprintf(what, "type '%s', item1", ts[i]);
        find_a(what, ts[i], "item1");
        sprintf(what, "type '%s', 300", ts[i]);
        find_a(what, ts[i], MAKEINTRESOURCEA(300));
    }
    find_a("MYTYPE 5", "MYTYPE", MAKEINTRESOURCEA(5));
    find_a("NULL name", (LPCSTR)RT_RCDATA, NULL);
    find_a("NULL type", NULL, MAKEINTRESOURCEA(300));
    find_a("no such number", (LPCSTR)RT_RCDATA, MAKEINTRESOURCEA(999));
    find_a("no such type", (LPCSTR)RT_BITMAP, MAKEINTRESOURCEA(300));
    SetLastError(0xDEAD);
    HRSRC r = FindResourceExW(NULL, L"mytype", L"item2", 0);
    DWORD e = GetLastError();
    found("FindResourceExW mytype item2", NULL, r, e);
    SetLastError(0xDEAD);
    r = FindResourceExW(NULL, L"#10", L"#0310", 0x409);
    e = GetLastError();
    found("FindResourceExW #10 #0310 0409", NULL, r, e);
    SetLastError(0xDEAD);
    r = FindResourceExW(NULL, (LPCWSTR)RT_RCDATA, L"myname", 0x407);
    e = GetLastError();
    found("FindResourceExW myname 0407", NULL, r, e);
    SetLastError(0xDEAD);
    r = FindResourceExW(NULL, (LPCWSTR)RT_RCDATA, MAKEINTRESOURCEW(999), 0x409);
    e = GetLastError();
    found("FindResourceExW 999 0409", NULL, r, e);
}

static void data(void)
{
    printf("== data\n");
    HRSRC r = FindResourceA(NULL, MAKEINTRESOURCEA(310), (LPCSTR)RT_RCDATA);
    printf("  entry at %lld\n", (long long)((char *)r - (char *)me));
    SetLastError(0xDEAD);
    HGLOBAL g = LoadResource(NULL, r);
    DWORD e = GetLastError();
    printf("  LoadResource, NULL module: data at %lld, error %lu\n", (long long)((char *)g - (char *)me), e);
    SetLastError(0xDEAD);
    void *p = LockResource(g);
    e = GetLastError();
    printf("  LockResource: the same %d, error %lu\n", p == (void *)g, e);
    SetLastError(0xDEAD);
    BOOL ok = FreeResource(g);
    e = GetLastError();
    printf("  FreeResource: %d, error %lu\n", ok, e);
    SetLastError(0xDEAD);
    ok = FreeResource(NULL);
    e = GetLastError();
    printf("  FreeResource NULL: %d, error %lu\n", ok, e);
    SetLastError(0xDEAD);
    p = LockResource(NULL);
    e = GetLastError();
    printf("  LockResource NULL: %d, error %lu\n", p == NULL, e);
    SetLastError(0xDEAD);
    g = LoadResource(me, NULL);
    e = GetLastError();
    printf("  LoadResource NULL: %d, error %lu\n", g == NULL, e);
    SetLastError(0xDEAD);
    DWORD n = SizeofResource(me, NULL);
    e = GetLastError();
    printf("  SizeofResource NULL: %lu, error %lu\n", n, e);
    SetLastError(0xDEAD);
    n = SizeofResource(NULL, r);
    e = GetLastError();
    printf("  SizeofResource, NULL module: %lu, error %lu\n", n, e);

    /* Entries that are not the module's. */
    IMAGE_RESOURCE_DATA_ENTRY fake = *(IMAGE_RESOURCE_DATA_ENTRY *)r;
    SetLastError(0xDEAD);
    g = LoadResource(me, (HRSRC)&fake);
    e = GetLastError();
    printf("  LoadResource, a copy of the entry: %d, error %lu\n", g == NULL, e);
    SetLastError(0xDEAD);
    n = SizeofResource(me, (HRSRC)&fake);
    e = GetLastError();
    printf("  SizeofResource, a copy of the entry: %lu, error %lu\n", n, e);
    SetLastError(0xDEAD);
    g = LoadResource(me, (HRSRC)((char *)me + 0x1000));
    e = GetLastError();
    printf("  LoadResource, code as an entry: %d, error %lu\n", g == NULL, e);

    /* Modules that are no modules, or have no resources. */
    HMODULE none = LoadLibraryA("resnone.dll");
    void *heap = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, 4096);
    void *gone = VirtualAlloc(NULL, 65536, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    VirtualFree(gone, 0, MEM_RELEASE);
    HMODULE bad[] = {none, (HMODULE)heap, (HMODULE)gone};
    const char *bad_names[] = {"no resources", "heap memory", "freed memory"};
    printf("  resnone.dll loaded: %d\n", none != NULL);
    for (int i = 0; i < 3; i++) {
        SetLastError(0xDEAD);
        r = FindResourceA(bad[i], MAKEINTRESOURCEA(310), (LPCSTR)RT_RCDATA);
        e = GetLastError();
        printf("  FindResource, %s: %d, error %lu\n", bad_names[i], r == NULL, e);
        SetLastError(0xDEAD);
        g = LoadResource(bad[i], FindResourceA(NULL, MAKEINTRESOURCEA(310), (LPCSTR)RT_RCDATA));
        e = GetLastError();
        printf("  LoadResource, %s: %d, error %lu\n", bad_names[i], g == NULL, e);
    }
    HeapFree(GetProcessHeap(), 0, heap);
    FreeLibrary(none);
}

/* ------------------------------------------------------ enumeration ---- */

static int calls;

static void show_a(const char *what, LPCSTR s)
{
    if (IS_INTRESOURCE(s))
        printf(" %s #%u", what, (unsigned)(ULONG_PTR)s);
    else
        printf(" %s '%s'", what, s);
}

static void show_w(const char *what, LPCWSTR s)
{
    if (IS_INTRESOURCE(s))
        printf(" %s #%u", what, (unsigned)(ULONG_PTR)s);
    else
        printf(" %s '%ls'", what, s);
}

static const char *module_name(HMODULE m)
{
    return m == NULL ? "NULL" : m == me ? "program" : "other";
}

static BOOL CALLBACK lang_a(HMODULE m, LPCSTR type, LPCSTR name, WORD lang, LONG_PTR stop)
{
    (void)m;
    (void)type;
    (void)name;
    printf(" %04X", lang);
    return ++calls != (int)stop;
}

static BOOL CALLBACK name_a(HMODULE m, LPCSTR type, LPSTR name, LONG_PTR stop)
{
    printf("   ");
    show_a("name", name);
    printf(" (module %s,", module_name(m));
    show_a("type", type);
    printf("):");
    EnumResourceLanguagesA(m, type, name, lang_a, 0);
    printf("\n");
    return ++calls != (int)stop;
}

static BOOL CALLBACK type_a(HMODULE m, LPSTR type, LONG_PTR stop)
{
    printf(" ");
    show_a("type", type);
    printf(" (module %s)\n", module_name(m));
    EnumResourceNamesA(m, type, name_a, 0);
    return ++calls != (int)stop;
}

static BOOL CALLBACK type_a_flat(HMODULE m, LPSTR type, LONG_PTR stop)
{
    printf("  ");
    show_a("type", type);
    printf(" (module %s)\n", module_name(m));
    return ++calls != (int)stop;
}

static BOOL CALLBACK lang_w(HMODULE m, LPCWSTR type, LPCWSTR name, WORD lang, LONG_PTR stop)
{
    printf("  ");
    show_w("type", type);
    show_w("name", name);
    printf(" language %04X (module %s)\n", lang, module_name(m));
    return ++calls != (int)stop;
}

static BOOL CALLBACK name_w(HMODULE m, LPCWSTR type, LPWSTR name, LONG_PTR stop)
{
    printf("  ");
    show_w("type", type);
    show_w("name", name);
    printf(" (module %s)\n", module_name(m));
    return ++calls != (int)stop;
}

static BOOL CALLBACK type_w(HMODULE m, LPWSTR type, LONG_PTR stop)
{
    printf("  ");
    show_w("type", type);
    printf(" (module %s)\n", module_name(m));
    return ++calls != (int)stop;
}

#define RUN(label, call)                                                       \
    do {                                                                       \
        calls = 0;                                                             \
        SetLastError(0xDEAD);                                                  \
        BOOL ok_ = call;                                                       \
        DWORD e_ = GetLastError();                                             \
        printf("  %s: %d, error %lu, %d calls\n", label, ok_, e_, calls);      \
    } while (0)

static void enumerations(HMODULE h)
{
    RUN("EnumResourceTypesA", EnumResourceTypesA(h, type_a, 0));
    RUN("EnumResourceTypesW", EnumResourceTypesW(h, type_w, 0));
    RUN("EnumResourceTypesA, stopped", EnumResourceTypesA(h, type_a_flat, 1));
    RUN("EnumResourceNamesW mytype", EnumResourceNamesW(h, L"mytype", name_w, 0));
    RUN("EnumResourceNamesW #10, stopped", EnumResourceNamesW(h, L"#10", name_w, 3));
    RUN("EnumResourceNamesA NoType", EnumResourceNamesA(h, "NoType", name_a, 0));
    RUN("EnumResourceNamesA #70000", EnumResourceNamesA(h, "#70000", name_a, 0));
    RUN("EnumResourceLanguagesW item1", EnumResourceLanguagesW(h, L"MyType", L"item1", lang_w, 0));
    RUN("EnumResourceLanguagesW #304", EnumResourceLanguagesW(h, (LPCWSTR)RT_RCDATA, L"#304", lang_w, 0));
    RUN("EnumResourceLanguagesW 304, stopped", EnumResourceLanguagesW(h, (LPCWSTR)RT_RCDATA, MAKEINTRESOURCEW(304), lang_w, 2));
    RUN("EnumResourceLanguagesA 999", EnumResourceLanguagesA(h, (LPCSTR)RT_RCDATA, MAKEINTRESOURCEA(999), lang_a, 0));
    RUN("EnumResourceLanguagesA NoType", EnumResourceLanguagesA(h, "NoType", MAKEINTRESOURCEA(1), lang_a, 0));
    RUN("EnumResourceTypesExW, flags 0", EnumResourceTypesExW(h, type_w, 0, 0, 0));
    RUN("EnumResourceTypesExW, RESOURCE_ENUM_LN", EnumResourceTypesExW(h, type_w, 0, RESOURCE_ENUM_LN, 0x407));
    RUN("EnumResourceTypesExA, RESOURCE_ENUM_MUI", EnumResourceTypesExA(h, type_a, 0, RESOURCE_ENUM_MUI, 0));
    RUN("EnumResourceTypesExW, flags 0x100", EnumResourceTypesExW(h, type_w, 0, 0x100, 0));
    RUN("EnumResourceNamesExA, RESOURCE_ENUM_LN", EnumResourceNamesExA(h, "MYTYPE", name_a, 0, RESOURCE_ENUM_LN, 0));
    RUN("EnumResourceLanguagesExW, flags 0", EnumResourceLanguagesExW(h, (LPCWSTR)RT_RCDATA, MAKEINTRESOURCEW(301), lang_w, 0, 0, 0));
    RUN("EnumResourceTypesA, NULL callback", EnumResourceTypesA(h, NULL, 0));
    RUN("EnumResourceNamesA, NULL callback", EnumResourceNamesA(h, "MYTYPE", NULL, 0));
    RUN("EnumResourceNamesA NoType, NULL callback", EnumResourceNamesA(h, "NoType", NULL, 0));
}

/* ----------------------------------------------------- string tables ---- */

static void dump_w(const WCHAR *s, int n)
{
    printf(" [");
    for (int i = 0; i < n; i++)
        printf(i ? " %04X" : "%04X", s[i]);
    printf("]");
}

static void dump_a(const char *s, int n)
{
    printf(" [");
    for (int i = 0; i < n; i++)
        printf(i ? " %02X" : "%02X", (unsigned char)s[i]);
    printf("]");
}

static void strings(HMODULE h, const UINT *ids, int count)
{
    static const int sizes[] = {0, 1, 2, 4, 100};
    char *base = base_of(h ? h : me);
    for (int i = 0; i < count; i++) {
        for (int k = 0; k < (int)(sizeof sizes / sizeof sizes[0]); k++) {
            WCHAR w[128];
            char a[128];
            for (int j = 0; j < 128; j++) {
                w[j] = 0x5858;
                a[j] = 'X';
            }
            SetLastError(0xDEAD);
            int n = LoadStringW(h, ids[i], w, sizes[k]);
            DWORD e = GetLastError();
            printf("  W %u/%d: %d, error %lu", ids[i], sizes[k], n, e);
            if (sizes[k] == 0) {
                const WCHAR *p = *(const WCHAR **)w;
                if (*(ULONG_PTR *)w == 0x5858585858585858ull)
                    printf(" (no pointer)");
                else {
                    printf(" at %lld", (long long)((const char *)p - base));
                    dump_w(p, n);
                }
            } else
                dump_w(w, sizes[k] < 8 ? sizes[k] + 1 : (n + 2 < 128 ? n + 2 : 128));
            printf("\n");
            SetLastError(0xDEAD);
            n = LoadStringA(h, ids[i], a, sizes[k]);
            e = GetLastError();
            printf("  A %u/%d: %d, error %lu", ids[i], sizes[k], n, e);
            dump_a(a, sizes[k] < 8 ? sizes[k] + 1 : (n > 0 && n + 2 < 128 ? n + 2 : 2));
            printf("\n");
        }
    }
}

static void string_tables(void)
{
    static const UINT ids[] = {1, 2, 3, 4, 15, 16, 17, 40, 100, 65535, 200, 5000, 0x10001};
    printf("== string tables\n");
    strings(NULL, ids, (int)(sizeof ids / sizeof ids[0]));
    WCHAR w[8];
    SetLastError(0xDEAD);
    int n = LoadStringW(me, 1, NULL, 8);
    DWORD e = GetLastError();
    printf("  LoadStringW, NULL buffer: %d, error %lu\n", n, e);
    HMODULE none = LoadLibraryA("resnone.dll");
    SetLastError(0xDEAD);
    n = LoadStringW(none, 1, w, 8);
    e = GetLastError();
    printf("  LoadStringW, no resources: %d, error %lu, %04X\n", n, e, w[0]);
    FreeLibrary(none);
}

/* --------------------------------------------- version information ---- */

static void hexdump(const unsigned char *p, int n)
{
    for (int i = 0; i < n; i += 16) {
        printf("  %04X:", i);
        for (int j = i; j < i + 16 && j < n; j++)
            printf(" %02X", p[j]);
        printf("\n");
    }
}

static const char *queries[] = {
    "\\", "", "\\\\", "\\VarFileInfo\\Translation", "\\VARFILEINFO\\translation", "\\VarFileInfo", "\\VarFileInfo\\",
    "\\StringFileInfo\\040904b0\\FileDescription", "\\StringFileInfo\\040904B0\\filedescription", "StringFileInfo\\040904b0\\FileVersion",
    "\\StringFileInfo\\040904b0\\FileVersion\\", "\\StringFileInfo\\\\040904b0\\FileVersion", "\\StringFileInfo\\040904b0\\Empty",
    "\\StringFileInfo\\040904b0\\Accent", "\\StringFileInfo\\040904b0\\Missing", "\\StringFileInfo\\040904b0", "\\StringFileInfo",
    "\\StringFileInfo\\040704b0\\FileDescription", "\\StringFileInfo\\041104b0\\FileDescription", "/StringFileInfo/040904b0/FileVersion",
    "\\StringFileInfo\\040904b0\\CompanyName", "\\StringFileInfo\\040904b0\\Company", "\\StringFileInfo\\040904b0\\FileVersionX",
    "\\Missing", "\\VarFileInfo\\Translation\\x",
};

static void query(unsigned char *buf, const char *q, int ansi)
{
    void *p = (void *)(ULONG_PTR)0x1234;
    UINT len = 0xDEAD;
    BOOL ok;
    SetLastError(0xDEAD);
    if (ansi)
        ok = VerQueryValueA(buf, q, &p, &len);
    else {
        WCHAR w[128];
        MultiByteToWideChar(CP_ACP, 0, q, -1, w, 128);
        ok = VerQueryValueW(buf, w, &p, &len);
    }
    DWORD e = GetLastError();
    printf("  %c '%s': %d, error %lu, length %u", ansi ? 'A' : 'W', q, ok, e, len);
    if (p == (void *)(ULONG_PTR)0x1234)
        printf(", no pointer");
    else
        printf(", at %lld", (long long)((unsigned char *)p - buf));
    if (ok && len < 100) {
        UINT bytes = ansi || !strstr(q, "String") ? len : 2 * len;
        printf(" [");
        for (UINT j = 0; j < bytes && j < 64; j++)
            printf(j ? " %02X" : "%02X", ((unsigned char *)p)[j]);
        printf("]");
    }
    printf("\n");
}

static void version_size(const char *what, const char *file)
{
    DWORD h = 0xDEAD;
    SetLastError(0xDEAD);
    DWORD n = GetFileVersionInfoSizeA(file, &h);
    DWORD e = GetLastError();
    printf("  GetFileVersionInfoSizeA, %s: %lu, handle %lu, error %lu\n", what, n, h, e);
}

static void version(void)
{
    printf("== version information\n");
    WCHAR wpath[MAX_PATH];
    MultiByteToWideChar(CP_ACP, 0, path, -1, wpath, MAX_PATH);
    version_size("the program", path);
    version_size("the DLL", "resdll.dll");
    version_size("a DLL without resources", "resnone.dll");
    version_size("a file that is not there", "nosuchfile.dll");
    version_size("a file that is no image", text);
    DWORD h = 0xDEAD;
    SetLastError(0xDEAD);
    DWORD n = GetFileVersionInfoSizeW(wpath, &h);
    DWORD e = GetLastError();
    printf("  GetFileVersionInfoSizeW: %lu, handle %lu, error %lu\n", n, h, e);
    SetLastError(0xDEAD);
    DWORD nx = GetFileVersionInfoSizeExW(FILE_VER_GET_NEUTRAL, wpath, &h);
    e = GetLastError();
    printf("  GetFileVersionInfoSizeExW: the same %d, error %lu\n", nx == n, e);

    unsigned char *buf = (unsigned char *)malloc(n + 64);
    memset(buf, 0xCC, n + 64);
    SetLastError(0xDEAD);
    BOOL ok = GetFileVersionInfoW(wpath, 0, n, buf);
    e = GetLastError();
    printf("  GetFileVersionInfoW: %d, error %lu\n", ok, e);
    hexdump(buf, (int)n + 16);
    for (int i = 0; i < (int)(sizeof queries / sizeof queries[0]); i++)
        query(buf, queries[i], 0);
    for (int i = 0; i < (int)(sizeof queries / sizeof queries[0]); i++)
        query(buf, queries[i], 1);
    printf("  after the ANSI queries:\n");
    hexdump(buf, (int)n + 16);

    memset(buf, 0xCC, n + 64);
    SetLastError(0xDEAD);
    ok = GetFileVersionInfoA(path, 0, n + 64, buf);
    e = GetLastError();
    printf("  GetFileVersionInfoA, a bigger buffer: %d, error %lu\n", ok, e);
    hexdump(buf + n - 16, 80);

    /* Buffers that are too small. */
    DWORD sizes[] = {0, 4, 91, 92, 95, 96, 120, 187, 189, 300, n / 2, n - 1};
    for (int i = 0; i < (int)(sizeof sizes / sizeof sizes[0]); i++) {
        for (int ex = 0; ex < 2; ex++) {
            memset(buf, 0xCC, n + 64);
            SetLastError(0xDEAD);
            ok = ex ? GetFileVersionInfoExW(FILE_VER_GET_NEUTRAL, wpath, 0, sizes[i], buf) : GetFileVersionInfoW(wpath, 0, sizes[i], buf);
            e = GetLastError();
            int last = 0;
            for (int j = 0; j < (int)n + 64; j++)
                if (buf[j] != 0xCC)
                    last = j + 1;
            printf("  %s, %lu bytes: %d, error %lu, %d bytes written, root length %u\n", ex ? "GetFileVersionInfoExW" : "GetFileVersionInfoW", sizes[i], ok, e, last,
                   *(WORD *)buf);
            if (ok) {
                query(buf, "\\", 0);
                query(buf, "\\StringFileInfo\\040904b0\\CompanyName", 0);
            }
        }
    }

    SetLastError(0xDEAD);
    ok = GetFileVersionInfoA("resnone.dll", 0, n, buf);
    e = GetLastError();
    printf("  GetFileVersionInfoA, no resources: %d, error %lu\n", ok, e);
    SetLastError(0xDEAD);
    ok = GetFileVersionInfoA("nosuchfile.dll", 0, n, buf);
    e = GetLastError();
    printf("  GetFileVersionInfoA, not there: %d, error %lu\n", ok, e);

    /* The DLL's. */
    n = GetFileVersionInfoSizeA("resdll.dll", NULL);
    memset(buf, 0xCC, n + 64);
    SetLastError(0xDEAD);
    ok = GetFileVersionInfoA("resdll.dll", 0, n, buf);
    e = GetLastError();
    printf("  GetFileVersionInfoA, the DLL: %d, error %lu\n", ok, e);
    VS_FIXEDFILEINFO *fixed;
    UINT len;
    if (VerQueryValueA(buf, "\\", (void **)&fixed, &len))
        printf("  the DLL's file version %u.%u.%u.%u, %u bytes\n", HIWORD(fixed->dwFileVersionMS), LOWORD(fixed->dwFileVersionMS), HIWORD(fixed->dwFileVersionLS),
               LOWORD(fixed->dwFileVersionLS), len);
    query(buf, "\\StringFileInfo\\040904b0\\FileDescription", 1);
    free(buf);
}

/* ------------------------------------------------------------- DLLs ---- */

static void dll(void)
{
    printf("== a DLL\n");
    HMODULE h = LoadLibraryA("resdll.dll");
    printf("  resdll.dll loaded: %d\n", h != NULL);
    if (!h)
        return;
    SetLastError(0xDEAD);
    HRSRC r = FindResourceA(h, "dlldata", (LPCSTR)RT_RCDATA);
    DWORD e = GetLastError();
    found("FindResourceA dlldata", h, r, e);
    printf("  entry at %lld\n", (long long)((char *)r - (char *)h));
    SetLastError(0xDEAD);
    r = FindResourceA(h, MAKEINTRESOURCEA(310), (LPCSTR)RT_RCDATA);
    e = GetLastError();
    found("FindResourceA 310", h, r, e);
    SetLastError(0xDEAD);
    HGLOBAL g = LoadResource(h, FindResourceA(NULL, MAKEINTRESOURCEA(310), (LPCSTR)RT_RCDATA));
    e = GetLastError();
    printf("  LoadResource, the program's entry: %d, error %lu\n", g == NULL, e);
    static const UINT ids[] = {1, 20, 21};
    strings(h, ids, 3);
    RUN("EnumResourceTypesA", EnumResourceTypesA(h, type_a, 0));
    FreeLibrary(h);
}

/* ------------------------------------------------------- data files ---- */

static void data_file(DWORD flags)
{
    printf("== the program's copy loaded with flags %lu\n", flags);
    SetLastError(0xDEAD);
    HMODULE h = LoadLibraryExA(copy, NULL, flags);
    DWORD e = GetLastError();
    printf("  handle & 3: %d, error %lu\n", (int)((ULONG_PTR)h & 3), e);
    if (!h)
        return;
    char *base = base_of(h);
    SetLastError(0xDEAD);
    HRSRC r = FindResourceA(h, MAKEINTRESOURCEA(310), (LPCSTR)RT_RCDATA);
    e = GetLastError();
    printf("  entry at %lld, error %lu\n", (long long)((char *)r - base), e);
    found("FindResourceA 310", h, r, e);
    HGLOBAL g = LoadResource(h, r);
    printf("  data at %lld\n", (long long)((char *)g - base));
    SetLastError(0xDEAD);
    g = LoadResource(NULL, r);
    e = GetLastError();
    printf("  LoadResource of its entry with the program: %d, error %lu\n", g == NULL, e);
    SetLastError(0xDEAD);
    r = FindResourceA(h, "myname", (LPCSTR)RT_RCDATA);
    e = GetLastError();
    found("FindResourceA myname", h, r, e);
    SetLastError(0xDEAD);
    r = FindResourceExA(h, (LPCSTR)RT_RCDATA, MAKEINTRESOURCEA(304), 0x0C07);
    e = GetLastError();
    found("FindResourceExA 304 0C07", h, r, e);
    static const UINT ids[] = {3, 17, 200};
    strings(h, ids, 3);
    RUN("EnumResourceTypesA", EnumResourceTypesA(h, type_a, 0));
    SetLastError(0xDEAD);
    BOOL ok = FreeLibrary(h);
    e = GetLastError();
    printf("  FreeLibrary: %d, error %lu\n", ok, e);
}

static void copy_file(const char *from, const char *to)
{
    HANDLE in = CreateFileA(from, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    HANDLE out = CreateFileA(to, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    static char buf[65536];
    DWORD n, w;
    while (in != INVALID_HANDLE_VALUE && out != INVALID_HANDLE_VALUE && ReadFile(in, buf, sizeof buf, &n, NULL) && n)
        WriteFile(out, buf, n, &w, NULL);
    if (in == INVALID_HANDLE_VALUE || out == INVALID_HANDLE_VALUE)
        printf("  cannot copy the program\n");
    CloseHandle(in);
    CloseHandle(out);
}

/* --------------------------------- files named as loaded modules ---- */

static HMODULE k32, resdll;

static const char *which(HMODULE h)
{
    h = (HMODULE)base_of(h);
    return h == NULL ? "NULL" : h == me ? "program" : h == k32 ? "kernel32" : h == resdll ? "resdll" : "another";
}

static void handle_of(const char *what, const char *name)
{
    SetLastError(0xDEAD);
    HMODULE h = GetModuleHandleA(name);
    DWORD e = GetLastError();
    printf("  GetModuleHandleA, %s: %s, error %lu\n", what, which(h), e);
}

static void version_of(const char *what, const char *file)
{
    SetLastError(0xDEAD);
    DWORD n = GetFileVersionInfoSizeA(file, NULL);
    DWORD e = GetLastError();
    unsigned char *buf = (unsigned char *)malloc(n ? n : 1);
    VS_FIXEDFILEINFO *f;
    UINT len;
    BOOL ok = FALSE;
    if (n) {
        SetLastError(0xDEAD);
        ok = GetFileVersionInfoA(file, 0, n, buf);
        e = GetLastError();
    }
    if (ok && VerQueryValueA(buf, "\\", (void **)&f, &len))
        printf("  version of %s: %u.%u.%u.%u\n", what, HIWORD(f->dwFileVersionMS), LOWORD(f->dwFileVersionMS), HIWORD(f->dwFileVersionLS), LOWORD(f->dwFileVersionLS));
    else
        printf("  version of %s: none, error %lu\n", what, e);
    free(buf);
}

static void data_file_named(const char *what, const char *file, int look)
{
    SetLastError(0xDEAD);
    HMODULE h = LoadLibraryExA(file, NULL, LOAD_LIBRARY_AS_DATAFILE);
    DWORD e = GetLastError();
    printf("  %s as a data file: %s, handle & 3: %d, error %lu\n", what, which(h), (int)((ULONG_PTR)h & 3), e);
    if (!h)
        return;
    if (look) {
        SetLastError(0xDEAD);
        HRSRC r = FindResourceA(h, MAKEINTRESOURCEA(310), (LPCSTR)RT_RCDATA);
        e = GetLastError();
        found("FindResourceA 310", h, r, e);
    }
    FreeLibrary(h);
}

static void same_names(void)
{
    static const char *names[] = {"kernel32.dll", "resdll.dll"};
    char dir[MAX_PATH], exe_dir[MAX_PATH], p[MAX_PATH], k32_path[MAX_PATH];
    printf("== files named as loaded modules, in another directory\n");
    k32 = GetModuleHandleA("kernel32.dll");
    resdll = LoadLibraryA("resdll.dll");
    GetModuleFileNameA(k32, k32_path, MAX_PATH);
    strcpy(exe_dir, path);
    *strrchr(exe_dir, '\\') = 0;
    SetCurrentDirectoryA(exe_dir);
    /* resources-<build>.dir, with copies of the program named as the
       modules. */
    strcpy(dir, path);
    strcpy(dir + strlen(dir) - 4, ".dir");
    CreateDirectoryA(dir, NULL);
    const char *dir_name = strrchr(dir, '\\') + 1;
    for (int i = 0; i < 2; i++) {
        char what[64];
        sprintf(p, "%s\\%s", dir, names[i]);
        copy_file(path, p);
        sprintf(what, "the copy named %s", names[i]);
        data_file_named(what, p, 1);
        handle_of(what, p);
        version_of(what, p);
        sprintf(p, "%s\\%s", dir_name, names[i]);
        sprintf(what, "the copy named %s, relative", names[i]);
        data_file_named(what, p, 1);
        handle_of(what, p);
        version_of(what, p);
    }
    data_file_named("resdll.dll", "resdll.dll", 1);
    version_of("resdll.dll", "resdll.dll");
    /* (Not its resources: OpOS's kernel32 has none.) */
    data_file_named("kernel32's path", k32_path, 0);

    handle_of("the program's path", path);
    strcpy(p, path);
    _strupr(p);
    handle_of("the program's path in capitals", p);
    strcpy(p, path);
    for (char *c = p; *c; c++)
        if (*c == '\\')
            *c = '/';
    handle_of("the program's path with slashes", p);
    sprintf(p, "%s\\%s\\..\\%s", exe_dir, dir_name, strrchr(path, '\\') + 1);
    handle_of("the program's path through ..", p);
    sprintf(p, ".\\%s", strrchr(path, '\\') + 1);
    handle_of(".\\ and the program's name", p);
    handle_of("kernel32's path", k32_path);
    strcpy(p, k32_path);
    p[strlen(p) - 4] = 0;
    handle_of("kernel32's path without .dll", p);
    handle_of(".\\kernel32.dll", ".\\kernel32.dll");
    handle_of("x\\kernel32.dll", "x\\kernel32.dll");
    handle_of("x/kernel32.dll", "x/kernel32.dll");

    FreeLibrary(resdll);
    for (int i = 0; i < 2; i++) {
        sprintf(p, "%s\\%s", dir, names[i]);
        DeleteFileA(p);
    }
    RemoveDirectoryA(dir);
}

/* ------------------------------------------ resources past the end ---- */

static BOOL CALLBACK count_type(HMODULE m, LPSTR type, LONG_PTR stop)
{
    (void)m;
    (void)type;
    return ++calls != (int)stop;
}

static void write_bytes(const char *name, const void *p, DWORD n)
{
    HANDLE f = CreateFileA(name, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD w;
    WriteFile(f, p, n, &w, NULL);
    CloseHandle(f);
}

static void damaged(const char *what, const char *file)
{
    printf("  %s\n", what);
    SetLastError(0xDEAD);
    HMODULE h = LoadLibraryExA(file, NULL, LOAD_LIBRARY_AS_DATAFILE);
    DWORD e = GetLastError();
    printf("  as a data file: handle & 3: %d, error %lu\n", (int)((ULONG_PTR)h & 3), e);
    if (h) {
        SetLastError(0xDEAD);
        HRSRC r = FindResourceA(h, MAKEINTRESOURCEA(310), (LPCSTR)RT_RCDATA);
        e = GetLastError();
        printf("  FindResourceA 310: %s, error %lu\n", r ? "found" : "NULL", e);
        if (r) {
            SetLastError(0xDEAD);
            HGLOBAL g = LoadResource(h, r);
            e = GetLastError();
            printf("  LoadResource: %s, error %lu\n", g ? (const char *)g : "NULL", e);
        }
        SetLastError(0xDEAD);
        r = FindResourceA(h, "MyName", (LPCSTR)RT_RCDATA);
        e = GetLastError();
        found("FindResourceA myname", h, r, e);
        RUN("EnumResourceTypesA", EnumResourceTypesA(h, count_type, 0));
        FreeLibrary(h);
    }
    version_of("the copy", file);
}

/* The program's file in memory, padded (see below), and its section
   holding the resource directory; NULL if it cannot be read. */
static unsigned char *program_file(DWORD *padded, IMAGE_SECTION_HEADER **rsrc)
{
    HANDLE f = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    DWORD len = GetFileSize(f, NULL), got;
    *padded = (len + 0xFFFF) / 0x10000 * 0x10000 + 0x8000;
    unsigned char *file = (unsigned char *)calloc(1, *padded);
    ReadFile(f, file, len, &got, NULL);
    CloseHandle(f);
    IMAGE_NT_HEADERS *nt = (IMAGE_NT_HEADERS *)(file + ((IMAGE_DOS_HEADER *)file)->e_lfanew);
    DWORD dir = nt->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_RESOURCE].VirtualAddress;
    IMAGE_SECTION_HEADER *s = IMAGE_FIRST_SECTION(nt);
    *rsrc = NULL;
    for (int i = 0; i < nt->FileHeader.NumberOfSections; i++)
        if (dir >= s[i].VirtualAddress && dir < s[i].VirtualAddress + s[i].SizeOfRawData)
            *rsrc = &s[i];
    if (!*rsrc || got != len) {
        printf("  no resource section\n");
        free(file);
        return NULL;
    }
    return file;
}

/* Copies of the program whose resources lie past the end of the file.
   The copies are padded with zeros to the middle of a 64 KiB block: a view
   of the file ends there on Windows, and nothing else can be mapped in the
   rest of the block, so that what lies past the end is no memory at all. */
static void past_the_end(void)
{
    char name[MAX_PATH];
    DWORD padded;
    IMAGE_SECTION_HEADER *rsrc;
    printf("== copies of the program with resources past their end\n");
    strcpy(name, path);
    strcpy(name + strlen(name) - 4, ".cut");
    unsigned char *file = program_file(&padded, &rsrc);
    if (!file)
        return;
    DWORD raw = rsrc->PointerToRawData;
    DWORD beyond = padded + 0x1000;

    /* The resource directory a page past the end. */
    rsrc->PointerToRawData = beyond;
    write_bytes(name, file, padded);
    damaged("the resource directory a page past the end", name);
    rsrc->PointerToRawData = raw;

    /* The file cut where its resources start. */
    write_bytes(name, file, raw);
    damaged("cut where the resources start", name);

    /* The data of 310 a page past the end (the section's raw data made
       long enough to hold it). */
    HRSRC r = FindResourceA(NULL, MAKEINTRESOURCEA(310), (LPCSTR)RT_RCDATA);
    DWORD entry = (DWORD)((char *)r - (char *)me) - rsrc->VirtualAddress + raw;
    DWORD data_rva = rsrc->VirtualAddress + (beyond - raw);
    memcpy(file + entry, &data_rva, 4);
    rsrc->SizeOfRawData = beyond + 0x1000 - raw;
    rsrc->Misc.VirtualSize = rsrc->SizeOfRawData;
    write_bytes(name, file, padded);
    damaged("the data of 310 a page past the end", name);
    DeleteFileA(name);
    free(file);
}

/* Copies of the program with headers laid out as linkers do not: a
   resource directory whose size runs past its section's raw data (only
   where it starts matters), and a section table past the first 4 KiB. */
static void laid_out_otherwise(void)
{
    char name[MAX_PATH];
    DWORD padded;
    IMAGE_SECTION_HEADER *rsrc;
    printf("== copies of the program laid out otherwise\n");
    strcpy(name, path);
    strcpy(name + strlen(name) - 4, ".cut");
    unsigned char *file = program_file(&padded, &rsrc);
    if (!file)
        return;
    IMAGE_DOS_HEADER *dos = (IMAGE_DOS_HEADER *)file;
    IMAGE_NT_HEADERS *nt = (IMAGE_NT_HEADERS *)(file + dos->e_lfanew);
    IMAGE_DATA_DIRECTORY *d = &nt->OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_RESOURCE];
    DWORD size = d->Size;
    d->Size = rsrc->SizeOfRawData - (d->VirtualAddress - rsrc->VirtualAddress) + 0x1000;
    write_bytes(name, file, padded);
    damaged("the resource directory's size past its section", name);
    d->Size = size;

    /* The headers moved so that the section table starts at 4 KiB (over
       code, which a data file does not need). */
    DWORD headers = 4 + sizeof(IMAGE_FILE_HEADER) + nt->FileHeader.SizeOfOptionalHeader + 40 * nt->FileHeader.NumberOfSections;
    LONG at = 0x1000 - (LONG)(4 + sizeof(IMAGE_FILE_HEADER) + nt->FileHeader.SizeOfOptionalHeader);
    memmove(file + at, file + dos->e_lfanew, headers);
    dos->e_lfanew = at;
    write_bytes(name, file, padded);
    damaged("the section table past the first 4 KiB", name);
    DeleteFileA(name);
    free(file);
}

/* VerQueryValueA in the version resource copied as it is (no signature
   behind it, as GetFileVersionInfo writes), and with the signature: where
   the ANSI forms go, and what is written behind the copy. */
static void ansi_in_copies(void)
{
    static const char *qs[] = {"\\StringFileInfo\\040904b0\\CompanyName", "\\StringFileInfo\\040904b0\\FileDescription", "\\StringFileInfo\\040704b0\\FileDescription",
                               "\\StringFileInfo\\040904b0\\Accent", "\\VarFileInfo\\Translation"};
    printf("== VerQueryValueA in copies of the version resource\n");
    HRSRC r = FindResourceA(NULL, MAKEINTRESOURCEA(1), (LPCSTR)RT_VERSION);
    const unsigned char *res = (const unsigned char *)LockResource(LoadResource(NULL, r));
    WORD wlen = *(const WORD *)res;
    DWORD total = 3 * wlen + 64;
    unsigned char *buf = (unsigned char *)malloc(total);
    for (int sig = 0; sig < 2; sig++) {
        memset(buf, 0xCC, total);
        memcpy(buf, res, wlen);
        if (sig)
            memcpy(buf + wlen, "FE2X", 4);
        printf("  %s, root length %u:\n", sig ? "with the signature" : "as it is", wlen);
        for (int i = 0; i < (int)(sizeof qs / sizeof qs[0]); i++)
            query(buf, qs[i], 1);
        int changed = 0, first = -1, last = -1;
        for (int j = wlen + (sig ? 4 : 0); j < (int)total; j++)
            if (buf[j] != 0xCC) {
                changed++;
                if (first < 0)
                    first = j;
                last = j;
            }
        printf("  bytes written behind the copy: %d, from %d to %d\n", changed, first, last);
    }
    free(buf);
}

/* --------------------------------------- many entries, long names ---- */

static BOOL CALLBACK long_type_a(HMODULE m, LPSTR type, LONG_PTR stop)
{
    (void)m;
    printf("  type of %d characters\n", IS_INTRESOURCE(type) ? -1 : (int)strlen(type));
    return ++calls != (int)stop;
}

static BOOL CALLBACK long_type_w(HMODULE m, LPWSTR type, LONG_PTR stop)
{
    (void)m;
    printf("  type of %d characters\n", IS_INTRESOURCE(type) ? -1 : (int)wcslen(type));
    return ++calls != (int)stop;
}

static BOOL CALLBACK long_name_w(HMODULE m, LPCWSTR type, LPWSTR name, LONG_PTR stop)
{
    (void)m;
    printf("  type of %d characters, name of %d\n", IS_INTRESOURCE(type) ? -1 : (int)wcslen(type), IS_INTRESOURCE(name) ? -1 : (int)wcslen(name));
    return ++calls != (int)stop;
}

/* A data file made here: 65535 types, each with the same 65535 names (all
   one name of 65535 characters). The enumerations give the entries one by
   one, as far as the callback goes. */
static void many_names(void)
{
    const DWORD n = 65535, chars = 65535;
    char name[MAX_PATH];
    printf("== 65535 entries named by one name of 65535 characters\n");
    strcpy(name, path);
    strcpy(name + strlen(name) - 4, ".many");
    DWORD names_at = 16 + 8 * n, empty_at = names_at + 16 + 8 * n, name_at = empty_at + 16;
    DWORD rsrc = name_at + 2 + 2 * chars, raw = (rsrc + 0x1FF) & ~0x1FF, len = 0x200 + raw;
    unsigned char *f = (unsigned char *)calloc(1, len);
    IMAGE_DOS_HEADER *dos = (IMAGE_DOS_HEADER *)f;
    dos->e_magic = IMAGE_DOS_SIGNATURE;
    dos->e_lfanew = 0x40;
    IMAGE_NT_HEADERS64 *nt = (IMAGE_NT_HEADERS64 *)(f + 0x40);
    nt->Signature = IMAGE_NT_SIGNATURE;
    nt->FileHeader.Machine = IMAGE_FILE_MACHINE_AMD64;
    nt->FileHeader.NumberOfSections = 1;
    nt->FileHeader.SizeOfOptionalHeader = sizeof(IMAGE_OPTIONAL_HEADER64);
    nt->FileHeader.Characteristics = IMAGE_FILE_EXECUTABLE_IMAGE | IMAGE_FILE_DLL | IMAGE_FILE_LARGE_ADDRESS_AWARE;
    IMAGE_OPTIONAL_HEADER64 *o = &nt->OptionalHeader;
    o->Magic = IMAGE_NT_OPTIONAL_HDR64_MAGIC;
    o->ImageBase = 0x180000000ull;
    o->SectionAlignment = 0x1000;
    o->FileAlignment = 0x200;
    o->MajorOperatingSystemVersion = 6;
    o->MajorSubsystemVersion = 6;
    o->SizeOfImage = 0x1000 + ((rsrc + 0xFFF) & ~0xFFF);
    o->SizeOfHeaders = 0x200;
    o->Subsystem = IMAGE_SUBSYSTEM_WINDOWS_CUI;
    o->NumberOfRvaAndSizes = 16;
    o->DataDirectory[IMAGE_DIRECTORY_ENTRY_RESOURCE].VirtualAddress = 0x1000;
    o->DataDirectory[IMAGE_DIRECTORY_ENTRY_RESOURCE].Size = rsrc;
    IMAGE_SECTION_HEADER *s = IMAGE_FIRST_SECTION(nt);
    memcpy(s->Name, ".rsrc", 5);
    s->Misc.VirtualSize = rsrc;
    s->VirtualAddress = 0x1000;
    s->SizeOfRawData = raw;
    s->PointerToRawData = 0x200;
    s->Characteristics = IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ;
    unsigned char *r = f + 0x200;
    ((IMAGE_RESOURCE_DIRECTORY *)r)->NumberOfNamedEntries = (WORD)n;
    ((IMAGE_RESOURCE_DIRECTORY *)(r + names_at))->NumberOfNamedEntries = (WORD)n;
    IMAGE_RESOURCE_DIRECTORY_ENTRY *types = (IMAGE_RESOURCE_DIRECTORY_ENTRY *)(r + 16);
    IMAGE_RESOURCE_DIRECTORY_ENTRY *names = (IMAGE_RESOURCE_DIRECTORY_ENTRY *)(r + names_at + 16);
    for (DWORD i = 0; i < n; i++) {
        types[i].Name = 0x80000000 | name_at;
        types[i].OffsetToData = 0x80000000 | names_at;
        names[i].Name = 0x80000000 | name_at;
        names[i].OffsetToData = 0x80000000 | empty_at;
    }
    *(WORD *)(r + name_at) = (WORD)chars;
    WCHAR *type_name = (WCHAR *)calloc(chars + 1, sizeof(WCHAR));
    for (DWORD i = 0; i < chars; i++)
        ((WCHAR *)(r + name_at + 2))[i] = type_name[i] = L'A';
    write_bytes(name, f, len);
    free(f);

    SetLastError(0xDEAD);
    HMODULE h = LoadLibraryExA(name, NULL, LOAD_LIBRARY_AS_DATAFILE);
    DWORD e = GetLastError();
    printf("  as a data file: handle & 3: %d, error %lu\n", (int)((ULONG_PTR)h & 3), e);
    if (h) {
        RUN("EnumResourceTypesA, stopped at 1", EnumResourceTypesA(h, long_type_a, 1));
        RUN("EnumResourceTypesW, stopped at 3", EnumResourceTypesW(h, long_type_w, 3));
        RUN("EnumResourceNamesW, stopped at 2", EnumResourceNamesW(h, type_name, long_name_w, 2));
        FreeLibrary(h);
    }
    free(type_name);
    DeleteFileA(name);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    me = GetModuleHandleA(NULL);
    GetModuleFileNameA(NULL, path, MAX_PATH);
    /* resources-<build>.exe: the copy and the text file are the build's
       own, next to it. */
    strcpy(copy, path);
    strcpy(copy + strlen(copy) - 4, ".copy");
    strcpy(text, path);
    strcpy(text + strlen(text) - 4, ".txt");
    copy_file(path, copy);
    HANDLE f = CreateFileA(text, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD written;
    WriteFile(f, "not an image\r\n", 14, &written, NULL);
    CloseHandle(f);

    languages();
    names();
    data();
    printf("== enumerations of the program\n");
    enumerations(NULL);
    string_tables();
    version();
    dll();
    data_file(LOAD_LIBRARY_AS_DATAFILE);
    data_file(LOAD_LIBRARY_AS_IMAGE_RESOURCE);
    data_file(LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE);
    printf("== a file that is no image\n");
    SetLastError(0xDEAD);
    HMODULE h = LoadLibraryExA(text, NULL, LOAD_LIBRARY_AS_DATAFILE);
    DWORD e = GetLastError();
    printf("  LoadLibraryExA as a data file: %d, error %lu\n", h == NULL, e);
    same_names();
    past_the_end();
    laid_out_otherwise();
    ansi_in_copies();
    many_names();
    DeleteFileA(copy);
    DeleteFileA(text);
    return 0;
}
