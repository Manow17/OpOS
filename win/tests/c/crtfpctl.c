/* Floating-point control in the C runtimes: _controlfp, _control87,
   _controlfp_s, _statusfp, _clearfp and _fpreset: the control word they
   report, what it does to rounding and to denormal numbers, which
   exceptions they see, and bits no control word has. */
#include <windows.h>
#include <errno.h>
#include <float.h>
#include <stdio.h>
#include <stdlib.h>

static int handled;
static unsigned *volatile nowhere;

static void __cdecl handler(const wchar_t *e, const wchar_t *f, const wchar_t *file, unsigned line, uintptr_t r)
{
    (void)e, (void)f, (void)file, (void)line, (void)r;
    handled++;
}

/* As at the start of a program (MinGW's _fpreset leaves SSE alone). */
static void restore(void)
{
    _controlfp(_CW_DEFAULT, 0xFFFFFFFF);
    _clearfp();
}

/* The control word after a change, then the exceptions one division
   leaves, and its result. */
static void change(const char *what, unsigned value, unsigned mask)
{
    volatile double one = 1, three = 3, tiny = 1e-310, up, down, half, twice;
    unsigned c, again, status, old;
    c = _controlfp(value, mask);
    again = _controlfp(0, 0);
    _clearfp();
    up = one / three;
    down = -one / three;
    status = _statusfp();
    half = tiny / 2;
    twice = tiny * 1e10;
    old = _clearfp();
    restore();
    printf("%s: %x %x; %.17g %.17g status %x; denormal %d %d status %x\n", what, c, again, up, down, status, half != 0, twice != 0, old);
}

static void words(void)
{
    static const struct {
        const char *name;
        unsigned value, mask;
    } t[] = {
        {"nothing", 0, 0},
        {"all of nothing", 0, 0},
        {"up", _RC_UP, _MCW_RC},
        {"down", _RC_DOWN, _MCW_RC},
        {"chop", _RC_CHOP, _MCW_RC},
        {"flush", _DN_FLUSH, _MCW_DN},
        {"flush operands", _DN_FLUSH_OPERANDS_SAVE_RESULTS, _MCW_DN},
        {"flush results", _DN_SAVE_OPERANDS_FLUSH_RESULTS, _MCW_DN},
        {"precision", _PC_24, _MCW_PC},
        {"infinity", _IC_AFFINE, _MCW_IC},
        {"denormal unmasked", 0, _EM_DENORMAL},
        {"default", _CW_DEFAULT, 0xFFFFFFFF},
    };
    int i;
    for (i = 0; i < (int)(sizeof t / sizeof t[0]); i++)
        change(t[i].name, t[i].value, t[i].mask);
}

/* No arithmetic between these: exceptions are unmasked. */
static void masks(void)
{
    unsigned a, b, c, d, e;
    a = _controlfp(0, _MCW_EM);
    b = _control87(0, _MCW_EM);
    c = _controlfp(_EM_INEXACT | _EM_UNDERFLOW, _MCW_EM);
    d = _controlfp(_MCW_EM, _MCW_EM);
    e = _control87(_MCW_EM, _MCW_EM);
    printf("masks: %x %x %x %x %x\n", a, b, c, d, e);
}

static void flags(void)
{
    volatile double one = 1, zero = 0, big = 1e300, tiny = 1e-300, denormal = 1e-310, r;
    unsigned s[7], kept, changed;
    _clearfp();
    r = one + one;
    s[0] = _statusfp();
    r = one / zero;
    s[1] = _clearfp();
    r = zero / zero;
    s[2] = _clearfp();
    r = big * big;
    s[3] = _clearfp();
    r = tiny * tiny;
    s[4] = _clearfp();
    r = denormal + one;
    s[5] = _clearfp();
    s[6] = _statusfp();
    (void)r;
    printf("flags: %x %x %x %x %x %x %x\n", s[0], s[1], s[2], s[3], s[4], s[5], s[6]);
    r = one / zero;
    _controlfp(_RC_NEAR, _MCW_RC);
    kept = _statusfp();
    _controlfp(_RC_UP, _MCW_RC);
    changed = _statusfp();
    r = one / zero;
    _fpreset();
    printf("flags after the same word %x, another %x, _fpreset %x\n", kept, changed, _statusfp());
    restore();
}

static void checked(void)
{
    unsigned c = 99;
    int r = _controlfp_s(&c, _RC_DOWN, _MCW_RC);
    printf("_controlfp_s: %d %x", r, c);
    r = _controlfp_s(&c, 0, _EM_DENORMAL);
    printf("; denormal %d %x", r, c);
    r = _controlfp_s(nowhere, _RC_UP, _MCW_RC);
    printf("; nowhere %d %x\n", r, _controlfp(0, 0));
    errno = handled = 0;
    c = 99;
    r = _controlfp_s(&c, _RC_CHOP | 0x40000000, 0xFFFFFFFF);
    printf("a bit too many: %d errno %d handler %d %x", r, errno, handled, c);
    r = _controlfp_s(&c, _RC_CHOP | 0x40000000, _MCW_RC);
    printf("; outside the mask %d %x\n", r, c);
    restore();
}

int main(void)
{
    _set_invalid_parameter_handler(handler);
    words();
    masks();
    flags();
    checked();
    return 0;
}
