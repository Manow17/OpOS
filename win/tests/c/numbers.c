/* String-to-number conversion and integer helpers. */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>

int main(void)
{
    const char *ints[] = {"0", "42", "-17", "  +99xyz", "0x1F", "077", "2147483647", "-2147483648", "99999999999", "junk"};
    for (int i = 0; i < 10; i++) {
        char *end;
        errno = 0;
        long v = strtol(ints[i], &end, 0);
        int e = errno;
        unsigned long u = strtoul(ints[i], NULL, 10);
        printf("%-12s atoi=%d strtol=%ld rest=[%s] erange=%d strtoul=%lu\n", ints[i], atoi(ints[i]), v, end, e == ERANGE, u);
    }
    const char *floats[] = {"3.14159", "-0.0", "1e10", "1.5e-7", "  2.5abc", "1e400", "0.1", "123456789012345678901234567890", ".5", "nan"};
    for (int i = 0; i < 10; i++) {
        char *end;
        errno = 0;
        double d = strtod(floats[i], &end);
        printf("%-32s %.17g rest=[%s] erange=%d atof=%g\n", floats[i], d, end, errno == ERANGE, atof(floats[i]));
    }
    printf("abs %d labs %ld\n", abs(-5), labs(-123456L));
    div_t q = div(17, 5);
    ldiv_t lq = ldiv(-17L, 5L);
    printf("div %d %d ldiv %ld %ld\n", q.quot, q.rem, lq.quot, lq.rem);
    char buf[40];
    printf("_itoa %s ", _itoa(-255, buf, 16));
    printf("_ultoa %s\n", _ultoa(255ul, buf, 2));
    return 0;
}
