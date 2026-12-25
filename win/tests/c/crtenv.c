/* The environment functions of the C runtimes that check their arguments:
   getenv_s, _dupenv_s (the UCRT only), _putenv_s and their wide forms, and
   what getenv and _putenv say about bad arguments: results, errno, how
   often the invalid-parameter handler runs, and what is left in the
   buffer. */
#include <windows.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

static int handled;
static char buf[64];
static wchar_t wide[64];
/* A null pointer the compiler does not know to be one. */
static char *volatile nothing;
static wchar_t *volatile wide_nothing;

static void __cdecl handler(const wchar_t *e, const wchar_t *f, const wchar_t *file, unsigned line, uintptr_t r)
{
    (void)e, (void)f, (void)file, (void)line, (void)r;
    handled++;
}

static void begin(void)
{
    int i;
    for (i = 0; i < 63; i++)
        buf[i] = 'x', wide[i] = 'x';
    buf[63] = 0;
    wide[63] = 0;
    errno = 0;
    handled = 0;
}

static void result(const char *what, int r)
{
    int e = errno;
    printf("%s: %d errno %d handler %d", what, r, e, handled);
}

static void get(const char *what, char *b, size_t size, const char *name)
{
    size_t n = 77;
    int r;
    begin();
    r = getenv_s(&n, b, size, name);
    result(what, r);
    printf(" size %d [%.10s]\n", (int)n, buf);
}

static void get_wide(const char *what, wchar_t *b, size_t size, const wchar_t *name)
{
    size_t n = 77;
    int r;
    begin();
    r = _wgetenv_s(&n, b, size, name);
    result(what, r);
    printf(" size %d [%.10ls]\n", (int)n, wide);
}

static void put(const char *what, const char *name, const char *value)
{
    int r;
    const char *now;
    begin();
    r = _putenv_s(name, value);
    result(what, r);
    now = getenv("OPOS_ENV");
    printf(" now %s\n", now ? now : "absent");
}

static void put_line(const char *what, const char *line)
{
    int r;
    const char *now;
    begin();
    r = _putenv(line);
    result(what, r);
    now = getenv("OPOS_ENV");
    printf(" now %s\n", now ? now : "absent");
}

static void getting(void)
{
    size_t n;
    int r;
    _putenv_s("OPOS_ENV", "hello");
    get("getenv_s", buf, 64, "OPOS_ENV");
    get("exact", buf, 6, "OPOS_ENV");
    get("too small", buf, 5, "OPOS_ENV");
    get("in small letters", buf, 64, "opos_env");
    get("absent", buf, 64, "OPOS_NONE");
    get("its size", nothing, 0, "OPOS_ENV");
    get("no name", buf, 64, nothing);
    get("empty name", buf, 64, "");
    get("no buffer but a size", nothing, 64, "OPOS_ENV");
    get("a buffer without a size", buf, 0, "OPOS_ENV");
    begin();
    r = getenv_s((size_t *)nothing, buf, 64, "OPOS_ENV");
    result("nowhere for the size", r);
    printf(" [%.10s]\n", buf);

    get_wide("_wgetenv_s", wide, 64, L"OPOS_ENV");
    get_wide("too small", wide, 5, L"OPOS_ENV");
    get_wide("absent", wide, 64, L"OPOS_NONE");
    get_wide("its size", wide_nothing, 0, L"OPOS_ENV");
    get_wide("a buffer without a size", wide, 0, L"OPOS_ENV");
    begin();
    n = getenv(nothing) != NULL;
    result("getenv of nothing", (int)n);
    begin();
    n = _wgetenv(wide_nothing) != NULL;
    result("; _wgetenv", (int)n);
    begin();
    n = getenv("") != NULL;
    result("; of an empty name", (int)n);
    printf("\n");
}

static void putting(void)
{
    char line[32] = "OPOS_ENV=copied";
    int r;
    put("_putenv_s", "OPOS_ENV", "a=b");
    put("in small letters", "opos_env", "again");
    put("empty value", "OPOS_ENV", "");
    put("once more", "OPOS_ENV", "");
    put("no name", nothing, "x");
    put("no value", "OPOS_ENV", nothing);
    put("empty name", "", "x");
    put_line("_putenv", line);
    line[9] = 'X';
    printf("the program's string changed: %s\n", getenv("OPOS_ENV"));
    put_line("nothing", nothing);
    put_line("without =", "OPOS_ENV");
    put_line("without a name", "=x");
    put_line("removed", "OPOS_ENV=");
    put_line("once more", "OPOS_ENV=");

    begin();
    r = _wputenv_s(L"OPOS_ENV", L"wide");
    result("_wputenv_s", r);
    printf(" now %s", getenv("OPOS_ENV"));
    r = GetEnvironmentVariableA("OPOS_ENV", buf, sizeof buf);
    printf(", the process has %d %s\n", r, buf);
    begin();
    r = _wputenv_s(wide_nothing, L"wide");
    result("no name", r);
    begin();
    r = _wputenv_s(L"OPOS_ENV", wide_nothing);
    result("; no value", r);
    begin();
    r = _wputenv(wide_nothing);
    result("; _wputenv of nothing", r);
    printf("\n");
}

#if defined(_MSC_VER) || defined(_UCRT)
static void duplicating(void)
{
    char *copy = buf;
    wchar_t *wide_copy = wide;
    size_t n = 77;
    int r;
    begin();
    r = _dupenv_s(&copy, &n, "OPOS_ENV");
    result("_dupenv_s", r);
    printf(" size %d %s\n", (int)n, copy);
    free(copy);
    begin();
    r = _dupenv_s(&copy, NULL, "OPOS_ENV");
    result("no size wanted", r);
    printf(" %s\n", copy);
    free(copy);
    copy = buf;
    begin();
    r = _dupenv_s(&copy, &n, "OPOS_NONE");
    result("absent", r);
    printf(" size %d null %d\n", (int)n, copy == NULL);
    copy = buf;
    n = 77;
    begin();
    r = _dupenv_s(&copy, &n, nothing);
    result("no name", r);
    printf(" size %d null %d\n", (int)n, copy == NULL);
    n = 77;
    begin();
    r = _dupenv_s((char **)nothing, &n, "OPOS_ENV");
    result("no pointer", r);
    printf(" size %d\n", (int)n);
    begin();
    r = _wdupenv_s(&wide_copy, &n, L"OPOS_ENV");
    result("_wdupenv_s", r);
    printf(" size %d %ls\n", (int)n, wide_copy);
    free(wide_copy);
}
#else
/* msvcrt.dll has no _dupenv_s. */
static void duplicating(void)
{
}
#endif

int main(void)
{
    _set_invalid_parameter_handler(handler);
    getting();
    putting();
    duplicating();
    return 0;
}
