/* The Str functions of shlwapi: searches, comparisons, numbers, sizes and
   times, copies into small buffers. Separators of the user's number format
   are printed as points. */
// libs: shlwapi user32
#include <windows.h>
#include <shlwapi.h>
#include <stdio.h>
#include <string.h>

static int at(const wchar_t *text, const wchar_t *found)
{
    return found ? (int)(found - text) : -1;
}

static void searches(void)
{
    static const wchar_t *const WHAT[] = {L"CA", L"ca", L"", L"b", L"x"};
    static const wchar_t S[] = L"abcabcAB";
    int i, n;
    for (i = 0; i < 5; i++) {
        const wchar_t *w = WHAT[i];
        printf("[%ls]: %d %d last %d,", w, at(S, StrStrW(S, w)), at(S, StrStrIW(S, w)), at(S, StrRStrIW(S, NULL, w)));
        for (n = 0; n < 9; n++)
            printf(" %d/%d/%d", at(S, StrRStrIW(S, S + n, w)), at(S, StrStrNW(S, w, n)), at(S, StrStrNIW(S, w, n)));
        printf(" sets %d %d %d %d\n", at(S, StrPBrkW(S, w)), StrSpnW(S, w), StrCSpnW(S, w), StrCSpnIW(S, w));
    }
    for (i = 0; i < 3; i++) {
        wchar_t c = L"bBx"[i];
        printf("%lc: %d %d last %d %d", c, at(S, StrChrW(S, c)), at(S, StrChrIW(S, c)), at(S, StrRChrW(S, NULL, c)), at(S, StrRChrIW(S, NULL, c)));
        for (n = 0; n < 9; n++)
            printf(" %d/%d/%d/%d", at(S, StrRChrW(S, S + n, c)), at(S, StrRChrIW(S, S + n, c)), at(S, StrChrNW(S, c, n)), at(S, StrChrNIW(S, c, n)));
        printf("\n");
    }
    printf("the NUL: %d, null: %d %d\n", at(S, StrChrW(S, 0)), StrStrIW(NULL, L"a") == NULL, StrStrIW(S, NULL) == NULL);
    printf("ANSI: %d %d %d %d\n", (int)(StrStrIA("abcABC", "CA") - (char *)"abcABC") >= 0, StrChrA("a\xC4", 0xE4) == NULL, StrChrIA("a\xC4", 0xE4) != NULL, StrCSpnA("abc", "c"));
}

static void comparisons(void)
{
    static const wchar_t *const PAIRS[][2] = {{L"a", L"a"}, {L"a", L"b"}, {L"a", L"A"}, {L"a", L"aa"}, {L"", L"a"}, {L"a", L"_"}, {L"a2", L"a10"}, {L"a02", L"a2"}, {L"A2", L"a10"}, {L"a.b", L"a1"}, {L"\xE4", L"z"}, {L"abc", L"ABD"}, {L"a02b", L"a2a"}, {L"a-2", L"a10"}, {L"1000000000000000000", L"999999999999999999"}, {L"10000000000000000000", L"9999999999999999999"}};
    int i;
    for (i = 0; i < 16; i++) {
        const wchar_t *a = PAIRS[i][0], *b = PAIRS[i][1];
        printf("%d: %d %d logical %d plain %d %d first %d %d %d %d equal %d %d\n", i, StrCmpW(a, b), StrCmpIW(a, b), StrCmpLogicalW(a, b), StrCmpCW(a, b), StrCmpICW(a, b),
               StrCmpNW(a, b, 1), StrCmpNIW(a, b, 2), StrCmpNCW(a, b, 2), StrCmpNICW(a, b, 2), StrIsIntlEqualW(TRUE, a, b, 2), StrIsIntlEqualW(FALSE, a, b, 2));
    }
    printf("characters: %d %d %d %d\n", ChrCmpIW('a', 'A'), ChrCmpIW('a', 'b'), ChrCmpIA('b', 'a'), ChrCmpIA(0xE4, 0xC4));
    printf("ANSI: %d %d %d\n", StrCmpNA("ab", "ac", 1), StrCmpNIA("ab", "AC", 2), StrCmpNICA("ab", "AB", 2));
}

