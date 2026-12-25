/* Wide characters and streams of bytes in the C runtimes: printf's %ls and
   %lc, wprintf's arguments and format, fputwc and fputws with characters the
   locale cannot show (streams and buffers: what is written, the result,
   errno); streams in binary mode, which hold UTF-16; fgetwc, fgetws and
   ungetwc; %n, which is refused. */
#define __USE_MINGW_ANSI_STDIO 0
#include <errno.h>
#include <locale.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define NAME "crtwide.tmp"

/* A character that ISO 8859-1 has, one that only code page 1252 has, one
   that neither has. */
static const wchar_t text[] = L"ab\x00e9\x20ac" L"cd";
static FILE *stream;
static int handled;

static void __cdecl handler(const wchar_t *e, const wchar_t *f, const wchar_t *file, unsigned line, uintptr_t r)
{
    (void)e, (void)f, (void)file, (void)line, (void)r;
    handled++;
}

static void bytes(const char *b, int n)
{
    int i;
    putchar('[');
    for (i = 0; i < n; i++) {
        if (b[i] >= 32 && b[i] < 127)
            putchar(b[i]);
        else
            printf("\\%02x", b[i] & 255);
    }
    printf("]\n");
}

static void open_as(const char *mode)
{
    stream = fopen(NAME, mode);
    if (!stream)
        exit(1);
    errno = 0;
}

/* Closes the stream and shows what the file holds. */
static void written(const char *what, int r)
{
    char b[100];
    int e = errno, bad = ferror(stream) != 0, n;
    FILE *f;
    fclose(stream);
    f = fopen(NAME, "rb");
    if (!f)
        exit(1);
    n = (int)fread(b, 1, sizeof b, f);
    fclose(f);
    printf("%s: %d errno %d error %d ", what, r, e, bad);
    bytes(b, n);
}

static void narrow(const char *format, ...)
{
    int r;
    va_list va;
    open_as("wb");
    va_start(va, format);
    r = vfprintf(stream, format, va);
    va_end(va);
    written(format, r);
}

static void wide(const char *mode, const char *what, const wchar_t *format, ...)
{
    int r;
    va_list va;
    open_as(mode);
    va_start(va, format);
    r = vfwprintf(stream, format, va);
    va_end(va);
    printf("%s ", mode);
    written(what, r);
}

static void streams(void)
{
    static const char *const modes[] = {"w", "wb"};
    int i, r;
    narrow(":%ls|\n", text);
    narrow(":%10ls|\n", text);
    narrow(":%-10ls|\n", text);
    narrow(":%010ls|\n", text);
    narrow(":%.*ls|\n", 3, text);
    narrow(":%12.4ls|%d\n", text, 7);
    narrow(":%S|\n", text);
    narrow(":%lc|\n", 0x20ac);
    narrow(":%5lc|%-5lc|%d\n", 0x20ac, 0x4e2d, 7);
    narrow(":%5lc|\n", 0xe9);
    for (i = 0; i < 2; i++) {
        wide(modes[i], "%ls", L":%ls|\n", text);
        wide(modes[i], "%10ls", L":%10ls|\n", text);
        wide(modes[i], "%-10.4ls", L":%-10.4ls|\n", text);
        wide(modes[i], "%hs", L":%hs|\n", "a\xe9\x80z");
        wide(modes[i], "%5hs", L":%5hs|%.2hs\n", "\xe9", "\x80\x81z");
        wide(modes[i], "%lc", L":%lc|\n", 0x20ac);
        wide(modes[i], "in the format", L"a\x20ac" L"b");
        open_as(modes[i]);
        written("fputws", r = fputws(text, stream));
        open_as(modes[i]);
        written("fputwc", r = fputwc(0x20ac, stream));
        open_as(modes[i]);
        written("fputwc", r = fputwc(0xe9, stream));
    }
}

static void put(size_t count, const char *format, ...)
{
    char b[12];
    int r, e;
    va_list va;
    memset(b, '#', sizeof b);
    errno = 0;
    va_start(va, format);
    r = _vsnprintf(b, count, format, va);
    e = errno;
    va_end(va);
    printf("%d %s: %d errno %d ", (int)count, format, r, e);
    bytes(b, sizeof b);
}

static void put_s(size_t size, size_t count, const char *format, ...)
{
    char b[12];
    int r, e;
    va_list va;
    memset(b, '#', sizeof b);
    errno = 0;
    handled = 0;
    va_start(va, format);
    r = _vsnprintf_s(b, size, count, format, va);
    e = errno;
    va_end(va);
    printf("_s %d %d %s: %d errno %d handler %d ", (int)size, (int)count, format, r, e, handled);
    bytes(b, sizeof b);
}

