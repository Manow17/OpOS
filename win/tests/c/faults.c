/* Exceptions the processor raises, taken by __try/__except and __finally:
   integer divide by zero, reads and writes through bad pointers, running
   code in a data page, a call through a null function pointer, an illegal
   instruction (ud2) and a breakpoint (__debugbreak). Each goes from the kernel to ntdll's
   KiUserExceptionDispatcher and then through the same search as a
   software exception: filters see the record and the context of the
   faulting instruction, __except blocks run after the frames between are
   unwound (their __finally blocks run), and a filter may fix the context
   and continue. An exception a vectored handler raises while a fault is
   dispatched is searched for through the faulting frames too.

   Only codes, flags and ExceptionInformation values are printed (the
   addresses in it are fixed ones the program chose, or compared with what
   they should be), never addresses themselves.

   The last part divides by zero with nothing to take it: the frames are
   unwound (a __finally block runs) and the process ends with the fault's
   status (0xC0000094), as on Windows.

   MSVC only: MinGW's C compiler has no __try. faultvec.c has the part
   that all four builds run. */
// toolchains: mt md
#include <windows.h>
#include <intrin.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>

#define NOINLINE __declspec(noinline)

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

static DWORD64 image_lo, image_hi;

static int in_image(DWORD64 a)
{
    return a >= image_lo && a < image_hi;
}

/* What ran, in order: words. */
static char trail[600];

static void mark(const char *fmt, ...)
{
    char word[80];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(word, sizeof word, fmt, ap);
    va_end(ap);
    size_t n = strlen(trail);
    if (n + strlen(word) + 2 < sizeof trail) {
        if (n)
            trail[n++] = ' ';
        strcpy(trail + n, word);
    }
}

static void show(const char *what)
{
    printf("%s:\n  %s\n", what, trail);
    trail[0] = 0;
}

static volatile int zero = 0;
static int *volatile null_pointer = NULL;
/* Never mapped: Windows keeps the first 64 KiB of the address space free,
   and so does OpOS. */
#define BAD_ADDRESS 0x4440
/* Read from a variable, so that the address is in a register (the
   compiler cannot put it in the instruction). */
static const int *volatile bad_pointer = (const int *)BAD_ADDRESS;
static void (*volatile null_function)(void) = NULL;

/* What a filter saw last (copied: both are on the dispatcher's stack). */
static EXCEPTION_RECORD seen;
static CONTEXT seen_context;
static int filters;

NOINLINE static LONG take(EXCEPTION_POINTERS *p, LONG answer)
{
    seen = *p->ExceptionRecord;
    seen_context = *p->ContextRecord;
    filters++;
    return answer;
}

/* The record a filter saw, and how its address relates to the context. */
static void show_seen(const char *what)
{
    printf("%s: code %08lx flags %08lx, nested record %s, %lu parameters:", what, seen.ExceptionCode, seen.ExceptionFlags, yes(seen.ExceptionRecord != NULL),
           seen.NumberParameters);
    for (DWORD i = 0; i < seen.NumberParameters && i < EXCEPTION_MAXIMUM_PARAMETERS; i++)
        printf(" %llx", (unsigned long long)seen.ExceptionInformation[i]);
    printf("\n  address is the context's rip: %s, in the program: %s; context has control and integer registers: %s\n",
           yes((DWORD64)seen.ExceptionAddress == seen_context.Rip), yes(in_image((DWORD64)seen.ExceptionAddress)),
           yes((seen_context.ContextFlags & CONTEXT_FULL) == CONTEXT_FULL));
}

NOINLINE static int divide(int a, int b)
{
    return a / b;
}

NOINLINE static int read_at(const int *p)
{
    return *p;
}

NOINLINE static void write_at(int *p, int v)
{
    *p = v;
}

/* ------------------------------------------------------ __except blocks -- */

static void divide_by_zero(void)
{
    volatile int r = -1;
    /* In the function with the __try block. */
    __try {
        r = 7 / zero;
        printf("not reached\n");
    } __except (take(GetExceptionInformation(), EXCEPTION_EXECUTE_HANDLER)) {
        printf("__except block: code %08lx\n", GetExceptionCode());
    }
    show_seen("divide by zero here");
    /* In a function it calls. */
    __try {
        r = divide(7, zero);
        printf("not reached\n");
    } __except (take(GetExceptionInformation(), EXCEPTION_EXECUTE_HANDLER)) {
        printf("__except block: code %08lx\n", GetExceptionCode());
    }
    show_seen("divide by zero in a callee");
    printf("the result was never stored: %s\n", yes(r == -1));
}

