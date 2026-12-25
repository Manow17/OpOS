/* Shaders that opos-jit compiled (helpers/jitcode.h) on four threads at once,
   beside four that use the same registers and another rounding: each run must
   give what the interpreter gave when the code was made. A register, or half
   of one, that does not survive a change of threads shows here. */
#include <emmintrin.h>
#include <stdio.h>
#include <string.h>
#include <windows.h>
#include "helpers/jitcode.h"

#define PROGRAMS (sizeof jit_programs / sizeof *jit_programs)
#define THREADS 4
#define ROUNDS 250
#define SHARED_AT 3072 /* where in the memory the group's starts */

/* opos_shader::run's Call and Help. */
struct help { void *sample, *fetch, *write, *atomic, *size; void (*barrier)(const void *); void *emit, *at, *samples; };
struct call {
    unsigned live, helpers, killed, reserved;
    const unsigned *inputs;
    unsigned *outputs;
    const unsigned *system, *root;
    const void *views, *samplers;
    unsigned char *shared, *scratch;
    const struct help *help;
    const unsigned *vertices, *points;
    const void *primitive;
    const volatile unsigned *stop;
};
typedef void (*program)(struct call *);

/* What one thread's shaders look at. */
struct world {
    unsigned memory[sizeof jit_memory / 4];
    unsigned outputs[64][8], scratch[8][16], root[sizeof jit_root / 4];
    unsigned long long views[sizeof jit_views / 8];
};

static program programs[PROGRAMS];
static struct world worlds[THREADS];
static volatile LONG working = THREADS, wrong, disturbed;

static void barrier(const void *call)
{
    (void)call;
}

static const struct help help = {0, 0, 0, 0, 0, barrier, 0, 0, 0};
static const volatile unsigned never;

static unsigned mix(unsigned hash, unsigned x)
{
    hash = (hash ^ x) * 0x01000193u;
    return hash << 5 | hash >> 27;
}

static unsigned run(struct world *w, unsigned n)
{
    unsigned long long start = (ULONG_PTR)w->memory;
    unsigned live = jit_programs[n].live, helpers = jit_programs[n].helpers, counts, hash, i, k;
    struct call c;

    memcpy(w->memory, jit_memory, sizeof jit_memory);
    memcpy(w->root, jit_root, sizeof jit_root);
    memcpy(w->views, jit_views, sizeof jit_views);
    /* A view's first word is where it starts, its last its counter. */
    for (i = 0; i < sizeof jit_views / 8; i += 8)
        for (k = 0; k < 8; k += 7)
            if (w->views[i + k])
                w->views[i + k] += start - 1;
    w->root[4] = (unsigned)(start + 1024);
    w->root[5] = (unsigned)((start + 1024) >> 32);
    for (i = 0; i < jit_programs[n].outputs * 8; i++)
        w->outputs[i / 8][i % 8] = 0x0bad0bad;
    memset(w->scratch, 0, sizeof w->scratch);
    memset(&c, 0, sizeof c);
    c.live = live;
    c.helpers = helpers;
    c.inputs = jit_inputs;
    c.outputs = w->outputs[0];
    c.system = jit_system;
    c.root = w->root;
    c.views = w->views;
    c.shared = (unsigned char *)w->memory + SHARED_AT;
    c.scratch = (unsigned char *)w->scratch;
    c.help = &help;
    c.stop = &never;
    programs[n](&c);

    counts = live & ~helpers;
    hash = mix(0, c.killed & counts);
    counts &= ~c.killed;
    for (i = 0; i < jit_programs[n].outputs * 8; i++) {
        unsigned x = w->outputs[i / 8][i % 8];
        if ((x & 0x7fffffff) > 0x7f800000)
            x = 0x7fc00000; /* any NaN */
        hash = mix(hash, counts >> i % 8 & 1 ? x : 0);
    }
    for (i = 0; i < sizeof jit_memory / 4; i++)
        hash = mix(hash, w->memory[i]);
    return hash;
}

static DWORD WINAPI work(void *arg)
{
    struct world *w = arg;
    unsigned mxcsr = _mm_getcsr(), round, n;

    for (round = 0; round < ROUNDS; round++)
        for (n = 0; n < PROGRAMS; n++)
            if (run(w, n) != jit_programs[n].right || _mm_getcsr() != mxcsr)
                InterlockedIncrement(&wrong);
    InterlockedDecrement(&working);
    return 0;
}

/* Thirds, rounded up: the same every time, whoever else runs. */
static DWORD WINAPI disturb(void *arg)
{
    __m128 sum, first = _mm_setzero_ps();
    int started = 0, i;

    (void)arg;
    _mm_setcsr(0x5f80);
    while (working) {
        sum = _mm_set_ps(1, 2, 4, 5);
        for (i = 0; i < 2000; i++)
            sum = _mm_add_ps(_mm_div_ps(sum, _mm_set1_ps(3)), _mm_set_ps(1, 2, 3, 4));
        if (!started++)
            first = sum;
        else if (_mm_movemask_ps(_mm_cmpeq_ps(sum, first)) != 15)
            InterlockedIncrement(&disturbed);
    }
    return 0;
}

int main(void)
{
    HANDLE threads[2 * THREADS];
    unsigned n, i;
    DWORD old;

    if (!IsProcessorFeaturePresent(40 /* PF_AVX2_INSTRUCTIONS_AVAILABLE */)) {
        printf("no AVX2 here\n");
        return 1;
    }
    for (n = 0; n < PROGRAMS; n++) {
        void *p = VirtualAlloc(NULL, jit_programs[n].bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if (!p)
            return 2;
        memcpy(p, jit_programs[n].code, jit_programs[n].bytes);
        if (!VirtualProtect(p, jit_programs[n].bytes, PAGE_EXECUTE_READ, &old) || !FlushInstructionCache(GetCurrentProcess(), p, jit_programs[n].bytes))
            return 3;
        programs[n] = (program)p;
        printf("program %u alone: %s\n", n, run(&worlds[0], n) == jit_programs[n].right ? "right" : "WRONG");
    }
    fflush(stdout);
    for (i = 0; i < 2 * THREADS; i++)
        threads[i] = CreateThread(NULL, 0, i < THREADS ? work : disturb, i < THREADS ? &worlds[i] : NULL, 0, NULL);
    WaitForMultipleObjects(2 * THREADS, threads, TRUE, INFINITE);
    printf("%u threads, %u runs each beside others: %ld wrong, %ld sums disturbed\n", THREADS, (unsigned)(ROUNDS * PROGRAMS), wrong, disturbed);
    return wrong || disturbed;
}