static void buffers(void)
{
    static const int counts[] = {3, 4, 5, 6, 11};
    int i, n = 77;
    for (i = 0; i <= 6; i++) {
        put(i, ":%ls|", text);
        put(i, "%s", "abcde");
    }
    put(12, ":%lc|", 0x20ac);
    put(12, ":%6ls|", text);
    for (i = 1; i <= 7; i++) {
        put_s(i, _TRUNCATE, ":%ls|", text);
        put_s(i, i, ":%ls|", text);
    }
    for (i = 0; i < 5; i++) {
        put_s(12, counts[i], ":%ls|", text);
        put_s(12, counts[i], "%s", "abcd");
    }
    put_s(12, _TRUNCATE, "%s", "abc");
    put_s(12, 20, "%s", "abc");
    put_s(3, 8, "%s", "abcd");
    put(12, "ab%n|", &n);
    printf("%%n wrote %d\n", n);
}

/* C99's snprintf and the UCRT's own functions; MinGW has another snprintf
   for msvcrt.dll. */
#if defined(_MSC_VER) || defined(_UCRT)
static void standard(void)
{
    char b[12];
    int i, r, e, n = 0;
    for (i = 0; i <= 6; i++) {
        memset(b, '#', sizeof b);
        errno = 0;
        r = snprintf(b, i, ":%ls|", text);
        e = errno;
        printf("snprintf %d: %d errno %d ", i, r, e);
        bytes(b, sizeof b);
    }
    for (i = 3; i <= 12; i += 3) {
        memset(b, '#', sizeof b);
        errno = 0;
        handled = 0;
        r = sprintf_s(b, i, ":%ls|", text);
        e = errno;
        printf("sprintf_s %d: %d errno %d handler %d ", i, r, e, handled);
        bytes(b, sizeof b);
    }
    r = _set_printf_count_output(5);
    printf("%%n allowed before %d", r);
    r = _get_printf_count_output();
    printf(" now %d", r);
    r = sprintf(b, "abc%n|", &n);
    printf(": %d wrote %d; before %d\n", r, n, _set_printf_count_output(0));
}
#else
static void standard(void)
{
}
#endif

static void reading(const char *mode, const void *data, size_t size)
{
    wchar_t b[10];
    int i, k, c, e, r;
    FILE *f = fopen(NAME, "wb");
    if (!f)
        exit(1);
    fwrite(data, 1, size, f);
    fclose(f);
    open_as(mode);
    for (i = 0; i < 4; i++) {
        for (k = 0; k < 10; k++)
            b[k] = '#';
        errno = 0;
        r = fgetws(b, i ? 10 : 3, stream) == b;
        e = errno;
        printf("%s fgetws %d errno %d end %d:", mode, r, e, feof(stream) != 0);
        for (k = 0; k < 8; k++)
            printf(" %x", b[k]);
        printf("\n");
    }
    rewind(stream);
    c = fgetwc(stream);
    printf("fgetwc %x", c);
    c = fgetwc(stream);
    printf(" %x", c);
    c = ungetwc(0x80, stream);
    printf(", ungetwc %x", c);
    c = ungetwc(WEOF, stream);
    printf(" %x, fgetwc", c);
    for (i = 0; i < 8; i++) {
        c = fgetwc(stream);
        printf(" %x", c);
    }
    c = ungetwc(0x20ac, stream);
    printf(", ungetwc %x end %d\n", c, feof(stream) != 0);
    fclose(stream);
}

static void other_locale(void)
{
    int c;
    if (!setlocale(LC_ALL, "English_United States.1252")) {
        printf("no locale\n");
        return;
    }
    narrow(":%ls|\n", L"\x20ac\x4e2dz");
    narrow(":%lc%lc|\n", 0x20ac, 0x4e2d);
    wide("w", "1252", L":%ls|\n", L"\x20ac\x4e2dz");
    open_as("w");
    c = fputws(L"\x20ac\x4e2dz", stream);
    written("fputws", c);
    open_as("r");
    c = fgetwc(stream);
    printf("fgetwc %x", c);
    c = ungetwc(0x20ac, stream);
    printf(" ungetwc %x", c);
    c = fgetc(stream);
    printf(" fgetc %x\n", c);
    fclose(stream);
    setlocale(LC_ALL, "C");
}

int main(void)
{
    _set_invalid_parameter_handler(handler);
    streams();
    buffers();
    standard();
    reading("r", "ab\xe9\r\ncd\x80", 8);
    reading("rb", "a\0b\0\n\0c\0\xac\x20\xac", 11);
    other_locale();
    remove(NAME);
    return 0;
}
