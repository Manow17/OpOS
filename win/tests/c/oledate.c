/* Automation's dates: from and to SYSTEMTIME, DOS's date and time, texts.
 */
// libs: oleaut32
#include <windows.h>
#include <oleauto.h>
#include <stdio.h>

#define COUNT(a) ((int)(sizeof(a) / sizeof *(a)))

int main(void)
{
    /* Year, month, day, hour, minute, second, milliseconds. */
    static const WORD TIMES[][7] = {
        {1899, 12, 30, 0, 0, 0, 0}, {1899, 12, 29, 6, 0, 0, 0}, {2000, 1, 1, 18, 0, 0, 0}, {2024, 2, 29, 23, 59, 59, 999}, {2024, 2, 30, 10, 0, 0, 0},
        {2024, 3, 0, 0, 0, 0, 0},   {100, 1, 1, 0, 0, 0, 0},    {9999, 12, 31, 0, 0, 0, 0}, {0, 1, 1, 0, 0, 0, 0},      {29, 1, 1, 0, 0, 0, 0},
        {99, 1, 1, 0, 0, 0, 0},     {10000, 1, 1, 0, 0, 0, 0},  {2024, 13, 1, 0, 0, 0, 0}, {2024, 1, 32, 0, 0, 0, 0},   {2024, 1, 1, 24, 0, 0, 0},
        {2024, 1, 1, 0, 0, 60, 0}};
    static const double DATES[] = {0,        -0.25,    -1.75,  2958465.999999, 2958466,      -657434, -657435, -657434.999,
                                   0.000005, 0.000006, 0.9999999, 36526.75,    45000.999999, 1,       366,     60};
    int i, ok;
    double d;
    WORD date = 0, time = 0;

    for (i = 0; i < COUNT(TIMES); i++) {
        const WORD *t = TIMES[i];
        SYSTEMTIME s;
        memset(&s, 0, sizeof s);
        s.wYear = t[0], s.wMonth = t[1], s.wDay = t[2], s.wHour = t[3], s.wMinute = t[4], s.wSecond = t[5], s.wMilliseconds = t[6];
        d = -1;
        ok = SystemTimeToVariantTime(&s, &d);
        printf("%u-%u-%u %u:%u:%u: %d", t[0], t[1], t[2], t[3], t[4], t[5], ok);
        if (ok) {
            printf(" %.12g", d);
        }
        printf("\n");
    }
    for (i = 0; i < COUNT(DATES); i++) {
        SYSTEMTIME s;
        BSTR text = NULL;
        HRESULT h;
        memset(&s, 0, sizeof s);
        ok = VariantTimeToSystemTime(DATES[i], &s);
        h = VarBstrFromDate(DATES[i], 0x409, 0, &text);
        printf("%.12g: %d %u-%u-%u, weekday %u, %u:%u:%u.%u, %lx [%ls]\n", DATES[i], ok, s.wYear, s.wMonth, s.wDay, s.wDayOfWeek, s.wHour, s.wMinute,
               s.wSecond, s.wMilliseconds, h, text ? text : L"");
        SysFreeString(text);
    }
    for (i = 1; i < 3; i++) {
        BSTR text = NULL;
        HRESULT h = VarBstrFromDate(1.5, 0x409, i, &text);
        printf("flag %d: %lx [%ls]\n", i, h, text);
        SysFreeString(text);
    }
    d = 0;
    ok = DosDateTimeToVariantTime(0x5821, 0x6000, &d);
    printf("DOS: %d %.12g\n", ok, d);
    ok = DosDateTimeToVariantTime(0, 0, &d);
    printf("DOS, all zero: %d %.12g\n", ok, d);
    printf("DOS, all ones: %d\n", DosDateTimeToVariantTime(0xFFFF, 0xFFFF, &d));
    ok = VariantTimeToDosDateTime(45000.5, &date, &time);
    printf("to DOS: %d %x %x\n", ok, date, time);
    printf("before DOS: %d\n", VariantTimeToDosDateTime(1, &date, &time));
    return 0;
}