static void numbers(void)
{
    static const wchar_t *const TEXTS[] = {L"", L"12", L"-12", L"+12", L" 12", L"\t12", L"\n12", L"\r12", L"12a", L"0x1F", L"0X1f", L"-0x10", L"0x", L"0xg", L"x", L"99999999999", L"4294967295", L"- 1", L"--1", L"0xffffffffff", L"012", L" -5"};
    int i, n;
    for (i = 0; i < 22; i++) {
        const wchar_t *s = TEXTS[i];
        int plain = 77, hex = 77, a, b, c;
        LONGLONG large = 77;
        a = StrToIntExW(s, STIF_DEFAULT, &plain);
        b = StrToIntExW(s, STIF_SUPPORT_HEX, &hex);
        c = StrToInt64ExW(s, STIF_SUPPORT_HEX, &large);
        printf("%d: %d, %d %d, %d %d, %d %lld\n", i, StrToIntW(s), a, plain, b, hex, c, large);
    }
    n = 7;
    i = StrToIntExA("0x7f", STIF_SUPPORT_HEX, &n);
    printf("ANSI: %d %d %d\n", StrToIntA("-34x"), i, n);
}

static void points(wchar_t *s)
{
    for (; *s; s++)
        if (*s == ',' || *s == '\'' || *s == 0xA0 || *s == 0x202F || *s == 0x2019)
            *s = '.';
}

static void sizes(void)
{
    static const LONGLONG SIZES[] = {0, 1, 532, 999, 1023, 1024, 1025, 1240, 1536, 10239, 10240, 102399, 102400, 1023999, 1024000, 1048575, 1048576, 2400016, 2400000000, 1LL << 40, 1LL << 50, 1LL << 60, 1LL << 62};
    static const DWORD TIMES[] = {0, 499, 500, 1500, 34000, 74000, 3600000, 36000000, 122461000};
    wchar_t a[64], b[64];
    int i, d;
    for (i = 0; i < 23; i++) {
        StrFormatByteSizeW(SIZES[i], a, 64);
        StrFormatKBSizeW(SIZES[i], b, 64);
        points(a);
        points(b);
        printf("[%ls] [%ls]\n", a, b);
    }
    for (i = 0; i < 9; i++) {
        lstrcpyW(a, L"kept");
        StrFormatByteSizeW(1536, a, i);
        points(a);
        printf("[%ls] ", a);
    }
    printf("\n");
    for (i = 0; i < 9; i++) {
        for (d = 0; d < 6; d++) {
            int n = StrFromTimeIntervalW(a, 64, TIMES[i], d);
            printf("%d[%ls] ", n, a);
        }
        printf("\n");
    }
}

static void copies(void)
{
    static const wchar_t *const TRIMS[][2] = {{L"  a b ", L" "}, {L"xx", L"x"}, {L"", L"x"}, {L"a", L""}, {L"_a_b", L"_a"}};
    wchar_t a[20], b[20], c[20], d[20], *copy;
    int i, r;
    for (i = 0; i < 9; i++) {
        lstrcpyW(a, L"xyzzy");
        StrCpyNW(a, L"abc", i);
        lstrcpyW(b, L"xy");
        StrNCatW(b, L"abc", i);
        lstrcpyW(c, L"xy");
        StrCatBuffW(c, L"abc", i);
        lstrcpyW(d, L"xy");
        r = i > 2 ? (int)StrCatChainW(d, i, 2, L"abc") : 0;
        printf("%d: [%ls] [%ls] [%ls] %d [%ls]\n", i, a, b, c, r, d);
    }
    for (i = 0; i < 5; i++) {
        lstrcpyW(a, TRIMS[i][0]);
        r = StrTrimW(a, TRIMS[i][1]);
        printf("trim: %d [%ls]\n", r, a);
    }
    copy = StrDupW(L"copy");
    printf("copy: [%ls], of null: %d\n", copy, StrDupW(NULL) == NULL);
    LocalFree(copy);
}

int main(void)
{
    searches();
    comparisons();
    numbers();
    sizes();
    copies();
    return 0;
}
