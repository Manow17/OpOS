/* Volumes and drives: what is told of a volume, its name, the volume a path
 * is on, the lists of volumes and devices, and the space on a disk. On `C:`,
 * a letter that no drive has, and folders and files made here. */
#define _WIN32_WINNT 0x0A00
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdio.h>
#include <wchar.h>

static WCHAR volume[60];
static WCHAR missing[4] = L"Q:\\";

/* `name` as it is the same everywhere: without the GUID and the letter of the
 * missing drive. */
static const WCHAR *shown(const WCHAR *name)
{
    static WCHAR out[400];
    WCHAR *at;
    if (!name)
        return L"(null)";
    wcscpy(out, name);
    at = wcschr(out, L'{');
    if (at && wcslen(at) >= 38)
        wmemmove(at + 1, at + 37, wcslen(at + 37) + 1);
    if (!wcsncmp(out, missing, 2))
        out[0] = L'?';
    return out;
}

static void information(const WCHAR *root)
{
    WCHAR label[300] = L"#", system[300] = L"#";
    DWORD serial = 0, longest = 1, flags = 0, e;
    BOOL ok;
    SetLastError(77);
    ok = GetVolumeInformationW(root, label, 300, &serial, &longest, &flags, system, 300);
    e = GetLastError();
    printf("information [%ls]: ", shown(root));
    if (ok)
        printf("%lu, a label %d, a number %d, a system %d, keeps case %d\n", longest, label[0] != L'#', serial != 0, system[0] != L'#', (flags & FILE_CASE_PRESERVED_NAMES) != 0);
    else
        printf("error %lu, %lu, %d %d\n", e, longest, label[0] == L'#', system[0] == L'#');
}

static void path_name(const WCHAR *path, DWORD size)
{
    WCHAR out[300] = L"#";
    BOOL ok;
    DWORD e;
    SetLastError(77);
    ok = GetVolumePathNameW(path, out, size);
    e = GetLastError();
    printf("path [%ls] %lu: %d", shown(path), size, ok);
    printf(" [%ls]", shown(out));
    if (!ok)
        printf(" error %lu", e);
    printf("\n");
}

static void volume_name(const WCHAR *path, DWORD size)
{
    WCHAR out[300] = L"#";
    BOOL ok;
    DWORD e;
    SetLastError(77);
    ok = GetVolumeNameForVolumeMountPointW(path, out, size);
    e = GetLastError();
    printf("name [%ls] %lu: %d", shown(path), size, ok);
    if (ok)
        printf(" same %d\n", !wcscmp(out, volume));
    else
        printf(" [%ls] error %lu\n", out, e);
}

static void space(const WCHAR *path)
{
    ULARGE_INTEGER available = {{0}}, total = {{0}}, unused = {{0}};
    DWORD sectors = 0, bytes = 0, free_clusters = 0, clusters = 0, e, f;
    BOOL ex, ok;
    SetLastError(77);
    ex = GetDiskFreeSpaceExW(path, &available, &total, &unused);
    e = GetLastError();
    SetLastError(77);
    ok = GetDiskFreeSpaceW(path, &sectors, &bytes, &free_clusters, &clusters);
    f = GetLastError();
    printf("space [%ls]: ", shown(path));
    if (ex && ok)
        printf("%d %d %d\n", available.QuadPart <= unused.QuadPart, unused.QuadPart <= total.QuadPart && total.QuadPart > 0, sectors && bytes >= 512 && free_clusters <= clusters);
    else
        printf("%d error %lu, %d error %lu\n", ex, e, ok, f);
}

static void path_names(const WCHAR *name, DWORD size)
{
    WCHAR out[300] = {0};
    DWORD needed = 99, e;
    BOOL ok;
    SetLastError(77);
    ok = GetVolumePathNamesForVolumeNameW(name, out, size, &needed);
    e = GetLastError();
    printf("paths [%ls] %lu: %d", shown(name), size, ok);
    if (ok)
        printf(" %lu [%ls] %d\n", needed, out, out[needed - 1] == 0 && out[needed - 2] == 0);
    else
        printf(" error %lu\n", e);
}

