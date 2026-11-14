/* Unwinding: a __try/__except block that takes an exception (the frames
   between are unwound, their __finally blocks run), __finally blocks
   on the normal way out and on the way out of an exception, RtlUnwindEx,
   RtlUnwind and longjmp across frames.

   Every step marks what runs in `trail`, in order, and prints it after;
   the same order is what Windows shows (this program runs on both and
   the outputs are compared). MSVC only: MinGW's C compiler has no __try.
   The /MT build has Microsoft's own __C_specific_handler (linked from
   libvcruntime), which starts the unwinds through kernel32's RtlUnwindEx;
   the /MD build uses vcruntime140.dll's.

   The last part raises an exception nothing takes: the top-level filter
   passes, the frames are unwound (their __finally blocks run) and the
   process ends with the exception code (0xE0010099). */
// toolchains: mt md
#include <windows.h>
#include <intrin.h>
#include <setjmp.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>

#define NOINLINE __declspec(noinline)

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

/* What ran, in order: words. */
static char trail[800];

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

/* The exception a filter last saw (copied: the record is on the stack of
   the dispatcher). */
static EXCEPTION_RECORD seen;

NOINLINE static LONG take(EXCEPTION_POINTERS *p, const char *who, LONG answer)
{
    seen = *p->ExceptionRecord;
    mark("%s-filter", who);
    return answer;
}

/* ----------------------------------------------- an __except block runs -- */

NOINLINE static void basic_except(void)
{
    ULONG_PTR a[3] = {0x1111, 0x2222, 0x3333};
    volatile int ran_on = 0;
    DWORD code = 0;
    __try {
        RaiseException(0xE0010001, 0, 3, a);
        ran_on = 1;
    } __except (take(GetExceptionInformation(), "basic", EXCEPTION_EXECUTE_HANDLER)) {
        code = GetExceptionCode();
        mark("block");
    }
    mark("after");
    show("a filter answers EXECUTE_HANDLER: filter, block, the code after it");
    printf("GetExceptionCode() in the block: %08lx; the code after the raise ran: %s\n", code, yes(ran_on));
    printf("the filter saw code %08lx flags %08lx, %lu arguments, as passed: %s\n", seen.ExceptionCode, seen.ExceptionFlags, seen.NumberParameters,
           yes(seen.ExceptionInformation[0] == a[0] && seen.ExceptionInformation[1] == a[1] && seen.ExceptionInformation[2] == a[2]));
}

/* The filter is a comparison with GetExceptionCode(), or a constant. */
NOINLINE static void filter_forms(void)
{
    volatile int n = 0;
    __try {
        RaiseException(0xE0010002, 0, 0, NULL);
    } __except (GetExceptionCode() == 0xE0010002 ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        mark("compare");
        n++;
    }
    __try {
        RaiseException(0xE0010003, 0, 0, NULL);
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        mark("constant");
        n++;
    }
    __try {
        RaiseException(0xE0010004, EXCEPTION_NONCONTINUABLE, 0, NULL);
    } __except (1) {
        mark("noncontinuable");
        n++;
    }
    show("filters of other forms");
    printf("%d blocks ran\n", n);
}

/* The inner filter passes: the outer block runs, the inner one never. */
NOINLINE static void inner_passes(void)
{
    __try {
        __try {
            RaiseException(0xE0010005, 0, 0, NULL);
            mark("not-reached");
        } __except (take(GetExceptionInformation(), "inner", EXCEPTION_CONTINUE_SEARCH)) {
            mark("inner-block");
        }
        mark("not-reached");
    } __except (take(GetExceptionInformation(), "outer", EXCEPTION_EXECUTE_HANDLER)) {
        mark("outer-block");
    }
    mark("after");
    show("inner filter passes, outer takes it");
}

/* A second exception raised in the block goes to the next frame out. */
NOINLINE static void raise_in_block(void)
{
    __try {
        __try {
            RaiseException(0xE0010006, 0, 0, NULL);
        } __except (EXCEPTION_EXECUTE_HANDLER) {
            mark("block-one");
            RaiseException(0xE0010007, 0, 0, NULL);
            mark("not-reached");
        }
    } __except (take(GetExceptionInformation(), "outer", EXCEPTION_EXECUTE_HANDLER)) {
        mark("block-two");
    }
    show("an exception raised in an __except block");
    printf("the outer filter saw %08lx\n", seen.ExceptionCode);
}

