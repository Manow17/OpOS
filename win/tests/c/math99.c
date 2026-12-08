/* C99 <math.h>: the float and long double forms, the C99 functions and the
   classification macros, with errno, at special arguments (signed zeros,
   infinities, quiet and signalling NaNs, subnormals, the edges of each
   function's range) and ordinary ones.

   Exact results (rounding, remainders, fma, neighbours, scaling, integer
   conversions) and NaNs are printed as bits. Other results are printed
   with 10 significant digits (6 for floats): OpOS's functions are
   correctly rounded where the runtimes' are a unit or more off.

   Arguments go through volatile memory so that no compiler evaluates a
   call at compile time. MinGW takes most of these functions from its own
   static library; MSVC /MD and MinGW's UCRT build call ucrtbase.dll. */
#include <errno.h>
#include <float.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

static volatile unsigned long long dbits[] = {
    0x0000000000000000ull, 0x8000000000000000ull, /* +-0 */
    0x3ff0000000000000ull, 0xbff0000000000000ull, /* +-1 */
    0x3fe0000000000000ull, 0xbfe0000000000000ull, /* +-0.5 */
    0x4004000000000000ull, 0xc004000000000000ull, /* +-2.5 */
    0x400921fb54442d18ull,                        /* pi */
    0x4024000000000000ull, 0xc03e000000000000ull, /* 10, -30 */
    0x4059000000000000ull, 0xc062c00000000000ull, /* 100, -150 */
    0x0000000000000001ull, 0x800fffffffffffffull, /* subnormals */
    0x0010000000000000ull,                        /* DBL_MIN */
    0x7fefffffffffffffull, 0xffefffffffffffffull, /* +-DBL_MAX */
    0x7ff0000000000000ull, 0xfff0000000000000ull, /* +-inf */
    0x7ff8000000000000ull, 0xfff8000000000000ull, /* +-NaN */
    0x7ff0000000000001ull,                        /* signalling NaN */
    0x43e0000000000000ull, 0x41e0000000000000ull, /* 2^63, 2^31 */
    0x41dfffffffe00000ull, 0xc1e0000000100000ull, /* 2^31-1, -2^31-0.5 */
    0x403b400000000000ull, 0x4086300000000000ull, /* 27.25, 710 */
    0x3e45798ee2308c3aull,                        /* 1e-8 */
};
#define ND (sizeof dbits / sizeof dbits[0])

static double arg(int i)
{
    unsigned long long b = dbits[i];
    double d;
    memcpy(&d, &b, 8);
    return d;
}

static float argf(int i)
{
    /* The float of each double argument (NaN payloads kept). */
    static volatile unsigned int fb[] = {
        0x00000000u, 0x80000000u, 0x3f800000u, 0xbf800000u, 0x3f000000u, 0xbf000000u, 0x40200000u, 0xc0200000u, 0x40490fdbu, 0x41200000u, 0xc1f00000u, 0x42c80000u, 0xc3160000u, 0x00000001u, 0x807fffffu, 0x00800000u,
        0x7f7fffffu, 0xff7fffffu, 0x7f800000u, 0xff800000u, 0x7fc00000u, 0xffc00000u, 0x7f800001u, 0x5f000000u, 0x4f000000u, 0x4effffffu, 0xcf000000u, 0x41da0000u, 0x42b20000u, 0x322bcc77u,
    };
    unsigned int b = fb[i];
    float f;
    memcpy(&f, &b, 4);
    return f;
}

/* A double: bits if NaN, else infinity or 10 digits ("sub" for a
   subnormal: a unit there is a large part of the value). */
static void pd(double v)
{
    unsigned long long b;
    memcpy(&b, &v, 8);
    if ((b & 0x7ff0000000000000ull) == 0x7ff0000000000000ull && (b & 0xfffffffffffffull))
        printf("nan:%08x%08x", (unsigned)(b >> 32), (unsigned)b);
    else if (v == HUGE_VAL || v == -HUGE_VAL)
        printf("%sinf", v < 0 ? "-" : "");
    else if (v == 0)
        printf("%s0", (b >> 63) ? "-" : "");
    else if (!(b & 0x7ff0000000000000ull))
        printf("%ssub", (b >> 63) ? "-" : "");
    else
        printf("%.10g", v);
}

/* A double's bits. */
static void px(double v)
{
    unsigned long long b;
    memcpy(&b, &v, 8);
    printf("%08x%08x", (unsigned)(b >> 32), (unsigned)b);
}

static void pf(float v)
{
    unsigned int b;
    memcpy(&b, &v, 4);
    if ((b & 0x7f800000u) == 0x7f800000u && (b & 0x7fffffu))
        printf("nan:%08x", b);
    else if (v == HUGE_VALF || v == -HUGE_VALF)
        printf("%sinf", v < 0 ? "-" : "");
    else if (v == 0)
        printf("%s0", (b >> 31) ? "-" : "");
    else if (!(b & 0x7f800000u))
        printf("%ssub", (b >> 31) ? "-" : "");
    else
        printf("%.6g", (double)v);
}

