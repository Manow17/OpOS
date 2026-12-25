/* ntdll's reading of the registry: RtlQueryRegistryValues, RtlCheckRegistryKey,
   RtlFormatCurrentUserKeyPath and NtOpenKeyEx, on a key of its own. */
// libs: advapi32 ntdll
#include <windows.h>
#include <winternl.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

typedef LONG(NTAPI *routine)(PWSTR, ULONG, PVOID, ULONG, PVOID, PVOID);
typedef struct {
    routine call;
    ULONG flags;
    const WCHAR *name;
    void *context;
    ULONG type;
    const void *data;
    ULONG length;
} entry;

#define FIND(p, name) (p = (void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), name))

static LONG(NTAPI *query)(ULONG, const WCHAR *, entry *, void *, void *);
static LONG(NTAPI *check)(ULONG, const WCHAR *);
static LONG(NTAPI *user_path)(PUNICODE_STRING);
static LONG(NTAPI *open_ex)(HANDLE *, ACCESS_MASK, OBJECT_ATTRIBUTES *, ULONG);
static LONG(NTAPI *value_of)(HANDLE, UNICODE_STRING *, ULONG, void *, ULONG, ULONG *);
static WCHAR path[200], sub[60];
static HKEY key;
static LONG answer;

static LONG NTAPI tell(PWSTR name, ULONG type, PVOID data, ULONG length, PVOID context, PVOID own)
{
    ULONG i;
    printf(" {%ls %lu %lu %d%d ", name ? name : L"(none)", type, length, context == (void *)14, own == (void *)1);
    for (i = 0; data && i < length; i++)
        printf("%02x", ((BYTE *)data)[i]);
    printf("}");
    return answer;
}

static void run(const char *what, entry one, entry two)
{
    entry table[3];
    LONG r;
    memset(table, 0, sizeof table);
    table[0] = one;
    table[1] = two;
    printf("%s:", what);
    r = query(0, path, table, (void *)14, NULL);
    printf(" %lx\n", (unsigned long)r);
}

static entry make(routine call, ULONG flags, const WCHAR *name, void *context, ULONG type, const void *data, ULONG length)
{
    entry e;
    e.call = call;
    e.flags = flags;
    e.name = name;
    e.context = context;
    e.type = type;
    e.data = data;
    e.length = length;
    return e;
}

static entry ask(ULONG flags, const WCHAR *name)
{
    return make(tell, flags, name, (void *)1, 0, NULL, 0);
}

static entry direct(const WCHAR *name, void *to)
{
    return make(NULL, 0x20, name, to, 0, NULL, 0);
}

static entry none(void)
{
    return make(NULL, 0, NULL, NULL, 0, NULL, 0);
}

static void called(void)
{
    DWORD number = 0x11223344;
    run("a number", ask(0, L"num"), ask(0, L"str"));
    run("expanded", ask(0, L"exp"), none());
    run("as it is", ask(0x10, L"exp"), ask(0x10, L"multi"));
    run("a list", ask(0, L"multi"), none());
    run("missing", ask(0, L"nope"), ask(0, L"num"));
    run("missing but wanted", ask(4, L"nope"), ask(0, L"num"));
    run("all", ask(0, NULL), none());
    run("no value", ask(8, NULL), none());
    run("a default", make(tell, 0, L"nope", (void *)1, REG_SZ, L"dflt", 0), make(tell, 4, L"nope", (void *)1, REG_DWORD, &number, 4));
    run("default lists", make(tell, 0, L"nope", (void *)1, REG_MULTI_SZ, L"a\0b\0", 0), make(tell, 0, L"nope", (void *)1, REG_EXPAND_SZ, L"%K32TEST%!", 0));
    run("a subkey", make(NULL, 1, L"kid", NULL, 0, NULL, 0), ask(0, L"in"));
    run("all of a subkey", ask(1, L"kid"), ask(2, L"num"));
    run("a missing subkey", make(NULL, 1, L"nokid", NULL, 0, NULL, 0), ask(0, L"in"));
    answer = (LONG)0xC0000001;
    run("refused", ask(0, L"num"), ask(0, L"str"));
    answer = (LONG)0xC0000023;
    run("too small", ask(0, L"num"), ask(0, L"str"));
    answer = 0;
}