/* A small function in a data page (the stack): running it is not allowed. */
NOINLINE static void run_data(void)
{
    volatile unsigned char code[16] = {0xC3};
    void (*f)(void) = (void (*)(void))(void *)code;
    f();
}

static void bad_pointers(void)
{
    volatile int r = -1;
    __try {
        r = *null_pointer;
    } __except (take(GetExceptionInformation(), EXCEPTION_EXECUTE_HANDLER)) {
        printf("__except block: code %08lx\n", GetExceptionCode());
    }
    show_seen("read through a null pointer");
    __try {
        write_at(null_pointer, 5);
    } __except (take(GetExceptionInformation(), EXCEPTION_EXECUTE_HANDLER)) {
        printf("__except block: code %08lx\n", GetExceptionCode());
    }
    show_seen("write through a null pointer, in a callee");
    __try {
        r = read_at(bad_pointer);
    } __except (take(GetExceptionInformation(), EXCEPTION_EXECUTE_HANDLER)) {
        printf("__except block: code %08lx\n", GetExceptionCode());
    }
    show_seen("read at 0x4440");
    __try {
        run_data();
    } __except (take(GetExceptionInformation(), EXCEPTION_EXECUTE_HANDLER)) {
        printf("__except block: code %08lx\n", GetExceptionCode());
    }
    /* The address is the code's, which is on the stack. */
    printf("run code on the stack: code %08lx, %lu parameters, kind %llx, at the faulting address %s, rip there %s\n", seen.ExceptionCode,
           seen.NumberParameters, (unsigned long long)seen.ExceptionInformation[0],
           yes(seen.ExceptionInformation[1] == (ULONG_PTR)seen.ExceptionAddress), yes(seen_context.Rip == (DWORD64)seen.ExceptionAddress));
    /* The fault is at address 0, with the return address on the stack. */
    __try {
        null_function();
    } __except (take(GetExceptionInformation(), EXCEPTION_EXECUTE_HANDLER)) {
        printf("__except block: code %08lx\n", GetExceptionCode());
    }
    printf("call through a null pointer: code %08lx, %lu parameters: %llx %llx, at address 0: %s, rip 0: %s\n", seen.ExceptionCode, seen.NumberParameters,
           (unsigned long long)seen.ExceptionInformation[0], (unsigned long long)seen.ExceptionInformation[1], yes(seen.ExceptionAddress == NULL),
           yes(seen_context.Rip == 0));
    printf("nothing was read: %s\n", yes(r == -1));
}

/* Filters that pass, then one that takes it, then the block: the search
   goes through every frame from the faulting one outwards. */
NOINLINE static void passes_inner(void)
{
    __try {
        write_at(null_pointer, 1);
    } __except (mark("inner-filter"), EXCEPTION_CONTINUE_SEARCH) {
        mark("not-reached");
    }
}

NOINLINE static void passes_middle(void)
{
    __try {
        passes_inner();
    } __except (mark("middle-filter(%08lx)", GetExceptionCode()), EXCEPTION_CONTINUE_SEARCH) {
        mark("not-reached");
    }
}

static void search_order(void)
{
    __try {
        passes_middle();
    } __except (mark("outer-filter"), EXCEPTION_EXECUTE_HANDLER) {
        mark("block");
    }
    show("filters, innermost first, then the block");
}

/* ---------------------------------------- a filter fixes the context -- */

static int good_value = 1234;
static int fixed_registers;

/* The faulting read used a register holding BAD_ADDRESS: point it at a
   real variable and run the read again. */
NOINLINE static LONG fix_pointer(EXCEPTION_POINTERS *p)
{
    const EXCEPTION_RECORD *r = p->ExceptionRecord;
    CONTEXT *c = p->ContextRecord;
    filters++;
    if (r->ExceptionCode != EXCEPTION_ACCESS_VIOLATION || r->NumberParameters != 2 || r->ExceptionInformation[1] != BAD_ADDRESS)
        return EXCEPTION_CONTINUE_SEARCH;
    DWORD64 *regs[] = {&c->Rax, &c->Rcx, &c->Rdx, &c->Rbx, &c->Rbp, &c->Rsi, &c->Rdi, &c->R8, &c->R9, &c->R10, &c->R11, &c->R12, &c->R13, &c->R14, &c->R15};
    int n = 0;
    for (int i = 0; i < (int)(sizeof regs / sizeof regs[0]); i++) {
        if (*regs[i] == BAD_ADDRESS) {
            *regs[i] = (DWORD64)&good_value;
            n++;
        }
    }
    fixed_registers += n;
    return n ? EXCEPTION_CONTINUE_EXECUTION : EXCEPTION_CONTINUE_SEARCH;
}