static void device(const WCHAR *name)
{
    WCHAR out[300] = {0};
    DWORD n, e;
    SetLastError(77);
    n = QueryDosDeviceW(name, out, 300);
    e = GetLastError();
    printf("device [%ls]: ", shown(name));
    if (n)
        printf("%lu more, [%.22ls]\n", n - (DWORD)wcslen(out), out);
    else
        printf("error %lu\n", e);
}

static void lists(void)
{
    static WCHAR all[70000];
    WCHAR name[60];
    HANDLE h;
    DWORD e, n;
    int count = 0, there = 0;
    BOOL ok;
    SetLastError(77);
    h = FindFirstVolumeW(name, 49);
    e = GetLastError();
    printf("volumes, 49 units: %d error %lu\n", h != INVALID_HANDLE_VALUE, e);
    h = FindFirstVolumeW(name, 50);
    if (h != INVALID_HANDLE_VALUE) {
        do {
            count++;
            there += !wcscmp(name, volume);
        } while (FindNextVolumeW(h, name, 60));
        e = GetLastError();
        printf("volumes: %d, this one %d, then error %lu\n", count > 0, there, e);
        ok = FindVolumeClose(h);
        printf("closed: %d\n", ok);
    }
    n = QueryDosDeviceW(NULL, all, 70000);
    printf("devices: %d, ends %d\n", n > 0, n > 1 && !all[n - 1] && !all[n - 2]);
    SetLastError(77);
    n = QueryDosDeviceW(NULL, all, 5);
    e = GetLastError();
    printf("devices, 5 units: %lu error %lu\n", n, e);
    for (n = 0, count = 0; n < 70000 && all[n]; n += (DWORD)wcslen(all + n) + 1)
        count++;
}

static void ansi(void)
{
    char label[300], system[20], name[60], path[20];
    WCHAR wide[60];
    DWORD serial = 0, wide_serial = 1, n, e, i;
    BOOL ok;
    ok = GetVolumeInformationA("C:\\", label, 300, &serial, NULL, NULL, system, 20);
    GetVolumeInformationW(L"C:\\", NULL, 0, &wide_serial, NULL, NULL, NULL, 0);
    printf("A: %d, same %d, %d\n", ok, serial == wide_serial, system[0] != 0);
    for (i = 0; i < 7; i++) {
        strcpy(system, "####");
        SetLastError(77);
        ok = GetVolumeInformationA("C:\\", NULL, 0, NULL, NULL, NULL, system, i);
        e = GetLastError();
        /* (NTFS and OpFS are both four letters.) */
        printf("A, system in %lu: %d %d %lu\n", i, ok, system[0] != '#', e);
    }
    ok = GetVolumeNameForVolumeMountPointA("C:\\", name, 60);
    MultiByteToWideChar(CP_ACP, 0, name, -1, wide, 60);
    printf("A, name: %d %d\n", ok, !wcscmp(wide, volume));
    ok = GetVolumePathNameA("c:\\windows", path, 20);
    printf("A, path: %d %s\n", ok, path);
    n = QueryDosDeviceA("C:", label, 300);
    printf("A, device: %d %.22s\n", n > 0, label);
    ok = GetDiskFreeSpaceA("C:\\", &n, NULL, NULL, NULL);
    printf("A, space: %d %d\n", ok, GetDiskFreeSpaceExA("C:\\", NULL, NULL, NULL));
}

static void by_handle(void)
{
    DWORD serial = 0, other = 1, longest = 0, e;
    HANDLE h = CreateFileW(L"k32vol.dir\\file", 0, 7, NULL, OPEN_EXISTING, 0, NULL);
    BOOL ok = GetVolumeInformationByHandleW(h, NULL, 0, &serial, &longest, NULL, NULL, 0);
    GetVolumeInformationW(NULL, NULL, 0, &other, NULL, NULL, NULL, 0);
    printf("by handle: %d %d %lu\n", ok, serial == other, longest);
    CloseHandle(h);
    h = CreateFileW(L"NUL", 0, 7, NULL, OPEN_EXISTING, 0, NULL);
    SetLastError(77);
    ok = GetVolumeInformationByHandleW(h, NULL, 0, &serial, NULL, NULL, NULL, 0);
    e = GetLastError();
    printf("by NUL's handle: %d %lu\n", ok, e);
    CloseHandle(h);
}

