/* FormatMessage on a string: escapes, inserts with printf formats from a
   va_list and an array, messages whose inserts are ignored, the maximum
   width, and buffers of every size. */
#include <windows.h>
#include <stdio.h>
#include <stdarg.h>
#include <string.h>

static void show(const char *b, DWORD n)
{
    DWORD i;
    putchar('[');
    for (i = 0; i < n; i++) {
        unsigned char c = (unsigned char)b[i];
        if (c == '\r')
            printf("\\r");
        else if (c == '\n')
            printf("\\n");
        else if (c == '\t')
            printf("\\t");
        else if (c < 32 || c > 126)
            printf("\\x%02x", c);
        else
            putchar(c);
    }
    putchar(']');
}

static void result(const char *text, DWORD flags, const char *b, DWORD n, DWORD e)
{
    show(text, (DWORD)strlen(text));
    printf(" flags %lx: ", flags);
    if (n)
        show(b, n);
    printf(" %lu, error %lx, %s\n", n, e, n == 0 || b[n] == 0 ? "ended" : "not ended");
}

/* The inserts follow. */
static void list(const char *text, DWORD flags, ...)
{
    char b[600];
    va_list args;
    DWORD n, e;
    memset(b, '#', sizeof b);
    va_start(args, flags);
    SetLastError(0x1234);
    n = FormatMessageA(FORMAT_MESSAGE_FROM_STRING | flags, text, 0, 0, b, sizeof b, &args);
    e = GetLastError();
    va_end(args);
    result(text, flags, b, n, e);
}

static void array(const char *text, const DWORD_PTR *args)
{
    char b[600];
    DWORD n, e;
    memset(b, '#', sizeof b);
    SetLastError(0x1234);
    n = FormatMessageA(FORMAT_MESSAGE_FROM_STRING | FORMAT_MESSAGE_ARGUMENT_ARRAY, text, 0, 0, b, sizeof b, (va_list *)args);
    e = GetLastError();
    printf("array: ");
    result(text, 0, b, n, e);
}

static void wide(const wchar_t *text, ...)
{
    wchar_t b[200];
    va_list args;
    DWORD n, e;
    va_start(args, text);
    SetLastError(0x1234);
    n = FormatMessageW(FORMAT_MESSAGE_FROM_STRING, text, 0, 0, b, 200, &args);
    e = GetLastError();
    va_end(args);
    if (n == 0)
        b[0] = 0;
    printf("wide [%ls]: [%ls] %lu, error %lx\n", text, b, n, e);
}

static void escapes(void)
{
    static const char *const texts[] = {
        "plain", "", "a%%b", "a%nb", "a%0b", "a%0", "%0", "%01", "a%tb", "a%rb", "a%bb", "a%Bb", "a% b", "a%.b", "a%!b", "a%xb", "a%\nb", "a%",
        "a\nb", "a\r\nb", "a\rb", "a\tb", "%1!d", "%1!",
    };
    static const char *const kept[] = {"%1 %2!d! %99", "a%%b", "a%nb%tc%rd%be%0f", "a%!b%.c% d%he%\nf", "a\nb\r\nc", "%n", "a%", "%", "%1!d"};
    int i;
    for (i = 0; i < (int)(sizeof texts / sizeof *texts); i++)
        list(texts[i], 0, "x");
    for (i = 0; i < (int)(sizeof kept / sizeof *kept); i++)
        list(kept[i], FORMAT_MESSAGE_IGNORE_INSERTS);
}

static void inserts(void)
{
    static const char *const numbers[] = {
        "%1!d!", "%1!5d!|", "%1!-5d!|", "%1!05d!|", "%1!+d!", "%1! d!", "%1!.5d!", "%1!020d!", "%1!i!", "%1!u!", "%1!o!", "%1!x!", "%1!X!", "%1!#x!", "%1!ld!", "%1!lu!", "%1!lx!",
        "%1!hd!", "%1!hu!", "%1!c!", "%1!3c!|", "%1!C!", "%1!hc!", "%1!lc!", "%1!wc!", "%1!d! and %1!x!", "%1!d d!", "%1!!", "%1!%!", "%1!%d!", "%1!q!", "%1!n!",
    };
    static const char *const strings[] = {"%1", "%1!s!", "%1!hs!", "%1!.2s!", "%1!10s!|", "%1!-10s!|", "%1!10.2s!|", "%1a", "%1%2", "%1 %1", "%2 %1", "%1!S"};
    const DWORD_PTR values[] = {6, 42, 7, 8, 9, 10, 11};
    const DWORD_PTR mixed[] = {(DWORD_PTR)"one", 2, (DWORD_PTR)"three", (DWORD_PTR)L"wide", 5};
    const DWORD_PTR documented[] = {4, 2, (DWORD_PTR)"Bill", (DWORD_PTR)"Bob", 6, (DWORD_PTR)"Bill"};
    int i;
    for (i = 0; i < (int)(sizeof numbers / sizeof *numbers); i++)
        list(numbers[i], 0, 0x71);
    list("%1!d! %1!u! %1!hd!", 0, -5);
    list("%1!I64d! %1!lld! %1!I64x!", 0, -5000000000LL);
    list("%1!Id! %1!Iu!", 0, (INT_PTR)77);
    list("%1!p!", 0, (void *)0x1234);
    list("%1!f! %1!g! %1!e! %1!a!", 0, 1.5);
    for (i = 0; i < (int)(sizeof strings / sizeof *strings); i++)
        list(strings[i], 0, "abcdef", "second");
    list("%1!S! %1!ls! %1!ws! %1!lS!", 0, L"wide");
    list("%1 %1!S!", 0, (char *)NULL);
    list("%1", 0, "");
    list("%1", 0, "a\nb\r\nc%n%1");
    list("%10 %11%2", 0, "1", "2", "3", "4", "5", "6", "7", "8", "9", "ten", "eleven");
    list("%1!*d!|", 0, 6, 42);
    list("%1!-*d!|", 0, 6, 42);
    list("%1!*.*s!|", 0, 8, 3, "abcdef");
    list("%1!*d! %1!*d! %2!d! %3!d!", 0, 3, 2, 5, 6, 7);
    array("%1!*d! %2!d! %3!d!", values);
    array("%3!d! %1!*d! %1!d!", values);
    array("%1!*d! %3!d! %1!*d!", values);
    array("%1!*d! %1!*d! %4!d! %1!*d!", values);
    array("%1 %2!d! %3 %4!S! %5!u!", mixed);
    array("%1!*.*s! %4 %5!*s!", documented);
    array("%7!d! %7!d!", values);
    array("no inserts", NULL);
    array("%1", NULL);
    wide(L"%1 %2!s! %3!S! %4!hs! %5!ls! %6!c! %7!C! %8!hc!", L"w1", L"w2", "n3", "n4", L"w5", L'c', 'C', 'h');
    wide(L"%1", (wchar_t *)NULL);
    wide(L"");
    wide(L"abc%0def");
}

