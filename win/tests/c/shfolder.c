/* The known folders: SHGetKnownFolderPath, SHGetFolderPath and relatives by
   GUID and by CSIDL, what fails and with what, and SHCreateDirectoryEx.
   Paths are printed from the user's folder or the system drive on, those a
   user can move only as there or not. */
// libs: shell32 ole32 user32
#define INITGUID
#include <windows.h>
#include <shlobj.h>
#include <knownfolders.h>
#include <stdio.h>
#include <string.h>

static wchar_t root[MAX_PATH], profile[MAX_PATH];

/* `path` with the user's folder and the drive taken off. */
static const wchar_t *tail(const wchar_t *path)
{
    size_t n = wcslen(profile);
    if (_wcsnicmp(path, profile, n) == 0)
        return path[n] ? path + n : L"(profile)";
    return path[0] && path[1] == ':' ? path + 2 : path;
}

static void known(const char *name, const GUID *id, DWORD flags, int movable)
{
    wchar_t *path = (wchar_t *)(ULONG_PTR)1;
    HRESULT h = SHGetKnownFolderPath(id, flags, NULL, &path);
    printf("%s, flags %lx: %08lx ", name, flags, h);
    if (h)
        printf("%s\n", path ? "pointer kept" : "null");
    else if (movable)
        printf("there: %d\n", (GetFileAttributesW(path) & FILE_ATTRIBUTE_DIRECTORY) != 0);
    else
        printf("%ls\n", _wcslwr(path) + (tail(path) - path));
    if (h == S_OK)
        CoTaskMemFree(path);
}

static void by_guid(void)
{
    static const GUID unknown = {1, 2, 3, {4}};
    known("profile", &FOLDERID_Profile, 0, 0);
    known("roaming", &FOLDERID_RoamingAppData, 0, 0);
    known("local", &FOLDERID_LocalAppData, 0, 0);
    known("local, create", &FOLDERID_LocalAppData, KF_FLAG_CREATE, 0);
    known("low", &FOLDERID_LocalAppDataLow, 0, 0);
    known("program data", &FOLDERID_ProgramData, 0, 0);
    known("public", &FOLDERID_Public, 0, 0);
    known("windows", &FOLDERID_Windows, 0, 0);
    known("system", &FOLDERID_System, 0, 0);
    known("fonts", &FOLDERID_Fonts, 0, 0);
    known("program files", &FOLDERID_ProgramFiles, 0, 0);
    known("documents", &FOLDERID_Documents, 0, 1);
    known("desktop", &FOLDERID_Desktop, 0, 1);
    known("saved games", &FOLDERID_SavedGames, 0, 1);
    known("pictures", &FOLDERID_Pictures, 0, 1);
    known("computer", &FOLDERID_ComputerFolder, 0, 0);
    known("recycle bin", &FOLDERID_RecycleBinFolder, 0, 0);
    known("unknown", &unknown, 0, 0);
    known("unknown", &unknown, KF_FLAG_DONT_VERIFY, 0);
    known("profile", &FOLDERID_Profile, 0x80000000, 0);
    known("profile", &FOLDERID_Profile, 0x1, 0);
    known("profile", &FOLDERID_Profile, KF_FLAG_NOT_PARENT_RELATIVE, 0);
}

static void by_number(const char *name, int csidl)
{
    wchar_t path[MAX_PATH] = L"kept", special[MAX_PATH] = L"kept";
    char narrow[MAX_PATH] = "kept", narrow_special[MAX_PATH] = "kept";
    HRESULT w = SHGetFolderPathW(NULL, csidl, NULL, 0, path);
    HRESULT a = SHGetFolderPathA(NULL, csidl, NULL, 0, narrow);
    BOOL sw = SHGetSpecialFolderPathW(NULL, special, csidl, FALSE);
    BOOL sa = SHGetSpecialFolderPathA(NULL, narrow_special, csidl, FALSE);
    printf("%s: %08lx %08lx %d %d", name, w, a, sw, sa);
    printf(" %ls, same: %d %d\n", w ? path : tail(path), lstrlenA(narrow) == lstrlenW(path), wcscmp(path, special) == 0 && strcmp(narrow, narrow_special) == 0);
}

static void sub(const char *name, int csidl, const wchar_t *folder)
{
    wchar_t path[MAX_PATH] = L"kept";
    HRESULT h = SHGetFolderPathAndSubDirW(NULL, csidl, NULL, 0, folder, path);
    printf("below, %s: %08lx [%ls]\n", name, h, tail(path));
}