static void fixed_and_continued(void)
{
    volatile int r = -1;
    filters = 0;
    __try {
        __try {
            r = read_at(bad_pointer);
            r += 1;
        } __except (fix_pointer(GetExceptionInformation())) {
            printf("not reached\n");
        }
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        printf("the filter could not fix it: code %08lx\n", GetExceptionCode());
    }
    printf("the filter pointed the register at a variable and continued: read %d (+1), filter ran %d time(s), a register fixed: %s\n", r, filters,
           yes(fixed_registers > 0));
}

/* ---------------------------------------- __finally while a fault unwinds -- */

NOINLINE static void finally_inner(void)
{
    __try {
        mark("inner-try");
        write_at(null_pointer, 1);
        mark("not-reached");
    } __finally {
        mark("inner-finally(abnormal=%d)", AbnormalTermination());
    }
}

NOINLINE static void finally_middle(void)
{
    __try {
        __try {
            finally_inner();
        } __finally {
            mark("middle-finally-1(abnormal=%d)", AbnormalTermination());
        }
    } __finally {
        mark("middle-finally-2(abnormal=%d)", AbnormalTermination());
    }
}

/* The fault is in the __try block itself here. */
NOINLINE static int finally_here(void)
{
    volatile int r = 0;
    __try {
        r = 1 / zero;
    } __finally {
        mark("here-finally(abnormal=%d)", AbnormalTermination());
    }
    return r;
}

static void finally_on_fault(void)
{
    __try {
        finally_middle();
    } __except (mark("filter(%08lx)", GetExceptionCode()), EXCEPTION_EXECUTE_HANDLER) {
        mark("block(%08lx)", GetExceptionCode());
    }
    show("an access violation two calls down");
    __try {
        finally_here();
    } __except (mark("filter(%08lx)", GetExceptionCode()), EXCEPTION_EXECUTE_HANDLER) {
        mark("block(%08lx)", GetExceptionCode());
    }
    show("a divide by zero inside the __try/__finally");
}

/* Registers live across the unwind of a fault are kept (see unwind.c). */
static unsigned seed = 3;

static unsigned long long fold(unsigned a, unsigned b, unsigned c, unsigned d, unsigned e, unsigned f, unsigned g, double x, double y, double z, double w)
{
    return (unsigned long long)a ^ ((unsigned long long)b << 3) ^ ((unsigned long long)c << 7) ^ ((unsigned long long)d << 11) ^ ((unsigned long long)e << 13) ^
           ((unsigned long long)f << 17) ^ ((unsigned long long)g << 19) ^ (unsigned long long)(x * 1e6) ^ ((unsigned long long)(y * 1e6) << 5) ^
           ((unsigned long long)(z * 1e6) << 9) ^ ((unsigned long long)(w * 1e6) << 15);
}

