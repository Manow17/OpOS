/* The _s string and memory functions of the C runtimes (copy, append, cut
   with _TRUNCATE, case, fill, tokens, memcpy_s, memmove_s) and the texts of
   errno (strerror_s, _strerror_s, their wide forms): results, errno, how
   often the invalid-parameter handler runs, and what is left in the buffer
   after an error. */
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

static void __cdecl handler(const wchar_t *e, const wchar_t *f, const wchar_t *file, unsigned line, uintptr_t r)
{
    (void)e, (void)f, (void)file, (void)line, (void)r;
    handled++;
}

/* The buffer: the text, its end, then 'x'. */
static void begin(const char *text)
{
    int i;
    memset(buf, 'x', sizeof buf);
    for (i = 0; i < 64; i++)
        wide[i] = 'x';
    memcpy(buf, text, strlen(text) + 1);
    for (i = 0; text[i]; i++)
        wide[i] = text[i];
    wide[i] = 0;
    errno = 0;
    handled = 0;
}

static void show(const char *what, int result, int n)
{
    int e = errno, i;
    printf("%s: %d errno %d handler %d [", what, result, e, handled);
    for (i = 0; i < n; i++)
        putchar(buf[i] ? buf[i] : '.');
    printf("]\n");
}

static void show_wide(const char *what, int result, int n)
{
    int i;
    for (i = 0; i < n; i++)
        buf[i] = (char)wide[i];
    show(what, result, n);
}

/* Runs a call on a fresh buffer. */
#define NARROW(text, call) (begin(text), show(#call, (int)(call), 14))
#define WIDE(text, call) (begin(text), show_wide(#call, (int)(call), 14))

static void copies(void)
{
    NARROW("abc", strcpy_s(buf, 10, "hello"));
    NARROW("abc", strcpy_s(buf, 6, "hello"));
    NARROW("abc", strcpy_s(buf, 5, "hello"));
    NARROW("abc", strcpy_s(buf, 5, nothing));
    NARROW("abc", strcpy_s(buf, 0, "hello"));
    NARROW("abc", strcpy_s(nothing, 5, "hello"));
    NARROW("abc", strcat_s(buf, 9, "hello"));
    NARROW("abc", strcat_s(buf, 8, "hello"));
    NARROW("abcdefghij", strcat_s(buf, 5, "hello"));
    NARROW("abc", strcat_s(buf, 8, nothing));
    NARROW("abc", strncpy_s(buf, 10, "hello", 3));
    NARROW("abc", strncpy_s(buf, 10, "hello", 9));
    NARROW("abc", strncpy_s(buf, 3, "hello", 3));
    NARROW("abc", strncpy_s(buf, 3, "hello", _TRUNCATE));
    NARROW("abc", strncpy_s(buf, 6, "hello", _TRUNCATE));
    NARROW("abc", strncpy_s(buf, 10, nothing, 0));
    NARROW("abc", strncpy_s(buf, 10, nothing, 2));
    NARROW("abc", strncpy_s(nothing, 0, nothing, 0));
    NARROW("abc", strncpy_s(nothing, 0, "a", 1));
    NARROW("abc", strncat_s(buf, 10, "hello", 2));
    NARROW("abc", strncat_s(buf, 5, "hello", 2));
    NARROW("abc", strncat_s(buf, 5, "hello", _TRUNCATE));
    NARROW("abc", strncat_s(buf, 4, "hello", _TRUNCATE));
    NARROW("abcdef", strncat_s(buf, 3, "hello", _TRUNCATE));
    NARROW("abc", strncat_s(buf, 10, nothing, 0));
    NARROW("abc", strncat_s(buf, 10, nothing, 2));
    WIDE("abc", wcscpy_s(wide, 6, L"hello"));
    WIDE("abc", wcscpy_s(wide, 5, L"hello"));
    WIDE("abc", wcscat_s(wide, 9, L"hello"));
    WIDE("abc", wcscat_s(wide, 8, L"hello"));
    WIDE("abc", wcsncpy_s(wide, 4, L"hello", _TRUNCATE));
    WIDE("abc", wcsncpy_s(wide, 4, L"hello", 2));
    WIDE("abc", wcsncat_s(wide, 6, L"hello", _TRUNCATE));
    WIDE("abc", wcsncat_s(wide, 6, L"hello", 3));
}

