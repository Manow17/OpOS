/* Numbers to text in the C runtimes: _itoa_s and its kin, _ecvt, _fcvt,
   _gcvt and their _s forms: the digits, rounding, the position of the
   decimal point, special values, and results, errno, the invalid-parameter
   handler and the buffer for bad arguments. */
#include <windows.h>
#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

static int handled;
static char buf[400];
static wchar_t wide[80];
/* Null pointers the compiler does not know to be null. */
static char *volatile nothing;
static int *volatile no_int;

static void __cdecl handler(const wchar_t *e, const wchar_t *f, const wchar_t *file, unsigned line, uintptr_t r)
{
    (void)e, (void)f, (void)file, (void)line, (void)r;
    handled++;
}

static void begin(void)
{
    memset(buf, 'x', sizeof buf);
    buf[20] = 0;
    wmemset(wide, 'x', 20);
    wide[20] = 0;
    errno = 0;
    handled = 0;
}

static void show(const char *what, int r)
{
    int e = errno;
    printf("%s: %d errno %d handler %d [%s]\n", what, r, e, handled, buf);
}

static void show_wide(const char *what, int r)
{
    int e = errno;
    printf("%s: %d errno %d handler %d [%ls]\n", what, r, e, handled, wide);
}

#define TRY(what, call) (begin(), show(what, call))
#define TRY_WIDE(what, call) (begin(), show_wide(what, call))

static void integers(void)
{
    TRY("_itoa_s", _itoa_s(-123, buf, 64, 10));
    TRY("exact", _itoa_s(-123, buf, 5, 10));
    TRY("too small", _itoa_s(-123, buf, 4, 10));
    TRY("one", _itoa_s(-123, buf, 1, 10));
    TRY("no room", _itoa_s(-123, buf, 0, 10));
    TRY("nowhere", _itoa_s(-123, nothing, 64, 10));
    TRY("radix 1", _itoa_s(5, buf, 64, 1));
    TRY("radix 37", _itoa_s(5, buf, 64, 37));
    TRY("radix 16", _itoa_s(-1, buf, 64, 16));
    TRY("radix 36", _itoa_s(-1, buf, 64, 36));
    TRY("zero", _itoa_s(0, buf, 2, 2));
    TRY("_ltoa_s", _ltoa_s(-2147483647L - 1, buf, 64, 10));
    TRY("_ultoa_s", _ultoa_s(4294967295UL, buf, 64, 10));
    TRY("_i64toa_s", _i64toa_s(-9223372036854775807LL - 1, buf, 64, 10));
    TRY("binary", _i64toa_s(-1, buf, 65, 2));
    TRY("binary, too small", _i64toa_s(-1, buf, 64, 2));
    TRY("_ui64toa_s", _ui64toa_s(18446744073709551615ULL, buf, 64, 10));
    TRY_WIDE("_itow_s", _itow_s(-123, wide, 64, 10));
    TRY_WIDE("too small", _itow_s(-123, wide, 4, 10));
    TRY_WIDE("_ltow_s", _ltow_s(-5, wide, 64, 16));
    TRY_WIDE("_ultow_s", _ultow_s(4000000000UL, wide, 64, 10));
    TRY_WIDE("_i64tow_s", _i64tow_s(-5, wide, 64, 10));
    TRY_WIDE("_ui64tow_s", _ui64tow_s(5000000000ULL, wide, 64, 7));
}

static void floats(void)
{
    static const double values[] = {0, -0.0, 1, 3.14159265358979, -123.456, 0.000123, 9.9999, 1e-300, 5e-324, 123456789.5, 0.5, 2.5, 0.95, 1.0 / 3, 1e23};
    static const int counts[] = {-3, -1, 0, 1, 2, 5, 17, 20};
    int i, k, point, sign;
    char *t;
    for (i = 0; i < (int)(sizeof values / sizeof values[0]); i++)
        for (k = 0; k < 8; k++) {
            point = sign = 77;
            t = _ecvt(values[i], counts[k], &point, &sign);
            printf("%g to %d digits: %s at %d%s", values[i], counts[k], t, point, sign ? " negative" : "");
            t = _fcvt(values[i], counts[k], &point, &sign);
            printf("; places: %s at %d%s", t, point, sign ? " negative" : "");
            if (counts[k] >= 0)
                printf("; text: %s", _gcvt(values[i], counts[k], buf));
            printf("\n");
        }
    t = _ecvt(1.0 / 3, 1000, &point, &sign);
    printf("1000 digits: %d", (int)strlen(t));
    t = _ecvt(5e-324, 1000, &point, &sign);
    printf(", ending %s", t + strlen(t) - 6);
    t = _fcvt(1e300, 3, &point, &sign);
    printf(", 1e300: %d at %d", (int)strlen(t), point);
    t = _fcvt(1e300, 60, &point, &sign);
    printf(", with 60 places %d\n", (int)strlen(t));
}

