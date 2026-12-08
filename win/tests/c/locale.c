/* Locales other than "C": setlocale names (Language_Country, aliases,
   code pages, the UCRT's locale names, composite strings), localeconv,
   the character tables and case maps of code page 1252, the wide case
   maps, conversions, collation (strcoll, _stricoll, _strncoll, wcscoll,
   strxfrm), and the decimal point in printf, scanf and strtod, also
   through _create_locale and the _l functions.
   "" and bare code pages name the user's locale, which differs between
   machines: the test checks them against GetLocaleInfoEx instead of
   printing them. Static-CRT builds would test the static runtime's own
   locale code, which builds its data from kernel32's NLS functions, so
   this runs in the DLL builds only. */
// toolchains: md mingw-msvcrt mingw-ucrt
#include <windows.h>
#include <ctype.h>
#include <errno.h>
#include <locale.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
#include <wctype.h>

#if defined(_MSC_VER) || defined(_UCRT)
#define UCRT 1
#else
#define UCRT 0
#endif

/* struct lconv with the wide fields both runtimes have. */
struct full_lconv {
    char *decimal_point, *thousands_sep, *grouping, *int_curr_symbol, *currency_symbol, *mon_decimal_point, *mon_thousands_sep,
        *mon_grouping, *positive_sign, *negative_sign;
    char int_frac_digits, frac_digits, p_cs_precedes, p_sep_by_space, n_cs_precedes, n_sep_by_space, p_sign_posn, n_sign_posn;
    wchar_t *w[8];
};

static void bytes(const char *label, const char *s)
{
    printf(" %s=[", label);
    for (const unsigned char *p = (const unsigned char *)s; *p; p++)
        printf(*p >= 0x20 && *p < 0x7F ? "%c" : "\\x%02X", *p);
    printf("]");
}

static void wbytes(const wchar_t *s)
{
    printf(" [");
    for (; *s; s++)
        printf(*s >= 0x20 && *s < 0x7F ? "%c" : "\\u%04X", (unsigned)*s);
    printf("]");
}

static void name(int cat, const char *n)
{
    const char *r = setlocale(cat, n);
    int e = errno;
    printf("setlocale(%d, \"%s\") = %s%s%s errno %d\n", cat, n, r ? "\"" : "", r ? r : "NULL", r ? "\"" : "", e);
}

static void show_lconv(void)
{
    struct full_lconv *l = (struct full_lconv *)localeconv();
    bytes("dp", l->decimal_point);
    bytes("ts", l->thousands_sep);
    printf(" grouping=%d", l->grouping[0]);
    bytes("int", l->int_curr_symbol);
    bytes("cur", l->currency_symbol);
    bytes("mdp", l->mon_decimal_point);
    bytes("mts", l->mon_thousands_sep);
    bytes("pos", l->positive_sign);
    bytes("neg", l->negative_sign);
    printf(" %d %d %d %d %d %d %d %d\n ", l->int_frac_digits, l->frac_digits, l->p_cs_precedes, l->p_sep_by_space, l->n_cs_precedes,
           l->n_sep_by_space, l->p_sign_posn, l->n_sign_posn);
    for (int i = 0; i < 8; i++)
        wbytes(l->w[i]);
    printf("\n");
}

static int sgn(int v)
{
    return v < 0 ? -1 : v > 0;
}

static const char *words[] = {"", "1", "10", "2", "a", "A", "\xE4", "\xC4", "\xE5", "a-b", "a b", "aa", "ab", "abc", "ABC", "abd", "ae",
                              "\xE6", "b", "co-op", "co op", "coop", "e", "\xE9", "\xC9", "f", "n", "\xF1", "o", "\xF6", "\xF8", "\xDF",
                              "ss", "u", "\xFC", "y", "z", "Z", "c\xF4te", "cot\xE9", "co\xEFncide"};
#define NWORDS (sizeof words / sizeof *words)

/* The order of the words (insertion sort with strcoll) and the
   _stricoll signs of neighbours. */
