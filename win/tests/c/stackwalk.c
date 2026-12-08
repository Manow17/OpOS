/* RtlCaptureContext, RtlLookupFunctionEntry, RtlVirtualUnwind and
   RtlPcToFileHeader, as error reports and stack traces use them: the
   program captures its context a few calls deep and walks its own stack
   back, frame by frame, until the return address leaves its image (and
   asks which image a few addresses are in). Only what does not depend on addresses
   is printed: which of its functions each frame is in, whether each
   return address is the one the callee saw, whether stack pointers, save
   locations and establisher frames lie in their frames, and how many
   frames there were (the C runtime's start-up frames included, so the
   count differs between builds, not between systems). A frame here is a
   function's stack from its stack pointer up to its caller's, plus the
   32-byte home area above the return address, which belongs to the
   function too (MSVC keeps locals and saved registers there).

   Then RtlCaptureStackBackTrace from the same place: the return addresses
   it reports are compared with those the functions saw, and with the
   walk's frames; parts of the trace (frames skipped, fewer asked for) with
   the whole; its hash with the sum of the addresses. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <stddef.h>
#include <malloc.h>
#include <xmmintrin.h>

#ifdef _MSC_VER
#include <intrin.h>
#define NOINLINE __declspec(noinline)
#define RETURN_ADDRESS() ((DWORD64)_ReturnAddress())
#else
#define NOINLINE __attribute__((noipa))
#define RETURN_ADDRESS() ((DWORD64)__builtin_return_address(0))
#endif

#define HOME_AREA 32

static DWORD64 image_lo, image_hi;

static int in_image(DWORD64 a)
{
    return a >= image_lo && a < image_hi;
}

/* What each function saw, in call order: its return address and where one
   of its locals lives. */
struct seen {
    const char *name;
    DWORD64 fn, ret, local;
};
static struct seen seen[16];
static int nseen;

static void note(const char *name, DWORD64 fn, DWORD64 ret, const volatile void *local)
{
    struct seen s = {name, fn, ret, (DWORD64)local};
    seen[nseen++] = s;
}

static DWORD64 reg(const CONTEXT *c, int i)
{
    DWORD64 v;
    memcpy(&v, (const char *)c + offsetof(CONTEXT, Rax) + 8 * i, 8);
    return v;
}

static PRUNTIME_FUNCTION entry_of(DWORD64 pc)
{
    DWORD64 base;
    return RtlLookupFunctionEntry(pc, &base, NULL);
}

