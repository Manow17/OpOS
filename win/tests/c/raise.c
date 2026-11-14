/* Software exceptions without frame handlers: RaiseException and ntdll's
   RtlRaiseException, taken by vectored exception handlers, vectored
   continue handlers and the top-level filter (SetUnhandledExceptionFilter).
   In each case a handler or the filter lets execution continue after the
   raise. The last raise is not handled, so the process ends with its code
   (0xE0000F1D). Only what does not depend on addresses is printed. There
   is no __try here: frame-based handlers are not tested. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#ifdef _MSC_VER
#define NOINLINE __declspec(noinline)
#else
#define NOINLINE __attribute__((noipa))
#endif

static DWORD64 image_lo, image_hi;

static int in_image(DWORD64 a)
{
    return a >= image_lo && a < image_hi;
}

static PRUNTIME_FUNCTION entry_of(DWORD64 pc)
{
    DWORD64 base;
    return RtlLookupFunctionEntry(pc, &base, NULL);
}

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

/* What the recording handler saw last. */
static EXCEPTION_RECORD rec;
static CONTEXT ctx;
static PEXCEPTION_RECORD rec_ptr;
static PCONTEXT ctx_ptr;
static DWORD64 handler_local;
static DWORD handler_thread;

/* The handlers that ran, in order: one letter each. */
static char trail[80];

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

/* Records the exception and continues execution. */
static LONG CALLBACK take(EXCEPTION_POINTERS *p)
{
    volatile int local = 0;
    rec_ptr = p->ExceptionRecord;
    ctx_ptr = p->ContextRecord;
    rec = *p->ExceptionRecord;
    ctx = *p->ContextRecord;
    handler_local = (DWORD64)&local;
    handler_thread = GetCurrentThreadId();
    mark('T');
    return EXCEPTION_CONTINUE_EXECUTION;
}

#define MARKER(name, letter)                                                                                                                         \
    static LONG CALLBACK name(EXCEPTION_POINTERS *p)                                                                                                 \
    {                                                                                                                                                \
        (void)p;                                                                                                                                     \
        mark(letter);                                                                                                                                \
        return EXCEPTION_CONTINUE_SEARCH;                                                                                                            \
    }
MARKER(mark_a, 'a')
MARKER(mark_b, 'b')
MARKER(mark_c, 'c')
MARKER(mark_d, 'd')
MARKER(cont_1, '1')
MARKER(cont_2, '2')
MARKER(cont_3, '3')

static int same_pointers = 1;

/* A continue handler that checks it sees what the exception handler saw,
   and ends the continue handlers' run. */
static LONG CALLBACK cont_stop(EXCEPTION_POINTERS *p)
{
    if (p->ExceptionRecord != rec_ptr || p->ContextRecord != ctx_ptr)
        same_pointers = 0;
    mark('S');
    return EXCEPTION_CONTINUE_EXECUTION;
}

static PVOID once_handle;

/* Removes itself the first time it runs. */
static LONG CALLBACK once(EXCEPTION_POINTERS *p)
{
    (void)p;
    mark('o');
    printf("the handler removing itself: %s\n", yes(RemoveVectoredExceptionHandler(once_handle) != 0));
    return EXCEPTION_CONTINUE_SEARCH;
}

static DWORD nested_flags;

/* Raises a second exception while it handles the first. */
static LONG CALLBACK nest(EXCEPTION_POINTERS *p)
{
    if (p->ExceptionRecord->ExceptionCode == 0xE0000300) {
        mark('N');
        RaiseException(0xE0000301, 0, 0, NULL);
        nested_flags = rec.ExceptionFlags;
        mark('/');
    } else {
        mark('n');
    }
    return EXCEPTION_CONTINUE_SEARCH;
}

static ULONG_PTR args[20];
static DWORD64 raiser_local;

NOINLINE static void raise_it(DWORD code, DWORD flags, DWORD count, const ULONG_PTR *a)
{
    volatile int local = 0;
    raiser_local = (DWORD64)&local;
    RaiseException(code, flags, count, a);
    local++;
}

static void show_record(void)
{
    int args_ok = 1;
    for (DWORD i = 0; i < rec.NumberParameters && i < EXCEPTION_MAXIMUM_PARAMETERS; i++)
        if (rec.ExceptionInformation[i] != args[i])
            args_ok = 0;
    printf("code %08lx flags %08lx nested record %s, %lu arguments, as passed %s\n", rec.ExceptionCode, rec.ExceptionFlags, rec.ExceptionRecord ? "set" : "null",
           rec.NumberParameters, yes(args_ok));
}