static void specials(void)
{
    static const char *const names[] = {"infinity", "-infinity", "nan", "-nan"};
    double values[4];
    int i, k, point, sign;
    values[0] = HUGE_VAL;
    values[1] = -HUGE_VAL;
    /* The quiet NaN with either sign; the negative one is "indeterminate". */
    {
        static const unsigned long long bits[2] = {0x7FF8000000000000ULL, 0xFFF8000000000000ULL};
        memcpy(values + 2, bits, sizeof bits);
    }
    for (i = 0; i < 4; i++)
        for (k = 0; k < 8; k++) {
            printf("%s, %d: %s", names[i], k, _ecvt(values[i], k, &point, &sign));
            printf(" at %d%s", point, sign ? " negative" : "");
            printf("; %s", _fcvt(values[i], k, &point, &sign));
            printf("; %s\n", _gcvt(values[i], k, buf));
        }
}

static void checked(void)
{
    int point = 77, sign = 77;
    TRY("_ecvt_s", _ecvt_s(buf, 64, 3.14159, 4, &point, &sign));
    TRY("one more than the text", _ecvt_s(buf, 6, 3.14159, 4, &point, &sign));
    TRY("exact", _ecvt_s(buf, 5, 3.14159, 4, &point, &sign));
    TRY("no digits", _ecvt_s(buf, 64, 3.14159, -1, &point, &sign));
    TRY("no room", _ecvt_s(buf, 0, 3.14159, 4, &point, &sign));
    TRY("nowhere", _ecvt_s(nothing, 64, 3.14159, 4, &point, &sign));
    TRY("no position", _ecvt_s(buf, 64, 3.14159, 4, no_int, &sign));
    TRY("no sign", _ecvt_s(buf, 64, 3.14159, 4, &point, no_int));
    TRY("350 digits", _ecvt_s(buf, 400, 3.5, 350, &point, &sign));
    begin();
    errno = 0;
    printf("_ecvt without a position: %d", _ecvt(1, 3, no_int, &sign) != NULL);
    printf(" errno %d handler %d\n", errno, handled);

    TRY("_fcvt_s", _fcvt_s(buf, 64, 3.14159, 4, &point, &sign));
    TRY("one more than the text", _fcvt_s(buf, 7, 3.14159, 4, &point, &sign));
    TRY("exact", _fcvt_s(buf, 6, 3.14159, 4, &point, &sign));
    TRY("rounded up", _fcvt_s(buf, 4, 0.96, 1, &point, &sign));
    TRY("rounded up, small", _fcvt_s(buf, 3, 0.96, 1, &point, &sign));
    TRY("rounded up, smaller", _fcvt_s(buf, 2, 0.96, 1, &point, &sign));
    TRY("nothing left", _fcvt_s(buf, 2, 0.00012, 2, &point, &sign));
    TRY("nothing left, small", _fcvt_s(buf, 1, 0.00012, 2, &point, &sign));
    TRY("hundreds", _fcvt_s(buf, 4, 1234.5, -2, &point, &sign));
    TRY("hundreds, small", _fcvt_s(buf, 3, 1234.5, -2, &point, &sign));

    TRY("_gcvt_s", _gcvt_s(buf, 64, 1234567.5, 4));
    TRY("a small number", _gcvt_s(buf, 64, 0.0001, 4));
    TRY("a round number", _gcvt_s(buf, 7, 100, 5));
    TRY("too small", _gcvt_s(buf, 6, 100, 5));
    TRY("a fraction", _gcvt_s(buf, 5, 0.5, 3));
    TRY("too small", _gcvt_s(buf, 4, 0.5, 3));
    TRY("a sign", _gcvt_s(buf, 8, -1, 5));
    TRY("too small", _gcvt_s(buf, 7, -1, 5));
    TRY("an exponent", _gcvt_s(buf, 11, 123, 2));
    TRY("too small", _gcvt_s(buf, 10, 123, 2));
    TRY("much too small", _gcvt_s(buf, 3, 1e100, 5));
    TRY("fewer than no digits", _gcvt_s(buf, 64, 1.5, -1));
    TRY("no room", _gcvt_s(buf, 0, 1.5, 5));
    TRY("nowhere", _gcvt_s(nothing, 64, 1.5, 5));
}

int main(void)
{
    _set_invalid_parameter_handler(handler);
    integers();
    floats();
    specials();
    checked();
    return 0;
}
