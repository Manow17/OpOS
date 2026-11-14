/* Frame-based exception handlers: __try/__except filters, which the frame
   search finds by walking the stack after the vectored handlers. Every
   filter here returns EXCEPTION_CONTINUE_EXECUTION or
   EXCEPTION_CONTINUE_SEARCH, so no __except block runs (that needs the
   stack unwound to it, which is not tested here), and a __finally block
   runs only when its __try ends normally.

   The last part raises a noncontinuable exception whose filter tries to
   continue it: STATUS_NONCONTINUABLE_EXCEPTION follows, nothing takes it,
   and the process ends with that code (0xC0000025).

   MSVC only: MinGW's C compiler has no __try. The /MT build has
   Microsoft's own __C_specific_handler (linked from libvcruntime) running
   on top of the system's frame search; the /MD build uses
   vcruntime140.dll's. Only what does not depend on addresses is printed. */
// toolchains: mt md
#include <windows.h>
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

/* The handlers and filters that ran, in order: one letter each. */
static char trail[200];

static void mark(char c)
{
    size_t n = strlen(trail);
    if (n + 1 < sizeof trail) {
        trail[n] = c;
        trail[n + 1] = 0;
    }
}

static void show_trail(const char *what)
{
    printf("%s: %s\n", what, trail);
    trail[0] = 0;
}

static ULONG_PTR args[4];

/* What a recording filter saw last. */
static EXCEPTION_RECORD rec;
static CONTEXT ctx;
static DWORD64 filter_local;

/* Records the exception, marks `letter` and returns `answer`. */
NOINLINE static LONG seen(EXCEPTION_POINTERS *p, char letter, LONG answer)
{
    volatile int local = 0;
    rec = *p->ExceptionRecord;
    ctx = *p->ContextRecord;
    filter_local = (DWORD64)&local;
    mark(letter);
    return answer;
}

/* Marks `letter`; continues the exception `want`, passes on others. */
NOINLINE static LONG by_code(DWORD code, DWORD want, char letter)
{
    mark(letter);
    return code == want ? EXCEPTION_CONTINUE_EXECUTION : EXCEPTION_CONTINUE_SEARCH;
}

static DWORD64 raiser_local;

NOINLINE static void raise_it(DWORD code, DWORD flags, DWORD count, const ULONG_PTR *a)
{
    volatile int local = 0;
    raiser_local = (DWORD64)&local;
    RaiseException(code, flags, count, a);
    local++;
}

/* ------------------------------------------------ a filter continues -- */

/* The filter sets one of this function's variables (through the frame it
   is given), which ends the loop. */
NOINLINE static void fixed_by_filter(void)
{
    volatile int fixed = 0;
    volatile int raises = 0;
    __try {
        while (!fixed && raises < 3) {
            raises++;
            raise_it(0xE0001000, 0, 2, args);
        }
    } __except (fixed = 1, seen(GetExceptionInformation(), 'f', EXCEPTION_CONTINUE_EXECUTION)) {
        printf("the __except block ran\n");
    }
    printf("raises: %d; the filter set the function's variable: %s\n", raises, yes(fixed));
    printf("code %08lx flags %08lx, %lu arguments, as passed %s\n", rec.ExceptionCode, rec.ExceptionFlags, rec.NumberParameters,
           yes(rec.ExceptionInformation[0] == args[0] && rec.ExceptionInformation[1] == args[1]));
    printf("address outside the program: %s, the context's rip: %s; context has control and integer registers: %s\n", yes(!in_image((DWORD64)rec.ExceptionAddress)),
           yes((DWORD64)rec.ExceptionAddress == ctx.Rip), yes((ctx.ContextFlags & CONTEXT_FULL) == CONTEXT_FULL));
    printf("context's stack between the filter's and the raiser's: %s\n", yes(ctx.Rsp > filter_local && ctx.Rsp < raiser_local));
}

/* The filter writes through the pointer the exception carries. */
NOINLINE static void raise_for_value(void)
{
    volatile int value = 0;
    ULONG_PTR a[1];
    a[0] = (ULONG_PTR)&value;
    RaiseException(0xE0001001, 0, 1, a);
    printf("the filter wrote through the exception's argument: %d\n", value);
}

static LONG write_through(EXCEPTION_POINTERS *p)
{
    *(volatile int *)p->ExceptionRecord->ExceptionInformation[0] = 42;
    mark('w');
    return EXCEPTION_CONTINUE_EXECUTION;
}

NOINLINE static void fixed_through_argument(void)
{
    __try {
        raise_for_value();
    } __except (write_through(GetExceptionInformation())) {
        printf("the __except block ran\n");
    }
}

