/* printf formats that the C runtimes check before they use them: the _s
   functions refuse conversions that do not exist, the _p functions (the
   UCRT only) let conversions name their arguments. Results, errno, the
   invalid-parameter handler and the buffer. Then the heap's _heapchk,
   _heapmin and _aligned_msize. */
#include <windows.h>
#include <errno.h>
#include <malloc.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#if defined(_MSC_VER) || defined(_UCRT)
#define UNIVERSAL 1
#endif

static int handled;
static char buf[64];
/* Null pointers the compiler does not know to be null. */
static char *volatile nothing;

static void __cdecl handler(const wchar_t *e, const wchar_t *f, const wchar_t *file, unsigned line, uintptr_t r)
{
    (void)e, (void)f, (void)file, (void)line, (void)r;
    handled++;
}

static void begin(void)
{
    memset(buf, 'x', 8);
    buf[8] = 0;
    errno = 0;
    handled = 0;
}

static void show(const char *what, int r)
{
    int e = errno;
    printf("%s: %d errno %d handler %d [%s]\n", what, r, e, handled, buf);
}

static int count_s(char *b, size_t size, size_t count, const char *format, ...)
{
    int r;
    va_list va;
    va_start(va, format);
    r = _vsnprintf_s(b, size, count, format, va);
    va_end(va);
    return r;
}

static void counted(void)
{
    static const char *const formats[] = {"%d", "%d%%", "%", "%d%", "%y", "%5%", "%-5d|", "%5-d", "%.5.3d", "%**d", "%Q"};
    int i;
    for (i = 0; i < (int)(sizeof formats / sizeof formats[0]); i++) {
        begin();
        show(formats[i], count_s(buf, 64, 63, formats[i], 7, 8, 9));
    }
    begin();
    show("cut", count_s(buf, 4, _TRUNCATE, "%d", 12345));
    begin();
    show("cut by the count", count_s(buf, 64, 2, "%d", 12345));
    begin();
    show("too small", count_s(buf, 4, 10, "%d", 12345));
    begin();
    show("no room", count_s(buf, 0, 10, "%d", 12345));
    begin();
    show("nowhere", count_s(nothing, 10, 10, "%d", 12345));
    begin();
    show("nowhere, no room", count_s(nothing, 0, 0, "%d", 12345));
    begin();
    show("no format", count_s(buf, 64, 10, nothing, 1));
}

#ifdef UNIVERSAL
static int print_s(const char *format, ...)
{
    int r;
    va_list va;
    va_start(va, format);
    r = vsprintf_s(buf, sizeof buf, format, va);
    va_end(va);
    return r;
}

static int stream_s(const char *format, ...)
{
    int r;
    va_list va;
    va_start(va, format);
    r = vfprintf_s(stdout, format, va);
    va_end(va);
    return r;
}

static int wide_stream_s(const wchar_t *format, ...)
{
    int r;
    va_list va;
    va_start(va, format);
    r = vfwprintf_s(stdout, format, va);
    va_end(va);
    return r;
}

static void safe(void)
{
    static const char *const formats[] = {
        "%ld", "%hd", "%zd", "%td", "%hhd", "%lld", "%I32d", "%I64d", "%Id", "%jx", "%I32", "%I65d", "%hld", "%lhd", "%llld", "%Ld",
        "%i %o %X", "%+05d", "%5.d", "%.d", "%.-3d", "%'d", "%#x", "%*d", "%5*d", "%zc", "%I64c", "%hhc", "%wc", "%w", "%q", "%m", "%D", "%U"};
    int i, r;
    for (i = 0; i < (int)(sizeof formats / sizeof formats[0]); i++) {
        begin();
        show(formats[i], print_s(formats[i], 65, 66, 67));
    }
    begin();
    show("%n", print_s("%n", &r));
    begin();
    show("%f %lf %Lf %hf", print_s("%f %lf %Lf %hf", 0.5, 1.5, 2.5, 3.5));
    begin();
    r = stream_s("vfprintf_s %d %s\n", 5, "five");
    show("vfprintf_s", r);
    begin();
    show("not valid", stream_s("%y"));
    begin();
    show("nothing", stream_s(nothing));
    begin();
    r = wide_stream_s(L"vfwprintf_s %d %ls\n", 6, L"six");
    show("vfwprintf_s", r);
    begin();
    show("not valid", wide_stream_s(L"%y"));
}