static void pfx(float v)
{
    unsigned int b;
    memcpy(&b, &v, 4);
    printf("%08x", b);
}

typedef double (*fn1)(double);
typedef float (*fn1f)(float);

/* Wrappers, so that each is a real call (the long double forms: on MSVC
   long double is double; MinGW's long double is wider, so its results
   are printed rounded to double). */
#define W1(name) \
    static double w_##name(double x) { return name(x); } \
    static float w_##name##f(float x) { return name##f(x); } \
    static double w_##name##l(double x) { return (double)name##l((long double)x); }
W1(cbrt) W1(exp2) W1(expm1) W1(log1p) W1(log2) W1(acosh) W1(asinh) W1(atanh) W1(erf) W1(erfc) W1(tgamma) W1(lgamma) W1(logb)
W1(trunc) W1(round) W1(rint) W1(nearbyint) W1(floor) W1(ceil)
W1(sin) W1(cos) W1(tan) W1(asin) W1(acos) W1(atan) W1(sinh) W1(cosh) W1(tanh) W1(exp) W1(log) W1(log10) W1(sqrt) W1(fabs)

struct one {
    const char *name;
    fn1 d;
    fn1f f;
    fn1 l;
    int exact;
    /* Whether MinGW's msvcrt flavour takes it from msvcrt.dll (it has the
       rest in its static library, which does not need testing here, and
       some of which do not return for huge arguments). */
    int in_msvcrt;
};

#if defined(__MINGW32__) && !defined(_UCRT)
#define MINGW_MSVCRT 1
#else
#define MINGW_MSVCRT 0
#endif

/* Whether fma and remquo are the DLL's: static code (MSVC /MT, MinGW's
   msvcrt flavour) uses instructions whose results differ under an
   emulator (fused multiply-add, x87 fprem1's quotient bits). */
#if (defined(_MSC_VER) && defined(_DLL)) || (defined(__MINGW32__) && defined(_UCRT))
#define VIA_DLL 1
#else
#define VIA_DLL 0
#endif

#define ONE(name, exact, in_msvcrt) {#name, w_##name, w_##name##f, w_##name##l, exact, in_msvcrt}
static const struct one ones[] = {
    ONE(cbrt, 0, 0), ONE(exp2, 0, 0), ONE(expm1, 0, 0), ONE(log1p, 0, 0), ONE(log2, 0, 0), ONE(acosh, 0, 0), ONE(asinh, 0, 0), ONE(atanh, 0, 0), ONE(erf, 0, 0), ONE(erfc, 0, 0), ONE(tgamma, 0, 0), ONE(lgamma, 0, 0), ONE(logb, 1, 0),
    ONE(trunc, 1, 0), ONE(round, 1, 0), ONE(rint, 1, 0), ONE(nearbyint, 1, 0), ONE(floor, 1, 0), ONE(ceil, 1, 0),
    ONE(sin, 0, 0), ONE(cos, 0, 0), ONE(tan, 0, 1), ONE(asin, 0, 1), ONE(acos, 0, 1), ONE(atan, 0, 1), ONE(sinh, 0, 1), ONE(cosh, 0, 1), ONE(tanh, 0, 1), ONE(exp, 0, 0), ONE(log, 0, 0), ONE(log10, 0, 1), ONE(sqrt, 1, 0), ONE(fabs, 1, 0),
};

static void unary(void)
{
    for (unsigned k = 0; k < sizeof ones / sizeof ones[0]; k++) {
        const struct one *o = &ones[k];
        if (MINGW_MSVCRT && !o->in_msvcrt)
            continue;
        printf("%s:", o->name);
        for (unsigned i = 0; i < ND; i++) {
            errno = 0;
            double r = o->d(arg(i));
            int e = errno;
            putchar(' ');
            if (o->exact)
                px(r);
            else
                pd(r);
            if (e)
                printf("/%d", e);
        }
        if (MINGW_MSVCRT) {
            putchar('\n');
            continue;
        }
        printf("\n%sf:", o->name);
        for (unsigned i = 0; i < ND; i++) {
            errno = 0;
            float r = o->f(argf(i));
            int e = errno;
            putchar(' ');
            if (o->exact)
                pfx(r);
            else
                pf(r);
            if (e)
                printf("/%d", e);
        }
#ifdef _MSC_VER
        /* The long double forms, which MSVC calls in the DLL (MinGW's are
           its own x87 code: erfcl(1e-8) of its msvcrt flavour does not
           return). */
        printf("\n%sl:", o->name);
        for (unsigned i = 0; i < ND; i++) {
            errno = 0;
            double r = o->l(arg(i));
            int e = errno;
            putchar(' ');
            if (o->exact)
                px(r);
            else
                pd(r);
            if (e)
                printf("/%d", e);
        }
#endif
        putchar('\n');
    }
}

