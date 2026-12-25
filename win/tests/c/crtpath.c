/* The C runtimes' paths: _splitpath(_s), _makepath(_s), _fullpath, the
   current directory and drive, _searchenv(_s) and the names of tmpnam and
   _tempnam. The results, errno and how often the invalid-parameter handler
   runs. */
#include <windows.h>
#include <direct.h>
#include <errno.h>
#include <io.h>
#include <process.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

static int handled;
/* A null pointer the compiler does not know to be one. */
static void *volatile nothing;

static void __cdecl handler(const wchar_t *e, const wchar_t *f, const wchar_t *file, unsigned line, uintptr_t r)
{
    (void)e, (void)f, (void)file, (void)line, (void)r;
    handled++;
}

static void show(const char *what, long long result)
{
    int e = errno;
    printf("%s: %lld errno %d handler %d\n", what, result, e, handled);
}

#define RUN(call) (errno = 0, handled = 0, show(#call, (long long)(call)))

static void splits(void)
{
    static const char *const paths[] = {"c:\\a\\b.txt", "c:b.txt", "\\a\\b", "a/b\\c.d.e", ".x", "a.b\\c", "c:", "", "\\\\srv\\sh\\f.t", "x:y:z", "dir\\", "..", "file."};
    char drive[_MAX_DRIVE], dir[_MAX_DIR], name[_MAX_FNAME], ext[_MAX_EXT];
    wchar_t wname[_MAX_FNAME];
    int i;
    for (i = 0; i < (int)(sizeof paths / sizeof *paths); i++) {
        _splitpath(paths[i], drive, dir, name, ext);
        printf("%s: [%s] [%s] [%s] [%s]\n", paths[i], drive, dir, name, ext);
    }
    _wsplitpath(L"a\\wide.name", NULL, NULL, wname, NULL);
    printf("wide [%ls]\n", wname);
    RUN(_splitpath_s("c:\\a\\bcd.txt", drive, 3, dir, 4, name, 4, ext, 5));
    printf("[%s] [%s] [%s] [%s]\n", drive, dir, name, ext);
    RUN(_splitpath_s("c:\\a\\bcd.txt", drive, 3, dir, 4, name, 3, ext, 5));
    printf("[%s] [%s] [%s] [%s]\n", drive, dir, name, ext);
    RUN(_splitpath_s(nothing, drive, 3, dir, 4, NULL, 0, NULL, 0));
    RUN(_splitpath_s("c:\\a", nothing, 3, NULL, 0, NULL, 0, NULL, 0));
    RUN(_splitpath_s("c:\\a", NULL, 0, NULL, 0, NULL, 0, NULL, 0));
    RUN(_wsplitpath_s(L"abc", NULL, 0, NULL, 0, wname, 2, NULL, 0));
}

static void joins(void)
{
    static const char *const parts[][4] = {{"c", "dir", "f", "e"}, {"c:", "dir\\", "f", ".e"}, {"", "dir/", "f", ""}, {NULL, NULL, "f", NULL}, {"c", NULL, NULL, "x"}, {NULL, "d", NULL, NULL}, {NULL, NULL, NULL, NULL}, {"cd", "\\", "", "."}};
    char path[_MAX_PATH];
    wchar_t wide[_MAX_PATH];
    int i;
    for (i = 0; i < 8; i++) {
        _makepath(path, parts[i][0], parts[i][1], parts[i][2], parts[i][3]);
        printf("joined [%s]\n", path);
    }
    _wmakepath(wide, L"c", L"wide", L"f", L"e");
    printf("wide [%ls]\n", wide);
    RUN(_makepath_s(path, 10, "c", "dir", "f", "e"));
    RUN(_makepath_s(path, 9, "c", "dir", "f", "e"));
    printf("[%s]\n", path);
    RUN(_makepath_s(path, 0, "c", "dir", "f", "e"));
    RUN(_makepath_s(nothing, 9, "c", "dir", "f", "e"));
    RUN(_wmakepath_s(wide, 3, L"c", L"dir", L"f", L"e"));
}

