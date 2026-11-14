/* setjmp and longjmp across frames, with every toolchain: the values that
   come back (0 becomes 1), jumps out of deep recursion, to the outer one of
   two jump buffers, registers that live across the jump (callee-saved
   integer and XMM registers are restored from the jump buffer), the stack
   pointer, and the SSE control register. MSVC's `__finally` blocks that a
   jump leaves are in unwind.c. */
#include <setjmp.h>
#include <stdio.h>
#include <xmmintrin.h>

#ifdef _MSC_VER
#define NOINLINE __declspec(noinline)
#else
#define NOINLINE __attribute__((noinline))
#endif

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

static jmp_buf outer, inner;
static volatile unsigned seed = 3;

NOINLINE static unsigned long long fold(unsigned a, unsigned b, unsigned c, unsigned d, unsigned e, unsigned f, unsigned g, double x, double y, double z, double w)
{
    return (unsigned long long)a ^ ((unsigned long long)b << 3) ^ ((unsigned long long)c << 7) ^ ((unsigned long long)d << 11) ^ ((unsigned long long)e << 13) ^
           ((unsigned long long)f << 17) ^ ((unsigned long long)g << 19) ^ (unsigned long long)(x * 1e6) ^ ((unsigned long long)(y * 1e6) << 5) ^
           ((unsigned long long)(z * 1e6) << 9) ^ ((unsigned long long)(w * 1e6) << 15);
}

/* Uses all the registers, then jumps. */
NOINLINE static unsigned long long churn(int rounds, jmp_buf *to, int value)
{
    unsigned a = seed, b = seed + 2, c = seed + 3, d = seed + 5, e = seed + 7, f = seed + 11, g = seed + 13;
    double x = 1.5 * seed, y = 2.25 * seed, z = 0.125 * seed, w = 3.0 * seed;
    for (int i = 0; i < rounds; i++) {
        if (to && i == rounds / 2)
            longjmp(*to, value);
        a = a * 3 + b;
        b ^= c << 1;
        c += d;
        d = d * 7 + e;
        e -= f;
        f += g ^ a;
        g = g * 5 + 1;
        x = x * 0.75 + y;
        y = y * 0.5 + z;
        z += w * 0.25;
        w = w * 0.9 - x * 0.01;
    }
    return fold(a, b, c, d, e, f, g, x, y, z, w);
}

NOINLINE static unsigned long long deeper(int levels, jmp_buf *to, int value)
{
    volatile char pad[48];
    pad[0] = (char)levels;
    if (levels == 0)
        return churn(40, to, value);
    return deeper(levels - 1, to, value) + pad[0];
}

/* The address of a local of a function called from here: the depth of the
   stack. */
NOINLINE static const void *depth_here(void)
{
    volatile int local = 0;
    return (const void *)&local;
}

NOINLINE static void values(void)
{
    volatile int calls = 0;
    int r = setjmp(outer);
    printf("setjmp returned %d\n", r);
    if (r == 0) {
        calls++;
        deeper(5, &outer, 7);
    } else if (r == 7) {
        calls++;
        deeper(3, &outer, 0);
    } else if (r == 1 && calls == 2) {
        calls++;
        deeper(0, &outer, -4);
    }
    printf("calls %d\n", calls);
}

NOINLINE static void registers(void)
{
    unsigned a = seed * 11, b = seed * 12 + 1, c = seed * 13 + 2, d = seed * 14 + 3, e = seed * 15 + 4, f = seed * 16 + 5, g = seed * 17 + 6;
    double x = 0.5 * seed, y = 1.25 * seed, z = 2.75 * seed, w = 4.5 * seed;
    unsigned long long before = fold(a, b, c, d, e, f, g, x, y, z, w);
    const void *depth = depth_here();
    volatile int jumps = 0;
    int r = setjmp(outer);
    if (r == 0) {
        jumps++;
        deeper(10, &outer, 3);
    }
    unsigned long long after = fold(a, b, c, d, e, f, g, x, y, z, w);
    printf("jumped %d time, setjmp returned %d; registers that lived across the jump are intact: %s; the stack is where it was: %s\n", jumps, r, yes(before == after),
           yes(depth_here() == depth));
}

/* A jump to the outer buffer skips the inner setjmp's function. */
NOINLINE static void inner_function(void)
{
    volatile int where = 0;
    if (setjmp(inner) == 0) {
        where = 1;
        deeper(4, &outer, 9);
        where = 2;
    }
    printf("not reached (%d)\n", where);
}

NOINLINE static void skipping(void)
{
    int r = setjmp(outer);
    if (r == 0)
        inner_function();
    printf("the outer jump skipped the inner function: setjmp returned %d\n", r);
    /* And the inner buffer, used from the function that set it. */
    volatile int n = 0;
    int s = setjmp(inner);
    if (s == 0) {
        n++;
        longjmp(inner, 4);
    }
    printf("a jump in the same function: setjmp returned %d after %d tries\n", s, n);
}

NOINLINE static void recursion(int n, jmp_buf *to)
{
    volatile char pad[200];
    pad[0] = (char)n;
    if (n == 0)
        longjmp(*to, 1 + pad[0]);
    recursion(n - 1, to);
    pad[1] = 1;
}

NOINLINE static void deep(void)
{
    const void *depth = depth_here();
    int r = setjmp(outer);
    if (r == 0)
        recursion(1000, &outer);
    printf("out of 1000 levels of recursion: setjmp returned %d; the stack is where it was: %s\n", r, yes(depth_here() == depth));
}

NOINLINE static void control_register(void)
{
    unsigned saved = _mm_getcsr();
    volatile int jumped = 0;
    int r = setjmp(outer);
    if (r == 0) {
        jumped = 1;
        /* Round toward zero while jumping. */
        _mm_setcsr((_mm_getcsr() & ~0x6000u) | 0x6000u);
        deeper(2, &outer, 2);
    }
    unsigned now = _mm_getcsr();
    _mm_setcsr(saved);
    printf("jumped %d, setjmp returned %d; the SSE control register is the one saved: %s\n", jumped, r, yes(now == saved));
}

int main(void)
{
    printf("== values\n");
    values();
    printf("== registers\n");
    registers();
    printf("== two buffers\n");
    skipping();
    printf("== deep\n");
    deep();
    printf("== control register\n");
    control_register();
    return 0;
}
