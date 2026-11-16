#include <windows.h>
#include <stdio.h>
static void dump(wchar_t w)
{
    BYTE k[64];
    int r = LCMapStringEx(L"en-US", LCMAP_SORTKEY, &w, 1, (LPWSTR)k, 64, NULL, NULL, 0);
    printf("%04X", w);
    for (int i = 0; i < r; i++)
        printf(" %02X", k[i]);
    BYTE k2[64];
    int r2 = LCMapStringEx(L"en-US", LCMAP_SORTKEY | SORT_STRINGSORT, &w, 1, (LPWSTR)k2, 64, NULL, NULL, 0);
    if (r2 != r || memcmp(k, k2, r))
    {
        printf(" |");
        for (int i = 0; i < r2; i++)
            printf(" %02X", k2[i]);
    }
    printf("\n");
}
int main(void)
{
    for (int c = 1; c < 0x180; c++)
        dump((wchar_t)c);
    static const wchar_t extra[] = {0x0192, 0x02C6, 0x02DC, 0x2013, 0x2014, 0x2018, 0x2019, 0x201A, 0x201C, 0x201D, 0x201E, 0x2020, 0x2021, 0x2022, 0x2026, 0x2030, 0x2039, 0x203A, 0x20AC, 0x2122};
    for (int i = 0; i < (int)(sizeof extra / sizeof *extra); i++)
        dump(extra[i]);
    return 0;
}