/* ------------------------------------------------- __finally, no unwind -- */

NOINLINE static void finally_normal(void)
{
    __try {
        mark("body");
    } __finally {
        mark(AbnormalTermination() ? "abnormal" : "normal");
    }
    mark("after");
}

NOINLINE static void finally_leave(void)
{
    __try {
        mark("body");
        __leave;
        mark("not-reached");
    } __finally {
        mark(AbnormalTermination() ? "abnormal" : "normal");
    }
    mark("after");
}

NOINLINE static int finally_return(int n)
{
    __try {
        __try {
            if (n)
                return 7;
            mark("not-returned");
        } __finally {
            mark(AbnormalTermination() ? "inner-abnormal" : "inner-normal");
        }
    } __finally {
        mark(AbnormalTermination() ? "outer-abnormal" : "outer-normal");
    }
    return 8;
}

NOINLINE static void finally_loop(void)
{
    for (int i = 0; i < 5; i++) {
        __try {
            if (i == 1)
                continue;
            if (i == 3)
                break;
            mark("body%d", i);
        } __finally {
            mark(AbnormalTermination() ? "fin%d-abnormal" : "fin%d-normal", i);
        }
    }
    __try {
        goto out;
    } __finally {
        mark(AbnormalTermination() ? "goto-abnormal" : "goto-normal");
    }
out:
    mark("after");
}

/* ------------------------------------- __finally while an exception goes -- */

NOINLINE static void d(void)
{
    __try {
        mark("d-raise");
        RaiseException(0xE0010010, 0, 0, NULL);
        mark("not-reached");
    } __finally {
        mark(AbnormalTermination() ? "d-fin-abnormal" : "d-fin-normal");
    }
}

NOINLINE static void c(void)
{
    __try {
        d();
    } __except (mark("c-filter"), EXCEPTION_CONTINUE_SEARCH) {
        mark("c-block");
    }
}

NOINLINE static void b(void)
{
    __try {
        __try {
            c();
        } __finally {
            mark(AbnormalTermination() ? "b-fin-abnormal" : "b-fin-normal");
        }
    } __except (mark("b-filter"), GetExceptionCode() == 0xE0010010 ? EXCEPTION_EXECUTE_HANDLER : EXCEPTION_CONTINUE_SEARCH) {
        mark("b-block");
    }
    mark("b-after");
}

NOINLINE static void a(void)
{
    __try {
        b();
        mark("a-after-b");
    } __finally {
        mark(AbnormalTermination() ? "a-fin-abnormal" : "a-fin-normal");
    }
}

/* Several __finally blocks in one function, and an __except block around
   them. */
NOINLINE static void several(void)
{
    __try {
        __try {
            __try {
                __try {
                    RaiseException(0xE0010011, 0, 0, NULL);
                } __finally {
                    mark("fin1");
                }
            } __finally {
                mark("fin2");
            }
            mark("not-reached");
        } __except (mark("filter"), EXCEPTION_EXECUTE_HANDLER) {
            mark("block");
        }
    } __finally {
        mark(AbnormalTermination() ? "fin3-abnormal" : "fin3-normal");
    }
    mark("after");
}

/* A __try/__except of its own inside a __finally that runs during the
   unwind: the nested exception is handled in the __finally block. */
NOINLINE static void handled_in_finally(void)
{
    __try {
        __try {
            RaiseException(0xE0010012, 0, 0, NULL);
        } __finally {
            mark("fin-start");
            __try {
                RaiseException(0xE0010013, 0, 0, NULL);
                mark("not-reached");
            } __except (take(GetExceptionInformation(), "nested", EXCEPTION_EXECUTE_HANDLER)) {
                mark("nested-block");
            }
            mark("fin-end");
        }
    } __except (take(GetExceptionInformation(), "outer", EXCEPTION_EXECUTE_HANDLER)) {
        mark("outer-block");
    }
    mark("after");
}

/* One __try per level of recursion, a __finally at each. */
static int fins[128];
static int fin_count;
static int fin_abnormal;