static void order(const char *locale)
{
    const char *w[NWORDS];
    memcpy(w, words, sizeof w);
    for (size_t i = 1; i < NWORDS; i++)
        for (size_t k = i; k > 0 && strcoll(w[k - 1], w[k]) > 0; k--) {
            const char *t = w[k];
            w[k] = w[k - 1];
            w[k - 1] = t;
        }
    printf("%s order:", locale);
    for (size_t i = 0; i < NWORDS; i++) {
        bytes("", w[i]);
        if (i + 1 < NWORDS)
            printf(" %d/%d", sgn(strcoll(w[i], w[i + 1])), sgn(_stricoll(w[i], w[i + 1])));
    }
    printf("\n");
}

static void xfrm(const char *s)
{
    char k[64];
    memset(k, 0xCC, sizeof k);
    size_t n = strxfrm(k, s, sizeof k);
    printf("strxfrm(\"%s\") = %u:", s, (unsigned)n);
    for (size_t i = 0; i <= n && i < sizeof k; i++)
        printf(" %02X", (unsigned char)k[i]);
    errno = 0;
    memset(k, 0xCC, sizeof k);
    n = strxfrm(k, s, 3);
    int e = errno;
    printf(" | short %u errno %d [0]=%02X\n", (unsigned)n, e, (unsigned char)k[0]);
}

static void numbers(void)
{
    char buf[200];
    int n = sprintf(buf, "%f %e %g %.0f %#.0f %.3f", 1.5, 1.5, 1.5, 2.5, 2.0, 1234567.25);
    printf("  sprintf %d [%s]\n", n, buf);
    wchar_t wb[100];
    swprintf(wb, 100, L"%f %g", 0.25, 12.5);
    printf("  swprintf");
    wbytes(wb);
    printf("\n");
    const char *in[] = {"1,5", "1.5", "1.234,5", "1,234.5", "-0,25e1", ",5", "1,"};
    for (int i = 0; i < 7; i++) {
        char *end;
        double d = strtod(in[i], &end);
        double a = atof(in[i]);
        double s = -1;
        int r = sscanf(in[i], "%lf", &s);
        printf("  [%s] strtod %g +%d atof %g sscanf %d %g\n", in[i], d, (int)(end - in[i]), a, r, s);
    }
    float f1 = 0, f2 = 0;
    int r = sscanf("2,5 3,75", "%f %f", &f1, &f2);
    printf("  sscanf two: %d %g %g\n", r, f1, f2);
    wchar_t *wend;
    double wd = wcstod(L"6,25x", &wend);
    printf("  wcstod %g +%d\n", wd, (int)(wend - L"6,25x"));
}

/* EOF and negative characters, through the functions (not the macros):
   EOF has no class in either runtime; below it msvcrt reads the table
   (the entries of 128-255), while the UCRT's is* functions give 0 and its
   _isctype still reads the table. __iscsym looks at the low byte. */
static void negative_classes(void)
{
    typedef int(__cdecl * is_t)(int);
    HMODULE m = GetModuleHandleA(UCRT ? "ucrtbase.dll" : "msvcrt.dll");
    is_t csym = (is_t)GetProcAddress(m, "__iscsym"), csymf = (is_t)GetProcAddress(m, "__iscsymf");
    const char *loc[] = {"C", "English_United States.1252", "French_France.850"};
    for (int t = 0; t < 3; t++) {
        setlocale(LC_ALL, loc[t]);
        const unsigned short *p = __pctype_func();
        printf("%s EOF: _pctype %X isalpha %X islower %X isupper %X isspace %X isalnum %X isprint %X isgraph %X _isctype %X toupper %X\n", loc[t],
               p[-1], (isalpha)(EOF), (islower)(EOF), (isupper)(EOF), (isspace)(EOF), (isalnum)(EOF), (isprint)(EOF), (isgraph)(EOF),
               _isctype(EOF, 0x1FF), (toupper)(EOF));
        printf("  isalpha(-23) %X isupper(-55) %X islower(-2) %X isspace(-96) %X isdigit(-78) %X ispunct(-85) %X iscntrl(-127) %X", (isalpha)(-23),
               (isupper)(-55), (islower)(-2), (isspace)(-96), (isdigit)(-78), (ispunct)(-85), (iscntrl)(-127));
        printf(" __iscsym %X %X %X __iscsymf %X %X %X\n", csym(-1), csym(-23), csym(0x161), csymf(-1), csymf(-23), csymf(-2));
        if (t > 0)
            printf("  _isctype(-23) %X _isctype(-96) %X\n", _isctype(-23, 0x1FF), _isctype(-96, 0x1FF));
    }
    setlocale(LC_ALL, "C");
}

