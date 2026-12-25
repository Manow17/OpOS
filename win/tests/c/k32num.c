// Numbers and amounts of money as text: GetNumberFormat and GetCurrencyFormat
// in English (United States) and the invariant locale.
#define _WIN32_WINNT 0x0601
#include <stdio.h>
#include <string.h>
#include <windows.h>

#define US MAKELCID(MAKELANGID(LANG_ENGLISH, SUBLANG_ENGLISH_US), SORT_DEFAULT)

static void put(const WCHAR *what, int n, DWORD e, const WCHAR *s) {
    printf("%ls: %d error %lu [", what, n, e);
    for (; *s; s++) {
        if (*s < 128) {
            printf("%c", (char)*s);
        } else {
            printf("{%x}", *s);
        }
    }
    printf("]\n");
}

static void number(const WCHAR *v, const NUMBERFMTW *f) {
    WCHAR b[200] = L"";
    SetLastError(0);
    int n = GetNumberFormatEx(L"en-US", 0, v, f, b, 200);
    DWORD e = GetLastError();
    put(v, n, e, b);
}

static void money(const WCHAR *v, const CURRENCYFMTW *f) {
    WCHAR b[200] = L"";
    SetLastError(0);
    int n = GetCurrencyFormatEx(L"en-US", 0, v, f, b, 200);
    DWORD e = GetLastError();
    put(v, n, e, b);
}

static void own_formats(void) {
    WCHAR dot[] = L".", comma[] = L",", empty[] = L"", odd[] = L"<d>", four[] = L"dddd", digit[] = L"5", dollar[] = L"$", usd[] = L"USD";
    NUMBERFMTW f = {2, 1, 3, dot, comma, 1};
    for (f.NegativeOrder = 0; f.NegativeOrder < 6; f.NegativeOrder++) {
        number(L"-1234.5", &f);
    }
    f.NegativeOrder = 1;
    static const UINT groupings[] = {0, 1, 2, 3, 4, 9, 10, 30, 32, 320, 321, 9999, 10000};
    for (int i = 0; i < 13; i++) {
        f.Grouping = groupings[i];
        printf("grouping %u ", f.Grouping);
        number(L"1234567890.5", &f);
    }
    f.Grouping = 3;
    for (f.NumDigits = 0; f.NumDigits < 11; f.NumDigits += 3) {
        number(L"1234.56789", &f);
        number(L"-9.99999", &f);
        number(L"0.4", &f);
    }
    f.NumDigits = 10;
    number(L"5", &f);
    f.LeadingZero = 0;
    for (f.NumDigits = 0; f.NumDigits < 3; f.NumDigits += 2) {
        number(L"0.5", &f);
        number(L"-0.5", &f);
        number(L"0", &f);
        number(L"12", &f);
    }
    f.NumDigits = 2;
    f.LeadingZero = 2;
    number(L"5", &f);
    f.LeadingZero = 1;
    f.lpDecimalSep = odd;
    number(L"5", &f);
    f.lpDecimalSep = four;
    number(L"5", &f);
    f.lpDecimalSep = empty;
    number(L"5", &f);
    f.NumDigits = 0;
    number(L"5", &f);
    f.lpDecimalSep = NULL;
    number(L"5", &f);
    f.lpDecimalSep = dot;
    f.lpThousandSep = empty;
    number(L"-1234", &f);
    f.lpThousandSep = digit;
    number(L"-1234", &f);

    CURRENCYFMTW c = {2, 1, 3, dot, comma, 0, 0, dollar};
    for (; c.PositiveOrder < 5; c.PositiveOrder++) {
        money(L"1234.5", &c);
    }
    c.PositiveOrder = 0;
    for (; c.NegativeOrder < 17; c.NegativeOrder++) {
        money(L"-1234.5", &c);
    }
    c.NegativeOrder = 1;
    c.lpCurrencySymbol = empty;
    money(L"-5", &c);
    c.lpCurrencySymbol = usd;
    money(L"-5", &c);
    c.lpCurrencySymbol = NULL;
    money(L"-5", &c);
}

static void buffers(void) {
    WCHAR w[40] = L"keep";
    char a[40];
    printf("ask %d", GetNumberFormatEx(L"en-US", 0, L"1234", NULL, NULL, 0));
    SetLastError(0);
    int n = GetNumberFormatEx(L"en-US", 0, L"1234", NULL, w, 8);
    DWORD e = GetLastError();
    printf(" short %d error %lu", n, e);
    n = GetNumberFormatEx(L"en-US", 0, L"1234", NULL, w, 9);
    printf(" exact %d [%ls]\n", n, w);
    SetLastError(0);
    n = GetNumberFormatEx(L"en-US", 1, L"1234", NULL, w, 40);
    e = GetLastError();
    printf("flags %d error %lu\n", n, e);
    SetLastError(0);
    n = GetNumberFormatEx(L"en-US", 0, NULL, NULL, w, 40);
    e = GetLastError();
    printf("no number %d error %lu\n", n, e);
    n = GetNumberFormatA(US, 0, "-1234.5", NULL, a, 40);
    printf("A %d [%s]", n, a);
    n = GetCurrencyFormatA(US, 0, "-1234.5", NULL, a, 40);
    printf(" %d [%s]\n", n, a);
    n = GetNumberFormatW(US, 0, L"-1234.5", NULL, w, 40);
    printf("W %d [%ls]", n, w);
    n = GetCurrencyFormatW(US, 0, L"-1234.5", NULL, w, 40);
    printf(" %d [%ls]\n", n, w);
    n = GetNumberFormatEx(L"", 0, L"-1234.5", NULL, w, 40);
    put(L"invariant", n, 0, w);
    n = GetCurrencyFormatEx(L"", 0, L"-1234.5", NULL, w, 40);
    put(L"invariant", n, 0, w);
}

int main(void) {
    static const WCHAR *const values[] = {
        L"0", L"1", L"12", L"123", L"1234", L"1234567", L"1234567.891", L"-1234.5", L"-0", L"-0.001", L"0.005", L"0.004", L"0.995",
        L"999.995", L"999999.999", L".5", L"5.", L"-.5", L"-", L"", L".", L"abc", L"1,234", L" 1", L"1 ", L"+5", L"1e5", L"--5",
        L"5-", L"1.2.3", L"00012", L"-00.00", L"123456789012345678901234567890.125", L"1.5a"};
    for (int i = 0; i < 34; i++) {
        number(values[i], NULL);
        money(values[i], NULL);
    }
    own_formats();
    buffers();
    return 0;
}