/* Two-argument functions on pairs of special and ordinary values. Two
   NaNs together are left out but in MSVC /MD builds (_DLL), where every
   call goes to the DLL: which of them an SSE instruction returns differs
   between processors and emulators, and static code (/MT, MinGW's
   library) leaves that to the instruction. */
static const int pick[] = {0, 1, 2, 3, 6, 7, 8, 13, 15, 16, 18, 19, 20, 21, 22, 23, 27};
#define NP (sizeof pick / sizeof pick[0])

static int nan_pair(int i, int j)
{
#if defined(_MSC_VER) && defined(_DLL)
    (void)i;
    (void)j;
    return 0;
#else
    double x = arg(i), y = arg(j);
    return x != x && y != y;
#endif
}

#define W2(name) \
    static double w_##name(double x, double y) { return name(x, y); } \
    static float w_##name##f(float x, float y) { return name##f(x, y); }
W2(remainder) W2(nextafter) W2(fdim) W2(fmax) W2(fmin) W2(copysign) W2(hypot) W2(atan2) W2(pow) W2(fmod)

struct two {
    const char *name;
    double (*d)(double, double);
    float (*f)(float, float);
    int exact;
    int in_msvcrt;
};

#define TWO(name, exact, in_msvcrt) {#name, w_##name, w_##name##f, exact, in_msvcrt}
static const struct two twos[] = {
    TWO(remainder, 1, 0), TWO(nextafter, 1, 1), TWO(fdim, 1, 0), TWO(fmax, 1, 0), TWO(fmin, 1, 0), TWO(copysign, 1, 0), TWO(hypot, 0, 1), TWO(atan2, 0, 0), TWO(pow, 0, 0), TWO(fmod, 1, 0),
};

static void binary(void)
{
    for (unsigned k = 0; k < sizeof twos / sizeof twos[0]; k++) {
        const struct two *t = &twos[k];
        if (MINGW_MSVCRT && !t->in_msvcrt)
            continue;
        for (unsigned i = 0; i < NP; i++) {
            printf("%s(%d,*):", t->name, pick[i]);
            for (unsigned j = 0; j < NP; j++) {
                if (nan_pair(pick[i], pick[j])) {
                    printf(" -");
                    continue;
                }
                errno = 0;
                double r = t->d(arg(pick[i]), arg(pick[j]));
                int e = errno;
                putchar(' ');
                if (t->exact)
                    px(r);
                else
                    pd(r);
                if (e)
                    printf("/%d", e);
            }
            if (MINGW_MSVCRT) {
                putchar('\n');
                continue;
            }
            printf("\n%sf(%d,*):", t->name, pick[i]);
            for (unsigned j = 0; j < NP; j++) {
                if (nan_pair(pick[i], pick[j])) {
                    printf(" -");
                    continue;
                }
                errno = 0;
                float r = t->f(argf(pick[i]), argf(pick[j]));
                int e = errno;
                putchar(' ');
                if (t->exact)
                    pfx(r);
                else
                    pf(r);
                if (e)
                    printf("/%d", e);
            }
            putchar('\n');
        }
    }
}