/* wcstombs_s converts at most min(count, size) characters (the terminator
   counts as one); only those can be EILSEQ. */
static void wcstombs_s_limits(void)
{
    static const wchar_t *ws[] = {L"abcdef\x4E00", L"ab\x4E00", L"abc\x4E00", L"abcd\x4E00", L"abc\x4E00x", L"a\x20AC\x4E00xyz"};
    static const size_t counts[] = {_TRUNCATE, 2, 3, 4, 5, 100};
    static const size_t sizes[] = {4, 8};
    const char *loc[] = {"C", "English_United States.1252"};
    for (int t = 0; t < 2; t++) {
        setlocale(LC_ALL, loc[t]);
        for (int i = 0; i < 6; i++)
            for (int z = 0; z < 2; z++) {
                printf("%s wcstombs_s limits %d size %d:", loc[t], i, (int)sizes[z]);
                for (int c = 0; c < 6; c++) {
                    unsigned char nb[10];
                    memset(nb, 0xCC, sizeof nb);
                    size_t r = 777;
                    errno = 0;
                    int ret = wcstombs_s(&r, (char *)nb, sizes[z], ws[i], counts[c]);
                    int e = errno;
                    printf(" %d/%d/%d:", ret, e, (int)r);
                    for (int k = 0; k < 9; k++)
                        printf("%02X", nb[k]);
                }
                printf("\n");
            }
    }
    setlocale(LC_ALL, "C");
}

/* The UCRT's %lc, %ls and %l[ store a narrow byte sign-extended in every
   locale; msvcrt converts it. */
static void narrow_to_wide_scan(void)
{
    const char *loc[] = {"C", "English_United States.1252"};
    for (int t = 0; t < 2; t++) {
        setlocale(LC_ALL, loc[t]);
        wchar_t w[3][4];
        memset(w, 0xCC, sizeof w);
        int r = sscanf("\xE9\x80 \x80\xFFz \xE9", "%2lc %ls %l[^z]", w[0], w[1], w[2]);
        printf("%s sscanf %%lc %%ls %%l[: %d", loc[t], r);
        for (int i = 0; i < 3; i++)
            printf(" | %X %X %X", (unsigned)w[i][0], (unsigned)w[i][1], (unsigned)w[i][2]);
        printf("\n");
    }
    setlocale(LC_ALL, "C");
}

/* wctomb_s: a null buffer with a size asks whether the encoding has
   shift states (0, length 0); a size of 0 is checked after the character
   (EILSEQ before ERANGE). */
static void wctomb_s_sizes(void)
{
    static const wchar_t wcs[] = {L'a', 0x00E9, 0x20AC, 0x4E00, 0};
    const char *loc[] = {"C", "English_United States.1252"};
    for (int t = 0; t < 2; t++) {
        setlocale(LC_ALL, loc[t]);
        for (int i = 0; i < 5; i++) {
            unsigned char nb[4];
            memset(nb, 0xCC, sizeof nb);
            int len = 777;
            errno = 0;
            int ret = wctomb_s(&len, NULL, 5, wcs[i]);
            int e = errno;
            printf("%s wctomb_s %X: null 5 %d errno %d len %d", loc[t], (unsigned)wcs[i], ret, e, len);
            len = 777;
            errno = 0;
            ret = wctomb_s(&len, (char *)nb, 0, wcs[i]);
            e = errno;
            printf(" | size 0 %d errno %d len %d %02X\n", ret, e, len, nb[0]);
        }
    }
    setlocale(LC_ALL, "C");
}