static void changes(void)
{
    NARROW("aBcD", _strlwr_s(buf, 5));
    NARROW("aBcD", _strlwr_s(buf, 4));
    NARROW("aBcD", _strupr_s(buf, 10));
    NARROW("aBcD", _strupr_s(nothing, 3));
    WIDE("aBcD", _wcslwr_s(wide, 5));
    WIDE("aBcD", _wcsupr_s(wide, 4));
    NARROW("abcd", _strset_s(buf, 10, 'z'));
    NARROW("abcd", _strset_s(buf, 4, 'z'));
    NARROW("abcd", _strnset_s(buf, 10, 'z', 2));
    NARROW("abcd", _strnset_s(buf, 10, 'z', 7));
    NARROW("abcd", _strnset_s(buf, 3, 'z', 2));
    NARROW("abcd", _strnset_s(buf, 3, 'z', 0));
    WIDE("abcd", _wcsnset_s(wide, 10, L'z', 2));
    WIDE("abcd", _wcsset_s(wide, 4, L'z'));
}

static void tokens(void)
{
    char *rest = NULL, *t;
    wchar_t *wrest = NULL, *w;
    begin("--a-b,,c");
    for (t = strtok_s(buf, "-,", &rest); t; t = strtok_s(NULL, "-,", &rest))
        printf("token %s\n", t);
    begin("--a-b,,c");
    for (w = wcstok_s(wide, L"-,", &wrest); w; w = wcstok_s(NULL, L"-,", &wrest))
        printf("wide token %ls\n", w);
    rest = NULL;
    NARROW("abc", strtok_s(NULL, "-", &rest) != NULL);
    NARROW("abc", strtok_s(buf, nothing, &rest) != NULL);
    NARROW("abc", strtok_s(buf, "-", (char **)nothing) != NULL);
}

static void blocks(void)
{
    NARROW("abcdefgh", memcpy_s(buf, 4, "1234", 4));
    NARROW("abcdefgh", memcpy_s(buf, 3, "1234", 4));
    NARROW("abcdefgh", memcpy_s(buf, 3, nothing, 2));
    NARROW("abcdefgh", memcpy_s(nothing, 3, "1234", 2));
    NARROW("abcdefgh", memcpy_s(nothing, 0, nothing, 0));
    NARROW("abcdefgh", memmove_s(buf + 1, 5, buf, 5));
    NARROW("abcdefgh", memmove_s(buf, 3, "1234", 4));
    NARROW("abcdefgh", memmove_s(buf, 3, nothing, 2));
    NARROW("abcdefgh", _memccpy(buf, "12345", '3', 5) == buf + 3);
    NARROW("abcdefgh", _memccpy(buf, "12345", '9', 4) == NULL);
}

static void errors(void)
{
    begin("");
    show("strerror_s", strerror_s(buf, 40, ENOENT), 30);
    NARROW("abc", strerror_s(buf, 5, ENOENT));
    NARROW("abc", strerror_s(buf, 1, ENOENT));
    NARROW("abc", strerror_s(buf, 0, ENOENT));
    NARROW("abc", strerror_s(nothing, 5, ENOENT));
    begin("");
    show("strerror_s of 999", strerror_s(buf, 40, 999), 16);
    begin("");
    errno = EACCES;
    show("_strerror_s", _strerror_s(buf, 40, "it"), 26);
    begin("");
    errno = EACCES;
    show("_strerror_s, cut", _strerror_s(buf, 10, "it"), 12);
    begin("");
    errno = EACCES;
    show("_strerror_s without a text", _strerror_s(buf, 40, NULL), 20);
    begin("");
    show_wide("_wcserror_s", _wcserror_s(wide, 40, EACCES), 20);
    errno = ENOENT;
    printf("%s", _strerror("here"));
    printf("%ls\n", _wcserror(EACCES));
}

int main(void)
{
    _set_invalid_parameter_handler(handler);
    copies();
    changes();
    tokens();
    blocks();
    errors();
    return 0;
}
