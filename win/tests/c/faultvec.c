/* Exceptions the processor raises, taken by vectored handlers: a handler
   catches an integer divide by zero, steps over the divide instruction
   (decoding its length) with a quotient of its choosing in RAX, and lets
   the program continue; the continue handlers run after it.

   A single-step trap (the trap flag set by the program) reaches a
   vectored handler once: the context it sees has the trap flag clear, so
   continuing does not step again.

   The last part writes through a null pointer with no handler to take it
   (the vectored handler sees it and passes; there is no top-level filter):
   the process ends with the fault's status, 0xC0000005, as on Windows.

   Built with all four toolchains: nothing here needs __try. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#ifdef _MSC_VER
#include <intrin.h>
#endif

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

static volatile int zero = 0;
static volatile int seven = 7;
static int *volatile null_pointer = NULL;

/* The length of the div or idiv instruction at `p` ([66] [REX] F6/F7 with
   ModRM reg 6 or 7, then SIB and displacement as the ModRM says); 0 if it
   is not one. */
static int divide_length(const unsigned char *p)
{
    int n = 0;
    if (p[n] == 0x66)
        n++;
    if ((p[n] & 0xF0) == 0x40)
        n++;
    if (p[n] != 0xF6 && p[n] != 0xF7)
        return 0;
    n++;
    unsigned char modrm = p[n++];
    int mod = modrm >> 6, reg = (modrm >> 3) & 7, rm = modrm & 7;
    if (reg != 6 && reg != 7)
        return 0;
    if (mod != 3 && rm == 4) {
        unsigned char sib = p[n++];
        if (mod == 0 && (sib & 7) == 5)
            n += 4;
    } else if (mod == 0 && rm == 5) {
        n += 4; /* rip-relative */
    }
    if (mod == 1)
        n += 1;
    else if (mod == 2)
        n += 4;
    return n;
}

static char trail[200];

static void mark(char c)
{
    size_t n = strlen(trail);
    if (n + 1 < sizeof trail) {
        trail[n] = c;
        trail[n + 1] = 0;
    }
}

static EXCEPTION_RECORD seen;
static int skipped;

/* Takes divide-by-zero faults, passes everything else. */
static LONG CALLBACK skip_divide(EXCEPTION_POINTERS *p)
{
    const EXCEPTION_RECORD *r = p->ExceptionRecord;
    CONTEXT *c = p->ContextRecord;
    if (r->ExceptionCode != EXCEPTION_INT_DIVIDE_BY_ZERO) {
        mark('p');
        printf("vectored handler: code %08lx flags %08lx, %lu parameters: %llx %llx; passes\n", r->ExceptionCode, r->ExceptionFlags, r->NumberParameters,
               (unsigned long long)r->ExceptionInformation[0], (unsigned long long)r->ExceptionInformation[1]);
        fflush(stdout);
        return EXCEPTION_CONTINUE_SEARCH;
    }
    mark('v');
    seen = *r;
    printf("vectored handler: code %08lx flags %08lx, nested record %s, %lu parameters; address is the context's rip: %s\n", r->ExceptionCode, r->ExceptionFlags,
           yes(r->ExceptionRecord != NULL), r->NumberParameters, yes((DWORD64)r->ExceptionAddress == c->Rip));
    int n = divide_length((const unsigned char *)c->Rip);
    printf("  at a divide instruction: %s\n", yes(n > 0));
    if (!n)
        return EXCEPTION_CONTINUE_SEARCH;
    c->Rip += n;
    c->Rax = 77;
    skipped++;
    return EXCEPTION_CONTINUE_EXECUTION;
}

static LONG CALLBACK on_continue(EXCEPTION_POINTERS *p)
{
    mark(p->ExceptionRecord->ExceptionCode == EXCEPTION_INT_DIVIDE_BY_ZERO ? 'c' : '?');
    return EXCEPTION_CONTINUE_SEARCH;
}

#ifdef _MSC_VER
#define NOINLINE __declspec(noinline)
#else
#define NOINLINE __attribute__((noinline))
#endif

NOINLINE static int divide(int a, int b)
{
    return a / b;
}

NOINLINE static unsigned divide_unsigned(unsigned a, unsigned b)
{
    return a / b;
}

static volatile LONG steps;
static volatile DWORD step_flags;
static volatile int sink;

static LONG CALLBACK on_step(PEXCEPTION_POINTERS e)
{
    if (e->ExceptionRecord->ExceptionCode != STATUS_SINGLE_STEP)
        return EXCEPTION_CONTINUE_SEARCH;
    if (steps == 0)
        step_flags = e->ContextRecord->EFlags;
    /* Should the flag stay set, stop after 50 steps. */
    if (InterlockedIncrement(&steps) > 50)
        e->ContextRecord->EFlags &= ~0x100u;
    return EXCEPTION_CONTINUE_EXECUTION;
}

static void set_trap_flag(void)
{
#ifdef _MSC_VER
    __writeeflags(__readeflags() | 0x100);
#else
    __asm__ volatile("pushfq\n\torq $0x100, (%%rsp)\n\tpopfq" ::: "memory", "cc");
#endif
}

int main(void)
{
    PVOID handler = AddVectoredExceptionHandler(1, skip_divide);
    PVOID cont = AddVectoredContinueHandler(1, on_continue);
    printf("handlers added: %s\n", yes(handler != NULL && cont != NULL));

    int q = seven / zero;
    printf("signed divide by zero: quotient %d\n", q);
    q = divide(seven, zero);
    printf("in a callee: quotient %d\n", q);
    unsigned u = divide_unsigned(10u, (unsigned)zero);
    printf("unsigned: quotient %u\n", u);
    long long big = (long long)seven * 1000000000000LL;
    long long qq = big / (long long)zero;
    printf("64-bit: quotient %lld\n", qq);
    printf("skipped %d divide(s); handlers ran: %s\n", skipped, trail);
    trail[0] = 0;

    /* A divide that does not fault is left alone. */
    printf("7 / 7 = %d; handlers ran: \"%s\"\n", divide(seven, seven), trail);

    printf("continue handler removed: %s\n", yes(RemoveVectoredContinueHandler(cont)));

    /* A single-step trap. */
    PVOID step = AddVectoredExceptionHandler(1, on_step);
    set_trap_flag();
    sink = 1;
    sink = 2;
    sink = 3;
    RemoveVectoredExceptionHandler(step);
    printf("single-step: %ld trap(s), trap flag in the handler's context: %s\n", steps, yes(step_flags & 0x100));

    /* Nothing takes this one: the process ends with its status. */
    SetUnhandledExceptionFilter(NULL);
    printf("writing through a null pointer\n");
    fflush(stdout);
    *null_pointer = 1;
    printf("still running\n");
    return 0;
}
