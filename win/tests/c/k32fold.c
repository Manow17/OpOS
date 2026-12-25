/* Texts in other characters: FoldString and domain names beyond ASCII;
 * characters a code page has only near ones for; and CompareString with
 * digits as numbers. */
#define _WIN32_WINNT 0x0A00
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdio.h>
#include <wchar.h>

typedef int (WINAPI *Idn)(DWORD flags, const WCHAR *name, int length, WCHAR *out, int size);
static Idn to_ascii, to_unicode;

static void units(const WCHAR *s, int n)
{
    int i;
    for (i = 0; i < n; i++)
        printf(s[i] > 0x20 && s[i] < 0x7F ? " %c" : " %x", s[i]);
}

static void fold(DWORD flags, const WCHAR *s, int length)
{
    WCHAR out[64];
    DWORD e;
    int n;
    SetLastError(77);
    n = FoldStringW(flags, s, length, out, 64);
    e = GetLastError();
    printf("fold %lx: %d", flags, n);
    if (n)
        units(out, n);
    else
        printf(" error %lu", e);
    printf("\n");
}

static void folding(void)
{
    static const DWORD flags[] = { MAP_FOLDCZONE, MAP_PRECOMPOSED, MAP_COMPOSITE, MAP_FOLDDIGITS, MAP_EXPAND_LIGATURES };
    static const WCHAR text[] = { 0x661, 0xB2, 0xFF21, 0xFF76, 0xFB01, 0xE9, L'e', 0x301, 0xC6, 0xAC01, 0xBD, 0 };
    WCHAR out[64];
    char bytes[16];
    DWORD e;
    int i, n;
    for (i = 0; i < 32; i++) {
        DWORD all = 0;
        int k;
        for (k = 0; k < 5; k++)
            all |= i >> k & 1 ? flags[k] : 0;
        fold(all, text, -1);
    }
    fold(0x1000, text, -1);
    fold(MAP_COMPOSITE, L"\x1EAD\x1E69", 2);
    fold(MAP_PRECOMPOSED, L"a\x302\x323" L"e\x327\x301" L"a\x301\x302\x1100\x1161\x11A8", 12);
    fold(MAP_FOLDDIGITS, L"", 0);
    fold(MAP_FOLDDIGITS, NULL, 3);
    SetLastError(77);
    n = FoldStringW(MAP_FOLDDIGITS, text, -1, NULL, 0);
    e = GetLastError();
    printf("needed %d, error %lu\n", n, e);
    n = FoldStringW(MAP_FOLDDIGITS, text, -1, out, 3);
    e = GetLastError();
    printf("short %d, error %lu\n", n, e);
    wcscpy(out, L"12");
    n = FoldStringW(MAP_FOLDDIGITS, out, -1, out, 64);
    e = GetLastError();
    printf("in place %d, error %lu\n", n, e);
    n = FoldStringA(MAP_COMPOSITE, "a\xE9", -1, bytes, 16);
    printf("bytes %d: %x %x\n", n, bytes[1] & 0xFF, bytes[2] & 0xFF);
    n = FoldStringA(MAP_EXPAND_LIGATURES, "a\xC6", -1, bytes, 16);
    printf("bytes %d: %s\n", n, bytes);
}

/* The nearest character of a code page, unless it is not wanted. */
static void near_enough(void)
{
    static const WCHAR text[] = { 0x100, 0x111, 0x1D5, 0x301, 0x3C0, 0x2011, 0x2026, 0x2212, 0x221E, 0x2560, 0x2665, 0xFF21, 0xFF1F, 0x1EA1, 0x4E00 };
    static const UINT pages[] = { 1252, 437, 850, 28591, 20127 };
    int i, k, flags;
    for (i = 0; i < 5; i++)
        for (flags = 0; flags <= WC_NO_BEST_FIT_CHARS; flags += WC_NO_BEST_FIT_CHARS) {
            printf("page %u, %x:", pages[i], flags);
            for (k = 0; k < 15; k++) {
                char byte = 0;
                BOOL missing = 7;
                int n = WideCharToMultiByte(pages[i], flags, text + k, 1, &byte, 1, "#", &missing);
                printf(" %d%02x%s", n, byte & 0xFF, missing ? "!" : "");
            }
            printf("\n");
        }
}