static void widths(void)
{
    static const struct {
        const char *text;
        DWORD width;
    } w[] = {
        {"one two three four five", 10}, {"one two three four five", 5}, {"one two\nthree four five six seven", 12}, {"one two three%nfour five six seven", 9},
        {"onetwothreefour five", 6}, {"one two\nthree four  five", 0xff}, {"one%ntwo three\r\nfour ", 0xff}, {"one\r\n\r\ntwo\n", 0xff},
        {"a%bb c%.d e", 3}, {"a b%tc d e f g h i", 6}, {"a%tbcdefghijk", 17}, {"abcdefg%th i", 10}, {"abcdefg%thi", 12}, {"a%t%tb", 18}, {"a%t%tb", 20}, {"a\tbc def", 7},
        {"aaaa bbbb", 4}, {"aaa ", 4}, {"aaaa ", 4}, {"aaa\nbbb", 4}, {"a%rb c d", 4}, {"abc%rdef g", 5}, {"a%%b c", 4}, {"ab%n%ncd", 9}, {"ab  cd", 4}, {"abc  cd", 4}, {"abcd  cd", 4},
        {"a", 1}, {"ab c", 1}, {"ab", 2}, {"ab c", 0xfe},
    };
    int i;
    for (i = 0; i < (int)(sizeof w / sizeof *w); i++)
        list(w[i].text, w[i].width);
    list("%1 two three", 7, "in  sert");
    list("ab %1 c", 6, "longer");
    list("ab %1 c", 6, "xy zv");
    list("ab%1 c", 6, "longer");
    list("ab cd%1 c", 9, "longer thing");
    list("%1%2 c", 6, "xyz", "uvw");
    list("a %1!d!b c", 6, 12345);
    list("%1 x", 0xff, "a\nb\r\nc");
    list("%1 two three", 7 | FORMAT_MESSAGE_IGNORE_INSERTS);
}

static void sizes(void)
{
    static const DWORD sizes[] = {0, 1, 5, 6, 7, 40};
    static char big[70000];
    static const DWORD lengths[] = {32000, 32766, 32767, 65535, 65536};
    int i;
    for (i = 0; i < (int)(sizeof sizes / sizeof *sizes); i++) {
        char a[41];
        wchar_t w[41];
        DWORD n, e;
        memset(a, '#', sizeof a);
        SetLastError(0x1234);
        n = FormatMessageA(FORMAT_MESSAGE_FROM_STRING, "hello", 0, 0, a, sizes[i], NULL);
        e = GetLastError();
        printf("size %lu: A %lu, error %lx, ", sizes[i], n, e);
        show(a, 7);
        for (n = 0; n < 40; n++)
            w[n] = '#';
        SetLastError(0x1234);
        n = FormatMessageW(FORMAT_MESSAGE_FROM_STRING, L"hello", 0, 0, w, sizes[i], NULL);
        e = GetLastError();
        for (int k = 0; k < 7; k++)
            a[k] = (char)w[k];
        printf(", W %lu, error %lx, ", n, e);
        show(a, 7);
        printf("\n");
    }
    for (i = 0; i < (int)(sizeof lengths / sizeof *lengths); i++) {
        char *p = NULL;
        DWORD n, e;
        memset(big, 'x', sizeof big);
        big[lengths[i]] = 0;
        SetLastError(0x1234);
        n = FormatMessageA(FORMAT_MESSAGE_FROM_STRING | FORMAT_MESSAGE_ALLOCATE_BUFFER, big, 0, 0, (char *)&p, 0, NULL);
        e = GetLastError();
        printf("%lu characters: %lu, error %lx, %s\n", lengths[i], n, e, p ? "allocated" : "null");
        LocalFree(p);
    }
}

int main(void)
{
    escapes();
    inserts();
    widths();
    sizes();
    return 0;
}