/* An int, a string, a double, a long long and a wide string. */
static void place(const char *format)
{
    begin();
    show(format, _sprintf_p(buf, sizeof buf, format, 5, "two", 1.5, 1234567890123LL, L"wide"));
}

static void positions(void)
{
    static const char *const formats[] = {
        "%2$s %1$d", "%1$d %1$d", "%d %s", "%1$d %s", "%2$s", "%3$.2f %1$03d %2$-5s|", "%1$*1$d", "%1$.*1$d", "%2$*1$s|", "%1$*d",
        "%1$d%1$x", "%1$d%1$ld", "%1$d%1$lld", "%1$d%1$hd", "%1$d%1$c", "%2$s%1$d%2$hs", "%2$s%1$d%2$p", "%1$d%2$s%3$f%3$g",
        "%4$lld %3$g %2$s %1$d", "%4$I64x %3$e %2$s %1$d", "%5$ls %4$lld %3$g %2$s %1$d", "%4$d %3$g %2$s %1$d %4$lld",
        "%1$d%%%2$s", "%1$%", "%0$d", "%01$d", "%1$1$d", "%-1$5d", "%101$d", "%1$", "%1$y", "%y"};
    int i, r;
    for (i = 0; i < (int)(sizeof formats / sizeof formats[0]); i++)
        place(formats[i]);
    begin();
    show("cut", _sprintf_p(buf, 4, "%2$s %1$d", 5, "two"));
    begin();
    show("exact", _sprintf_p(buf, 6, "%2$s %1$d", 5, "two"));
    begin();
    show("only counted", _sprintf_p(nothing, 0, "%2$s %1$d", 5, "two"));
    begin();
    show("nowhere", _sprintf_p(nothing, 10, "%2$s %1$d", 5, "two"));
    begin();
    show("no format", _sprintf_p(buf, 10, nothing, 5, "two"));
    begin();
    r = _fprintf_p(stdout, "_fprintf_p %2$s %1$d\n", 5, "two");
    show("", r);
#ifdef _MSC_VER
    /* MinGW's headers do not have the wide ones. */
    {
        wchar_t wide[16];
        begin();
        r = _swprintf_p(wide, 16, L"%2$ls %1$d", 5, L"two");
        show("_swprintf_p", r);
        printf("%ls\n", wide);
        begin();
        r = _fwprintf_p(stdout, L"_fwprintf_p %2$ls %1$d\n", 5, L"two");
        show("", r);
    }
#endif
}

static void aligned(void)
{
    void *a = _aligned_malloc(100, 16), *b = _aligned_malloc(100, 4096), *c = _aligned_offset_malloc(100, 32, 8), *d = _aligned_malloc(7, 2);
    int r;
    printf("_aligned_msize: %d %d %d %d", (int)_aligned_msize(a, 16, 0), (int)_aligned_msize(b, 4096, 0), (int)_aligned_msize(c, 32, 8), (int)_aligned_msize(d, 2, 0));
    _aligned_free(a);
    _aligned_free(b);
    _aligned_free(c);
    _aligned_free(d);
    begin();
    r = (int)_aligned_msize(nothing, 16, 0);
    printf("; nothing %d errno %d handler %d\n", r, errno, handled);
}
#else
/* msvcrt.dll has none of these. */
static void safe(void)
{
}
static void positions(void)
{
}
static void aligned(void)
{
}
#endif

int main(void)
{
    _set_invalid_parameter_handler(handler);
    counted();
    safe();
    positions();
    aligned();
    printf("heap: %d %d\n", _heapchk(), _heapmin());
    return 0;
}