NOINLINE static void recurse(int n)
{
    __try {
        if (n == 0)
            RaiseException(0xE0010014, 0, 0, NULL);
        else
            recurse(n - 1);
    } __finally {
        if (fin_count < 128)
            fins[fin_count++] = n;
        fin_abnormal += AbnormalTermination() ? 1 : 0;
    }
}

/* Where this call's return address is: the depth of the stack. */
NOINLINE static LONG_PTR depth_here(void)
{
    return (LONG_PTR)_AddressOfReturnAddress();
}

NOINLINE static void deep_unwind(void)
{
    LONG_PTR before = depth_here();
    __try {
        recurse(99);
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        mark("block");
    }
    int in_order = fin_count == 100;
    for (int i = 0; i < fin_count; i++)
        if (fins[i] != i)
            in_order = 0;
    show("100 levels of recursion");
    printf("%d __finally blocks ran, innermost first: %s; all abnormal: %s\n", fin_count, yes(in_order), yes(fin_abnormal == fin_count));
    printf("the stack is where it was: %s\n", yes(depth_here() == before));
    /* Many exceptions do not leak stack or anything else. */
    volatile int n = 0;
    for (int i = 0; i < 2000; i++) {
        __try {
            __try {
                RaiseException(0xE0010015, 0, 0, NULL);
            } __finally {
                n++;
            }
        } __except (EXCEPTION_EXECUTE_HANDLER) {
            n++;
        }
    }
    printf("2000 exceptions taken: %d blocks ran; the stack is where it was: %s\n", n, yes(depth_here() == before));
}

/* --------------------------------------------- registers across a unwind -- */

static volatile unsigned seed = 3;

NOINLINE static unsigned long long fold(unsigned a, unsigned b, unsigned c, unsigned d, unsigned e, unsigned f, unsigned g, double x, double y, double z, double w)
{
    return (unsigned long long)a ^ ((unsigned long long)b << 3) ^ ((unsigned long long)c << 7) ^ ((unsigned long long)d << 11) ^ ((unsigned long long)e << 13) ^
           ((unsigned long long)f << 17) ^ ((unsigned long long)g << 19) ^ (unsigned long long)(x * 1e6) ^ ((unsigned long long)(y * 1e6) << 5) ^
           ((unsigned long long)(z * 1e6) << 9) ^ ((unsigned long long)(w * 1e6) << 15);
}

/* Uses many registers, then raises. */
NOINLINE static unsigned long long churn(int rounds, int raise)
{
    unsigned a = seed, b = seed + 2, c = seed + 3, d = seed + 5, e = seed + 7, f = seed + 11, g = seed + 13;
    double x = 1.5 * seed, y = 2.25 * seed, z = 0.125 * seed, w = 3.0 * seed;
    for (int i = 0; i < rounds; i++) {
        if (raise && i == 20)
            RaiseException(0xE0010020, 0, 0, NULL);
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
        return churn(50, 1);
    } __finally {
        seed += 0;
    }
}

NOINLINE static void registers_kept(void)
{
    /* Live across the unwind: kept in callee-saved registers or on the
       stack, and used again after the __except block. */
    unsigned a = seed * 11, b = seed * 12 + 1, c = seed * 13 + 2, d = seed * 14 + 3, e = seed * 15 + 4, f = seed * 16 + 5, g = seed * 17 + 6;
    double x = 0.5 * seed, y = 1.25 * seed, z = 2.75 * seed, w = 4.5 * seed;
    unsigned long long before = fold(a, b, c, d, e, f, g, x, y, z, w), got = 0;
    __try {
        got = churn_deeper(3);
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        mark("block");
    }
    unsigned long long after = fold(a, b, c, d, e, f, g, x, y, z, w);
    show("registers");
    printf("values that lived across the unwind are intact: %s (%016llx); the call never returned: %s\n", yes(before == after), after, yes(got == 0));
}

/* ----------------------------------------------- RtlUnwindEx, RtlUnwind -- */

/* The establisher frame of the caller of the function that called this one,
   found by undoing frames with RtlVirtualUnwind. */