static int walk(const CONTEXT *start)
{
    static CONTEXT ctx;
    static UNWIND_HISTORY_TABLE history;
    int frames = 0, leaves = 0, restored = 0, handlers = 0;
    int same_entries = 1, bases = 1, rising = 1, saves_inside = 1, saves_equal = 1, establishers_ok = 1, handlers_ok = 1, caller_of_main_ok = 1;
    ctx = *start;
    while (in_image(ctx.Rip) && frames < 64) {
        DWORD64 pc = ctx.Rip, rsp = ctx.Rsp, base = 0, base2 = 0;
        PRUNTIME_FUNCTION f = RtlLookupFunctionEntry(pc, &base, &history);
        if (RtlLookupFunctionEntry(pc, &base2, NULL) != f || base2 != base)
            same_entries = 0;
        if (base != image_lo)
            bases = 0;
        if (!f) {
            /* A leaf function: the return address is on top of the stack. */
            leaves++;
            ctx.Rip = *(DWORD64 *)ctx.Rsp;
            ctx.Rsp += 8;
            frames++;
            continue;
        }
        KNONVOLATILE_CONTEXT_POINTERS ptrs;
        memset(&ptrs, 0, sizeof ptrs);
        PVOID data = NULL;
        DWORD64 est = 0;
        PEXCEPTION_ROUTINE h = RtlVirtualUnwind(UNW_FLAG_EHANDLER, base, pc, f, &ctx, &data, &est, &ptrs);
        if (ctx.Rsp <= rsp)
            rising = 0;
        if (est < rsp || est >= ctx.Rsp)
            establishers_ok = 0;
        int n = 0;
        for (int i = 0; i < 16; i++) {
            DWORD64 at = (DWORD64)ptrs.IntegerContext[i];
            if (at) {
                n++;
                if (at < rsp || at + 8 > ctx.Rsp + HOME_AREA)
                    saves_inside = 0;
                if (*(DWORD64 *)at != reg(&ctx, i))
                    saves_equal = 0;
            }
            at = (DWORD64)ptrs.FloatingContext[i];
            if (at) {
                n++;
                if (at < rsp || at + 16 > ctx.Rsp + HOME_AREA)
                    saves_inside = 0;
                if (memcmp((void *)at, &ctx.FltSave.XmmRegisters[i], 16) != 0)
                    saves_equal = 0;
            }
        }
        restored += n;
        if (h) {
            handlers++;
            if (!in_image((DWORD64)h) || !in_image((DWORD64)data))
                handlers_ok = 0;
        }
        if (frames == nseen && pc != seen[0].ret)
            caller_of_main_ok = 0;
        if (frames < nseen) {
            const struct seen *s = &seen[nseen - 1 - frames];
            int in_fn = entry_of(s->fn) == f;
            /* The callee (the frame before) saw this return address. */
            const char *ret = frames == 0 ? "-" : pc == seen[nseen - frames].ret ? "yes" : "no";
            int local_inside = s->local >= rsp && s->local < ctx.Rsp + HOME_AREA;
            printf("frame %d: in %s %s, return address as the callee saw it %s, its local inside the frame %s, %d registers restored\n", frames, s->name,
                   in_fn ? "yes" : "no", ret, local_inside ? "yes" : "no", n);
        }
        frames++;
    }
    printf("frames in the image: %d (the C runtime's: %d), without an entry: %d\n", frames, frames - nseen, leaves);
    printf("main's caller found at main's return address: %s\n", frames > nseen && caller_of_main_ok ? "yes" : "no");
    printf("same entry with and without a history table: %s; image base reported: %s\n", same_entries ? "yes" : "no", bases ? "yes" : "no");
    printf("stack pointer rises every frame: %s; establisher frames inside their frames: %s\n", rising ? "yes" : "no", establishers_ok ? "yes" : "no");
    printf("registers restored from the stack: %d, each from inside its frame: %s, equal to the restored value: %s\n", restored, saves_inside ? "yes" : "no",
           saves_equal ? "yes" : "no");
    printf("frames with an exception handler: %d, handler and its data in the image: %s\n", handlers, handlers_ok ? "yes" : "no");
    printf("walk ended outside the image: %s\n", !in_image(ctx.Rip) ? "yes" : "no");
    return frames;
}

/* RtlCaptureStackBackTrace's results, printed at the end. */
static struct {
    int walked, total, first_here, returns_seen, in_program, rest_outside, hash_sum;
    int part, part_same, part_hash, skip_all, skip_all_hash, none, none_hash, null_hash;
} bt;

static PVOID trace_frames[256], trace_part[8];

static DWORD sum_of(PVOID *f, int n)
{
    DWORD s = 0;
    for (int i = 0; i < n; i++)
        s += (DWORD)(DWORD_PTR)f[i];
    return s;
}

int capture(int depth);

/* Called by capture: trace_frames[0] is in this function, [1] in capture,
   [2] onwards are the return addresses the functions noted. */