/* Values that live across each raise in callee-saved registers (integer
   and XMM) or on the stack; computed again without raising. */
NOINLINE static unsigned long long churn(int rounds, int raise)
{
    unsigned a = 1, b = 2, c = 3, d = 5, e = 7, f = 11, g = 13;
    double x = 1.5, y = 2.25, z = 0.125, w = 3.0;
    for (int i = 0; i < rounds; i++) {
        if (raise)
            RaiseException(0xE0001100 + i, 0, 0, NULL);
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
    return (unsigned long long)a ^ ((unsigned long long)b << 3) ^ ((unsigned long long)c << 7) ^ ((unsigned long long)d << 11) ^ ((unsigned long long)e << 13) ^
           ((unsigned long long)f << 17) ^ ((unsigned long long)g << 19) ^ (unsigned long long)(x * 1e6) ^ ((unsigned long long)(y * 1e6) << 5) ^
           ((unsigned long long)(z * 1e6) << 9) ^ ((unsigned long long)(w * 1e6) << 15);
}

NOINLINE static void registers_kept(void)
{
    volatile int count = 0;
    unsigned long long with = 0, without = churn(50, 0);
    __try {
        with = churn(50, 1);
    } __except (count++, EXCEPTION_CONTINUE_EXECUTION) {
        printf("the __except block ran\n");
    }
    printf("50 raises in a loop, continued by the filter %d times: values kept in registers %s (%016llx)\n", count, yes(with == without), with);
}

/* -------------------------------------------- nested in one function -- */

NOINLINE static void nested_here(void)
{
    __try {
        __try {
            raise_it(0xE0002000, 0, 0, NULL);
            mark('-');
            __try {
                raise_it(0xE0002001, 0, 0, NULL);
            } __except (seen(GetExceptionInformation(), '3', EXCEPTION_CONTINUE_SEARCH)) {
                printf("the __except block ran\n");
            }
            mark('-');
        } __except (seen(GetExceptionInformation(), '2', EXCEPTION_CONTINUE_SEARCH)) {
            printf("the __except block ran\n");
        }
        mark('-');
        raise_it(0xE0002002, 0, 0, NULL);
    } __except (seen(GetExceptionInformation(), '1', EXCEPTION_CONTINUE_EXECUTION)) {
        printf("the __except block ran\n");
    }
}

/* Each filter continues only its own exception. */
NOINLINE static void by_code_here(void)
{
    __try {
        __try {
            raise_it(0xE0002100, 0, 0, NULL);
            raise_it(0xE0002101, 0, 0, NULL);
        } __except (by_code(GetExceptionCode(), 0xE0002100, 'i')) {
            printf("the __except block ran\n");
        }
    } __except (by_code(GetExceptionCode(), 0xE0002101, 'o')) {
        printf("the __except block ran\n");
    }
}

/* ------------------------------------------------- across functions -- */

/* No __try here: a frame without a handler. */
NOINLINE static void level_d(void)
{
    raise_it(0xE0003000, 0, 0, NULL);
    mark('-');
}

NOINLINE static void level_c(void)
{
    __try {
        level_d();
    } __except (seen(GetExceptionInformation(), 'c', EXCEPTION_CONTINUE_SEARCH)) {
        printf("the __except block ran\n");
    }
}

NOINLINE static void level_b(void)
{
    __try {
        level_c();
    } __except (seen(GetExceptionInformation(), 'b', EXCEPTION_CONTINUE_SEARCH)) {
        printf("the __except block ran\n");
    }
}

NOINLINE static void level_a(void)
{
    __try {
        level_b();
    } __except (seen(GetExceptionInformation(), 'a', EXCEPTION_CONTINUE_EXECUTION)) {
        printf("the __except block ran\n");
    }
}

/* The __try here has ended when the raise happens: its filter is not
   asked. */
NOINLINE static void tried_before(void)
{
    __try {
        mark('t');
    } __except (seen(GetExceptionInformation(), 'X', EXCEPTION_CONTINUE_EXECUTION)) {
        printf("the __except block ran\n");
    }
    raise_it(0xE0003001, 0, 0, NULL);
}

NOINLINE static void around_tried_before(void)
{
    __try {
        tried_before();
    } __except (seen(GetExceptionInformation(), 'A', EXCEPTION_CONTINUE_EXECUTION)) {
        printf("the __except block ran\n");
    }
}

/* One __try per level of recursion; each filter records its own n. */
static int depths[64];
static int depth_count;

static LONG at_depth(int n)
{
    if (depth_count < 64)
        depths[depth_count++] = n;
    return EXCEPTION_CONTINUE_SEARCH;
}

NOINLINE static void deep(int n)
{
    __try {
        if (n == 0)
            raise_it(0xE0003002, 0, 0, NULL);
        else
            deep(n - 1);
    } __except (at_depth(n)) {
        printf("the __except block ran\n");
    }
}

NOINLINE static void around_deep(void)
{
    __try {
        deep(40);
    } __except (seen(GetExceptionInformation(), 'D', EXCEPTION_CONTINUE_EXECUTION)) {
        printf("the __except block ran\n");
    }
    int in_order = depth_count == 41;
    for (int i = 0; i < depth_count; i++)
        if (depths[i] != i)
            in_order = 0;
    printf("41 levels of recursion: %d filters asked, innermost first, each with its own frame: %s\n", depth_count, yes(in_order));
}

/* --------------------------------------------------------- __finally -- */

NOINLINE static void with_finally(void)
{
    __try {
        __try {
            raise_it(0xE0004000, 0, 0, NULL);
            mark('-');
        } __finally {
            mark(AbnormalTermination() ? '!' : 'F');
        }
    } __except (seen(GetExceptionInformation(), 'o', EXCEPTION_CONTINUE_EXECUTION)) {
        printf("the __except block ran\n");
    }
}

/* ------------------------------------------------------------- order -- */

static LONG CALLBACK vectored(EXCEPTION_POINTERS *p)
{
    (void)p;
    mark('v');
    return EXCEPTION_CONTINUE_SEARCH;
}

/* Continues e0005001 itself. */
static LONG CALLBACK vectored_takes(EXCEPTION_POINTERS *p)
{
    mark('V');
    return p->ExceptionRecord->ExceptionCode == 0xE0005001 ? EXCEPTION_CONTINUE_EXECUTION : EXCEPTION_CONTINUE_SEARCH;
}

static LONG CALLBACK continued(EXCEPTION_POINTERS *p)
{
    (void)p;
    mark('k');
    return EXCEPTION_CONTINUE_SEARCH;
}

static LONG WINAPI top_level(EXCEPTION_POINTERS *p)
{
    (void)p;
    mark('T');
    return EXCEPTION_CONTINUE_EXECUTION;
}

NOINLINE static void ordered(DWORD code, LONG outer_answer)
{
    __try {
        __try {
            raise_it(code, 0, 0, NULL);
        } __except (seen(GetExceptionInformation(), 'i', EXCEPTION_CONTINUE_SEARCH)) {
            printf("the __except block ran\n");
        }
    } __except (seen(GetExceptionInformation(), 'o', outer_answer)) {
        printf("the __except block ran\n");
    }
}

static DWORD WINAPI thread_main(void *unused)
{
    (void)unused;
    __try {
        raise_it(0xE0005100, 0, 0, NULL);
    } __except (seen(GetExceptionInformation(), 'h', EXCEPTION_CONTINUE_EXECUTION)) {
        printf("the __except block ran\n");
    }
    return 0;
}

/* -------------------------------------------- a filter that raises -- */

static DWORD inner_flags;

static LONG raises_too(EXCEPTION_POINTERS *p)
{
    (void)p;
    mark('(');
    __try {
        raise_it(0xE0006001, 0, 0, NULL);
    } __except (seen(GetExceptionInformation(), 'n', EXCEPTION_CONTINUE_EXECUTION)) {
        printf("the __except block ran\n");
    }
    inner_flags = rec.ExceptionFlags;
    mark(')');
    return EXCEPTION_CONTINUE_EXECUTION;
}

NOINLINE static void filter_raises(void)
{
    __try {
        raise_it(0xE0006000, 0, 0, NULL);
    } __except (raises_too(GetExceptionInformation())) {
        printf("the __except block ran\n");
    }
}

/* ---------------------------------------------------- noncontinuable -- */

static EXCEPTION_RECORD first, nested;

static LONG nc_inner(EXCEPTION_POINTERS *p)
{
    PEXCEPTION_RECORD r = p->ExceptionRecord;
    if (r->ExceptionCode == 0xE0007000) {
        first = *r;
        mark('i');
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    if (r->ExceptionCode == STATUS_NONCONTINUABLE_EXCEPTION) {
        nested = *r;
        mark('I');
    } else {
        mark('?');
    }
    return EXCEPTION_CONTINUE_SEARCH;
}

static LONG nc_outer(EXCEPTION_POINTERS *p)
{
    mark(p->ExceptionRecord->ExceptionCode == STATUS_NONCONTINUABLE_EXCEPTION ? 'O' : 'o');
    return EXCEPTION_CONTINUE_SEARCH;
}

static LONG CALLBACK nc_vectored(EXCEPTION_POINTERS *p)
{
    mark(p->ExceptionRecord->ExceptionCode == STATUS_NONCONTINUABLE_EXCEPTION ? 'V' : 'v');
    return EXCEPTION_CONTINUE_SEARCH;
}

static LONG WINAPI last_filter(EXCEPTION_POINTERS *p)
{
    PEXCEPTION_RECORD r = p->ExceptionRecord;
    mark(r->ExceptionCode == STATUS_NONCONTINUABLE_EXCEPTION ? 'T' : 't');
    show_trail("vectored, inner filter continues; then for c0000025 vectored, inner, outer, top-level filter");
    printf("first: code %08lx flags %08lx\n", first.ExceptionCode, first.ExceptionFlags);
    printf("then: code %08lx flags %08lx, %lu arguments, address outside the program: %s, nested record %s\n", nested.ExceptionCode, nested.ExceptionFlags,
           nested.NumberParameters, yes(!in_image((DWORD64)nested.ExceptionAddress)), nested.ExceptionRecord ? "set" : "null");
    printf("the top-level filter saw code %08lx; passing it on\n", r->ExceptionCode);
    fflush(stdout);
    return EXCEPTION_CONTINUE_SEARCH;
}

NOINLINE static void noncontinuable(void)
{
    __try {
        __try {
            raise_it(0xE0007000, EXCEPTION_NONCONTINUABLE, 0, NULL);
            printf("the raise returned\n");
        } __except (nc_inner(GetExceptionInformation())) {
            printf("the __except block ran\n");
        }
    } __except (nc_outer(GetExceptionInformation())) {
        printf("the __except block ran\n");
    }
}

int main(void)
{
    image_lo = (DWORD64)GetModuleHandleA(NULL);
    const IMAGE_NT_HEADERS *nt = (const IMAGE_NT_HEADERS *)(image_lo + ((const IMAGE_DOS_HEADER *)image_lo)->e_lfanew);
    image_hi = image_lo + nt->OptionalHeader.SizeOfImage;
    for (int i = 0; i < 4; i++)
        args[i] = 0x7000 + 0x111 * (ULONG_PTR)i;

    printf("== a filter continues\n");
    fixed_by_filter();
    show_trail("filters");
    fixed_through_argument();
    show_trail("filters");
    registers_kept();

    printf("== nested in one function\n");
    nested_here();
    show_trail("inner passes on to outer; then inmost, middle, outer; then outer alone");
    by_code_here();
    show_trail("each continues its own");

    printf("== across functions\n");
    level_a();
    show_trail("c, b pass on, a continues");
    around_tried_before();
    show_trail("a __try that has ended is not asked");
    around_deep();
    show_trail("the outermost continues");

    printf("== __finally\n");
    with_finally();
    show_trail("filter, then the __finally block as the __try ends");

    printf("== order\n");
    PVOID hv = AddVectoredExceptionHandler(0, vectored);
    PVOID hw = AddVectoredExceptionHandler(0, vectored_takes);
    PVOID hk = AddVectoredContinueHandler(0, continued);
    ordered(0xE0005000, EXCEPTION_CONTINUE_EXECUTION);
    show_trail("vectored handlers, inner filter, outer filter continues, continue handler");
    ordered(0xE0005001, EXCEPTION_CONTINUE_EXECUTION);
    show_trail("a vectored handler continues: no filter asked");
    LPTOP_LEVEL_EXCEPTION_FILTER previous = SetUnhandledExceptionFilter(top_level);
    ordered(0xE0005002, EXCEPTION_CONTINUE_SEARCH);
    show_trail("both filters pass on: the top-level filter continues");
    SetUnhandledExceptionFilter(previous);
    HANDLE th = CreateThread(NULL, 0, thread_main, NULL, 0, NULL);
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);
    show_trail("on another thread");

    printf("== a filter that raises\n");
    filter_raises();
    show_trail("the filter's own __try takes its exception");
    printf("inner exception: code %08lx flags %08lx\n", rec.ExceptionCode, inner_flags);
    RemoveVectoredExceptionHandler(hv);
    RemoveVectoredExceptionHandler(hw);
    RemoveVectoredContinueHandler(hk);

    printf("== noncontinuable\n");
    AddVectoredExceptionHandler(0, nc_vectored);
    SetUnhandledExceptionFilter(last_filter);
    noncontinuable();
    printf("still running\n");
    return 0;
}