static void directories(void)
{
    static const char *const names[] = {"a", "..\\a\\.\\b", "\\q", "c:x", "/a/b/", "", "C:\\", "a."};
    char path[_MAX_PATH];
    wchar_t wide[_MAX_PATH];
    char *own;
    int i;
    RUN(_chdir("C:\\Windows"));
    for (i = 0; i < (int)(sizeof names / sizeof *names); i++)
        printf("%s: %s\n", names[i], _fullpath(path, names[i], _MAX_PATH));
    own = _fullpath(NULL, "a", 0);
    printf("own block %s\n", own);
    free(own);
    printf("wide %ls\n", _wfullpath(wide, L"b", _MAX_PATH));
    RUN(_fullpath(path, "a", 5) != NULL);
    printf("%s\n", _getcwd(path, _MAX_PATH));
    printf("wide %ls\n", _wgetcwd(wide, _MAX_PATH));
    own = _getcwd(NULL, 0);
    printf("own block %s\n", own);
    free(own);
    RUN(_getcwd(path, 3) != NULL);
    printf("drive 3: %s\n", _getdcwd(3, path, _MAX_PATH));
    printf("drive 0: %s\n", _getdcwd(0, path, _MAX_PATH));
    RUN(_getdrive());
    RUN(_getdrives() >> 2 & 1);
    RUN(_chdrive(3));
    RUN(_chdrive(0));
    RUN(_chdrive(27));
    RUN(_chdir("C:\\none\\none"));
    RUN(_chdir(nothing));
    RUN(_chdir(""));
    RUN(_wchdir(L"System32"));
    printf("%s\n", _getcwd(path, _MAX_PATH));
    _chdir("..");
}

static void searches(void)
{
    char path[_MAX_PATH];
    wchar_t wide[_MAX_PATH];
    _putenv("CRTPATH=C:\\none;C:\\Windows\\;C:\\Windows\\System32");
    _chdir("C:\\");
    _searchenv("kernel32.dll", "CRTPATH", path);
    printf("found [%s]\n", path);
    _searchenv("system32\\kernel32.dll", "CRTPATH", path);
    printf("found [%s]\n", path);
    _searchenv("none.dll", "CRTPATH", path);
    printf("not found [%s]\n", path);
    _wsearchenv(L"kernel32.dll", L"CRTPATH", wide);
    printf("wide [%ls]\n", wide);
    RUN(_searchenv_s("kernel32.dll", "CRTPATH", path, 33));
    RUN(_searchenv_s("kernel32.dll", "CRTPATH", path, 32));
    printf("[%s]\n", path);
    RUN(_searchenv_s("none.dll", "CRTPATH", path, 99));
    RUN(_searchenv_s("kernel32.dll", "CRTNONE", path, 99));
    RUN(_searchenv_s("", "CRTPATH", path, 99));
    RUN(_searchenv_s(nothing, "CRTPATH", path, 99));
    RUN(_searchenv_s("kernel32.dll", "CRTPATH", nothing, 99));
    RUN(_wsearchenv_s(L"none.dll", L"CRTPATH", wide, 99));
}

/* Whether a path is in a folder and its name starts with a prefix. */
static int is_in(const char *path, const char *folder, const char *prefix)
{
    size_t n = strlen(folder);
    return _strnicmp(path, folder, n) == 0 && strncmp(path + n, prefix, strlen(prefix)) == 0;
}

static void temporary(void)
{
    int base = 32;
    char folder[_MAX_PATH] = "\\", prefix[40], first[_MAX_PATH], *second, *own;
    wchar_t wide[_MAX_PATH];
#ifdef _UCRT
    GetTempPathA(_MAX_PATH, folder);
    base = 36;
#endif
    strcpy(prefix, "s");
    _itoa(_getpid(), prefix + 1, base);
    strcat(prefix, ".");
    printf("tmpnam %d", tmpnam(first) == first && is_in(first, folder, prefix));
    second = tmpnam(NULL);
    printf(" %d %d\n", is_in(second, folder, prefix), strcmp(first, second) != 0);
    RUN(tmpnam_s(first, _MAX_PATH));
    RUN(_access(first, 0));
    RUN(tmpnam_s(first, 3));
    printf("[%s]\n", first);
    RUN(tmpnam_s(nothing, 3));
    RUN(_wtmpnam_s(wide, 3));

    /* The folder in TMP comes first, then the caller's, then the root. */
    _putenv("TMP=C:\\Windows");
    own = _tempnam("C:\\", "abc");
    printf("_tempnam %d", is_in(own, "C:\\Windows\\", "abc"));
    free(own);
    _putenv("TMP=");
    own = _tempnam("C:\\Windows\\System32", "abc");
    printf(" %d", is_in(own, "C:\\Windows\\System32\\", "abc"));
    free(own);
    own = _tempnam("C:\\none", NULL);
    printf(" %d\n", is_in(own, "\\", ""));
    free(own);
}

int main(void)
{
    _set_invalid_parameter_handler(handler);
    splits();
    joins();
    directories();
    searches();
    temporary();
    return 0;
}