NOINLINE static int trace(int walked)
{
    DWORD hash = 0;
    int n = RtlCaptureStackBackTrace(0, 256, trace_frames, &hash);
    bt.walked = walked;
    bt.total = n;
    bt.first_here = n > 0 && entry_of((DWORD64)trace_frames[0]) == entry_of((DWORD64)trace);
    bt.returns_seen = n >= nseen + 2 && entry_of((DWORD64)trace_frames[1]) == entry_of((DWORD64)capture);
    for (int i = 0; i < nseen && i + 2 < n; i++)
        if ((DWORD64)trace_frames[i + 2] != seen[nseen - 1 - i].ret)
            bt.returns_seen = 0;
    int k = 0;
    while (k < n && in_image((DWORD64)trace_frames[k]))
        k++;
    bt.in_program = k;
    bt.rest_outside = 1;
    for (int i = k; i < n; i++)
        if (in_image((DWORD64)trace_frames[i]))
            bt.rest_outside = 0;
    bt.hash_sum = hash == sum_of(trace_frames, n);
    /* Frames 2-4: two skipped (this function's own and capture's), three
       asked for. */
    DWORD part_hash = 0;
    bt.part = RtlCaptureStackBackTrace(2, 3, trace_part, &part_hash);
    bt.part_same = bt.part == 3 && trace_part[0] == trace_frames[2] && trace_part[1] == trace_frames[3] && trace_part[2] == trace_frames[4];
    bt.part_hash = part_hash == sum_of(trace_part, bt.part);
    /* More skipped than there are frames, and none asked for: nothing,
       and the hash is left alone. */
    hash = 0x12345678;
    bt.skip_all = RtlCaptureStackBackTrace(1000, 8, trace_part, &hash);
    bt.skip_all_hash = hash == 0x12345678;
    hash = 0x12345678;
    bt.none = RtlCaptureStackBackTrace(0, 0, trace_part, &hash);
    bt.none_hash = hash == 0x12345678;
    bt.null_hash = RtlCaptureStackBackTrace(0, 3, trace_part, NULL);
    return n;
}

static void show_trace(void)
{
    printf("== RtlCaptureStackBackTrace\n");
    printf("frame 0 in the caller: %s; then the return addresses the functions saw: %s\n", bt.first_here ? "yes" : "no", bt.returns_seen ? "yes" : "no");
    printf("frames in the program: %d, one more than the walk's (the caller's own): %s; the rest outside it: %s, at least one: %s\n", bt.in_program,
           bt.in_program == bt.walked + 1 ? "yes" : "no", bt.rest_outside ? "yes" : "no", bt.total > bt.in_program ? "yes" : "no");
    printf("hash is the sum of the addresses' low halves: %s\n", bt.hash_sum ? "yes" : "no");
    printf("two skipped, three asked for: %d, the same as frames 2-4: %s, hash their sum: %s\n", bt.part, bt.part_same ? "yes" : "no",
           bt.part_hash ? "yes" : "no");
    printf("all skipped: %d, hash left alone: %s; none asked for: %d, hash left alone: %s; no hash: %d\n", bt.skip_all, bt.skip_all_hash ? "yes" : "no",
           bt.none, bt.none_hash ? "yes" : "no", bt.null_hash);
}

NOINLINE int capture(int depth)
{
    static CONTEXT ctx;
    volatile int here = depth;
    note("capture", (DWORD64)capture, RETURN_ADDRESS(), &here);
    RtlCaptureContext(&ctx);
    /* The walk runs below this frame, which stays as it was captured. */
    int walked = walk(&ctx);
    return walked + trace(walked) + here;
}

static volatile double factor = 0.75;

NOINLINE int level3(int n, double scale)
{
    volatile int here = n;
    note("level3", (DWORD64)level3, RETURN_ADDRESS(), &here);
    int r = n > 0 ? level3(n - 1, scale * 2) : capture(n);
    /* Work after the call: it is not a tail call. */
    return r + here + (int)scale;
}

NOINLINE int level2(int n)
{
    /* A variable-size allocation gives this function a frame pointer. */
    volatile char *buf = _alloca(16 + (n & 0x30));
    buf[0] = (char)n;
    volatile int here = n;
    note("level2", (DWORD64)level2, RETURN_ADDRESS(), &here);
    int r = level3(3, 1.0);
    return r + buf[0] + here;
}

NOINLINE int level1(int n)
{
    /* Lives across the call (in a saved XMM register or on the stack). */
    double kept = factor * n;
    volatile int here = n;
    note("level1", (DWORD64)level1, RETURN_ADDRESS(), &here);
    int r = level2(n + 1);
    return r + (int)(kept * here);
}

/* RtlPcToFileHeader (kernel32's export) runs on a thread of its own, so
   that one that never returns fails the test after a few seconds rather
   than at the runner's timeout. */