static void make(const wchar_t *path)
{
    int r;
    DWORD e;
    SetLastError(77);
    r = SHCreateDirectoryExW(NULL, path, NULL);
    e = GetLastError();
    printf("  %d, error %lu, folder: %d\n", r, e, GetFileAttributesW(path) != INVALID_FILE_ATTRIBUTES && (GetFileAttributesW(path) & FILE_ATTRIBUTE_DIRECTORY));
}

static const wchar_t *in(const wchar_t *name)
{
    static wchar_t path[1024];
    wsprintfW(path, L"%s\\%s", root, name);
    return path;
}

static void directories(void)
{
    static const wchar_t *const names[] = {L"m\\n\\o", L"m\\n\\o", L"t\\", L"t\\", L"f", L"f\\g", L"bad*x", L"p/q", L"u\\..\\v"};
    static const wchar_t *const whole[] = {L"rel", L"rel\\a", L"", L"C:"};
    char narrow[MAX_PATH * 2];
    wchar_t path[600];
    HANDLE h;
    int i;
    CreateDirectoryW(root, NULL);
    h = CreateFileW(in(L"f"), GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    CloseHandle(h);
    for (i = 0; i < 9; i++) {
        printf("make %ls\n", names[i]);
        make(in(names[i]));
    }
    for (i = 0; i < 4; i++) {
        printf("make [%ls]\n", whole[i]);
        make(whole[i]);
    }
    printf("make null: %d\n", SHCreateDirectoryExW(NULL, NULL, NULL));
    lstrcpyW(path, in(L"m\\"));
    while (wcslen(path) < 247)
        wcscat(path, L"l");
    printf("make 247 characters\n");
    make(path);
    RemoveDirectoryW(path);
    WideCharToMultiByte(CP_ACP, 0, in(L"a\\b"), -1, narrow, sizeof narrow, NULL, NULL);
    printf("make, ANSI: %d", SHCreateDirectoryExA(NULL, narrow, NULL));
    printf(" %d\n", SHCreateDirectoryExA(NULL, narrow, NULL));
}

static void clean(void)
{
    static const wchar_t *const names[] = {L"m\\n\\o", L"m\\n", L"m", L"t", L"p\\q", L"p", L"u", L"v", L"a\\b", L"a"};
    int i;
    DeleteFileW(in(L"f"));
    for (i = 0; i < 10; i++)
        RemoveDirectoryW(in(names[i]));
    printf("cleaned: %d\n", RemoveDirectoryW(root));
}

int main(void)
{
    wchar_t *path, *name;
    static wchar_t self[MAX_PATH];
    setvbuf(stdout, NULL, _IONBF, 0);
    GetModuleFileNameW(NULL, self, MAX_PATH);
    name = wcsrchr(self, '\\') + 1;
    if (wcsrchr(name, '.'))
        *wcsrchr(name, '.') = 0;
    GetCurrentDirectoryW(MAX_PATH, root);
    if (root[wcslen(root) - 1] == '\\')
        root[wcslen(root) - 1] = 0;
    wcscat(root, L"\\");
    wcscat(root, name);
    wcscat(root, L"-dir");
    if (SHGetKnownFolderPath(&FOLDERID_Profile, 0, NULL, &path) == S_OK) {
        lstrcpynW(profile, path, MAX_PATH);
        CoTaskMemFree(path);
    }

    by_guid();
    by_number("roaming", CSIDL_APPDATA);
    by_number("local", CSIDL_LOCAL_APPDATA);
    by_number("common", CSIDL_COMMON_APPDATA);
    by_number("profile", CSIDL_PROFILE);
    by_number("computer", CSIDL_DRIVES);
    by_number("no number", 0x7f);
    by_number("a high bit", CSIDL_PROFILE | 0x10000);
    printf("no buffer: %08lx %d\n", SHGetFolderPathW(NULL, CSIDL_PROFILE, NULL, 0, NULL), SHGetSpecialFolderPathW(NULL, NULL, CSIDL_PROFILE, FALSE));
    sub("none", CSIDL_LOCAL_APPDATA, NULL);
    sub("empty", CSIDL_LOCAL_APPDATA, L"");
    sub("missing", CSIDL_LOCAL_APPDATA, L"no such\\folder");
    sub("missing, not looked at", CSIDL_LOCAL_APPDATA | CSIDL_FLAG_DONT_VERIFY, L"no such\\folder");
    directories();
    clean();
    return 0;
}
