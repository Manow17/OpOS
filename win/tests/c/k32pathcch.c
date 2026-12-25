/* PathCch*: paths in buffers of a known size. What they make of each kind of
   path is compared by opos-rtl's unit tests; here it is the buffers. */
// libs: pathcch
#include <windows.h>
#include <pathcch.h>
#include <stdio.h>
#include <wchar.h>


static WCHAR buf[400];

static const WCHAR *set(const WCHAR *path)
{
    wcscpy(buf, path);
    return buf;
}

static void show(const char *what, size_t room, HRESULT r)
{
    printf("%s %d: %lx '%ls'\n", what, (int)room, (unsigned long)r, buf);
}

int main(void)
{
    static const size_t rooms[] = {0, 1, 3, 4, 5, 6, 7, 8, 32768, 32769};
    static const WCHAR *exts[] = {L".x", L"x", L"", L".", L".x.y", L"x y", L"\\"};
    static const WCHAR *paths[] = {L"C:\\a\\..\\b.c", L"\\\\?\\C:\\a", L"\\\\s\\h\\x\\", L"..\\a", L"C:", L"a.b"};
    const WCHAR *at;
    WCHAR *end, *made;
    size_t left;
    int i;
    for (i = 0; i < 8; i++) {
        size_t n = rooms[i];
        set(L"a.b");
        show("add a backslash", n, PathCchAddBackslash(buf, n));
        set(L"a.b\\");
        show("remove it", n, PathCchRemoveBackslash(buf, n));
        set(L"a.b");
        show("remove the extension", n, PathCchRemoveExtension(buf, n));
        set(L"a.b");
        show("another extension", n, PathCchRenameExtension(buf, n, L"cde"));
        set(L"\\\\?\\C:");
        show("strip the prefix", n, PathCchStripPrefix(buf, n));
        set(L"\\\\?\\C:\\abc");
        show("of a longer one", n, PathCchStripPrefix(buf, n));
        set(L"\\\\?\\UNC\\s\\x");
        show("of a share", n, PathCchStripPrefix(buf, n));
        set(L"C:\\abc");
        show("where there is none", n, PathCchStripPrefix(buf, n));
        set(L"Q");
        show("canonical", n, PathCchCanonicalize(buf, n, L"C:\\abc"));
        set(L"a.b");
        show("append", n, PathCchAppend(buf, n, L"c"));
    }
    for (i = 8; i < 10; i++) {
        set(L"C:\\a");
        show("add a backslash", rooms[i], PathCchAddBackslash(buf, rooms[i]));
        show("remove it", rooms[i], PathCchRemoveBackslash(buf, rooms[i]));
        show("remove the file", rooms[i], PathCchRemoveFileSpec(buf, rooms[i]));
        show("canonical", rooms[i], PathCchCanonicalize(buf, rooms[i], L"D:\\"));
    }
    for (i = 0; i < 7; i++) {
        set(L"a");
        show("extension", i, PathCchAddExtension(buf, 300, exts[i]));
        set(L"a.b");
        show("where one is", i, PathCchAddExtension(buf, 300, exts[i]));
        show("another", i, PathCchRenameExtension(buf, 300, exts[i]));
    }
    for (i = 0; i < 6; i++) {
        HRESULT r;
        at = NULL;
        r = PathCchSkipRoot(paths[i], &at);
        printf("%ls: %lx %d, root %d, unc %d", paths[i], (unsigned long)r, at ? (int)(at - paths[i]) : -1, PathCchIsRoot(paths[i]), PathIsUNCEx(paths[i], &at));
        PathCchFindExtension(paths[i], 100, &at);
        printf(", extension %d\n", (int)(at - paths[i]));
        set(paths[i]);
        show("  to the root", 300, PathCchStripToRoot(buf, 300));
        show("  canonical", 300, PathCchCanonicalizeEx(buf, 300, paths[i], PATHCCH_ENSURE_TRAILING_SLASH));
        show("  with the prefix", 300, PathCchCanonicalizeEx(buf, 300, paths[i], PATHCCH_ENSURE_IS_EXTENDED_LENGTH_PATH));
        show("  combined", 300, PathCchCombine(buf, 300, paths[i], L"\\z"));
        set(paths[i]);
        show("  appended", 300, PathCchAppend(buf, 300, L"\\z"));
    }
    set(L"a.b");
    show("with the end", 300, PathCchAddBackslashEx(buf, 300, &end, &left));
    printf("%d %d\n", (int)(end - buf), (int)left);
    show("with the end", 300, PathCchRemoveBackslashEx(buf, 300, &end, &left));
    printf("%d %d\n", (int)(end - buf), (int)left);
    for (i = 0; i < 300; i++)
        buf[i] = i % 100 == 99 ? '\\' : 'b';
    memcpy(buf, L"C:\\", 6);
    buf[300] = 0;
    printf("long: %lx", (unsigned long)PathAllocCanonicalize(buf, 0, &made));
    printf(" %d", made == NULL);
    /* (Without the second flag the program's manifest and a setting of the
       PC decide whether the prefix is needed.) */
    printf(" %lx", (unsigned long)PathAllocCanonicalize(buf, PATHCCH_ALLOW_LONG_PATHS | PATHCCH_FORCE_DISABLE_LONG_NAME_PROCESS, &made));
    printf(" %d '%.8ls'\n", (int)wcslen(made), made);
    LocalFree(made);
    printf("both: %lx", (unsigned long)PathAllocCombine(L"C:\\a", L"..\\b", 0, &made));
    printf(" '%ls'\n", made);
    LocalFree(made);
    printf("neither: %lx\n", (unsigned long)PathAllocCombine(NULL, NULL, 0, &made));
    return 0;
}