#ifdef _MSC_VER
/* The _s conversions report a buffer too small as an invalid parameter;
   MinGW's start-up code installs a handler that returns, this does the
   same for MSVC. */
static void quiet(const wchar_t *e, const wchar_t *f, const wchar_t *file, unsigned line, uintptr_t r)
{
}
#endif

int main(void)
{
#ifdef _MSC_VER
    _set_invalid_parameter_handler(quiet);
#endif
    printf("start: \"%s\" MB_CUR_MAX %d\n", setlocale(LC_ALL, NULL), MB_CUR_MAX);

    /* Names. */
    const char *names[] = {"English_United States.1252", "English", "english_united states.1252", "American", "us", "ENU", "English_USA",
                           "English_America", "English_United States.ACP", "English_United States.OCP", "French", "fra",
                           "French_France.OCP", "German_Germany", "deu", "Spanish_Spain.1252", "esn", "Italian", "Dutch_Holland",
                           "Portuguese_Brazil", "ptb", "Swedish", "English_United Kingdom", "uk", "english-uk", "English_Britain",
                           "German_Switzerland", "swiss", "German_Germany.850", "English_United States.437", "C", "c", "POSIX",
                           "Klingon", "English_Mars", "English_United States.1252.1252", "English_United States.", ".0x4e4",
                           "en-US", "en_US", "fr-FR", "de", "sv-SE", "en-GB", "en-US.1252"};
    for (size_t i = 0; i < sizeof names / sizeof *names; i++) {
        errno = 0;
        name(LC_ALL, names[i]);
    }
    setlocale(LC_ALL, "C");

    /* The user's locale: setlocale("") against GetLocaleInfoEx. */
    {
        wchar_t lang[64], country[64], dec[8];
        GetLocaleInfoEx(LOCALE_NAME_USER_DEFAULT, LOCALE_SENGLISHLANGUAGENAME, lang, 64);
        GetLocaleInfoEx(LOCALE_NAME_USER_DEFAULT, LOCALE_SENGLISHCOUNTRYNAME, country, 64);
        GetLocaleInfoEx(LOCALE_NAME_USER_DEFAULT, LOCALE_SDECIMAL, dec, 8);
        char want[200];
        snprintf(want, sizeof want, "%ls_%ls.%u", lang, country, GetACP());
        const char *r = setlocale(LC_ALL, "");
        printf("setlocale(\"\") names the user locale: %s\n", r && !strcmp(r, want) ? "yes" : "no");
        printf("its decimal point is LOCALE_SDECIMAL's: %s\n", localeconv()->decimal_point[0] == (char)dec[0] ? "yes" : "no");
        r = setlocale(LC_ALL, ".1252");
        printf("\".1252\" too: %s\n", r && !strcmp(r, want) ? "yes" : "no");
        setlocale(LC_ALL, "C");
    }

    /* Composite strings. */
    setlocale(LC_NUMERIC, "French_France.1252");
    setlocale(LC_CTYPE, "German");
    char saved[300];
    snprintf(saved, sizeof saved, "%s", setlocale(LC_ALL, NULL));
    printf("composite: \"%s\"\n", saved);
    printf("LC_NUMERIC alone: \"%s\"\n", setlocale(LC_NUMERIC, NULL));
    setlocale(LC_ALL, "C");
    name(LC_ALL, saved);
    name(LC_ALL, "LC_CTYPE=Swedish;LC_TIME=C");
    name(LC_ALL, "LC_CTYPE=Klingon;LC_NUMERIC=C");
    name(LC_ALL, "LC_CTYPE=Klingon");
    name(LC_ALL, "LC_COLLATE=C;LC_CTYPE=C;LC_MONETARY=C;LC_NUMERIC=C;LC_TIME=C");
    name(LC_CTYPE, "LC_CTYPE=German_Germany.1252");
    {
        const wchar_t *w = _wsetlocale(LC_ALL, L"Italian_Italy.1252");
        printf("_wsetlocale:");
        wbytes(w ? w : L"(null)");
        w = _wsetlocale(LC_ALL, NULL);
        wbytes(w ? w : L"(null)");
        printf("\n");
    }
    setlocale(LC_ALL, "C");

    /* localeconv. */
    const char *lc[] = {"C", "English_United States.1252", "English_United Kingdom.1252", "French_France.1252", "German_Germany.1252",
                        "Spanish_Spain.1252", "Dutch_Netherlands.1252", "Portuguese_Brazil.1252", "Swedish_Sweden.1252",
                        "German_Switzerland.1252", "French_France.850"};
    for (size_t i = 0; i < sizeof lc / sizeof *lc; i++) {
        setlocale(LC_ALL, lc[i]);
        printf("localeconv %s:", lc[i]);
        show_lconv();
    }
    setlocale(LC_ALL, "C");
    setlocale(LC_NUMERIC, "French_France.1252");
    printf("LC_NUMERIC French only:");
    show_lconv();
    setlocale(LC_ALL, "C");

    /* Character tables. */
    const char *ct[] = {"C", "English_United States.1252", "French_France.850"};
    for (int t = 0; t < 3; t++) {
        setlocale(LC_ALL, ct[t]);
        printf("%s: MB_CUR_MAX %d codepage %u\n", ct[t], MB_CUR_MAX, ___lc_codepage_func());
        const unsigned short *p = __pctype_func();
        for (int c = 128; c < 256; c += 16) {
            printf("  %02X", c);
            for (int k = 0; k < 16; k++)
                printf(" %03X", p[c + k]);
            printf(" |");
            for (int k = 0; k < 16; k++)
                printf(" %02X%02X", toupper(c + k), tolower(c + k));
            printf("\n");
        }
        printf("  isalpha(0xE9) %X isupper('A') %X isspace(0xA0) %X isblank(0xA0) %X isdigit(0xB2) %X ispunct(0x80) %X\n", isalpha(0xE9),
               isupper('A'), isspace(0xA0), isblank(0xA0), isdigit(0xB2), ispunct(0x80));
        printf("  toupper(-2) %X tolower(255) %X isleadbyte(0x81) %d\n", toupper(-2), tolower(255), isleadbyte(0x81));
        printf("  towupper:");
        for (int c = 0xDC; c < 0x100; c++)
            printf(" %X", towupper((wint_t)c));
        printf("\n  towupper/towlower 0x100-0x17F:");
        unsigned sum = 0;
        for (int c = 0x100; c < 0x180; c++)
            sum = sum * 31 + towupper((wint_t)c) * 7 + towlower((wint_t)c);
        printf(" %08X towlower(0x178) %X towupper(0xB5) %X\n", sum, towlower(0x178), towupper(0xB5));
    }
    setlocale(LC_ALL, "C");
    printf("iswalpha(0xAA) %X iswspace(0xA0) %X iswblank(0xA0) %X iswcntrl(0x85) %X iswspace(0x85) %X\n", iswalpha(0xAA), iswspace(0xA0),
           iswblank(0xA0), iswcntrl(0x85), iswspace(0x85));

    /* Conversions. */
    for (int t = 0; t < 2; t++) {
        setlocale(LC_ALL, ct[t]);
        printf("%s conversions:", ct[t]);
        for (int b = 0x80; b < 0xA0; b++) {
            char c = (char)b;
            wchar_t w = 0;
            int r = mbtowc(&w, &c, 1);
            printf(" %d:%X", r, (unsigned)w);
        }
        printf("\n ");
        const wchar_t wc[] = {0x20AC, 0x0081, 0x00E9, 0x00FF, 0x0152, 0x2122, 0x0400};
        for (int i = 0; i < 7; i++) {
            char out[8] = {0};
            errno = 0;
            int r = wctomb(out, wc[i]);
            int e = errno;
            printf(" wctomb(%X)=%d %02X e%d", wc[i], r, (unsigned char)out[0], e);
        }
        printf("\n  btowc(0x80) %X btowc(EOF) %X mblen %d %d\n", (unsigned)btowc(0x80), (unsigned)btowc(EOF), mblen("\x80", 1), mblen("", 1));
        wchar_t ws[16];
        size_t n = mbstowcs(ws, "\x80\x9F\xE9z", 16);
        printf("  mbstowcs %d:", (int)n);
        for (size_t i = 0; i < n; i++)
            printf(" %X", ws[i]);
        char nb[16];
        memset(nb, 0, sizeof nb);
        errno = 0;
        n = wcstombs(nb, L"\x20AC\x0152uvre", 16);
        int e = errno;
        printf(" | wcstombs %d errno %d:", (int)n, e);
        for (int i = 0; i < 6; i++)
            printf(" %02X", (unsigned char)nb[i]);
        errno = 0;
        n = wcstombs(nb, L"a\x0400", 16);
        e = errno;
        printf(" | unconvertible %d errno %d\n", (int)n, e);
    }
    setlocale(LC_ALL, "C");

    /* The _s conversions. */
    for (int t = 0; t < 2; t++) {
        setlocale(LC_ALL, ct[t]);
        static const wchar_t *ws[] = {L"abc", L"abc", L"abcdef", L"abcdef", L"a\x0400" L"b", L"\x20AC\x0101"};
        static const size_t counts[] = {100, 100, _TRUNCATE, 2, 100, 100};
        static const size_t sizes[] = {8, 3, 4, 8, 8, 8};
        for (int i = 0; i < 6; i++) {
            char nb[8];
            memset(nb, 0xCC, sizeof nb);
            size_t r = 777;
            errno = 0;
            int ret = wcstombs_s(&r, nb, sizes[i], ws[i], counts[i]);
            int e = errno;
            printf("%s wcstombs_s %d: %d errno %d r %d:", ct[t], i, ret, e, (int)r);
            for (int k = 0; k < 6; k++)
                printf(" %02X", (unsigned char)nb[k]);
            r = 777;
            errno = 0;
            ret = wcstombs_s(&r, NULL, 0, ws[i], counts[i]);
            e = errno;
            printf(" | count %d errno %d r %d\n", ret, e, (int)r);
        }
        static const char *ms[] = {"abc", "abc", "abcdef", "\x80\xE9"};
        static const size_t mcounts[] = {100, 100, _TRUNCATE, 100};
        static const size_t msizes[] = {8, 3, 4, 8};
        for (int i = 0; i < 4; i++) {
            wchar_t wb[8];
            for (int k = 0; k < 8; k++)
                wb[k] = 0xCCCC;
            size_t r = 777;
            errno = 0;
            int ret = mbstowcs_s(&r, wb, msizes[i], ms[i], mcounts[i]);
            int e = errno;
            printf("%s mbstowcs_s %d: %d errno %d r %d:", ct[t], i, ret, e, (int)r);
            for (int k = 0; k < 5; k++)
                printf(" %X", (unsigned)wb[k]);
            printf("\n");
        }
        static const wchar_t wcs[] = {L'a', 0x20AC, 0x0400, 0};
        for (int i = 0; i < 4; i++) {
            char nb[4];
            memset(nb, 0xCC, sizeof nb);
            int len = 777;
            errno = 0;
            int ret = wctomb_s(&len, nb, sizeof nb, wcs[i]);
            int e = errno;
            printf("%s wctomb_s %X: %d errno %d len %d: %02X %02X", ct[t], (unsigned)wcs[i], ret, e, len, (unsigned char)nb[0], (unsigned char)nb[1]);
            len = 777;
            ret = wctomb_s(&len, NULL, 0, wcs[i]);
            printf(" | null %d len %d\n", ret, len);
        }
    }
    setlocale(LC_ALL, "C");

    /* Collation. */
    const char *co[] = {"C", "English_United States.1252", "French_France.1252", "German_Germany.1252", "Swedish_Sweden.1252",
                        "Spanish_Spain.1252"};
    for (int t = 0; t < 6; t++) {
        setlocale(LC_ALL, co[t]);
        order(co[t]);
    }
    for (int t = 0; t < 2; t++) {
        setlocale(LC_ALL, co[t]);
        printf("%s: _stricoll(\xE9,e) %d _stricoll(,a) %d _strncoll(abc,abd,2) %d _strnicoll(ABx,aby,2) %d wcscoll %d _wcsicoll %d\n",
               co[t], _stricoll("\xE9", "e"), _stricoll("", "a"), _strncoll("abc", "abd", 2), _strnicoll("ABx", "aby", 2),
               sgn(wcscoll(L"co-op", L"coop")), sgn(_wcsicoll(L"\x00C4", L"\x00E4")));
        xfrm("a");
        xfrm("A");
        xfrm("co-op");
        xfrm("\xE9t\xE9");
        xfrm("");
    }
    setlocale(LC_ALL, "C");

    /* Numbers and the decimal point. */
    const char *nm[] = {"C", "French_France.1252", "German_Germany.1252", "German_Switzerland.1252"};
    for (int t = 0; t < 4; t++) {
        setlocale(LC_ALL, nm[t]);
        printf("%s numbers:\n", nm[t]);
        numbers();
    }
    setlocale(LC_ALL, "C");
    setlocale(LC_CTYPE, "French_France.1252");
    printf("LC_CTYPE French only:\n");
    numbers();
    setlocale(LC_ALL, "C");

    /* _create_locale and the _l functions. */
    {
        _locale_t fr = _create_locale(LC_ALL, "French_France.1252");
        errno = 0;
        _locale_t bad = _create_locale(LC_ALL, "Klingon");
        int e = errno;
        _locale_t cl = _create_locale(LC_ALL, "C");
        _locale_t num = _create_locale(LC_NUMERIC, "German_Germany.1252");
        printf("_create_locale: %s %s(errno %d) %s %s\n", fr ? "ok" : "NULL", bad ? "ok" : "NULL", e, cl ? "ok" : "NULL", num ? "ok" : "NULL");
#ifdef _MSC_VER
        char buf[100];
        _sprintf_l(buf, "%.2f %g", fr, 1234.5, 0.5);
        printf("_sprintf_l [%s]", buf);
        _sprintf_l(buf, "%.2f", num, 2.25);
        printf(" numeric [%s]", buf);
        char *end;
        double d = _strtod_l("1,5", &end, fr);
        printf(" _strtod_l %g +%d _atof_l %g", d, (int)(end - "1,5"), _atof_l("2,5", fr));
        double s = 0;
        int r = _sscanf_l("3,5", "%lf", fr, &s);
        printf(" _sscanf_l %d %g\n", r, s);
        printf("_toupper_l(0xE9) %X _isalpha_l(0xE9) %X _strcoll_l %d _stricoll_l %d\n", _toupper_l(0xE9, fr), _isalpha_l(0xE9, fr),
               sgn(_strcoll_l("\xE4", "b", fr)), sgn(_stricoll_l("\xC4", "\xE4", fr)));
        setlocale(LC_ALL, "German_Germany.1252");
        _sprintf_l(buf, "%.1f", cl, 1.5);
        printf("C handle under German [%s]", buf);
        sprintf(buf, "%.1f", 1.5);
        printf(" global [%s]\n", buf);
        setlocale(LC_ALL, "C");
        _locale_t cur = _get_current_locale();
        _sprintf_l(buf, "%.1f", cur, 1.5);
        printf("_get_current_locale [%s]\n", buf);
        _free_locale(cur);
#endif
        _free_locale(fr);
        _free_locale(cl);
        _free_locale(num);
        _free_locale(NULL);
    }
    negative_classes();
    wcstombs_s_limits();
    narrow_to_wide_scan();
    wctomb_s_sizes();
    printf("end: \"%s\"\n", setlocale(LC_ALL, NULL));
    return 0;
}