/* Values that live across each raise in callee-saved registers (integer
   and XMM) or on the stack; computed again without raising. */
NOINLINE static unsigned long long churn(int rounds, int raise)
{
    unsigned a = 1, b = 2, c = 3, d = 5, e = 7, f = 11, g = 13;
    double x = 1.5, y = 2.25, z = 0.125, w = 3.0;
    for (int i = 0; i < rounds; i++) {
        if (raise)
            RaiseException(0xE0000200 + i, 0, 0, NULL);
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

typedef VOID(NTAPI *raise_fn)(PEXCEPTION_RECORD);

NOINLINE static void raise_directly(raise_fn rtl_raise)
{
    volatile int local = 0;
    EXCEPTION_RECORD r;
    memset(&r, 0, sizeof r);
    r.ExceptionCode = 0xE0000400;
    r.ExceptionFlags = 0;
    r.ExceptionAddress = (PVOID)1;
    r.NumberParameters = 2;
    r.ExceptionInformation[0] = args[0];
    r.ExceptionInformation[1] = args[1];
    rtl_raise(&r);
    printf("the handler got this record: %s; flags now %08lx\n", yes(rec_ptr == &r), r.ExceptionFlags);
    printf("address set in it: %s, in this function: %s, the context's rip: %s\n", yes(r.ExceptionAddress == rec.ExceptionAddress),
           yes(entry_of((DWORD64)r.ExceptionAddress) == entry_of((DWORD64)raise_directly)), yes((DWORD64)r.ExceptionAddress == ctx.Rip));
    printf("context's stack between the handler's and this function's: %s\n", yes(ctx.Rsp > handler_local && ctx.Rsp < (DWORD64)&local));
}

static DWORD WINAPI thread_main(void *unused)
{
    (void)unused;
    raise_it(0xE0000500, 0, 0, NULL);
    return GetCurrentThreadId();
}

static EXCEPTION_RECORD filtered;
static int filter_context_ok;

static LONG WINAPI filter(EXCEPTION_POINTERS *p)
{
    filtered = *p->ExceptionRecord;
    filter_context_ok = p->ContextRecord->Rip == (DWORD64)p->ExceptionRecord->ExceptionAddress;
    mark('F');
    return EXCEPTION_CONTINUE_EXECUTION;
}

static LONG CALLBACK last_words(EXCEPTION_POINTERS *p)
{
    printf("a vectored handler saw %08lx\n", p->ExceptionRecord->ExceptionCode);
    fflush(stdout);
    return EXCEPTION_CONTINUE_SEARCH;
}

int main(void)
{
    image_lo = (DWORD64)GetModuleHandleA(NULL);
    const IMAGE_NT_HEADERS *nt = (const IMAGE_NT_HEADERS *)(image_lo + ((const IMAGE_DOS_HEADER *)image_lo)->e_lfanew);
    image_hi = image_lo + nt->OptionalHeader.SizeOfImage;
    for (int i = 0; i < 20; i++)
        args[i] = 0x5000 + 0x111 * (ULONG_PTR)i;

    printf("== a vectored handler\n");
    PVOID ht = AddVectoredExceptionHandler(1, take);
    printf("added: %s\n", yes(ht != NULL));
    raise_it(0xE0000100, 0, 3, args);
    show_record();
    printf("address outside the program: %s, the context's rip: %s; context has control and integer registers: %s\n", yes(!in_image((DWORD64)rec.ExceptionAddress)),
           yes((DWORD64)rec.ExceptionAddress == ctx.Rip), yes((ctx.ContextFlags & CONTEXT_FULL) == CONTEXT_FULL));
    printf("context's stack between the handler's and the raiser's: %s; same thread: %s\n", yes(ctx.Rsp > handler_local && ctx.Rsp < raiser_local),
           yes(handler_thread == GetCurrentThreadId()));
    raise_it(0xE0000101, EXCEPTION_NONCONTINUABLE, 1, args);
    printf("noncontinuable, continued by the handler: ");
    show_record();
    raise_it(0xE0000102, 0xFFFFFFFE, 2, args);
    printf("other flags: ");
    show_record();
    raise_it(0xE0000103, 0, 20, args);
    printf("20 arguments: ");
    show_record();
    raise_it(0xE0000104, 0, 5, NULL);
    printf("no argument array: ");
    show_record();
    show_trail("handlers");
    unsigned long long with = churn(50, 1), without = churn(50, 0);
    printf("50 raises in a loop, handled %u times: values kept in registers %s (%016llx)\n", (unsigned)strlen(trail), yes(with == without), with);
    trail[0] = 0;

    printf("== RtlRaiseException\n");
    raise_directly((raise_fn)(void (*)(void))GetProcAddress(GetModuleHandleA("ntdll.dll"), "RtlRaiseException"));
    show_trail("handlers");

    printf("== order\n");
    RemoveVectoredExceptionHandler(ht);
    PVOID ha = AddVectoredExceptionHandler(0, mark_a);
    PVOID hb = AddVectoredExceptionHandler(1, mark_b);
    ht = AddVectoredExceptionHandler(0, take);
    PVOID hc = AddVectoredExceptionHandler(1, mark_c);
    PVOID hd = AddVectoredExceptionHandler(0, mark_d);
    raise_it(0xE0000110, 0, 0, NULL);
    show_trail("a last, b first, take last, c first, d last");

    printf("== continue handlers\n");
    PVOID k1 = AddVectoredContinueHandler(0, cont_1);
    PVOID k2 = AddVectoredContinueHandler(1, cont_2);
    PVOID ks = AddVectoredContinueHandler(0, cont_stop);
    PVOID k3 = AddVectoredContinueHandler(0, cont_3);
    raise_it(0xE0000120, 0, 0, NULL);
    show_trail("1 last, 2 first, S last (stops), 3 last");
    printf("continue handler saw the same record and context: %s\n", yes(same_pointers));

    printf("== removing\n");
    /* One at a time: the order of a call's arguments is not defined. */
    int removed_b = RemoveVectoredExceptionHandler(hb) != 0;
    int removed_b_again = RemoveVectoredExceptionHandler(hb) != 0;
    int removed_s = RemoveVectoredContinueHandler(ks) != 0;
    int removed_k1 = RemoveVectoredExceptionHandler(k1) != 0;
    int removed_stack = RemoveVectoredExceptionHandler((PVOID)&k1) != 0;
    printf("b: %s, b again: %s, S: %s, a continue handler as an exception handler: %s, a stack address: %s\n", yes(removed_b), yes(removed_b_again),
           yes(removed_s), yes(removed_k1), yes(removed_stack));
    raise_it(0xE0000130, 0, 0, NULL);
    show_trail("without b and S");
    once_handle = AddVectoredExceptionHandler(1, once);
    raise_it(0xE0000131, 0, 0, NULL);
    show_trail("with a handler that removes itself");
    raise_it(0xE0000132, 0, 0, NULL);
    show_trail("after it");

    printf("== nested\n");
    PVOID hn = AddVectoredExceptionHandler(1, nest);
    raise_it(0xE0000300, 0, 0, NULL);
    show_trail("a handler raising while it handles");
    printf("code %08lx, inner flags %08lx\n", rec.ExceptionCode, nested_flags);
    RemoveVectoredExceptionHandler(hn);

    printf("== another thread\n");
    DWORD tid = 0;
    HANDLE th = CreateThread(NULL, 0, thread_main, NULL, 0, &tid);
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);
    printf("handled on the raising thread: %s, code %08lx\n", yes(handler_thread == tid), rec.ExceptionCode);
    show_trail("handlers");

    printf("== top-level filter\n");
    RemoveVectoredExceptionHandler(ht);
    RemoveVectoredExceptionHandler(hc);
    RemoveVectoredExceptionHandler(hd);
    RemoveVectoredContinueHandler(k2);
    RemoveVectoredContinueHandler(k3);
    LPTOP_LEVEL_EXCEPTION_FILTER previous = SetUnhandledExceptionFilter(filter);
    raise_it(0xE0000140, 0, 4, args);
    show_trail("a, the filter, continue handler 1");
    int fargs = 1;
    for (int i = 0; i < 4; i++)
        if (filtered.ExceptionInformation[i] != args[i])
            fargs = 0;
    printf("filter saw code %08lx flags %08lx, %lu arguments, as passed %s; its context's rip is the address %s\n", filtered.ExceptionCode, filtered.ExceptionFlags,
           filtered.NumberParameters, yes(fargs), yes(filter_context_ok));
    printf("filter replaced: %s\n", yes(SetUnhandledExceptionFilter(previous) == filter));

    printf("== unhandled\n");
    RemoveVectoredExceptionHandler(ha);
    RemoveVectoredContinueHandler(k1);
    AddVectoredExceptionHandler(0, last_words);
    SetUnhandledExceptionFilter(NULL);
    printf("raising e0000f1d, which nothing takes\n");
    fflush(stdout);
    raise_it(0xE0000F1D, 0, 0, NULL);
    printf("still running\n");
    return 0;
}
