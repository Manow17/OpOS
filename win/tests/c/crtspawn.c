/* Starting programs with the C runtime: _spawnv and its kin in each mode,
   the command line and the variables the program gets, the descriptors it
   inherits (text and binary, _O_NOINHERIT, the shared position), _execv
   with text still in a stream, _cwait, system, and _popen with _pclose in
   both directions (these not with /MT, see below). The program starts
   itself; the shell is only asked for `echo` and `exit`, which every shell
   has. */
#include <windows.h>
#include <errno.h>
#include <fcntl.h>
#include <io.h>
#include <process.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static char self[MAX_PATH];
static const char data_file[] = "crtspawn.tmp";

/* What a started program does; its result is the exit code. */
static int child(int argc, char **argv)
{
    const char *what = argv[1];
    char text[8] = {0};
    int i, n;
    if (!strcmp(what, "args")) {
        for (i = 2; i < argc; i++)
            printf(" [%s]", argv[i]);
        printf("\n");
        return argc;
    }
    if (!strcmp(what, "env")) {
        printf(" CRTSPAWN=%s SystemRoot %s PATH %s\n", getenv("CRTSPAWN") ? getenv("CRTSPAWN") : "(none)", getenv("SystemRoot") ? "there" : "gone",
               getenv("PATH") ? "there" : "gone");
        return 3;
    }
    if (!strcmp(what, "files")) {
        int first = atoi(argv[2]), second = atoi(argv[3]), third = atoi(argv[4]);
        n = _read(first, text, 4);
        printf(" read %d [%s], mode %x\n", n, text, _setmode(first, _O_TEXT));
        printf(" second: mode %x\n", _setmode(second, _O_TEXT));
        printf(" third: %s\n", _get_osfhandle(third) == -1 ? "closed" : "open");
        printf(" output: mode %x\n", _setmode(1, _O_TEXT));
        return 0;
    }
    if (!strcmp(what, "exec")) {
        const char *next[] = {"crtspawn", "args", "executed", NULL};
        printf(" [before]");
        errno = 0;
        n = (int)_execv("crtspawn-missing", next);
        printf(" [missing: %d errno %d]\n", n, errno);
        fflush(stdout);
        _execv(self, next);
        return 99;
    }
    if (!strcmp(what, "upper")) {
        while ((n = getchar()) != EOF)
            putchar(n >= 'a' && n <= 'z' ? n - 32 : n);
        return 6;
    }
    return atoi(what);
}

#if defined(_MSC_VER) || defined(_UCRT)
static void __cdecl ignore(const wchar_t *a, const wchar_t *b, const wchar_t *c, unsigned d, uintptr_t e)
{
    (void)a, (void)b, (void)c, (void)d, (void)e;
}
#endif

static void result(const char *what, intptr_t r)
{
    int e = errno;
    printf("%s: %d errno %d\n", what, (int)r, r == -1 ? e : 0);
    fflush(stdout);
    errno = 0;
}

static void spawning(void)
{
    const char *args[] = {"crtspawn", "args", "a b", "\"c d\"", "", "e", NULL};
    const char *none[] = {NULL}, *empty[] = {"", NULL}, *five[] = {"crtspawn", "5", NULL};
    const wchar_t *wide[] = {L"crtspawn", L"args", L"wide", NULL};
    wchar_t wself[MAX_PATH];
    char bare[MAX_PATH];
    int status = 77;
    intptr_t process, ended;
    GetModuleFileNameW(NULL, wself, MAX_PATH);
    result("wait", _spawnv(_P_WAIT, self, args));
    result("wide", _wspawnv(_P_WAIT, wself, wide));
    strcpy(bare, self);
    bare[strlen(bare) - 4] = 0;
    result("no extension", _spawnv(_P_WAIT, bare, five));
    result("no extension, vp", _spawnvp(_P_WAIT, bare, five));
    result("missing", _spawnv(_P_WAIT, "crtspawn-missing", five));
    result("missing.exe", _spawnv(_P_WAIT, "crtspawn-missing.exe", five));
    result("missing, vp", _spawnvp(_P_WAIT, "crtspawn-missing", five));
    result("no program", _spawnv(_P_WAIT, data_file, five));
    result("null name", _spawnv(_P_WAIT, NULL, five));
    result("empty name", _spawnv(_P_WAIT, "", five));
    result("null arguments", _spawnv(_P_WAIT, self, NULL));
    result("no arguments", _spawnv(_P_WAIT, self, none));
    result("empty argument", _spawnv(_P_WAIT, self, empty));
    result("mode 5", _spawnv(5, self, five));
    process = _spawnv(_P_NOWAIT, self, five);
    printf("no wait: %s\n", process > 0 ? "a handle" : "failed");
    ended = _cwait(&status, process, 0);
    printf("_cwait: %d, status %d\n", ended == process, status);
    errno = 0;
    process = _cwait(&status, -1, 0);
    printf("_cwait(-1): %d errno %d status %d\n", (int)process, errno, status);
    errno = 0;
    process = _cwait(NULL, 0, 0);
    printf("_cwait(0): %d errno %d\n", (int)process, errno);
    fflush(stdout);
    result("detached", _spawnv(_P_DETACH, self, five));
}

