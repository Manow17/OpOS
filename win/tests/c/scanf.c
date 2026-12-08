/* The scanf family: integers, floats, strings, %[ sets, %n, widths, *,
   size prefixes, the _s forms with their buffer sizes, wide functions,
   _snscanf, fscanf on a file (what the one character of look-ahead leaves
   in the stream) and scanf on standard input (the runner gives scanf.in).
   Every field goes into its own 32-byte buffer filled with 0xCC, so the
   output shows exactly which bytes each conversion wrote; msvcrt and the
   UCRT differ in places, and each build is compared with itself on
   Windows. MinGW's msvcrt builds carry their own sscanf, swscanf, fscanf,
   fwscanf, scanf and wscanf (from libmingwex); there the test calls
   msvcrt.dll's through GetProcAddress, so that they are compared too. */
#include <errno.h>
#include <locale.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

#if defined(__MINGW32__) && !defined(_UCRT)
#include <windows.h>
static int (__cdecl *p_sscanf)(const char *, const char *, ...);
static int (__cdecl *p_swscanf)(const wchar_t *, const wchar_t *, ...);
static int (__cdecl *p_fscanf)(FILE *, const char *, ...);
static int (__cdecl *p_fwscanf)(FILE *, const wchar_t *, ...);
static int (__cdecl *p_scanf)(const char *, ...);
static int (__cdecl *p_wscanf)(const wchar_t *, ...);
static void use_runtime(void)
{
    HMODULE m = GetModuleHandleA("msvcrt.dll");
    p_sscanf = (void *)GetProcAddress(m, "sscanf");
    p_swscanf = (void *)GetProcAddress(m, "swscanf");
    p_fscanf = (void *)GetProcAddress(m, "fscanf");
    p_fwscanf = (void *)GetProcAddress(m, "fwscanf");
    p_scanf = (void *)GetProcAddress(m, "scanf");
    p_wscanf = (void *)GetProcAddress(m, "wscanf");
}
#define sscanf p_sscanf
#define swscanf p_swscanf
#define fscanf p_fscanf
#define fwscanf p_fwscanf
#define scanf p_scanf
#define wscanf p_wscanf
#else
static void use_runtime(void)
{
}
#endif

#define SLOTS 6
static unsigned char buf[SLOTS][32];

static void clear(void)
{
    memset(buf, 0xCC, sizeof buf);
}

/* The return value, errno, and each buffer up to its last written byte. */
static void report(const char *what, int r)
{
    int e = errno;
    printf("%-24s ret %2d errno %2d", what, r, e);
    for (int i = 0; i < SLOTS; i++) {
        int end = 32;
        while (end > 0 && buf[i][end - 1] == 0xCC)
            end--;
        if (end == 0)
            continue;
        printf(" |");
        for (int k = 0; k < end; k++)
            printf(" %02x", buf[i][k]);
    }
    printf("\n");
}

static void narrow(const char *input, const char *format)
{
    char what[64];
    clear();
    errno = 0;
    int r = sscanf(input, format, buf[0], buf[1], buf[2], buf[3], buf[4], buf[5]);
    snprintf(what, sizeof what, "\"%s\" %s", input, format);
    report(what, r);
}

static void wide(const wchar_t *input, const wchar_t *format)
{
    char what[64];
    clear();
    errno = 0;
    int r = swscanf(input, format, buf[0], buf[1], buf[2], buf[3], buf[4], buf[5]);
    snprintf(what, sizeof what, "L\"%ls\" %ls", input, format);
    report(what, r);
}

/* Wide characters with no narrow form (U+4E00, written <4E00>) stored
   narrow: what the conversion leaves in the buffer, within the _s sizes,
   and whether the field counts. In a locale Windows writes '?' there. */
