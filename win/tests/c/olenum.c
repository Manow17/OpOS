/* The VarXFromY functions: numbers as texts, texts as numbers, rounding,
 * ends of the types, in American English whatever the user has set.
 */
// libs: oleaut32
#include <windows.h>
#include <oleauto.h>
#include <stdio.h>

#define US 0x409
#define COUNT(a) ((int)(sizeof(a) / sizeof *(a)))

static void written(void)
{
    static const double DOUBLES[] = {1e14, 123456789012345678.0, 999999999999999.5, 0.00001234, 0.0001, 0.000099999, 1e-15, 1.23e-10, 1e-7,
                                     12345678901234.56, 0.1 + 0.2, 100, -1e-300, 1.7976931348623157e308, 1e100, 99999999999999.95, 1.5e15,
                                     3.14159265358979312, 0.000012345678901234567, 0.0000012, -0.0, 263316267382430.5};
    static const float FLOATS[] = {0.1f, 1234567.0f, 12345678.0f, 1e7f, 0.0001f, 1e-10f, 3.14159274f, 16777216.0f, 9999999.0f, 0.00012345678f, 484309.25f};
    static const LONGLONG CURRENCIES[] = {0, 1, 10, 12340000, -12345, -5, 9223372036854775807LL};
    BSTR s;
    int i;

    for (i = 0; i < COUNT(DOUBLES); i++) {
        VarBstrFromR8(DOUBLES[i], US, 0, &s);
        printf("[%ls] ", s);
        SysFreeString(s);
    }
    printf("\nfloats: ");
    for (i = 0; i < COUNT(FLOATS); i++) {
        VarBstrFromR4(FLOATS[i], US, 0, &s);
        printf("[%ls] ", s);
        SysFreeString(s);
    }
    printf("\ncurrencies: ");
    for (i = 0; i < COUNT(CURRENCIES); i++) {
        CY c;
        c.int64 = CURRENCIES[i];
        VarBstrFromCy(c, US, 0, &s);
        printf("[%ls] ", s);
        SysFreeString(s);
    }
    VarBstrFromBool(5, US, 0, &s);
    printf("\nbool: [%ls]\n", s);
    SysFreeString(s);
}

static void integers(void)
{
    static const wchar_t *const TEXTS[] = {L"&H7F", L"&HFF", L"&HFF80", L"&H8000", L"&HFFFF", L"&H10000", L"&HFFFFFF80", L"&HFFFFFFFF", L"&H80000000",
                                           L"0.5", L"1.5", L"-1.5", L"127.4999999999999999999999999", L"127.5", L"32767.5", L"2147483647.5",
                                           L"-2147483648.5", L"4294967296", L"0e400", L"1.2.3", L""};
    int i;

    for (i = 0; i < COUNT(TEXTS); i++) {
        CHAR a = 0;
        BYTE b = 0;
        SHORT c = 0;
        USHORT d = 0;
        LONG e = 0;
        ULONG f = 0;
        HRESULT h[6];
        h[0] = VarI1FromStr(TEXTS[i], US, 0, &a);
        h[1] = VarUI1FromStr(TEXTS[i], US, 0, &b);
        h[2] = VarI2FromStr(TEXTS[i], US, 0, &c);
        h[3] = VarUI2FromStr(TEXTS[i], US, 0, &d);
        h[4] = VarI4FromStr(TEXTS[i], US, 0, &e);
        h[5] = VarUI4FromStr(TEXTS[i], US, 0, &f);
        printf("%ls: %lx %d, %lx %u, %lx %d, %lx %u, %lx %ld, %lx %lu\n", TEXTS[i], h[0], (signed char)a, h[1], b, h[2], c, h[3], d, h[4], e, h[5], f);
    }
}

static void doubles(void)
{
    static const wchar_t *const TEXTS[] = {L"$1,234.50", L"- 5", L"5 -", L"1e+", L",5", L"+-5", L"&H", L"&h1g", L"&10", L"&O8", L"1_000", L"--5", L"1 e3",
                                           L"$", L".", L"1E+2", L"1D-2", L"5$$", L"1e+3 ", L"4.35", L"123456789012345678901234567890"};
    int i;
    double d;

    for (i = 0; i < COUNT(TEXTS); i++) {
        HRESULT h;
        d = -7;
        h = VarR8FromStr(TEXTS[i], US, 0, &d);
        printf("%ls: %lx %.15g\n", TEXTS[i], h, d);
    }
}

int main(void)
{
    static const double TO_CURRENCY[] = {1.00005, 1.00015, 0.00015, 0.03125, 1.09375, -0.00005, 922337203685478.0};
    static const LONGLONG HALVES[] = {5000, 15000, 25000, -5000, -15000, 5001, -5001};
    HRESULT h;
    LONG n;
    float f;
    double d;
    CY c;
    int i;

    written();
    integers();
    doubles();
    for (i = 0; i < COUNT(TO_CURRENCY); i++) {
        c.int64 = 0;
        h = VarCyFromR8(TO_CURRENCY[i], &c);
        printf("%lx %ld  ", h, (long)c.int64);
    }
    printf("\nhalves: ");
    for (i = 0; i < COUNT(HALVES); i++) {
        c.int64 = HALVES[i];
        VarI4FromCy(c, &n);
        printf("%ld ", n);
    }
    n = 0;
    h = VarI4FromR8(2147483647.5, &n);
    printf("\nends: %lx %ld, ", h, n);
    h = VarI4FromR8(-2147483648.5, &n);
    printf("%lx %ld, ", h, n);
    f = 0;
    h = VarR4FromR8(3.40282357e38, &f);
    printf("%lx %g, ", h, f);
    h = VarR4FromR8(3.4028235e38, &f);
    printf("%lx %g, ", h, f);
    h = VarR4FromR8(1e-60, &f);
    printf("%lx %g, ", h, f);
    d = 0;
    h = VarDateFromR8(2958466, &d);
    printf("%lx %g, ", h, d);
    h = VarDateFromR8(-657434.5, &d);
    printf("%lx %.10g\n", h, d);
    return 0;
}
