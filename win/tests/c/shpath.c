/* The Path functions of shlwapi that work on text alone: each over a list of
   awkward paths, wide and ANSI. */
// libs: shlwapi user32
#include <windows.h>
#include <shlwapi.h>
#include <stdio.h>
#include <string.h>

static const wchar_t *const PATHS[] = {
    L"", L"\\", L"a", L"a\\", L"a\\b", L"a\\b\\", L"a\\\\b", L"a/b", L"a/b/", L"a.b", L"a.b\\c", L"a.b c", L"a.", L"a..b", L".a", L"..", L"..\\a", L"a\\..", L"a\\.\\b", L"a\\..\\b", L"a\\..\\..\\b",
    L"\\a", L"\\a\\b", L"c:", L"c:a", L"c:\\", L"C:\\Dir\\File.Txt", L"c:\\a\\", L"c:\\a\\\\b", L"c:\\..\\a", L"c:\\a\\..", L"c:a:b", L"ab:c", L"\\\\", L"\\\\s", L"\\\\s\\", L"\\\\s\\t", L"\\\\s\\t\\", L"\\\\s\\t\\u", L"\\\\s\\t\\..\\u", L"\\\\s\\\\t",
    L"\\\\?\\c:\\a", L"\\\\?\\c:", L"\\\\?\\UNC\\s\\t\\u", L"\\\\?\\UNC\\s", L"\\\\?a", L"\\\\.\\pipe", L"http://a/b", L"h:a", L"ab+c.d:x", L"NAME.TXT", L"ABCDEFGHI.TXT", L"a.text", L"a b.c", L"a[1].txt", L"a[12]", L"[1].txt", L"a[x].txt", L"a*..", L"a...",
};

static const wchar_t *const LINES[] = {L"", L" ", L"a b", L"a  b c", L"\"a b\" c", L"\"a b", L"a ", L"  a  ", L"\"a\"", L"\"", L"\"\"", L"a,1", L"a, 1", L"\"a b\",-2", L"a,x", L"a,1,2", L" \"a\" ", L"a,0x1"};

static void change(const wchar_t *text)
{
    typedef BOOL(WINAPI * tells)(LPWSTR);
    typedef void(WINAPI * silent)(LPWSTR);
    static const struct { const char *name; tells f; } ONE[] = {{"spec", PathRemoveFileSpecW}, {"root", PathStripToRootW}, {"pretty", PathMakePrettyW}, {"quote", PathQuoteSpacesW}, {"icon", PathParseIconLocationW}};
    static const struct { const char *name; silent f; } TWO[] = {{"strip", PathStripPathW}, {"ext", PathRemoveExtensionW}, {"args", PathRemoveArgsW}, {"blanks", PathRemoveBlanksW}, {"plain", PathUndecorateW}};
    wchar_t path[MAX_PATH], *end;
    int i, r;
    printf("[%ls]", text);
    for (i = 0; i < 5; i++) {
        lstrcpyW(path, text);
        r = ONE[i].f(path);
        printf(" %s %d [%ls]", ONE[i].name, r, path);
    }
    for (i = 0; i < 5; i++) {
        lstrcpyW(path, text);
        TWO[i].f(path);
        printf(" %s [%ls]", TWO[i].name, path);
    }
    lstrcpyW(path, text);
    PathUnquoteSpacesW(path);
    printf(" unquoted [%ls]", path);
    lstrcpyW(path, text);
    end = PathAddBackslashW(path);
    printf(" + %d [%ls]", (int)(end - path), path);
    lstrcpyW(path, text);
    end = PathRemoveBackslashW(path);
    printf(" - %d [%ls]", (int)(end - path), path);
    lstrcpyW(path, text);
    r = PathAddExtensionW(path, L".x");
    printf(" .x %d [%ls]", r, path);
    lstrcpyW(path, text);
    r = PathRenameExtensionW(path, L".x");
    printf(" .x %d [%ls]\n", r, path);
}

static int place(const wchar_t *text, const wchar_t *found)
{
    return found ? (int)(found - text) : -1;
}

static void ask(const wchar_t *p)
{
    wchar_t out[MAX_PATH] = L"kept";
    BOOL r = PathCanonicalizeW(out, p);
    printf("[%ls] name %d ext %d next %d root %d args %d", p, place(p, PathFindFileNameW(p)), place(p, PathFindExtensionW(p)), place(p, PathFindNextComponentW(p)), place(p, PathSkipRootW(p)), place(p, PathGetArgsW(p)));
    printf(" is %d%d%d%d%d%d%d%d%d", PathIsRelativeW(p) != 0, PathIsRootW(p) != 0, PathIsUNCW(p) != 0, PathIsUNCServerW(p) != 0, PathIsUNCServerShareW(p) != 0, PathIsNetworkPathW(p) != 0, PathIsFileSpecW(p) != 0, PathIsLFNFileSpecW(p) != 0, PathIsURLW(p) != 0);
    printf(" drive %d whole %d [%ls]\n", PathGetDriveNumberW(p), r, out);
}

static void two(const wchar_t *a, const wchar_t *b)
{
    wchar_t out[4][MAX_PATH];
    int made, added, common, from_file, from_folder;
    memset(out, 0, sizeof out);
    made = PathCombineW(out[0], a, b) != NULL;
    lstrcpyW(out[1], a);
    added = PathAppendW(out[1], b);
    common = PathCommonPrefixW(a, b, NULL);
    from_file = PathRelativePathToW(out[2], a, 0, b, 0);
    from_folder = PathRelativePathToW(out[3], a, FILE_ATTRIBUTE_DIRECTORY, b, 0);
    printf("[%ls] [%ls] combine %d [%ls] append %d [%ls] common %d prefix %d root %d relative %d [%ls] %d [%ls]\n", a, b, made, out[0], added, out[1], common, PathIsPrefixW(a, b) != 0, PathIsSameRootW(a, b) != 0, from_file, out[2], from_folder, out[3]);
}