static void no_narrow_form(void)
{
    static const struct {
        const char *what;
        const wchar_t *input, *format;
    } plain[] = {
        {"<4E00> %hs", L"\x4E00", L"%hs"},
        {"a<4E00> %hs", L"a\x4E00", L"%hs"},
        {"<4E00>a %hs", L"\x4E00" L"a", L"%hs"},
        {"<4E00> 5 %hs %d", L"\x4E00 5", L"%hs %d"},
        {"x<4E00> %2hc", L"x\x4E00", L"%2hc"},
        {"<4E00>x %2hc", L"\x4E00x", L"%2hc"},
        {"<4E00>, %h[^,]%n", L"\x4E00,", L"%h[^,]%n"},
    };
    static const struct {
        const char *what;
        const wchar_t *input, *format;
        unsigned size;
    } sized[] = {
        {"_s <4E00> %hc (1)", L"\x4E00", L"%hc", 1},
        {"_s <4E00>x %2hc (2)", L"\x4E00x", L"%2hc", 2},
        {"_s a<4E00> %2hc (1)", L"a\x4E00", L"%2hc", 1},
        {"_s <4E00> %hs (3)", L"\x4E00", L"%hs", 3},
        {"_s <4E00> %hs (1)", L"\x4E00", L"%hs", 1},
        {"_s ab<4E00> %hs (3)", L"ab\x4E00", L"%hs", 3},
        {"_s ab<4E00> %hs (4)", L"ab\x4E00", L"%hs", 4},
    };
#if !defined(_MSC_VER) || defined(_DLL)
    const int locales = 2;
#else
    /* A static runtime has its own locale code. */
    const int locales = 1;
#endif
    const char *loc[] = {"C", "English_United States.1252"};
    for (int t = 0; t < locales; t++) {
        setlocale(LC_ALL, loc[t]);
        printf("-- no narrow form, %s\n", loc[t]);
        for (size_t i = 0; i < sizeof plain / sizeof *plain; i++) {
            clear();
            errno = 0;
            int r = swscanf(plain[i].input, plain[i].format, buf[0], buf[1], buf[2], buf[3], buf[4], buf[5]);
            report(plain[i].what, r);
        }
        for (size_t i = 0; i < sizeof sized / sizeof *sized; i++) {
            clear();
            errno = 0;
            int r = swscanf_s(sized[i].input, sized[i].format, (char *)buf[0], sized[i].size);
            report(sized[i].what, r);
        }
        clear();
        errno = 0;
        int r = sscanf_s("abc", "%s", (char *)buf[0], 0u);
        report("sscanf_s %s (0)", r);
        clear();
        errno = 0;
        r = sscanf_s("abc", "%c", (char *)buf[0], 0u);
        report("sscanf_s %c (0)", r);
    }
    setlocale(LC_ALL, "C");
}

