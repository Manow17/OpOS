/* The C runtimes' files by name and by descriptor: _stat64 and _fstat64,
   _access, _chmod, _mkdir, _umask, _sopen_s with its sharing modes, _dup,
   _dup2, _pipe, _chsize, fopen_s, freopen, tmpfile. The results, errno and
   how often the invalid-parameter handler runs. */
#include <windows.h>
#include <direct.h>
#include <errno.h>
#include <fcntl.h>
#include <io.h>
#include <process.h>
#include <share.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>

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

static void make(const char *name, const char *text)
{
    FILE *f = fopen(name, "wb");
    if (f) {
        fputs(text, f);
        fclose(f);
    }
}

static void print_file(const char *name)
{
    char text[64];
    int i, n = 0;
    FILE *f = fopen(name, "rb");
    if (f) {
        n = (int)fread(text, 1, sizeof text, f);
        fclose(f);
    }
    printf("%s holds [", name);
    for (i = 0; i < n; i++)
        printf(text[i] >= ' ' ? "%c" : "<%d>", text[i]);
    printf("]\n");
}

static void print_stat(const char *what, int result, const struct _stat64 *s)
{
    int e = errno;
    printf("%s: %d errno %d handler %d", what, result, e, handled);
    if (result == 0)
        printf(" mode %o links %d size %d times %d %d %d", s->st_mode, s->st_nlink, s->st_mode & _S_IFDIR ? 0 : (int)s->st_size,
               s->st_atime > 1000000000, s->st_mtime > 1000000000, s->st_ctime > 1000000000);
    printf("\n");
}

static void stats(void)
{
    static const char *const names[] = {"d\\a.txt", "d\\b.exe", "d\\c.BAT", "d\\ro.txt", "d", ".", "d\\none", "none\\x", "", "d\\*"};
    struct _stat64 s;
    int i, fd;
    for (i = 0; i < (int)(sizeof names / sizeof *names); i++) {
        errno = handled = 0;
        print_stat(names[i], _stat64(names[i], &s), &s);
    }
    errno = handled = 0;
    print_stat("null", _stat64(nothing, &s), &s);
    errno = handled = 0;
    print_stat("wide", _wstat64(L"d\\a.txt", &s), &s);
    fd = _open("d\\ro.txt", _O_RDONLY);
    errno = handled = 0;
    print_stat("descriptor", _fstat64(fd, &s), &s);
    printf("device 0: %d\n", s.st_dev == 0);
    _close(fd);
    fd = _open("NUL", _O_RDONLY);
    errno = handled = 0;
    i = _fstat64(fd, &s);
    printf("NUL: %d mode %o device %d\n", i, s.st_mode, s.st_dev == (unsigned)fd);
    _close(fd);
    errno = handled = 0;
    print_stat("closed", _fstat64(77, &s), &s);
}

static void names(void)
{
    int mode;
    for (mode = 0; mode < 8; mode += 2) {
        printf("mode %d: ", mode);
        RUN(_access("d\\a.txt", mode));
        RUN(_access("d\\ro.txt", mode));
        RUN(_access("d", mode));
        RUN(_access_s("d\\ro.txt", mode));
        RUN(_access_s("d\\none", mode));
    }
    RUN(_access(nothing, 0));
    RUN(_waccess(L"d\\a.txt", 6));
    RUN(_chmod("d\\a.txt", _S_IREAD));
    RUN(_access("d\\a.txt", 2));
    RUN(_unlink("d\\a.txt"));
    RUN(_wchmod(L"d\\a.txt", _S_IREAD | _S_IWRITE));
    RUN(_access("d\\a.txt", 2));
    RUN(_chmod("d\\none", _S_IWRITE));
    RUN(_chmod(nothing, _S_IWRITE));
    RUN(_mkdir("d\\sub"));
    RUN(_mkdir("d\\sub"));
    RUN(_wmkdir(L"d\\no\\sub"));
    RUN(_mkdir(nothing));
    RUN(_rmdir("d"));
    RUN(_rmdir("d\\none"));
    RUN(_wrmdir(L"d\\sub"));
    RUN(_unlink("d"));
    RUN(_wunlink(L"d\\none"));
    RUN(remove(nothing));
    make("d\\from", "x");
    RUN(rename("d\\from", "d\\a.txt"));
    RUN(rename("d\\from", "d\\to"));
    RUN(_wrename(L"d\\from", L"d\\to"));
    RUN(_wremove(L"d\\to"));
}

