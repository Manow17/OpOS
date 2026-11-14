/* <math.h>. Results are printed with 12 significant digits so the last
   bit of a library's rounding does not matter. */
#include <math.h>
#include <stdio.h>

int main(void)
{
    double xs[] = {0.0, 0.5, 1.0, 2.0, 3.25, 10.0, 100.5, -0.75, 1e-3, 12345.678};
    for (int i = 0; i < 10; i++) {
        double x = xs[i];
        printf("x=%g sqrt=%.12g floor=%g ceil=%g fabs=%g fmod=%.12g\n", x, sqrt(fabs(x)), floor(x), ceil(x), fabs(x), fmod(x, 0.75));
        printf("  sin=%.12g cos=%.12g tan=%.12g atan=%.12g exp=%.12g\n", sin(x), cos(x), tan(x), atan(x), exp(x / 10));
        if (x > 0)
            printf("  log=%.12g log10=%.12g pow=%.12g\n", log(x), log10(x), pow(x, 1.5));
    }
    printf("atan2 %.12g %.12g asin %.12g acos %.12g\n", atan2(1, -1), atan2(-2, 3), asin(0.5), acos(-0.25));
    printf("sinh %.12g cosh %.12g tanh %.12g\n", sinh(1.5), cosh(1.5), tanh(0.3));
    double ip;
    double fp = modf(-3.75, &ip);
    int e;
    double m = frexp(48.0, &e);
    printf("modf %g %g frexp %g %d ldexp %g\n", fp, ip, m, e, ldexp(0.75, 4));
    printf("pow exact %g %g %g\n", pow(2, 10), pow(10, -2), pow(-2, 3));
    return 0;
}
