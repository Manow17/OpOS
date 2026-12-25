/* <mbstring.h> in a single-byte code page: the searches, comparisons and
   copies, their answers to null pointers, _mbstok, the case functions in
   the code pages 1252 and 437 and in none, and _setmbcp and _getmbcp.
   (In 437 Windows makes "?" of a letter whose other case the code page
   does not have; OpOS keeps the letter, so none is used here.) */
#include <errno.h>
#include <limits.h>
#include <locale.h>
#include <mbctype.h>
#include <mbstring.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef const unsigned char *S;

#if defined(_MSC_VER) || defined(_UCRT)
static void __cdecl ignore(const wchar_t *a, const wchar_t *b, const wchar_t *c, unsigned d, uintptr_t e)
{
    (void)a, (void)b, (void)c, (void)d, (void)e;
}
#endif

static int sign(int r)
{
    return r == INT_MAX ? 9 : (r > 0) - (r < 0);
}

/* Where `p` is in `s`; -1 for a null pointer. */
static int at(const unsigned char *s, const unsigned char *p)
{
    return p ? (int)(p - s) : -1;
}

static void searches(void)
{
    static const unsigned char s[] = "hello world";
    int e;
    printf("_mbschr: %d %d %d\n", at(s, _mbschr(s, 'o')), at(s, _mbschr(s, 0)), at(s, _mbschr(s, 'z')));
    printf("_mbsrchr: %d %d %d\n", at(s, _mbsrchr(s, 'o')), at(s, _mbsrchr(s, 0)), at(s, _mbsrchr(s, 'z')));
    printf("_mbspbrk: %d %d %d\n", at(s, _mbspbrk(s, (S) "wo")), at(s, _mbspbrk(s, (S) "z")), at(s, _mbspbrk(s, (S) "")));
    printf("_mbsstr: %d %d %d\n", at(s, _mbsstr(s, (S) "lo")), at(s, _mbsstr(s, (S) "")), at(s, _mbsstr(s, (S) "low")));
    printf("_mbsspn %d, _mbscspn %d\n", (int)_mbsspn(s, (S) "hel"), (int)_mbscspn(s, (S) " "));
    printf("_mbslen: %d %d\n", (int)_mbslen(s), (int)_mbslen((S) "\xe9\x81\x40"));
    printf("_mbsinc %d, _mbsdec %d %d\n", at(s, _mbsinc(s)), at(s, _mbsdec(s, s + 3)), at(s, _mbsdec(s, s)));
    printf("_mbsnextc %u, _mbclen %d %d\n", _mbsnextc((S) "\xe9x"), (int)_mbclen((S) "\xe9x"), (int)_mbclen((S) ""));
    errno = 0;
    e = _mbschr(NULL, 'a') != NULL;
    printf("null: %d errno %d", e, errno);
    errno = 0;
    e = _mbsrchr(NULL, 'a') != NULL;
    printf(", %d errno %d", e, errno);
    errno = 0;
    e = _mbsinc(NULL) != NULL;
    printf(", %d errno %d\n", e, errno);
}

static void compare(const char *a, const char *b)
{
    int plain, no_case, first, first_bytes, first_no_case, e;
    errno = 0;
    plain = _mbscmp((S)a, (S)b);
    no_case = _mbsicmp((S)a, (S)b);
    first_no_case = _mbsnbicmp((S)a, (S)b, 2);
    e = errno;
    printf("%s, %s: %d %d %d errno %d", a ? a : "null", b ? b : "null", sign(plain), sign(no_case), sign(first_no_case), e);
    if (a && b) {
        first = _mbsncmp((S)a, (S)b, 2);
        first_bytes = _mbsnbcmp((S)a, (S)b, 2);
        printf(", first two: %d %d", sign(first), sign(first_bytes));
    }
    printf("\n");
}

static void copies(void)
{
    unsigned char d[8];
    int r, i;
    memset(d, 'x', sizeof d);
    r = _mbsnbcpy(d, (S) "abc", 6) == d;
    printf("_mbsnbcpy: %d", r);
    for (i = 0; i < 8; i++)
        printf(" %d", d[i]);
    r = _mbsncpy(d, (S) "zyxw", 2) == d;
    printf("\n_mbsncpy: %d %.3s\n", r, (char *)d);
    errno = 0;
    r = _mbsnbcpy(d, NULL, 1) == NULL;
    printf("null: %d errno %d\n", r, errno);
    errno = 0;
    r = _mbsnbcpy(NULL, (S) "a", 0) == NULL;
    printf("nothing to null: %d errno %d\n", r, errno);
}

static void tokens(void)
{
    unsigned char text[] = ",a,,bc,";
    unsigned char *t = _mbstok(text, (S) ",");
    printf("_mbstok:");
    while (t) {
        printf(" [%s]", (char *)t);
        t = _mbstok(NULL, (S) ",");
    }
    printf("\n");
}

static void cases(const char *what, int code_page)
{
    static const unsigned char letters[] = {'a', 'Z', '_', 0xE4, 0xC4, 0x9A, 0x81, 0x90};
    unsigned char text[] = "aB\xe4\xc4";
    int i, r = _setmbcp(code_page);
    printf("%s: %d, _getmbcp %d, lead bytes %d%d:", what, r, _getmbcp(), _ismbblead(0x81) != 0, _ismbblead('a') != 0);
    for (i = 0; i < 8; i++)
        printf(" %02x/%02x", _mbctoupper(letters[i]), _mbctolower(letters[i]));
    _mbslwr(text);
    printf(" _mbslwr %02x%02x%02x%02x", text[0], text[1], text[2], text[3]);
    _mbsupr(text);
    printf(" _mbsupr %02x%02x%02x%02x\n", text[0], text[1], text[2], text[3]);
}

int main(void)
{
    int r;
#if defined(_MSC_VER) || defined(_UCRT)
    _set_invalid_parameter_handler(ignore);
#endif
    searches();
    compare("abc", "abd");
    compare("abc", "ABC");
    compare("b", "a");
    compare("\xe9", "a");
    compare(NULL, "a");
    compare("a", NULL);
    copies();
    tokens();
    cases("1252", 1252);
    cases("437", 437);
    cases("none", _MB_CP_SBCS);
    cases("the locale's", _MB_CP_LOCALE);
    printf("two bytes: %x %x\n", _mbctoupper(0x1E9), _mbctolower(0x1C9));
    errno = 0;
    r = _setmbcp(9999);
    printf("no such code page: %d errno %d\n", r, errno);
    return 0;
}