static void sharing(void)
{
    static const int modes[] = {_SH_DENYRW, _SH_DENYWR, _SH_DENYRD, _SH_DENYNO, _SH_SECURE};
    int i, fd;
    for (i = 0; i < 10; i++) {
        HANDLE r, w;
        if (_sopen_s(&fd, "d\\a.txt", i < 5 ? _O_RDWR : _O_RDONLY, modes[i % 5], 0))
            continue;
        r = CreateFileA("d\\a.txt", GENERIC_READ, 7, NULL, OPEN_EXISTING, 0, NULL);
        w = CreateFileA("d\\a.txt", GENERIC_WRITE, 7, NULL, OPEN_EXISTING, 0, NULL);
        printf("sharing %x of a %s file: read %d write %d\n", modes[i % 5], i < 5 ? "written" : "read", r != INVALID_HANDLE_VALUE, w != INVALID_HANDLE_VALUE);
        if (r != INVALID_HANDLE_VALUE)
            CloseHandle(r);
        if (w != INVALID_HANDLE_VALUE)
            CloseHandle(w);
        _close(fd);
    }
    fd = 99;
    RUN(_sopen_s(&fd, "d\\none", _O_RDONLY, _SH_DENYNO, 0));
    printf("descriptor %d\n", fd);
    RUN(_sopen_s(&fd, "d\\a.txt", _O_RDONLY, 5, 0));
    RUN(_sopen_s(&fd, "d\\new", _O_RDWR | _O_CREAT, _SH_DENYNO, 1));
    RUN(_sopen_s(&fd, nothing, _O_RDONLY, _SH_DENYNO, 0));
    RUN(_sopen_s(nothing, "d\\a.txt", _O_RDONLY, _SH_DENYNO, 0));
    RUN(_wsopen_s(&fd, L"d\\new", _O_RDWR | _O_CREAT, _SH_DENYNO, _S_IREAD));
    _close(fd);
    printf("read-only %d\n", (GetFileAttributesA("d\\new") & FILE_ATTRIBUTE_READONLY) != 0);
    _chmod("d\\new", _S_IREAD | _S_IWRITE);
    _unlink("d\\new");
    printf("masks %o", _umask(_S_IWRITE));
    printf(" %o", _umask(0777));
    printf(" %o\n", _umask(0));
}

static void descriptors(void)
{
    char text[8] = "";
    int ends[2], copy, fd;
    make("d\\len", "hello world");
    fd = _open("d\\len", _O_RDWR | _O_BINARY);
    printf("length %ld %d\n", _filelength(fd), (int)_filelengthi64(fd));
    _lseek(fd, 3, SEEK_SET);
    RUN(_chsize(fd, 5));
    RUN(_chsize_s(fd, 7));
    printf("position %ld\n", _tell(fd));
    RUN(_chsize_s(fd, -1));
    RUN(_chsize(77, 1));
    copy = _dup(fd);
    _lseek(fd, 1, SEEK_SET);
    printf("a copy has its position %ld\n", _tell(copy));
    RUN(_dup2(fd, 40));
    RUN(_write(40, "E", 1));
    RUN(_dup2(77, 3));
    RUN(_dup2(fd, -1));
    RUN(_dup2(fd, fd));
    RUN(_dup(77));
    _close(40);
    _close(copy);
    _close(fd);
    print_file("d\\len");
    fd = _open("d\\len", _O_RDONLY);
    RUN(_chsize(fd, 1));
    _close(fd);
    RUN(_close(77));
    RUN(_read(77, text, 1));
    RUN(_write(77, text, 1));
    RUN(_lseek(77, 0, SEEK_SET));
    RUN(_isatty(77));
    RUN(_setmode(77, _O_TEXT));
    RUN(_pipe(ends, 64, _O_BINARY));
    RUN(_write(ends[1], "abc", 3));
    RUN(_read(ends[0], text, 8));
    printf("read %s\n", text);
    _close(ends[1]);
    RUN(_read(ends[0], text, 8));
    _close(ends[0]);
    RUN(_pipe(ends, 64, 3));
    printf("ends %d %d\n", ends[0], ends[1]);
    _unlink("d\\len");
}