NOINLINE static DWORD64 grandparent_frame(void)
{
    CONTEXT ctx;
    RtlCaptureContext(&ctx);
    DWORD64 base, frame = 0;
    PVOID data;
    for (int i = 0; i < 3; i++) {
        PRUNTIME_FUNCTION f = RtlLookupFunctionEntry(ctx.Rip, &base, NULL);
        RtlVirtualUnwind(UNW_FLAG_NHANDLER, base, ctx.Rip, f, &ctx, &data, &frame, NULL);
    }
    return frame;
}

static EXCEPTION_RECORD unwind_record;

NOINLINE static int unwinder(int depth, DWORD64 frame, DWORD64 ip, int value, int use_ex)
{
    CONTEXT ctx;
    __try {
        if (depth == 0) {
            memset(&unwind_record, 0, sizeof unwind_record);
            unwind_record.ExceptionCode = 0xE0010030;
            mark("unwinding");
            if (use_ex)
                RtlUnwindEx((PVOID)frame, (PVOID)ip, &unwind_record, (PVOID)(ULONG_PTR)value, &ctx, NULL);
            else
                RtlUnwind((PVOID)frame, (PVOID)ip, &unwind_record, (PVOID)(ULONG_PTR)value);
            mark("returned");
        } else {
            return unwinder(depth - 1, frame, ip, value, use_ex) + 1;
        }
    } __finally {
        /* The record's code while the unwind goes on: the caller's own
           (libgcc's handlers rely on it); only after it, STATUS_UNWIND. */
        mark("fin%d%s", depth, AbnormalTermination() ? "-abnormal" : "-normal");
        if (depth == 0)
            mark("code-%08lx", unwind_record.ExceptionCode);
    }
    return -1;
}

/* Called by the function to resume: makes the call to `unwinder` look as if
   it returned `value` to that function. */
NOINLINE static int resume_caller(int depth, int value, int use_ex)
{
    DWORD64 ip = (DWORD64)_ReturnAddress();
    DWORD64 frame = grandparent_frame();
    volatile int r = unwinder(depth, frame, ip, value, use_ex);
    return r;
}

/* The target frame has no handler. */
NOINLINE static void unwind_plain(int use_ex)
{
    volatile int local = 5;
    int v = resume_caller(3, 77, use_ex);
    mark("resumed");
    show(use_ex ? "RtlUnwindEx to a frame without a handler" : "RtlUnwind to a frame without a handler");
    printf("the call returned %d; a local is intact: %d\n", v, local);
    printf("the record: code %08lx, flags %08lx\n", unwind_record.ExceptionCode, unwind_record.ExceptionFlags);
}

/* The target frame has a __try with a __finally, and the place the unwind
   resumes at is inside the __try: that block is not left. */
NOINLINE static void unwind_into_try(int use_ex)
{
    int v = 0;
    __try {
        v = resume_caller(2, 33, use_ex);
        mark("resumed");
    } __finally {
        mark(AbnormalTermination() ? "target-fin-abnormal" : "target-fin-normal");
    }
    show("the place resumed at is inside a __try");
    printf("the call returned %d; the record: code %08lx, flags %08lx\n", v, unwind_record.ExceptionCode, unwind_record.ExceptionFlags);
}

/* ------------------------------------------------------------ longjmp -- */

static jmp_buf jb;

NOINLINE static void jumper(int depth, int value)
{
    __try {
        if (depth == 0)
            longjmp(jb, value);
        jumper(depth - 1, value);
        mark("not-reached");
    } __finally {
        mark("fin%d%s", depth, AbnormalTermination() ? "-abnormal" : "-normal");
    }
}

NOINLINE static void longjmp_across(void)
{
    volatile int round = 0;
    unsigned a = seed * 21, b = seed * 22 + 1, c = seed * 23 + 2, d = seed * 24 + 3, e = seed * 25 + 4, f = seed * 26 + 5, g = seed * 27 + 6;
    double x = 0.75 * seed, y = 1.5 * seed, z = 2.25 * seed, w = 3.5 * seed;
    unsigned long long before = fold(a, b, c, d, e, f, g, x, y, z, w);
    int r = setjmp(jb);
    mark("setjmp=%d", r);
    if (round < 2) {
        round++;
        jumper(2, round * 10);
    } else if (round == 2) {
        round++;
        jumper(1, 0);
    }
    unsigned long long after = fold(a, b, c, d, e, f, g, x, y, z, w);
    show("longjmp out of nested __try blocks (a value of 0 comes back as 1)");
    printf("registers intact after the jumps: %s\n", yes(before == after));
}

