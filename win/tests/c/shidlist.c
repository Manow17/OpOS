/* Item lists: paths to lists and back, the IL functions, the lists of known
   folders, and names that lead to nothing. */
// libs: shell32 ole32 user32
#include <windows.h>
#include <shlobj.h>
#include <stdio.h>
#include <string.h>

static wchar_t windows[MAX_PATH];

/* Whether the path of `list` is `path`. */
static int leads_to(LPCITEMIDLIST list, const wchar_t *path)
{
    wchar_t found[MAX_PATH] = L"kept";
    return SHGetPathFromIDListW(list, found) && _wcsicmp(found, path) == 0;
}

static void lists(void)
{
    LPITEMIDLIST folder = ILCreateFromPathW(windows), copy = ILClone(folder), first, both, file;
    LPCITEMIDLIST last = ILFindLastID(folder);
    wchar_t path[MAX_PATH], drive[4];
    char narrow[MAX_PATH];
    int r;
    if (!folder) {
        printf("no list for the Windows folder\n");
        return;
    }
    printf("from a path: %d, a copy equal: %d\n", leads_to(folder, windows), ILIsEqual(folder, copy));
    r = SHGetPathFromIDListA(folder, narrow);
    printf("ANSI: %d, %d\n", r, lstrlenA(narrow) == lstrlenW(windows));
    printf("sizes agree: %d\n", ILGetSize(folder) == ILGetSize(copy));
    printf("its own parent: %d, at once: %d\n", ILIsParent(folder, copy, FALSE), ILIsParent(folder, copy, TRUE));
    r = ILRemoveLastID(copy);
    lstrcpynW(drive, windows, 4);
    printf("last one off: %d, the drive: %d\n", r, leads_to(copy, drive));
    printf("parent: %d, at once: %d, the other way: %d\n", ILIsParent(copy, folder, FALSE), ILIsParent(copy, folder, TRUE), ILIsParent(folder, copy, FALSE));
    printf("the child is the last: %d\n", ILFindChild(copy, folder) == last);
    both = ILCombine(copy, last);
    printf("together again: %d\n", ILIsEqual(both, folder));
    ILFree(both);
    both = ILCombine(NULL, folder);
    printf("with none: %d\n", ILIsEqual(both, folder));
    ILFree(both);
    first = ILCloneFirst(folder);
    printf("first alone, more follows: %d %d\n", first->mkid.cb == folder->mkid.cb, ILGetNext(ILGetNext(first)) != NULL);
    ILFree(first);
    while (ILRemoveLastID(copy))
        ;
    printf("emptied: size %u, equal: %d, next null: %d\n", ILGetSize(copy), ILIsEqual(copy, folder), ILGetNext(copy) == NULL);
    ILFree(copy);

    wsprintfW(path, L"%s\\no such\\file.txt", windows);
    file = SHSimpleIDListFromPath(path);
    printf("not there: %d, below: %d\n", leads_to(file, path), ILIsParent(folder, file, FALSE));
    ILFree(file);
    printf("not there, asked for: %d\n", ILCreateFromPathW(path) == NULL);
    lstrcpyW(path, windows);
    lstrcatW(path, L"\\");
    file = ILCreateFromPathW(path);
    printf("a backslash more: %d\n", leads_to(file, windows));
    ILFree(file);
    ILFree(folder);
    printf("null: size %u, %d %d %d %d\n", ILGetSize(NULL), ILClone(NULL) == NULL, ILGetNext(NULL) == NULL, ILFindLastID(NULL) == NULL, ILRemoveLastID(NULL));
}

static void parse(const char *what, const wchar_t *name)
{
    LPITEMIDLIST list = (LPITEMIDLIST)(ULONG_PTR)1;
    SFGAOF attributes = 0;
    HRESULT h = SHParseDisplayName(name, NULL, &list, SFGAO_FOLDER | SFGAO_FILESYSTEM | SFGAO_STREAM, &attributes);
    printf("%s: %08lx, null: %d, attributes %08lx\n", what, h, list == NULL, attributes);
    if (h == S_OK)
        ILFree(list);
}

static void folder(const char *what, int csidl)
{
    LPITEMIDLIST list = NULL;
    wchar_t path[MAX_PATH] = L"kept";
    HRESULT h = SHGetSpecialFolderLocation(NULL, csidl, &list);
    BOOL ok;
    printf("%s: %08lx, null: %d", what, h, list == NULL);
    if (list) {
        ok = SHGetPathFromIDListW(list, path);
        printf(", size %u, path: %d, empty: %d", csidl == CSIDL_WINDOWS ? 0 : ILGetSize(list), ok, path[0] == 0);
        ILFree(list);
    }
    printf("\n");
}

int main(void)
{
    wchar_t path[MAX_PATH] = L"kept";
    int r;
    CoInitialize(NULL);
    SHGetFolderPathW(NULL, CSIDL_WINDOWS, NULL, 0, windows);
    lists();
    parse("a folder", windows);
    parse("a missing file", L"C:\\no such file");
    parse("a missing folder", L"C:\\no such folder\\x");
    parse("a relative name", L"no such name");
    folder("the desktop", CSIDL_DESKTOP);
    folder("the computer", CSIDL_DRIVES);
    folder("windows", CSIDL_WINDOWS);
    folder("no such number", 0x7f);
    r = SHGetPathFromIDListW(NULL, path);
    printf("no list: %d, empty: %d\n", r, path[0] == 0);
    CoUninitialize();
    return 0;
}