/* Uses many registers, then divides by zero. */
NOINLINE static unsigned long long churn(int rounds)
{
    unsigned a = seed, b = seed + 2, c = seed + 3, d = seed + 5, e = seed + 7, f = seed + 11, g = seed + 13;
    double x = 1.5 * seed, y = 2.25 * seed, z = 0.125 * seed, w = 3.0 * seed;
    for (int i = 0; i < rounds; i++) {
        if (i == 20)
            a /= (unsigned)zero;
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

NOINLINE static unsigned long long churn_deeper(int levels)
{
    __try {
        if (levels)
            return churn_deeper(levels - 1) + 1;
        return churn(50);
    } __finally {
        seed += 0;
    }
}

static void registers_kept(void)
{
    unsigned a = seed * 11, b = seed * 12 + 1, c = seed * 13 + 2, d = seed * 14 + 3, e = seed * 15 + 4, f = seed * 16 + 5, g = seed * 17 + 6;
    double x = 0.5 * seed, y = 1.25 * seed, z = 2.75 * seed, w = 4.5 * seed;
    unsigned long long before = fold(a, b, c, d, e, f, g, x, y, z, w), got = 0;
    __try {
        got = churn_deeper(3);
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        mark("block(%08lx)", GetExceptionCode());
    }
    unsigned long long after = fold(a, b, c, d, e, f, g, x, y, z, w);
    show("registers");
    printf("values that lived across the unwind are intact: %s (%016llx); the call never returned: %s\n", yes(before == after), after, yes(got == 0));
}

/* ------------------------------------ illegal instruction, breakpoint -- */

static void illegal_instruction(void)
{
    __try {
        __ud2();
    } __except (take(GetExceptionInformation(), EXCEPTION_EXECUTE_HANDLER)) {
        printf("__except block: code %08lx\n", GetExceptionCode());
    }
    show_seen("ud2");
}

/* Continues after the int3 (the context's rip is the int3 itself). */
NOINLINE static LONG over_breakpoint(EXCEPTION_POINTERS *p)
{
    take(p, 0);
    if (p->ExceptionRecord->ExceptionCode != EXCEPTION_BREAKPOINT)
        return EXCEPTION_CONTINUE_SEARCH;
    mark("filter(rip at int3: %s)", yes(*(const unsigned char *)p->ContextRecord->Rip == 0xCC));
    p->ContextRecord->Rip += 1;
    return EXCEPTION_CONTINUE_EXECUTION;
}

static void breakpoint(void)
{
    __try {
        __debugbreak();
    } __except (take(GetExceptionInformation(), EXCEPTION_EXECUTE_HANDLER)) {
        printf("__except block: code %08lx\n", GetExceptionCode());
    }
    show_seen("__debugbreak");
    __try {
        mark("before");
        __debugbreak();
        mark("after");
    } __except (over_breakpoint(GetExceptionInformation())) {
        mark("not-reached");
    }
    show("a filter steps over the breakpoint");
}

/* ------------------------------------------------------- another thread -- */

static DWORD WINAPI thread_main(void *unused)
{
    (void)unused;
    DWORD code = 0;
    __try {
        write_at(null_pointer, 2);
    } __except (code = GetExceptionCode(), EXCEPTION_EXECUTE_HANDLER) {
        mark("thread-block");
    }
    return code;
}

/* ------------------------------------ raised while a fault is dispatched -- */

/* A vectored handler raises an exception of its own while a call through a
   null pointer is dispatched: that search goes back through the dispatcher
   to the faulting context, whose pc is 0, and on to the __except outside
   the call. */
static volatile int raise_once;

static LONG CALLBACK raise_on_fault(EXCEPTION_POINTERS *p)
{
    if (p->ExceptionRecord->ExceptionCode == EXCEPTION_ACCESS_VIOLATION && raise_once) {
        raise_once = 0;
        mark("vectored(%08lx, rip 0: %s)-raises", p->ExceptionRecord->ExceptionCode, yes(p->ContextRecord->Rip == 0));
        RaiseException(0xE0000001, 0, 0, NULL);
        mark("not-reached");
    }
    return EXCEPTION_CONTINUE_SEARCH;
}

NOINLINE static int call_null(void)
{
    null_function();
    return 5;
}

static void raised_while_dispatching(void)
{
    PVOID h = AddVectoredExceptionHandler(1, raise_on_fault);
    raise_once = 1;
    __try {
        mark("result-%d", call_null());
    } __except (mark("filter(%08lx)", GetExceptionCode()), GetExceptionCode() == 0xE0000001 ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        mark("__except(%08lx)", GetExceptionCode());
    }
    RemoveVectoredExceptionHandler(h);
    show("raised by a vectored handler while a call through a null pointer is dispatched");
}

/* ------------------------------------------------------ nothing takes it -- */

static LONG WINAPI last_filter(EXCEPTION_POINTERS *p)
{
    printf("top-level filter: code %08lx, passes\n", p->ExceptionRecord->ExceptionCode);
    fflush(stdout);
    return EXCEPTION_CONTINUE_SEARCH;
}

NOINLINE static void unhandled(void)
{
    volatile int r = 0;
    __try {
        r = divide(1, zero);
    } __finally {
        printf("__finally (abnormal %d) runs before the process ends\n", AbnormalTermination());
        fflush(stdout);
    }
}

int main(void)
{
    image_lo = (DWORD64)GetModuleHandleA(NULL);
    const IMAGE_NT_HEADERS *nt = (const IMAGE_NT_HEADERS *)(image_lo + ((const IMAGE_DOS_HEADER *)image_lo)->e_lfanew);
    image_hi = image_lo + nt->OptionalHeader.SizeOfImage;

    printf("== __except blocks\n");
    divide_by_zero();
    bad_pointers();
    search_order();

    printf("== a filter fixes the context\n");
    fixed_and_continued();

    printf("== __finally while a fault unwinds\n");
    finally_on_fault();
    registers_kept();

    printf("== illegal instruction and breakpoint\n");
    illegal_instruction();
    breakpoint();

    printf("== another thread\n");
    HANDLE th = CreateThread(NULL, 0, thread_main, NULL, 0, NULL);
    WaitForSingleObject(th, INFINITE);
    DWORD code = 0;
    GetExitCodeThread(th, &code);
    CloseHandle(th);
    show("in a thread");
    printf("thread result %08lx\n", code);

    printf("== an exception raised while a fault at address 0 is dispatched\n");
    raised_while_dispatching();

    printf("== nothing takes it\n");
    SetUnhandledExceptionFilter(last_filter);
    fflush(stdout);
    unhandled();
    printf("still running\n");
    return 0;
}