static void streams(void)
{
    FILE *f, *g;
    int copy;
    RUN(fopen_s(&f, "d\\a.txt", "r"));
    fclose(f);
    RUN(fopen_s(&f, "d\\none", "r"));
    printf("stream %d\n", f != NULL);
    RUN(fopen_s(&f, "d\\a.txt", "q"));
    RUN(fopen_s(&f, "", "r"));
    RUN(fopen_s(&f, nothing, "r"));
    RUN(fopen_s(nothing, "d\\a.txt", "r"));
    RUN(_wfopen_s(&f, L"d\\none", L"rb"));
    RUN(fopen("d\\a.txt", "q") != NULL);
    RUN(_fsopen("d\\a.txt", "r", 7) != NULL);
    f = fopen("d\\a.txt", "r");
    g = freopen("d\\out", "w", f);
    printf("the same stream %d\n", f == g);
    fputs("one\n", g);
    RUN(freopen_s(&g, "d\\none", "r", f));
    printf("stream %d\n", g != NULL);
    RUN(fclose(f));
    print_file("d\\out");

    /* stdout to a file and back; what a child would write to follows. */
    fflush(stdout);
    copy = _dup(1);
    freopen("d\\out", "w", stdout);
    printf("to the file %d", GetStdHandle(STD_OUTPUT_HANDLE) == (HANDLE)_get_osfhandle(1));
    fflush(stdout);
    _dup2(copy, 1);
    _close(copy);
    printf("back %d\n", GetStdHandle(STD_OUTPUT_HANDLE) == (HANDLE)_get_osfhandle(1));
    print_file("d\\out");
    _unlink("d\\out");

    /* msvcrt.dll's tmpfile needs administrator rights. */
#ifdef _UCRT
    f = tmpfile();
    if (f) {
        fputs("temporary", f);
        rewind(f);
        printf("tmpfile starts with %c\n", fgetc(f));
    }
    RUN(tmpfile_s(nothing));
    RUN(_rmtmp());
#endif
}

int main(void)
{
    char folder[MAX_PATH];
    _set_invalid_parameter_handler(handler);
    GetTempPathA(MAX_PATH, folder);
    sprintf(folder + strlen(folder), "crtfile%d", _getpid());
    if (_mkdir(folder) || _chdir(folder) || _mkdir("d"))
        return 1;
    make("d\\a.txt", "hello");
    make("d\\b.exe", "MZ");
    make("d\\c.BAT", "");
    make("d\\ro.txt", "ro");
    SetFileAttributesA("d\\ro.txt", FILE_ATTRIBUTE_READONLY);
    stats();
    names();
    sharing();
    descriptors();
    streams();
    _chmod("d\\ro.txt", _S_IREAD | _S_IWRITE);
    _unlink("d\\a.txt");
    _unlink("d\\b.exe");
    _unlink("d\\c.BAT");
    _unlink("d\\ro.txt");
    RUN(_rmdir("d"));
    _chdir("..");
    RUN(_rmdir(folder));
    return 0;
}
