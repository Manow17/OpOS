/* printf family: integers, floating point, strings, widths, precision. */
#include <stdio.h>
#include <string.h>

int main(void)
{
    char buf[128];
    printf("[%d] [%5d] [%-5d] [%05d] [%+d] [% d] [%i]\n", 42, 42, 42, 42, 42, 42, -7);
    printf("[%u] [%x] [%X] [%#x] [%o] [%#o] [%hd] [%hu]\n", 3000000000u, 0xbeefu, 0xbeefu, 0xbeefu, 8u, 8u, (short)-2, (unsigned short)65535);
    printf("[%lld] [%llu] [%llx] [%ld]\n", -9223372036854775807LL - 1, 18446744073709551615ULL, 0x123456789abcdefULL, -123456789L);
    printf("[%f] [%.2f] [%10.3f] [%-10.1f] [%.0f] [%#.0f]\n", 3.14159, 2.5, -1.0 / 3, 100.0, 0.5, 1.0);
    printf("[%e] [%E] [%.3e] [%g] [%G] [%g] [%g]\n", 12345.678, 0.000123, 1e300, 0.0001, 1e20, 123456789.0, 1e-5);
    printf("[%s] [%10s] [%-10s] [%.3s] [%c] [%5c] [%%]\n", "abc", "right", "left", "truncate", 'Z', 'y');
    printf("[%*d] [%-*d] [%.*f]\n", 6, 1, 6, 2, 3, 2.0 / 3);
    int n = sprintf(buf, "%s-%d-%.1f", "x", 7, 0.25);
    printf("sprintf %d [%s]\n", n, buf);
    n = _snprintf(buf, 5, "%s", "overflowing");
    printf("_snprintf %d\n", n);
    for (double d = 1; d < 1e20; d *= 7.5)
        printf("%.17g %.3f %.4e\n", d, d / 3, d * 1.1);
    for (int i = -3; i <= 3; i++)
        printf("%+.1f|%5.2f|%g\n", i / 2.0, i * 0.125, i * 1e-7);
    return 0;
}
