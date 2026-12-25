/* SHGetFileInfo: type names, display names, attributes and kinds of
   programs; ExtractIconEx on a program with icons; SHGetStockIconInfo's
   arguments. */
// libs: shell32 ole32 user32
#include <windows.h>
#include <shellapi.h>
#include <shlobj.h>
#include <stdio.h>
#include <string.h>

static void info(const char *what, const wchar_t *path, DWORD attributes, UINT flags)
{
    SHFILEINFOW f;
    DWORD_PTR r;
    DWORD e;
    memset(&f, 0, sizeof f);
    lstrcpyW(f.szDisplayName, L"kept");
    SetLastError(77);
    r = SHGetFileInfoW(path, attributes, &f, sizeof f, flags);
    e = GetLastError();
    printf("%s: %d", what, (int)r);
    if (!r)
        printf(", error %lu", e);
    if (flags & SHGFI_ATTRIBUTES)
        printf(", folder %d, on a disk %d", (f.dwAttributes & SFGAO_FOLDER) != 0, (f.dwAttributes & SFGAO_FILESYSTEM) != 0);
    printf(", name [%ls]\n", f.szDisplayName);
}

/* The type's name: only that there is one, since it is in the PC's
   language. */
static void type(const char *what, const wchar_t *path, DWORD attributes)
{
    SHFILEINFOW w;
    SHFILEINFOA a;
    char narrow[MAX_PATH];
    DWORD_PTR r, s;
    memset(&w, 0, sizeof w);
    memset(&a, 0, sizeof a);
    WideCharToMultiByte(CP_ACP, 0, path, -1, narrow, MAX_PATH, NULL, NULL);
    r = SHGetFileInfoW(path, attributes, &w, sizeof w, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES);
    s = SHGetFileInfoA(narrow, attributes, &a, sizeof a, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES);
    printf("type of %s: %d %d, a name: %d, the same: %d\n", what, (int)r, (int)s, w.szTypeName[0] != 0, lstrlenA(a.szTypeName) == lstrlenW(w.szTypeName));
}

static void stock(const char *what, int id, UINT flags, DWORD size)
{
    SHSTOCKICONINFO s;
    HRESULT h;
    memset(&s, 0, sizeof s);
    s.cbSize = size;
    h = SHGetStockIconInfo((SHSTOCKICONID)id, flags, &s);
    printf("stock icon %s: %08lx, an icon: %d\n", what, h, s.hIcon != NULL);
    if (s.hIcon)
        DestroyIcon(s.hIcon);
}

int main(void)
{
    wchar_t self[MAX_PATH], folder[MAX_PATH];
    HICON none = NULL;
    SHFILEINFOW f;
    DWORD_PTR r;
    int i;
    CoInitialize(NULL);
    GetModuleFileNameW(NULL, self, MAX_PATH);
    lstrcpyW(folder, self);
    wcsrchr(folder, '\\')[1] = 0;
    lstrcatW(folder, L"no such file.zork");

    info("a missing file", folder, 0, SHGFI_TYPENAME | SHGFI_DISPLAYNAME);
    info("a missing file, attributes given", folder, FILE_ATTRIBUTE_NORMAL, SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES);
    info("no file", NULL, 0, SHGFI_TYPENAME);
    SHGetFolderPathW(NULL, CSIDL_WINDOWS, NULL, 0, folder);
    info("a folder", folder, 0, SHGFI_ATTRIBUTES);
    info("a program", self, 0, SHGFI_ATTRIBUTES);
    type("a folder", L"some", FILE_ATTRIBUTE_DIRECTORY);
    type("a text", L"some.txt", FILE_ATTRIBUTE_NORMAL);
    type("a program", L"some.exe", FILE_ATTRIBUTE_NORMAL);
    type("an unknown file", L"some.zork", FILE_ATTRIBUTE_NORMAL);
    type("a file without an extension", L"some", FILE_ATTRIBUTE_NORMAL);
    r = SHGetFileInfoW(self, 0, &f, sizeof f, SHGFI_EXETYPE);
    printf("a console program: %x\n", (unsigned)r);
    r = SHGetFileInfoW(folder, 0, &f, sizeof f, SHGFI_EXETYPE);
    printf("a folder is no program: %x\n", (unsigned)r);
    memset(&f, 0, sizeof f);
    r = SHGetFileInfoW(self, 0, &f, sizeof f, SHGFI_ICON | SHGFI_SMALLICON);
    printf("an icon: %d %d\n", (int)r, f.hIcon != NULL);
    DestroyIcon(f.hIcon);

    printf("icons in this program: %u\n", ExtractIconExW(self, -1, NULL, NULL, 0));
    for (i = 0; i < 5; i++) {
        HICON large = NULL;
        static const int from[] = {0, 1, 2, -7, -8};
        HICON big[3] = {0}, tiny[3] = {0};
        UINT both = ExtractIconExW(self, from[i], big, tiny, 3), k;
        printf("from %d: %u,", from[i], both);
        for (k = 0; k < 3; k++) {
            printf(" %d%d", big[k] != NULL, tiny[k] != NULL);
            DestroyIcon(big[k]);
            DestroyIcon(tiny[k]);
        }
        printf(", one alone: %u", ExtractIconExW(self, from[i], &large, NULL, 1));
        DestroyIcon(large);
        printf(", in both sizes: %u\n", ExtractIconExW(self, from[i], big, tiny, 1));
        large = ExtractIconW(NULL, self, (UINT)from[i]);
        printf("    ExtractIcon: %d\n", large != NULL);
        DestroyIcon(large);
    }
    printf("icons in a missing file: %u", ExtractIconExW(L"C:\\no such file.exe", -1, NULL, NULL, 0));
    printf(", taken: %x\n", ExtractIconExW(L"C:\\no such file.exe", 0, &none, NULL, 1));

    stock("application", SIID_APPLICATION, SHGSI_ICON, sizeof(SHSTOCKICONINFO));
    stock("warning", SIID_WARNING, SHGSI_ICON, sizeof(SHSTOCKICONINFO));
    stock("shield", SIID_SHIELD, SHGSI_ICON | SHGSI_SMALLICON, sizeof(SHSTOCKICONINFO));
    stock("error", SIID_ERROR, SHGSI_ICON, sizeof(SHSTOCKICONINFO));
    stock("past the last", 181, SHGSI_ICON, sizeof(SHSTOCKICONINFO));
    stock("before the first", -1, SHGSI_ICON, sizeof(SHSTOCKICONINFO));
    stock("of a wrong size", SIID_WARNING, SHGSI_ICON, 20);
    CoUninitialize();
    return 0;
}