/* How much of the value "list" the registry keeps, and what
   RegQueryValueExW makes of it. */
static void kept(void)
{
    static const WCHAR name[] = L"list";
    UNICODE_STRING s = {8, 10, (WCHAR *)name};
    ULONG b[20], n = 0;
    BYTE data[20];
    DWORD size = sizeof data, i;
    LONG e = value_of(key, &s, 2, b, sizeof b, &n);
    memset(data, 0x58, sizeof data);
    RegQueryValueExW(key, name, NULL, NULL, data, &size);
    printf("  kept %lx %lu, read %lu:", (unsigned long)e, b[2], size);
    for (i = 0; i < sizeof data; i++)
        printf(" %02x", data[i]);
    printf("\n");
}

/* Lists of every form, and values without data, which count as missing. */
static void lists(void)
{
    static const struct { const WCHAR *what; const WCHAR *data; DWORD size; } forms[] = {
        {L"two NULs", L"a\0b\0", 10}, {L"one NUL", L"a\0b\0", 8}, {L"no NUL", L"a\0b", 6}, {L"three NULs", L"a\0b\0\0", 12},
        {L"no NUL, more behind", L"a\0bc", 6}, {L"text, no NUL", L"ab", 4}, {L"text, more behind", L"abc", 4},
        {L"an empty text", L"a\0\0b\0", 12}, {L"first an empty one", L"\0a\0", 8}, {L"only a NUL", L"", 2}, {L"nothing", L"", 0},
    };
    char what[40];
    int i;
    for (i = 0; i < 11; i++) {
        RegSetValueExW(key, L"list", 0, forms[i].what[0] == 't' && i > 3 ? REG_SZ : REG_MULTI_SZ, (const BYTE *)forms[i].data, forms[i].size);
        snprintf(what, sizeof what, "%ls", forms[i].what);
        kept();
        run(what, ask(0, L"list"), ask(0x10, L"list"));
    }
    run("nothing but wanted", ask(4, L"list"), none());
    run("nothing with a default", make(tell, 0, L"list", (void *)1, REG_SZ, L"dflt", 0), none());
    run("no default", make(tell, 0, L"nope", (void *)1, REG_SZ, NULL, 0), none());
    run("nothing deleted", ask(0x40, L"list"), none());
    printf("  %ld\n", RegQueryValueExW(key, L"list", NULL, NULL, NULL, NULL));
}

static void stored(void)
{
    DWORD n = 9, d = 7;
    WCHAR w[20] = L"zz";
    UNICODE_STRING s = {0, sizeof w, w}, fresh = {0, 0, NULL}, tiny = {0, 4, w}, list = {0, 0, NULL};
    LONG b[8] = {-32}, c[8] = {32}, tight[4] = {-8};
    entry typed;
    run("a number", direct(L"num", &n), none());
    printf("  %lx\n", n);
    run("a text", direct(L"str", &s), none());
    printf("  %u %u [%ls]\n", s.Length, s.MaximumLength, w);
    run("a new text", direct(L"exp", &fresh), none());
    printf("  %u %u [%ls]\n", fresh.Length, fresh.MaximumLength, fresh.Buffer);
    RtlFreeUnicodeString(&fresh);
    run("no room", direct(L"str", &tiny), direct(L"bin", tight));
    printf("  %u %ld\n", tiny.Length, tight[0]);
    run("of a list", direct(L"multi", &list), none());
    printf("  %u [%ls]\n", list.Length, list.Buffer);
    RtlFreeUnicodeString(&list);
    run("bytes", direct(L"bin", b), direct(L"bin", c));
    printf("  [%.11s] %lu %lu [%.11s]\n", (char *)b, c[0], c[1], (char *)(c + 2));
    run("missing", direct(L"nope", &d), make(NULL, 0x20, NULL, &d, 0, NULL, 0));
    run("with a function", make(tell, 0x20, L"num", &d, 0, NULL, 0), none());
    typed = direct(L"num", &d);
    typed.flags |= 0x100;
    typed.type = (ULONG)REG_SZ << 24;
    run("another type", typed, none());
    printf("  %lu\n", d);
    typed.type = (ULONG)REG_DWORD << 24;
    run("that type", typed, none());
    printf("  %lx\n", d);
    d = 7;
    run("no texts", make(NULL, 0xA0, L"str", &d, 0, NULL, 0), none());
    printf("  %lu\n", d);
    run("deleted", ask(0x40, L"num"), ask(0, L"num"));
}