static void pairs(void)
{
    static const wchar_t *const FROM[] = {L"", L"a", L"c:\\x", L"c:\\x\\y\\", L"c:\\", L"\\\\s\\t\\u"};
    static const wchar_t *const TO[] = {L"", L"b", L"\\b", L"..\\b", L"..\\..\\..\\b", L"d:\\b", L"c:b", L"\\\\s\\t\\v", L".", L"b\\", L"c:\\x\\z", L"C:\\X\\Y", L"c:\\xy"};
    wchar_t out[MAX_PATH] = L"kept";
    int i, j;
    for (i = 0; i < 6; i++)
        for (j = 0; j < 13; j++)
            two(FROM[i], TO[j]);
    i = PathCombineW(out, NULL, NULL) != NULL;
    printf("two nulls: %d [%ls]\n", i, out);
    i = PathCombineW(out, L"a", NULL) != NULL;
    printf("one null: %d [%ls]\n", i, out);
}

static void patterns(void)
{
    static const wchar_t *const SPECS[] = {L"", L"*", L"*.*", L"*.txt", L"*.TXT", L"a*", L"?", L"??", L"*.t?t", L"x;*.txt", L"x; *.txt", L"*.txt;", L"a.txt?", L"*.a*.t*"};
    static const wchar_t *const NAMES[] = {L"a.txt", L"a", L"a.b.txt", L"c:\\a.txt", L"ab"};
    int i, j;
    for (i = 0; i < 14; i++) {
        printf("[%ls]:", SPECS[i]);
        for (j = 0; j < 5; j++)
            printf(" %d%d%d", PathMatchSpecW(NAMES[j], SPECS[i]) != 0, PathMatchSpecExW(NAMES[j], SPECS[i], PMSF_NORMAL) == S_OK, PathMatchSpecExW(NAMES[j], SPECS[i], PMSF_MULTIPLE | PMSF_DONT_STRIP_SPACES) == S_OK);
        printf("\n");
    }
}

static void lengths(void)
{
    wchar_t path[MAX_PATH + 10], out[MAX_PATH + 10];
    int n, r[5], size;
    for (n = 256; n < 260; n++) {
        for (size = 0; size < n; size++)
            path[size] = size == 1 ? ':' : size == 2 ? '\\' : size == 5 ? ' ' : 'a';
        path[n] = 0;
        lstrcpyW(out, path);
        r[0] = PathAddBackslashW(out) != NULL;
        lstrcpyW(out, path);
        r[1] = PathQuoteSpacesW(out);
        r[2] = PathCombineW(out, path, L"b") != NULL;
        lstrcpyW(out, path);
        r[3] = PathAppendW(out, L"b");
        r[4] = PathCanonicalizeW(out, path);
        printf("%d: %d %d %d %d %d\n", n, r[0], r[1], r[2], r[3], r[4]);
    }
    for (n = 0; n < 24; n++) {
        lstrcpyW(out, L"kept");
        size = PathCompactPathExW(out, L"c:\\one\\two\\three.txt", n, 0);
        printf("%d: %d [%ls]\n", n, size, out);
    }
}

static void ansi(void)
{
    char path[MAX_PATH] = "c:\\d\xE4r\\file.txt", out[MAX_PATH];
    int r;
    printf("ANSI: name %d ext %d", (int)(PathFindFileNameA(path) - path), (int)(PathFindExtensionA(path) - path));
    r = PathCombineA(out, path, "..\\x") != NULL;
    printf(" combine %d [%s]", r, out + 6);
    r = PathMatchSpecA(path, "*.TXT");
    printf(" match %d", r);
    r = PathRemoveFileSpecA(path);
    printf(" spec %d length %d", r, lstrlenA(path));
    r = PathAppendA(path, "b");
    printf(" append %d [%s]", r, path + 6);
    PathStripPathA(path);
    printf(" strip [%s] %d %d", path, PathIsRelativeA(path), PathIsUNCA("\\\\a\\b"));
    PathBuildRootA(path, 2);
    printf(" root [%s] type %u\n", path, PathGetCharTypeA('*'));
}

int main(void)
{
    int i;
    wchar_t root[8];
    for (i = 0; i < (int)(sizeof PATHS / sizeof *PATHS); i++)
        ask(PATHS[i]);
    for (i = 0; i < (int)(sizeof PATHS / sizeof *PATHS); i++)
        change(PATHS[i]);
    for (i = 0; i < (int)(sizeof LINES / sizeof *LINES); i++) {
        ask(LINES[i]);
        change(LINES[i]);
    }
    pairs();
    patterns();
    lengths();
    ansi();
    for (i = -1; i < 27; i += 9) {
        PathBuildRootW(root, i);
        printf("root %d [%ls]\n", i, root);
    }
    for (i = 0; i < 256; i++)
        printf("%u%s", PathGetCharTypeW((wchar_t)i), i % 32 == 31 ? "\n" : " ");
    printf("null: %d %d %d %d %d\n", PathIsRelativeW(NULL), PathFindFileNameW(NULL) == NULL, PathRemoveFileSpecW(NULL), PathAddBackslashW(NULL) == NULL, PathGetDriveNumberW(NULL));
    return 0;
}