static void name(const char *what, Idn f, DWORD flags, const WCHAR *s, int length)
{
    WCHAR out[300];
    DWORD e;
    int n;
    SetLastError(77);
    n = f(flags, s, length, out, 300);
    e = GetLastError();
    printf("%s:", what);
    if (n)
        units(out, n);
    else
        printf(" error %lu", e);
    printf("\n");
}

static void names(void)
{
    static const WCHAR *const good[] = {
        L"b\xFC" L"cher.de", L"EXAMPLE.com", L"\xC9" L"COLE.FR", L"stra\xDF" L"e", L"e\x301", L"\xFF41\xFF42", L"ab\x3002" L"cd",
        L"\xD83D\xDE00", L"a\xAD\xE9", L"\x3B1\x3C3\x3C2", L"\x5D0\x5D1", L"\x65E5\x672C\x8A9E", L"xn--a", L"a.b.", L"-a.b", L"a b", L"\xE9-",
    };
    static const WCHAR *const bad[] = { L"", L".", L".a", L"a..b", L"a\x1", L"\xAD", L"\xD800" L"a", L"xn--\xE9" };
    static const WCHAR *const coded[] = {
        L"xn--bcher-kva.DE", L"XN--BCHER-KVA", L"Plain", L"xn--e28h", L"a.", L"xn--", L"xn--a", L"xn--abc-", L"b\xFC" L"cher", L"a..b", L"",
    };
    WCHAR out[8], longest[70];
    DWORD e;
    int i, n;
    for (i = 0; i < (int)(sizeof good / sizeof *good); i++)
        name("to ascii", to_ascii, 0, good[i], -1);
    for (i = 0; i < (int)(sizeof bad / sizeof *bad); i++)
        name("bad", to_ascii, 0, bad[i], -1);
    for (i = 0; i < (int)(sizeof coded / sizeof *coded); i++)
        name("to unicode", to_unicode, 0, coded[i], -1);
    name("strict", to_ascii, IDN_USE_STD3_ASCII_RULES, L"a_b", -1);
    name("strict", to_ascii, IDN_USE_STD3_ASCII_RULES, L"-a", -1);
    name("without a NUL", to_ascii, 0, L"M\xFCnchen", 7);
    name("null", to_ascii, 0, NULL, 3);
    name("no length", to_ascii, 0, L"abc", 0);
    wmemset(longest, L'a', 64);
    longest[64] = 0;
    name("64 letters", to_ascii, 0, longest, 64);
    name("63 letters", to_ascii, 0, longest, 63);
    n = to_ascii(0, L"\x65E5\x672C\x8A9E", -1, NULL, 0);
    printf("needed %d\n", n);
    n = to_ascii(0, L"\x65E5\x672C\x8A9E", -1, out, 8);
    e = GetLastError();
    printf("short %d, error %lu\n", n, e);
}

static void numbers(void)
{
    static const WCHAR *const texts[] = { L"a2", L"a10", L"a02", L"a", L"a1b", L"a1", L"a010", L"b1", L"a-2", L"a-10", L"0", L"00" };
    const int count = sizeof texts / sizeof *texts;
    int i, k;
    for (i = 0; i < count; i++) {
        printf("%-5ls", texts[i]);
        for (k = 0; k < count; k++)
            printf(" %d", CompareStringW(0x409, SORT_DIGITSASNUMBERS, texts[i], -1, texts[k], -1));
        printf("\n");
    }
    printf("without case %d\n", CompareStringW(0x409, SORT_DIGITSASNUMBERS | NORM_IGNORECASE, L"A2", -1, L"a10", -1));
}

int main(void)
{
    HMODULE kernel = GetModuleHandleA("kernel32.dll");
    to_ascii = (Idn)(void *)GetProcAddress(kernel, "IdnToAscii");
    to_unicode = (Idn)(void *)GetProcAddress(kernel, "IdnToUnicode");
    folding();
    near_enough();
    names();
    numbers();
    return 0;
}