static void keys(void)
{
    static const ULONG options[] = {0, 8, 0x10, 4, 1, 2, 0x20};
    UNICODE_STRING name;
    OBJECT_ATTRIBUTES oa;
    HANDLE h;
    LONG r;
    int i;
    r = check(0, path);
    printf("check: %lx", (unsigned long)r);
    printf(", of the user %lx", (unsigned long)check(5, sub));
    printf(", missing %lx", (unsigned long)check(0, L"\\Registry\\Machine\\Nowhere"));
    printf(", the control set %lx %lx", (unsigned long)check(1, L""), (unsigned long)check(2, L""));
    printf(", Windows NT %lx", (unsigned long)check(3, L""));
    printf(", unknown place %lx", (unsigned long)check(6, L""));
    printf(", a key %lx, no path %lx\n", (unsigned long)check(0x40000000, (const WCHAR *)key), (unsigned long)check(0, NULL));
    RtlInitUnicodeString(&name, path);
    InitializeObjectAttributes(&oa, &name, OBJ_CASE_INSENSITIVE, NULL, NULL);
    for (i = 0; i < 7; i++) {
        r = open_ex(&h, KEY_READ, &oa, options[i]);
        printf("options %lx: %lx\n", options[i], (unsigned long)r);
        if (r >= 0)
            RegCloseKey((HKEY)h);
    }
}

int main(void)
{
    UNICODE_STRING user;
    DWORD number = 0x11223344;
    HKEY kid;
    LONG r;
    FIND(value_of, "NtQueryValueKey");
    FIND(query, "RtlQueryRegistryValues");
    FIND(check, "RtlCheckRegistryKey");
    FIND(user_path, "RtlFormatCurrentUserKeyPath");
    FIND(open_ex, "NtOpenKeyEx");
    SetEnvironmentVariableW(L"K32TEST", L"var");
    r = user_path(&user);
    printf("the user's key: %lx %d\n", (unsigned long)r, _wcsnicmp(user.Buffer, L"\\REGISTRY\\USER\\", 15) == 0);
    swprintf(sub, 60, L"Software\\k32rtlreg_%lu", GetCurrentProcessId());
    swprintf(path, 200, L"%ls\\%ls", user.Buffer, sub);
    RtlFreeUnicodeString(&user);
    if (RegCreateKeyExW(HKEY_CURRENT_USER, sub, 0, NULL, REG_OPTION_VOLATILE, KEY_ALL_ACCESS, NULL, &key, NULL) != 0)
        return 1;
    RegCreateKeyExW(key, L"kid", 0, NULL, REG_OPTION_VOLATILE, KEY_ALL_ACCESS, NULL, &kid, NULL);
    RegSetValueExW(key, L"num", 0, REG_DWORD, (const BYTE *)&number, 4);
    RegSetValueExW(key, L"str", 0, REG_SZ, (const BYTE *)L"abc", 8);
    RegSetValueExW(key, L"exp", 0, REG_EXPAND_SZ, (const BYTE *)L"%K32TEST%x", 22);
    RegSetValueExW(key, L"multi", 0, REG_MULTI_SZ, (const BYTE *)L"a\0bc\0", 12);
    RegSetValueExW(key, L"bin", 0, REG_BINARY, (const BYTE *)"12345678901", 11);
    RegSetValueExW(kid, L"in", 0, REG_DWORD, (const BYTE *)&number, 4);
    keys();
    called();
    lists();
    stored();
    RegCloseKey(kid);
    RegCloseKey(key);
    RegDeleteTreeW(HKEY_CURRENT_USER, sub);
    return 0;
}