NOINLINE static void longjmp_from_churn(void)
{
    volatile int jumped = 0;
    unsigned a = seed * 31, b = seed * 32 + 1, c = seed * 33 + 2, d = seed * 34 + 3, e = seed * 35 + 4, f = seed * 36 + 5, g = seed * 37 + 6;
    double x = 0.375 * seed, y = 1.125 * seed, z = 2.5 * seed, w = 5.5 * seed;
    unsigned long long before = fold(a, b, c, d, e, f, g, x, y, z, w);
    int r = setjmp(jb);
    if (r == 0) {
        jumped = 1;
        __try {
            churn_deeper(2);
        } __except (EXCEPTION_EXECUTE_HANDLER) {
            /* The exception was raised deep inside; jump from the block. */
            mark("block");
            longjmp(jb, 5);
        }
    }
    unsigned long long after = fold(a, b, c, d, e, f, g, x, y, z, w);
    printf("a jump from an __except block: setjmp returned %d, registers intact: %s, jumped: %s\n", r, yes(before == after), yes(jumped));
}

/* ------------------------------------------------------------ threads -- */

static DWORD WINAPI thread_main(void *unused)
{
    (void)unused;
    __try {
        __try {
            RaiseException(0xE0010040, 0, 0, NULL);
        } __finally {
            mark("thread-fin");
        }
    } __except (EXCEPTION_EXECUTE_HANDLER) {
        mark("thread-block");
    }
    return 6;
}

/* ------------------------------------------------- nothing takes it ---- */

static LONG WINAPI last_filter(EXCEPTION_POINTERS *p)
{
    printf("top-level filter: code %08lx; passing it on\n", p->ExceptionRecord->ExceptionCode);
    fflush(stdout);
    return EXCEPTION_CONTINUE_SEARCH;
}

NOINLINE static void unhandled_inner(void)
{
    __try {
        RaiseException(0xE0010099, 0, 0, NULL);
        printf("not reached\n");
    } __finally {
        printf("inner __finally: abnormal %s\n", yes(AbnormalTermination()));
        fflush(stdout);
    }
}

NOINLINE static void unhandled_outer(void)
{
    __try {
        unhandled_inner();
    } __except (printf("a filter that passes\n"), fflush(stdout), EXCEPTION_CONTINUE_SEARCH) {
        printf("not reached\n");
    }
}

int main(void)
{
    printf("== an __except block runs\n");
    basic_except();
    filter_forms();
    inner_passes();
    raise_in_block();

    printf("== __finally without an exception\n");
    finally_normal();
    show("normal exit");
    finally_leave();
    show("__leave");
    int r1 = finally_return(1);
    show("return from nested __try blocks");
    int r0 = finally_return(0);
    show("falling out of them");
    printf("returned %d and %d\n", r1, r0);
    finally_loop();
    show("continue, break and goto out of a __try");

    printf("== __finally while an exception goes\n");
    a();
    show("search (filters, innermost first), then unwind (innermost first), then the block");
    several();
    show("several levels in one function");
    handled_in_finally();
    show("an exception handled inside a __finally block");
    deep_unwind();

    printf("== registers\n");
    registers_kept();

    printf("== RtlUnwindEx and RtlUnwind\n");
    unwind_plain(1);
    unwind_plain(0);
    unwind_into_try(1);
    unwind_into_try(0);

    printf("== longjmp\n");
    longjmp_across();
    longjmp_from_churn();
    show("longjmp from a block");

    printf("== another thread\n");
    HANDLE th = CreateThread(NULL, 0, thread_main, NULL, 0, NULL);
    WaitForSingleObject(th, INFINITE);
    DWORD code = 0;
    GetExitCodeThread(th, &code);
    CloseHandle(th);
    show("in a thread");
    printf("thread result %lu\n", code);

    printf("== nothing takes it\n");
    SetUnhandledExceptionFilter(last_filter);
    fflush(stdout);
    unhandled_outer();
    printf("still running\n");
    return 0;
}
