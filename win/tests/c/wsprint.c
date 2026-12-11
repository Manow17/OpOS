/* user32's wsprintfA, wsprintfW, wvsprintfA and wvsprintfW (added when
   the real GUI programs of the desktop's exit tests needed them): flags,
   widths, precisions, sizes, both kinds of characters and strings, NULL
   strings, unknown types, the 1024-character limit, and the counts
   returned. Each result is printed with its count; wide results as
   hexadecimal units where they are not ASCII. */
// libs: user32
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>

static void show_a(int n, const char *s)
{
    printf("%d [%s]\n", n, s);
}

static void show_w(int n, const WCHAR *s)
{
    printf("%d [", n);
    for (; *s; s++) {
        if (*s >= 32 && *s < 127)
            putchar((char)*s);
        else
            printf("\\u%04x", *s);
    }
    printf("]\n");
}

static int va_a(char *out, const char *fmt, ...)
{
    va_list a;
    int n;
    va_start(a, fmt);
    n = wvsprintfA(out, fmt, a);
    va_end(a);
    return n;
}

static int va_w(WCHAR *out, const WCHAR *fmt, ...)
{
    va_list a;
    int n;
    va_start(a, fmt);
    n = wvsprintfW(out, fmt, a);
    va_end(a);
    return n;
}

int main(void)
{
    char a[1100];
    WCHAR w[1100];
    char big[1500];
    int n;

    printf("-- numbers\n");
    n = wsprintfA(a, "%d %i %u %x %X", 42, -42, 3000000000u, 0xBEEF, 0xBEEF);
    show_a(n, a);
    n = wsprintfA(a, "[%5d] [%-5d] [%05d] [%.3d] [%8.3d] [%-8.3d|] [%05d]", 42, 42, 42, 7, 7, 7, -42);
    show_a(n, a);
    n = wsprintfA(a, "%#x %#X %#x %#08x %lx %lu %ld %li", 255, 255, 0, 255, 0xFFFFFFFFu, 4000000000u, -5L, 6L);
    show_a(n, a);
    /* The width and the 0x of the # flag. */
    n = wsprintfA(a, "[%#8x] [%#-8x|] [%#08X] [%#.4x] [%#010x] [%#2x] [%#08x] [%#8.4x]", 255, 255, 255, 255, 255, 255, 0, 255);
    show_a(n, a);
    n = wsprintfA(a, "[%#08lx] [%#08I64x] [%#08o] [%#08d] [%08u] [%5q]", 255, (ULONGLONG)255, 8, 5, 7);
    show_a(n, a);
    n = wsprintfA(a, "%I64d %I64u %I64x %I64X", (LONGLONG)-1234567890123LL, (ULONGLONG)18446744073709551615ULL, (ULONGLONG)0x123456789ABCULL,
                  (ULONGLONG)0xABCDEF0123ULL);
    show_a(n, a);
    n = wsprintfA(a, "%hd %hu %hx", 70000, 70000, 0x12345);
    show_a(n, a);
    n = wsprintfA(a, "%d %u %x", 0, 0, 0);
    show_a(n, a);
    n = wsprintfA(a, "%.0d|%.0x|%5.0d|", 0, 0, 0);
    show_a(n, a);

    printf("-- characters and strings\n");
    n = wsprintfA(a, "%c%c%c [%3c] [%-3c] %C %hc %lc", 'a', 'b', 'c', 'x', 'y', L'Z', 'h', L'l');
    show_a(n, a);
    n = wsprintfA(a, "[%s] [%10s] [%-10s] [%.3s] [%8.2s] [%S] [%hs] [%ls]", "text", "right", "left", "precision", "pr", L"wide", "narrow", L"wide2");
    show_a(n, a);
    n = wsprintfA(a, "[%s] [%S]", (char *)NULL, (WCHAR *)NULL);
    show_a(n, a);
    n = wsprintfA(a, "100%% sure, %%d is not a number");
    show_a(n, a);
    n = wsprintfA(a, "%q %y end \xe0\xa0");
    show_a(n, a);
    n = wsprintfA(a, "caf\xe9 %s %c", "na\xefve", 0xE9);
    show_a(n, a);
    n = wsprintfA(a, "%S", L"\x00e9t\x00e9 \x20ac");
    show_a(n, a);

    printf("-- wide\n");
    n = wsprintfW(w, L"%d %u %x %X %#x [%5d] [%-5d|] [%05d]", -1, 7u, 0xABC, 0xABC, 16, 3, 3, -3);
    show_w(n, w);
    /* Types past ASCII whose low bytes are d and x: no types. */
    n = wsprintfW(w, L"[%\x0164] [%\x0178] end", 5, 6);
    show_w(n, w);
    n = wsprintfW(w, L"[%s] [%S] [%hs] [%ls] [%.2s] [%6s]", L"wide", "narrow", "h", L"l", L"precision", L"r");
    show_w(n, w);
    n = wsprintfW(w, L"%c %C %hc %lc", L'\x20ac', 'A', 'B', L'\x00e9');
    show_w(n, w);
    n = wsprintfW(w, L"%S|%C", "caf\xe9 \x80", 0x80);
    show_w(n, w);
    n = wsprintfW(w, L"%I64d %I64x", (LONGLONG)-9, (ULONGLONG)0xFFFFFFFFFULL);
    show_w(n, w);
    n = wsprintfW(w, L"[%s]", (WCHAR *)NULL);
    show_w(n, w);

    printf("-- wvsprintf\n");
    n = va_a(a, "%s=%d (%#x)", "answer", 42, 42);
    show_a(n, a);
    n = va_w(w, L"%s=%d (%#x)", L"answer", 42, 42);
    show_w(n, w);

    printf("-- the 1024-character limit\n");
    memset(big, 'x', sizeof big - 1);
    big[sizeof big - 1] = 0;
    n = wsprintfA(a, "%s", big);
    printf("%d %d\n", n, (int)strlen(a));
    n = wsprintfA(a, "%s%d", big + 500, 12345);
    printf("%d %d %c\n", n, (int)strlen(a), a[n - 1]);
    n = wsprintfA(a, "%1500d", 5);
    printf("%d %d\n", n, (int)strlen(a));
    return 0;
}
