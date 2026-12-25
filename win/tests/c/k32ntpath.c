/* ntdll's DOS paths: which form a path has, the device it names, its full
   and its NT path, and the current directory. */
#include <windows.h>
#include <winternl.h>
#include <stdio.h>
#include <wchar.h>

typedef struct {
    UNICODE_STRING name;
    HANDLE directory;
    void *reference;
} relative_name;

static ULONG(NTAPI *form)(PCWSTR);
static ULONG(NTAPI *device)(PCWSTR);
static ULONG(NTAPI *full)(PCWSTR, ULONG, PWSTR, PWSTR *);
static LONG(NTAPI *full_ex)(PCWSTR, ULONG, PWSTR, PWSTR *, ULONG *);
static LONG(NTAPI *nt)(PCWSTR, PUNICODE_STRING, PWSTR *, relative_name *);
static BOOLEAN(NTAPI *nt_bool)(PCWSTR, PUNICODE_STRING, PWSTR *, relative_name *);
static LONG(NTAPI *set_directory)(PUNICODE_STRING);
static ULONG(NTAPI *get_directory)(ULONG, PWSTR);
static void(NTAPI *init)(PUNICODE_STRING, PCWSTR);
static void(NTAPI *release)(PUNICODE_STRING);

#define FIND(p, name) (p = (void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), name))

static const WCHAR *const paths[] = {
    L"C:\\a\\b.txt", L"C:/a/./x/../b.txt", L"C:a", L"a\\b", L"..\\x", L"\\x\\y", L"\\\\srv\\sh\\f", L"\\\\srv", L"\\\\srv\\sh\\..\\..\\x", L"\\\\.\\COM1",
    L"\\\\.\\x\\..\\y", L"\\\\.", L"\\\\?", L"\\\\?\\C:\\a\\..\\b", L"\\??\\C:\\a", L"NUL", L"nul:", L"C:\\a\\nul", L"nul.txt", L"COM1", L"com1:x", L"COM0",
    L"CON", L"conout$", L"C:\\a\\con", L"LPT9 ", L"AUX.txt", L"C:\\a. .", L"C:\\a.\\b", L"C:\\a..\\b", L"C:\\a\\", L"C:\\", L"c:\\x", L"C:\\...", L"", L" ",
    L"a ", L" a", L".", L"\\", L"//a/b/c", L"\\\\?\\UNC\\s\\x", L"1:\\x", L"C:\\nul\\x", L"NUL .txt", L"::", L":\\"};

static void show(const WCHAR *path)
{
    WCHAR b[300] = L"";
    PWSTR part = NULL, nt_part = NULL;
    ULONG f = form(path), d = device(path), n = full(path, sizeof b, b, &part);
    UNICODE_STRING u;
    relative_name rel;
    LONG s = nt(path, &u, &nt_part, &rel);
    printf("[%ls] form %lu, device %lx, full %lu [%ls] part [%ls]", path, f, d, n, b, part ? part : L"(none)");
    if (s < 0) {
        printf(", NT %lx\n", (unsigned long)s);
        return;
    }
    printf(", NT [%ls] +%d part [%ls]\n", u.Buffer, u.MaximumLength - u.Length, nt_part ? nt_part : L"(none)");
    release(&u);
}

static void sizes(void)
{
    static const ULONG room[] = {600, 18, 17, 16, 4, 0};
    static const WCHAR *const some[] = {L"C:\\abc\\x", L"C:\\abc\\", L"", L"NUL"};
    int i, k;
    for (i = 0; i < 4; i++)
        for (k = 0; k < 6; k++) {
            WCHAR b[300] = L"zz";
            PWSTR part = (PWSTR)1;
            ULONG length = 77;
            LONG s = full_ex(some[i], room[k], b, &part, &length);
            printf("[%ls] in %lu: %lx, [%ls], part %s, length %lu\n", some[i], room[k], (unsigned long)s, b, part ? "there" : "none", length);
        }
}

static void go(const WCHAR *to)
{
    UNICODE_STRING u;
    WCHAR b[300] = L"";
    LONG s;
    ULONG n;
    init(&u, to);
    s = set_directory(&u);
    n = get_directory(sizeof b, b);
    printf("to [%ls]: %lx, now %lu [%ls]\n", to, (unsigned long)s, n, b);
}

static void directory(void)
{
    static const WCHAR *const to[] = {L"C:\\Windows\\", L"nowhere", L"", L"System32", L"..", L"\\", L"C:\\Windows", L"C:", L"NUL", L"C:\\nowhere\\x"};
    WCHAR b[4] = L"zz", w[MAX_PATH];
    ULONG n;
    BOOL ok;
    DWORD e;
    int i;
    for (i = 0; i < 10; i++)
        go(to[i]);
    n = get_directory(4, b);
    printf("in 4 bytes: %lu [%ls]\n", n, b);
    ok = SetCurrentDirectoryW(L"nowhere");
    e = GetLastError();
    printf("SetCurrentDirectoryW: %d, error %lu\n", ok, e);
    SetCurrentDirectoryW(L"System32");
    GetCurrentDirectoryW(MAX_PATH, w);
    printf("the same directory: [%ls]\n", w);
}

int main(void)
{
    WCHAR b[MAX_PATH];
    PWSTR part;
    UNICODE_STRING u;
    BOOLEAN ok;
    DWORD n;
    int i;
    FIND(form, "RtlDetermineDosPathNameType_U");
    FIND(device, "RtlIsDosDeviceName_U");
    FIND(full, "RtlGetFullPathName_U");
    FIND(full_ex, "RtlGetFullPathName_UEx");
    FIND(nt, "RtlDosPathNameToNtPathName_U_WithStatus");
    FIND(nt_bool, "RtlDosPathNameToNtPathName_U");
    FIND(set_directory, "RtlSetCurrentDirectory_U");
    FIND(get_directory, "RtlGetCurrentDirectory_U");
    FIND(init, "RtlInitUnicodeString");
    FIND(release, "RtlFreeUnicodeString");
    SetCurrentDirectoryW(L"C:\\Windows");
    for (i = 0; i < (int)(sizeof paths / sizeof *paths); i++)
        show(paths[i]);
    sizes();
    ok = nt_bool(L"a\\", &u, NULL, NULL);
    printf("as a BOOLEAN: %d [%ls]\n", ok, u.Buffer);
    release(&u);
    printf("of nothing: %d\n", nt_bool(L"", &u, NULL, NULL));
    n = GetFullPathNameW(L"\\\\srv\\sh\\f", MAX_PATH, b, &part);
    printf("GetFullPathNameW: %lu [%ls] part [%ls]\n", n, b, part);
    n = GetFullPathNameW(L"nul.txt", MAX_PATH, b, &part);
    printf("GetFullPathNameW: %lu [%ls] part [%ls]\n", n, b, part);
    directory();
    return 0;
}