int main(void)
{
    static const WCHAR *const roots[] = {NULL, L"", L"C:", L"C:\\", L"c:/", L"C:\\Windows", L"C:\\Windows\\", L"k32vol.dir\\", L"k32vol.dir", L"\\", missing, L"\\\\?\\C:\\", L"\\\\.\\C:\\",
                                         L"\\\\?\\C:", L"none\\", L"C:\\.", L"k32vol.dir\\file\\", L"C:\\Windows\\..\\"};
    static const WCHAR *const paths[] = {NULL, L"", L"C:", L"C:\\", L"c:\\windows\\none\\x", L"\\\\?\\C:\\Windows", L"\\\\?\\c:", L"\\\\.\\C:\\a", L"c:/x", missing, L"  ", L"1:\\x", L"C:x"};
    static const WCHAR *const points[] = {NULL, L"", L"C:", L"C:\\", L"c:\\", L"C:\\Windows\\", L"C:\\Windows", missing, L"\\\\?\\C:\\", L".\\", L"C:/", L"none\\"};
    static const WCHAR *const devices[] = {L"C:", L"c:", L"C:\\", missing, L"NUL", L"none", L""};
    WCHAR path[100];
    DWORD drives = GetLogicalDrives(), n;
    UINT type;
    size_t i;

    while (drives & 1u << (missing[0] - L'A'))
        missing[0]++;
    CreateDirectoryW(L"k32vol.dir", NULL);
    CloseHandle(CreateFileW(L"k32vol.dir\\file", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));
    if (!GetVolumeNameForVolumeMountPointW(L"C:\\", volume, 60))
        printf("no name\n");
    printf("a name: %d %.11ls %ls\n", (int)wcslen(volume), volume, volume + 47);

    for (i = 0; i < sizeof roots / sizeof *roots; i++)
        information(roots[i]);
    information(volume);
    for (i = 0; i < sizeof paths / sizeof *paths; i++)
        path_name(paths[i], 300);
    for (n = 0; n < 6; n++)
        path_name(L"c:\\windows", n);
    path_name(L"\\\\?\\C:\\Windows", 7);
    path_name(L"\\\\?\\C:\\Windows", 8);
    for (i = 0; i < sizeof points / sizeof *points; i++)
        volume_name(points[i], 300);
    volume_name(volume, 300);
    volume_name(L"C:\\", 49);
    volume_name(L"C:\\", 50);
    volume_name(L"C:\\", 0);
    for (i = 0; i < 16; i++)
        space(roots[i]);
    space(L"k32vol.dir\\file");
    space(L"NUL");
    space(volume);
    path_names(volume, 300);
    path_names(volume, 5);
    path_names(volume, 4);
    path_names(volume, 0);
    path_names(L"C:\\", 300);
    path_names(L"", 300);
    path_names(L"\\\\?\\Volume{00000000-0000-0000-0000-000000000000}\\", 300);

    /* A path below the volume's name. */
    wcscpy(path, volume);
    wcscat(path, L"Windows");
    n = GetFileAttributesW(path);
    printf("a folder below: %d\n", n != INVALID_FILE_ATTRIBUTES && (n & FILE_ATTRIBUTE_DIRECTORY));
    path_name(path, 300);
    type = GetDriveTypeW(volume);
    printf("the type: %d\n", type == GetDriveTypeW(L"C:\\"));
    volume[48] = 0;
    information(volume);
    space(volume);
    path_names(volume, 300);
    volume_name(volume, 300);
    volume[48] = L'\\';

    for (i = 0; i < sizeof devices / sizeof *devices; i++) {
        wcscpy(path, devices[i]);
        if (devices[i] == missing)
            path[2] = 0;
        device(path);
    }
    lists();
    ansi();
    by_handle();
    DeleteFileW(L"k32vol.dir\\file");
    RemoveDirectoryW(L"k32vol.dir");
    return 0;
}