static void integers(void)
{
    static volatile double xs[] = {0.5, 1.5, 2.5, -2.5, 3.5, -0.5, 2147483647.0, 2147483647.5, 2147483648.0, -2147483648.5, -2147483649.0, 9007199254740993.0, 9.2233720368547748e18, 1e19};
    for (unsigned i = 0; i < sizeof xs / sizeof xs[0]; i++) {
        double x = xs[i];
        errno = 0;
        long a = lround(x);
        int ea = errno;
        errno = 0;
        long b = lrint(x);
        int eb = errno;
        errno = 0;
        long long c = llround(x);
        int ec = errno;
        errno = 0;
        long long d = llrint(x);
        int ed = errno;
        printf("int %.17g: lround %ld/%d lrint %ld/%d llround %08x%08x/%d llrint %08x%08x/%d\n", x, a, ea, b, eb, (unsigned)((unsigned long long)c >> 32), (unsigned)c, ec, (unsigned)((unsigned long long)d >> 32), (unsigned)d, ed);
        float xf = (float)x;
        errno = 0;
        a = lroundf(xf);
        ea = errno;
        errno = 0;
        b = lrintf(xf);
        eb = errno;
        errno = 0;
        c = llroundf(xf);
        ec = errno;
        printf("  float %.9g: lroundf %ld/%d lrintf %ld/%d llroundf %08x%08x/%d\n", (double)xf, a, ea, b, eb, (unsigned)((unsigned long long)c >> 32), (unsigned)c, ec);
    }
    for (unsigned i = 0; i < ND; i++) {
        double x = arg(i);
        int q = 12345;
        errno = 0;
        int il = ilogb(x);
        int e1 = errno;
        int ex = 0;
        double fr = frexp(x, &ex);
        printf("ilogb %d/%d ilogbf %d frexp ", il, e1, ilogbf(argf(i)));
        px(fr);
        printf(" %d", x == x && x - x == 0 ? ex : 0);
        errno = 0;
        double rq = remquo(x, 3.0, &q);
        int e2 = errno;
        printf(" remquo ");
        px(rq);
        printf(" %d/%d\n", VIA_DLL ? q : 0, e2);
    }
    static volatile int ns[] = {0, 1, -1, 1023, 1024, -1022, -1074, -1075, -1100, 2000, -2000};
    for (unsigned i = 0; i < ND; i += 3) {
        printf("scale ");
        px(arg(i));
        printf(":");
        for (unsigned j = 0; j < sizeof ns / sizeof ns[0]; j++) {
            errno = 0;
            double a = scalbn(arg(i), ns[j]);
            int ea = errno;
            errno = 0;
            double b = ldexp(arg(i), ns[j]);
            int eb = errno;
            errno = 0;
            float c = scalbnf(argf(i), ns[j]);
            int ec = errno;
            putchar(' ');
            px(a);
            printf("/%d,", ea);
            px(b);
            printf("/%d,", eb);
            pfx(c);
            printf("/%d", ec);
        }
        putchar('\n');
    }
}

static void fused(void)
{
    static volatile double v[] = {1.0, -1.0, 0.1, 3.0, 1e308, 1e-308, 0x1.0000000000001p0, -0x1.ffffffffffffep-1, 0x1p-1074, 0.0};
    for (unsigned i = 0; i < 10; i++) {
        printf("fma %u:", i);
        for (unsigned j = 0; j < 10; j++) {
            errno = 0;
            double r = fma(v[i], v[j], -(v[i] * v[j]));
            double s = fma(v[i], v[j], v[(i + j) % 10]);
            float t = fmaf((float)v[i], (float)v[j], (float)v[(i * j) % 10]);
            int e = errno;
            putchar(' ');
            px(r);
            putchar(',');
            px(s);
            putchar(',');
            pfx(t);
            if (e)
                printf("/%d", e);
        }
        putchar('\n');
    }
    double n = nan("");
    printf("nan(\"\") ");
    px(n);
    printf(" nanf ");
    pfx(nanf(""));
    printf(" nexttoward ");
    px(nexttoward(1.0, 2.0L));
    printf(" nexttowardf ");
    pfx(nexttowardf(1.0f, 0.5L));
    putchar('\n');
}

static void classify(void)
{
    for (unsigned i = 0; i < ND; i++) {
        double x = arg(i);
        float f = argf(i);
        printf("class %d %d %d %d %d %d | %d %d %d %d %d | %d %d %d %d %d %d\n", fpclassify(x), isnan(x) != 0, isinf(x) != 0, isfinite(x) != 0, isnormal(x) != 0, signbit(x) != 0, fpclassify(f), isnan(f) != 0, isinf(f) != 0, signbit(f) != 0, isnormal(f) != 0,
               isgreater(x, 1.0), isgreaterequal(x, 1.0), isless(x, 1.0), islessequal(x, 1.0), islessgreater(x, 1.0), isunordered(x, 1.0));
    }
}

/* frexp at zeros, infinities and NaNs (the exponent too), and modf and
   modff there (the integer part of a NaN is the NaN itself), with errno. */
static void parts(void)
{
    static const int which[] = {0, 1, 2, 18, 19, 20, 21, 22};
    for (unsigned k = 0; k < sizeof which / sizeof which[0]; k++) {
        int i = which[k];
        int ex = 12345;
        errno = 0;
        double fr = frexp(arg(i), &ex);
        int e1 = errno;
        double ip = 7.0;
        errno = 0;
        double f = modf(arg(i), &ip);
        int e2 = errno;
        float ipf = 7.0f;
        errno = 0;
        float ff = modff(argf(i), &ipf);
        int e3 = errno;
        printf("parts %d: frexp ", i);
        px(fr);
        printf(" %d/%d modf ", ex, e1);
        px(f);
        putchar(',');
        px(ip);
        printf("/%d modff ", e2);
        pfx(ff);
        putchar(',');
        pfx(ipf);
        printf("/%d\n", e3);
    }
}

int main(void)
{
    unary();
    binary();
    integers();
    if (VIA_DLL)
        fused();
    classify();
    parts();
    return 0;
}
