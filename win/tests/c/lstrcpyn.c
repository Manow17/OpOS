/* lstrcpyn (W and A) reads no more than n - 1 characters of its source:
   a source with no terminator that ends where an unreadable page starts
   is copied as far as n allows. When the copy would read into that page,
   Windows catches the access violation: lstrcpyn returns NULL, with what
   it copied left unterminated (also for a wide source at an odd
   address, whose last unit is half on that page). Also the ordinary
   cases: a short source, one cut to n - 1 characters, n of 1 and of
   0. */
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

static void show_w(const char *what, const WCHAR *r, const WCHAR *d, int n)
{
    printf("%-40s %s '", what, r == d ? "d" : r ? "other" : "NULL");
    for (int i = 0; i < n; i++)
        putchar(d[i] == 0 ? '0' : d[i] < 128 ? (int)d[i] : '?');
    printf("'\n");
}

static void show_a(const char *what, const char *r, const char *d, int n)
{
    printf("%-40s %s '", what, r == d ? "d" : r ? "other" : "NULL");
    for (int i = 0; i < n; i++)
        putchar(d[i] == 0 ? '0' : d[i]);
    printf("'\n");
}

int main(void)
{
    SYSTEM_INFO si;
    GetSystemInfo(&si);
    char *p = (char *)VirtualAlloc(NULL, 2 * si.dwPageSize, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
    DWORD old;
    VirtualProtect(p + si.dwPageSize, si.dwPageSize, PAGE_NOACCESS, &old);
    char *end = p + si.dwPageSize;
    WCHAR d[8];
    char da[8];
    WCHAR *r;
    char *ra;

    /* Four wide characters right before the unreadable page. */
    WCHAR *s4 = (WCHAR *)end - 4;
    for (int i = 0; i < 4; i++)
        s4[i] = (WCHAR)('a' + i);
    for (int n = 1; n <= 6; n++) {
        char what[64];
        wmemset(d, L'#', 8);
        r = lstrcpynW(d, s4, n);
        sprintf(what, "W, 4 readable, n %d:", n);
        show_w(what, r, d, 8);
    }
    WCHAR *s5 = (WCHAR *)end - 5;
    for (int i = 0; i < 5; i++)
        s5[i] = (WCHAR)('a' + i);
    wmemset(d, L'#', 8);
    r = lstrcpynW(d, s5, 5);
    show_w("W, 5 readable, n 5:", r, d, 8);
    wmemset(d, L'#', 8);
    r = lstrcpynW(d, s5, 6);
    show_w("W, 5 readable, n 6:", r, d, 8);

    /* A wide source at an odd address: its last unit has one byte before
       the unreadable page and one in it. */
    WCHAR *odd = (WCHAR *)(end - 7);
    memcpy(end - 7, "a\0b\0c\0d", 7);
    for (int n = 3; n <= 5; n++) {
        char what[64];
        wmemset(d, L'#', 8);
        r = lstrcpynW(d, odd, n);
        sprintf(what, "W, odd, 3.5 readable, n %d:", n);
        show_w(what, r, d, 8);
    }
    wmemset(d, L'#', 8);
    r = lstrcpynW(d, (WCHAR *)(end - 1), 2);
    show_w("W, odd, 0.5 readable, n 2:", r, d, 8);

    char *a4 = end - 4;
    memcpy(a4, "wxyz", 4);
    for (int n = 3; n <= 6; n++) {
        char what[64];
        memset(da, '#', 8);
        ra = lstrcpynA(da, a4, n);
        sprintf(what, "A, 4 readable, n %d:", n);
        show_a(what, ra, da, 8);
    }

    /* Terminated sources. */
    wmemset(d, L'#', 8);
    r = lstrcpynW(d, L"hi", 8);
    show_w("W, \"hi\", n 8:", r, d, 8);
    wmemset(d, L'#', 8);
    r = lstrcpynW(d, L"abcdefgh", 4);
    show_w("W, \"abcdefgh\", n 4:", r, d, 8);
    wmemset(d, L'#', 8);
    r = lstrcpynW(d, L"abc", 1);
    show_w("W, \"abc\", n 1:", r, d, 8);
    wmemset(d, L'#', 8);
    r = lstrcpynW(d, L"abc", 0);
    show_w("W, \"abc\", n 0:", r, d, 8);
    memset(da, '#', 8);
    ra = lstrcpynA(da, "abcdefgh", 5);
    show_a("A, \"abcdefgh\", n 5:", ra, da, 8);
    return 0;
}