static DWORD WINAPI pc_to_file_header(void *unused)
{
    (void)unused;
    PVOID base = (PVOID)1;
    PVOID r = RtlPcToFileHeader((PVOID)level1, &base);
    printf("a function of the program: the program %s, image base the same %s\n", r == (PVOID)image_lo ? "yes" : "no", base == r ? "yes" : "no");
    const char *dlls[] = {"kernel32.dll", "ntdll.dll"};
    for (int i = 0; i < 2; i++) {
        char *dll = (char *)GetModuleHandleA(dlls[i]);
        base = NULL;
        r = RtlPcToFileHeader(dll + 0x1000, &base);
        printf("%s's code: %s %s, image base the same %s\n", dlls[i], dlls[i], r == dll ? "yes" : "no", base == r ? "yes" : "no");
    }
    volatile int local = 0;
    base = (PVOID)1;
    r = RtlPcToFileHeader((PVOID)&local, &base);
    printf("stack address: an image %s, image base set to null %s\n", r ? "yes" : "no", base == NULL ? "yes" : "no");
    fflush(stdout);
    return 0;
}

static void fill(volatile unsigned char *p, unsigned char v)
{
    for (size_t i = 0; i < sizeof(CONTEXT); i++)
        p[i] = v;
}

int main(void)
{
    static CONTEXT a, b;
    image_lo = (DWORD64)GetModuleHandleA(NULL);
    const IMAGE_NT_HEADERS *nt = (const IMAGE_NT_HEADERS *)(image_lo + ((const IMAGE_DOS_HEADER *)image_lo)->e_lfanew);
    image_hi = image_lo + nt->OptionalHeader.SizeOfImage;

    printf("== RtlCaptureContext\n");
    /* Bytes written: those that differ from both fill patterns. */
    fill((volatile unsigned char *)&a, 0xA5);
    RtlCaptureContext(&a);
    fill((volatile unsigned char *)&b, 0x5A);
    RtlCaptureContext(&b);
    const unsigned char *pa = (const unsigned char *)&a, *pb = (const unsigned char *)&b;
    printf("bytes written:");
    size_t start = 0;
    int in = 0;
    for (size_t i = 0; i <= sizeof(CONTEXT); i++) {
        int w = i < sizeof(CONTEXT) && (pa[i] != 0xA5 || pb[i] != 0x5A);
        if (w && !in) {
            start = i;
            in = 1;
        } else if (!w && in) {
            printf(" %#lx-%#lx", (unsigned long)start, (unsigned long)i);
            in = 0;
        }
    }
    printf("\n");
    printf("context flags %#lx; MxCsr is MXCSR: %s, and FltSave's too: %s\n", (unsigned long)a.ContextFlags, a.MxCsr == _mm_getcsr() ? "yes" : "no",
           a.FltSave.MxCsr == a.MxCsr ? "yes" : "no");
    printf("rip in main: %s\n", entry_of(a.Rip) == entry_of((DWORD64)main) ? "yes" : "no");

    printf("== RtlLookupFunctionEntry\n");
    DWORD64 base = 0;
    PRUNTIME_FUNCTION f = RtlLookupFunctionEntry((DWORD64)main, &base, NULL);
    printf("main: entry %s, starts at main %s, image base %s\n", f ? "yes" : "no", f && base + f->BeginAddress == (DWORD64)main ? "yes" : "no",
           base == image_lo ? "yes" : "no");
    base = 0;
    f = RtlLookupFunctionEntry(image_lo + 0x10, &base, NULL);
    printf("image header: entry %s, image base %s\n", f ? "yes" : "no", base == image_lo ? "yes" : "no");
    volatile int local = 0;
    base = 0x1234;
    f = RtlLookupFunctionEntry((DWORD64)&local, &base, NULL);
    printf("stack address: entry %s, image base left alone %s\n", f ? "yes" : "no", base == 0x1234 ? "yes" : "no");

    printf("== RtlPcToFileHeader\n");
    fflush(stdout);
    HANDLE t = CreateThread(NULL, 0, pc_to_file_header, NULL, 0, NULL);
    if (!t || WaitForSingleObject(t, 10000) != WAIT_OBJECT_0) {
        printf("RtlPcToFileHeader did not return\n");
        fflush(stdout);
        ExitProcess(1);
    }
    CloseHandle(t);

    printf("== walk\n");
    volatile int here = 0;
    note("main", (DWORD64)main, RETURN_ADDRESS(), &here);
    int r = level1(7);
    /* (Without the trace's length, which differs between systems.) */
    printf("result %d\n", r - bt.total + here + local);
    show_trace();
    return 0;
}