int main(void)
{
    use_runtime();
    printf("-- integers\n");
    narrow("123 -45 +6", "%d %d %d");
    narrow("4294967296", "%d");
    narrow("99999999999999999999", "%lld");
    narrow("-9223372036854775809", "%lld");
    narrow("ffffffffffffffffff", "%llx");
    narrow("0x1A 0X1a 017 0x", "%x %X %i %i");
    narrow("0xg", "%x%n%s");
    narrow("12345678", "%3d%3d%n%d");
    narrow("70000 300", "%hd %hhd");
    narrow("5000000000", "%I64d");
    narrow("5000000000 6", "%I32d %Id");
    narrow("ff 0x10", "%p %p");
    narrow("-x", "%d%s");
    narrow("", "%d");
    narrow("   ", "%d");
    narrow("5", "%*d%d");
    narrow("12z5", "%Iz%d");
    narrow("12", "%D%n");
    narrow("12", "%hld");
    printf("-- floats\n");
    narrow("1.5 -2.25e3 .5", "%f %lf %le");
    narrow("1e 1e+", "%lf%n");
    narrow("1e5x", "%lf%s");
    narrow(".", "%lf");
    narrow("inf -infinity nan", "%lf %lf %lf");
    narrow("nan(ind) nan(snan)", "%lf %lf");
    narrow("0x1.8p3", "%lf%n");
    narrow("3.4028235677973366e38", "%f");
    narrow("1.000000178813934326171875", "%f");
    narrow("1e400 1e-400", "%lf %lf");
    narrow("123456", "%3lf%lf");
    narrow("1.5", "%Lf");
    narrow("1.5 2.5", "%E %G");
    narrow("1.5", "%a");
    printf("-- strings and sets\n");
    narrow("hello world", "%s %s");
    narrow("hello", "%3s%s");
    narrow("  x", "%c");
    narrow("abc", "%2c%c");
    narrow("ab", "%5c%n");
    narrow("abcd", "%[a-c]%s");
    narrow("xyz", "%[^y]%s");
    narrow("]a-b", "%[]a-]%n");
    narrow("abc", "%ls");
    narrow("abc", "%S %n");
    narrow("\xe9t\xe9", "%lc%ls");
    narrow("abc", "%hhs");
    narrow("abc", "%Ls");
    narrow("abc", "%*s%n");
    printf("-- literals and directives\n");
    narrow(" %5", "%%%d");
    narrow("%5", "%%%d");
    narrow("ab", "abc");
    narrow("12", "%hn%d%hhn%lln");
    narrow("5x", "%d%y");
    narrow("5", "%0d");
    narrow("abc", "%[abc");

    printf("-- _s forms\n");
    {
        clear();
        errno = 0;
        int r = sscanf_s("hello world", "%s %s", (char *)buf[0], 10u, (char *)buf[1], 5u);
        report("sscanf_s %s %s (10, 5)", r);
        clear();
        errno = 0;
        r = sscanf_s("hello", "%s", (char *)buf[0], 5u);
        report("sscanf_s %s (5)", r);
        clear();
        errno = 0;
        r = sscanf_s("abc", "%2c%c", (char *)buf[0], 2u, (char *)buf[1], 1u);
        report("sscanf_s %2c%c", r);
        clear();
        errno = 0;
        r = sscanf_s("5 abc", "%d %[a-z]", (int *)buf[0], (char *)buf[1], 2u);
        report("sscanf_s %d %[a-z] (2)", r);
        clear();
        errno = 0;
        r = swscanf_s(L"abc def", L"%s %s", (wchar_t *)buf[0], 4u, (wchar_t *)buf[1], 3u);
        report("swscanf_s %s %s (4, 3)", r);
    }

    printf("-- wide\n");
    wide(L"123 abc", L"%d %s");
    wide(L"abc", L"%hs");
    wide(L"abc", L"%ls");
    wide(L"abc", L"%S");
    wide(L"abc def", L"%c%3c");
    wide(L"a\x0100" L"b", L"%hs%n");
    wide(L"\x20ac", L"%hc%n");
    wide(L"", L"%d");
    wide(L"1.5 0x10", L"%lf %x");
    wide(L"xyz", L"%[^z]%n");

    printf("-- _snscanf\n");
    {
        clear();
        errno = 0;
        int r = _snscanf("12345", 3, "%d%n", (int *)buf[0], (int *)buf[1]);
        report("_snscanf 3 %d%n", r);
        clear();
        r = _snscanf("ab\0cd", 5, "%s%n", (char *)buf[0], (int *)buf[1]);
        report("_snscanf 5 ab\\0cd", r);
#if defined(_MSC_VER) || !defined(_UCRT)
        /* MinGW's UCRT headers name an export ucrtbase.dll does not have. */
        clear();
        r = _snwscanf(L"12 45", 3, L"%d %d", (int *)buf[0], (int *)buf[1]);
        report("_snwscanf 3", r);
#endif
    }

    printf("-- fscanf\n");
    {
        FILE *f = fopen("scanf.tmp", "w");
        fputs("  42 -7x 3.5e2\nword, 0x1Fz\n-\n", f);
        fclose(f);
        f = fopen("scanf.tmp", "r");
        int a = 0, b = 0;
        double d = 0;
        int r = fscanf(f, "%d %d", &a, &b);
        printf("fscanf %d: %d %d, at %ld, next [%c]\n", r, a, b, ftell(f), fgetc(f));
        r = fscanf(f, "%lf", &d);
        printf("fscanf %d: %g, at %ld\n", r, d, ftell(f));
        char w[16];
        unsigned x = 0;
        r = fscanf(f, "%s %x", w, &x);
        printf("fscanf %d: [%s] %x, next [%c]\n", r, w, x, fgetc(f));
        r = fscanf(f, "%d", &a);
        int c = fgetc(f);
        printf("fscanf %d, then %d, eof %d\n", r, c, feof(f) != 0);
        r = fscanf(f, "%d", &a);
        printf("fscanf at the end %d, eof %d\n", r, feof(f) != 0);
        fclose(f);

        f = fopen("scanf.tmp", "r");
        wchar_t ws[16];
        r = fwscanf(f, L"%d %ls", &a, ws);
        printf("fwscanf %d: %d [%ls], at %ld\n", r, a, ws, ftell(f));
        fclose(f);
        remove("scanf.tmp");
    }

    printf("-- scanf on standard input\n");
    {
        int a = 0, n = 0;
        char s[32];
        int r = scanf("%d%n", &a, &n);
        printf("scanf %d: %d (%d characters)\n", r, a, n);
        r = scanf("%31s", s);
        printf("scanf %d: [%s]\n", r, s);
        r = scanf(" %[^\n]", s);
        printf("scanf %d: [%s]\n", r, s);
        double d = 0;
        r = scanf("%lf", &d);
        printf("scanf %d: %g, next [%c]\n", r, d, getchar());
        r = scanf("%d", &a);
        printf("scanf at a letter %d, next [%c]\n", r, getchar());
        r = wscanf(L"%d", &a);
        printf("wscanf %d: %d\n", r, a);
        r = scanf("%d", &a);
        printf("scanf at the end %d\n", r);
    }
    no_narrow_form();
    return 0;
}