static void variables(void)
{
    const char *args[] = {"crtspawn", "env", NULL}, *list[] = {"CRTSPAWN=given", "OTHER=1", NULL}, *nothing[] = {NULL};
    char here[MAX_PATH];
    /* The UCRT of Windows needs a variable like this (see process.rs). */
    GetCurrentDirectoryA(sizeof here, here);
    SetEnvironmentVariableA("=C:", here);
    _putenv("CRTSPAWN=own");
    result("own variables", _spawnv(_P_WAIT, self, args));
    result("null list", _spawnve(_P_WAIT, self, args, NULL));
    result("a list", _spawnve(_P_WAIT, self, args, list));
    result("an empty list", _spawnve(_P_WAIT, self, args, nothing));
    result("a list, vpe", _spawnvpe(_P_WAIT, self, args, list));
}

static void descriptors(void)
{
    char a[8], b[8], c[8], text[8] = {0};
    int first = _open(data_file, _O_RDONLY | _O_BINARY), second = _open(data_file, _O_RDONLY | _O_TEXT);
    int third = _open(data_file, _O_RDONLY | _O_NOINHERIT), n;
    const char *args[] = {"crtspawn", "files", a, b, c, NULL};
    sprintf(a, "%d", first);
    sprintf(b, "%d", second);
    sprintf(c, "%d", third);
    _lseek(first, 2, SEEK_SET);
    result("files", _spawnv(_P_WAIT, self, args));
    n = _read(first, text, 3);
    printf("then read %d [%s]\n", n, text);
    fflush(stdout);
    _close(first);
    _close(second);
    _close(third);
}

static void executing(void)
{
    const char *args[] = {"crtspawn", "exec", NULL};
    HANDLE read, write, copy;
    char text[200];
    DWORD n, total = 0;
    int out = _dup(1), pipe;
    /* The executed program outlives the one _spawnv waits for, so its
       output comes through a pipe that ends with the last of them. */
    CreatePipe(&read, &write, NULL, 0);
    DuplicateHandle(GetCurrentProcess(), write, GetCurrentProcess(), &copy, 0, TRUE, DUPLICATE_SAME_ACCESS | DUPLICATE_CLOSE_SOURCE);
    pipe = _open_osfhandle((intptr_t)copy, _O_TEXT);
    _dup2(pipe, 1);
    _close(pipe);
    n = (DWORD)_spawnv(_P_WAIT, self, args);
    _dup2(out, 1);
    _close(out);
    printf("exec: %d\n", (int)n);
    while (total < sizeof text - 1 && ReadFile(read, text + total, sizeof text - 1 - total, &n, NULL) && n)
        total += n;
    CloseHandle(read);
    text[total] = 0;
    for (n = 0; n < total; n++)
        if (text[n] != '\r')
            putchar(text[n]);
    fflush(stdout);
}

/* The runtime that /MT links in runs only the file COMSPEC names or cmd.exe,
   and OpOS has neither: its shell is opsh.exe, which only the runtime DLLs
   of OpOS itself know. So what needs a shell is not asked of /MT. */
#if !defined(_MSC_VER) || defined(_DLL)
#define HAS_SHELL
#endif

#ifdef HAS_SHELL
static void shell(void)
{
    result("system(NULL)", system(NULL) != 0);
    result("exit 12", system("exit 12"));
    result("echo", system("echo from the shell"));
    result("wide", _wsystem(L"exit 7"));
}

static void show(const char *command, const char *mode)
{
    char line[80];
    FILE *f = _popen(command, mode);
    printf("%s, %s:", command, mode);
    if (!f) {
        printf(" no stream\n");
        return;
    }
    while (fgets(line, sizeof line, f)) {
        line[strcspn(line, "\r\n")] = 0;
        printf(" [%s]", line);
    }
    printf(" %s", feof(f) ? "end" : "error");
    printf(", %d\n", _pclose(f));
    fflush(stdout);
}

static void pipes(void)
{
    char command[MAX_PATH + 20];
    FILE *f, *g;
    int n;
    show("echo one two", "r");
    show("echo binary", "rb");
    show("exit 9", " rt");
    sprintf(command, "\"%s\" upper", self);
    f = _popen(command, "w");
    fprintf(f, "to the program\nand its end\n");
    fflush(stdout);
    n = _pclose(f);
    printf("written: %d\n", n);
    f = _popen("exit 1", "r");
    g = _popen("exit 2", "r");
    n = _pclose(f);
    printf("two at once: %d", n);
    n = _pclose(g);
    printf(" %d\n", n);
}
#endif

static void pipe_errors(void)
{
    FILE *f;
    int n;
    errno = 0;
    f = _popen("exit", "x");
    printf("mode x: %d errno %d\n", f != NULL, errno);
    errno = 0;
    f = _popen(NULL, "r");
    printf("null command: %d errno %d\n", f != NULL, errno);
    f = fopen(data_file, "r");
    errno = 0;
    n = _pclose(f);
    printf("_pclose of a file: %d errno %d\n", n, errno);
    fclose(f);
    errno = 0;
    n = _pclose(NULL);
    printf("_pclose(NULL): %d errno %d\n", n, errno);
}

int main(int argc, char **argv)
{
    FILE *f;
    GetModuleFileNameA(NULL, self, sizeof self);
#if defined(_MSC_VER) || defined(_UCRT)
    _set_invalid_parameter_handler(ignore);
#endif
    if (argc > 1)
        return child(argc, argv);
    f = fopen(data_file, "wb");
    fputs("0123456789abcdef\r\n", f);
    fclose(f);
    spawning();
    variables();
    descriptors();
    executing();
#ifdef HAS_SHELL
    shell();
    pipes();
#endif
    pipe_errors();
    remove(data_file);
    return 0;
}
