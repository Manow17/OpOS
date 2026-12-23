// The effects that come with XAudio2 (the volume meter, the reverb and
// CreateFX's EQ, limiter, reverb and echo), used as XAPO objects without an
// engine: every buffer is this program's own and nothing reaches a sound
// device. Compared: interfaces, properties, the formats they take and
// propose, codes, flags, when parameters take effect, the meter's levels
// and the echo's samples to the last bit. A reverb's sound is each system's
// own; of it only what must hold for any is printed.
// libs: ole32 uuid
#include <windows.h>
#include <objbase.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#pragma pack(push, 1)
struct Wave {
    WORD tag, channels;
    DWORD rate, average;
    WORD align, bits, extra;
    WORD valid; // from here on only if tag is 0xFFFE
    DWORD mask;
    GUID sub;
};
struct Properties {
    CLSID clsid;
    WCHAR name[256], copyright[256];
    UINT32 major, minor, flags, min_in, max_in, min_out, max_out;
};
struct LockBuffer {
    const Wave *format;
    UINT32 frames;
};
struct Buffer {
    void *data;
    int flags; // 0 silent, 1 valid
    UINT32 frames;
};
struct Levels {
    float *peaks, *means;
    UINT32 channels;
};
#pragma pack(pop)

struct Xapo : IUnknown {
    virtual HRESULT __stdcall GetRegistrationProperties(Properties **) = 0;
    virtual HRESULT __stdcall IsInputFormatSupported(const Wave *output, const Wave *input, Wave **) = 0;
    virtual HRESULT __stdcall IsOutputFormatSupported(const Wave *input, const Wave *output, Wave **) = 0;
    virtual HRESULT __stdcall Initialize(const void *, UINT32) = 0;
    virtual void __stdcall Reset() = 0;
    virtual HRESULT __stdcall LockForProcess(UINT32, const LockBuffer *, UINT32, const LockBuffer *) = 0;
    virtual void __stdcall UnlockForProcess() = 0;
    virtual void __stdcall Process(UINT32, const Buffer *, UINT32, Buffer *, BOOL) = 0;
    virtual UINT32 __stdcall CalcInputFrames(UINT32) = 0;
    virtual UINT32 __stdcall CalcOutputFrames(UINT32) = 0;
};
struct Parameters : IUnknown {
    virtual void __stdcall SetParameters(const void *, UINT32) = 0;
    virtual void __stdcall GetParameters(void *, UINT32) = 0;
};

static const GUID XAPO9 = {0xA410B984, 0x9839, 0x4819, {0xA0, 0xBE, 0x28, 0x56, 0xAE, 0x6B, 0x3A, 0xDB}};
static const GUID PARAMETERS9 = {0x26D95C66, 0x80F2, 0x499A, {0xAD, 0x54, 0x5A, 0xE7, 0xF0, 0x1C, 0x6D, 0x98}};
static const GUID XAPO7 = {0xA90BC001, 0xE897, 0xE897, {0x55, 0xE4, 0x9E, 0x47, 0, 0, 0, 0}};
static const GUID PARAMETERS7 = {0xA90BC001, 0xE897, 0xE897, {0x55, 0xE4, 0x9E, 0x47, 0, 0, 0, 1}};
static const GUID METER7 = {0xCAC1105F, 0x619B, 0x4D04, {0x83, 0x1A, 0x44, 0xE1, 0xCB, 0xF1, 0x2D, 0x57}};
static const GUID REVERB7 = {0x6A93130E, 0x1D53, 0x41D1, {0xA9, 0xCF, 0xE7, 0x58, 0x80, 0x0B, 0xB1, 0x79}};
static const GUID FX[4] = {
    {0xF5E01117, 0xD6C4, 0x485A, {0xA3, 0xF5, 0x69, 0x51, 0x96, 0xF3, 0xDB, 0xFA}},
    {0xC4137916, 0x2BE1, 0x46FD, {0x85, 0x99, 0x44, 0x15, 0x36, 0xF4, 0x98, 0x56}},
    {0x7D9ACA56, 0xCB68, 0x4807, {0xB6, 0x32, 0xB1, 0x37, 0x35, 0x2E, 0x85, 0x96}},
    {0x5039D740, 0xF736, 0x449A, {0x84, 0xD3, 0xA5, 0x62, 0x02, 0x55, 0x7B, 0x87}},
};

typedef HRESULT(WINAPI *Create)(IUnknown **);
typedef HRESULT(__cdecl *CreateFx)(REFCLSID, IUnknown **, const void *, UINT32);
typedef HRESULT(WINAPI *GetClass)(REFCLSID, REFIID, void **);
static Create create_meter, create_reverb, create_reverb28;
static CreateFx create_fx;

enum { METER, REVERB, REVERB28, EQ, LIMITER, ROOM, ECHO, KINDS };
static const char *const NAMES[] = {"meter", "reverb", "reverb 2.8", "eq", "limiter", "fx reverb", "echo", "meter 2.7", "reverb 2.7"};

struct Effect {
    Xapo *x;
    Parameters *p;
    void take(IUnknown *u, bool old = false)
    {
        x = 0;
        p = 0;
        if (!u) {
            printf("no object\n");
            exit(0);
        }
        HRESULT a = u->QueryInterface(old ? XAPO7 : XAPO9, (void **)&x);
        HRESULT b = u->QueryInterface(old ? PARAMETERS7 : PARAMETERS9, (void **)&p);
        if (a || b) {
            printf("interfaces %08lx %08lx\n", (unsigned long)a, (unsigned long)b);
            exit(0);
        }
        u->Release();
    }
    explicit Effect(int kind, const void *init = 0, UINT32 size = 0)
    {
        IUnknown *u = 0;
        if (kind == METER)
            create_meter(&u);
        else if (kind == REVERB)
            create_reverb(&u);
        else if (kind == REVERB28)
            create_reverb28(&u);
        else
            create_fx(FX[kind - EQ], &u, init, size);
        take(u);
    }
    Effect(IUnknown *u, bool old) { take(u, old); }
    ~Effect()
    {
        p->Release();
        x->Release();
    }
    HRESULT lock(const Wave &in, UINT32 in_frames, const Wave &out, UINT32 out_frames)
    {
        LockBuffer a = {&in, in_frames}, b = {&out, out_frames};
        return x->LockForProcess(1, &a, 1, &b);
    }
    // The flag of the output; it is VALID before, as an engine has it.
    int run(float *in, float *out, UINT32 frames, int flags = 1, BOOL on = TRUE)
    {
        Buffer a = {in, flags, frames}, b = {out, 1, frames};
        x->Process(1, &a, 1, &b, on);
        return b.flags;
    }
};

static unsigned long hex(HRESULT r) { return (unsigned long)r; }

static unsigned bits(float f)
{
    unsigned u;
    memcpy(&u, &f, 4);
    return u;
}

static Wave wave(int tag, int channels, int rate, int width)
{
    Wave w;
    memset(&w, 0, sizeof w);
    w.tag = (WORD)tag;
    w.channels = (WORD)channels;
    w.rate = rate;
    w.bits = (WORD)width;
    w.align = (WORD)(channels * width / 8);
    w.average = rate * w.align;
    return w;
}

static Wave floats(int channels, int rate = 48000) { return wave(3, channels, rate, 32); }

static Wave extended(int channels, int rate, int width, int valid, DWORD mask, int sub)
{
    static const GUID tail = {0, 0, 0x10, {0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71}};
    Wave w = wave(0xFFFE, channels, rate, width);
    w.extra = 22;
    w.valid = (WORD)valid;
    w.mask = mask;
    w.sub = tail;
    w.sub.Data1 = sub;
    return w;
}

// Noise in [-1, 1) without the C library.
static unsigned seed = 1;
static float noise()
{
    seed = seed * 1664525u + 1013904223u;
    return (float)((int)(seed >> 8) - 0x800000) / 8388608.0f;
}

static float in[8 * 4800], out[8 * 4800];

static void fill(int count, float value)
{
    for (int i = 0; i < count; i++)
        in[i] = value;
}

static double energy(const float *v, int count)
{
    double sum = 0;
    for (int i = 0; i < count; i++)
        sum += (double)v[i] * v[i];
    return sum;
}

static unsigned hash(unsigned h, const float *v, int count)
{
    for (int i = 0; i < count; i++)
        h = (h ^ bits(v[i])) * 16777619u;
    return h;
}

// ------------------------------------------------------------ objects ----

static void describe(int name, Effect &e, bool old)
{
    IUnknown *u = 0, *v = 0, *w = (IUnknown *)1;
    e.x->QueryInterface(IID_IUnknown, (void **)&u);
    e.p->QueryInterface(IID_IUnknown, (void **)&v);
    HRESULT other = e.x->QueryInterface(old ? XAPO9 : XAPO7, (void **)&w);
    printf("%s: same IUnknown %d, IUnknown is IXAPO %d, the other version's IXAPO %08lx %d", NAMES[name], u == v, (void *)u == (void *)e.x, hex(other), w != 0);
    u->Release();
    v->Release();
    ULONG more = e.x->AddRef(), less = e.p->Release();
    printf(", references %lu %lu\n", more, less);
    Properties *p = 0;
    HRESULT r = e.x->GetRegistrationProperties(&p);
    const GUID &id = p->clsid;
    printf("  %08lx {%08lX-%04X-%04X-", hex(r), id.Data1, id.Data2, id.Data3);
    for (int i = 0; i < 8; i++) printf(i == 2 ? "-%02X" : "%02X", id.Data4[i]);
    printf("} '%ls' '%ls' %u.%u flags %02x buffers %u-%u %u-%u\n", p->name, p->copyright, p->major, p->minor, p->flags, p->min_in, p->max_in, p->min_out, p->max_out);
    CoTaskMemFree(p);
    UINT32 a = e.x->CalcInputFrames(480), b = e.x->CalcOutputFrames(0xFFFFFFFF);
    float some[16] = {250};
    HRESULT init = e.x->Initialize(some, 4);
    printf("  frames %u %u, Initialize %08lx\n", a, b, hex(init));
}

// ------------------------------------------------------------ formats ----

static void show(const Wave *w)
{
    printf("%x/%d/%lu/%d", w->tag, w->channels, (unsigned long)w->rate, w->bits);
    if (w->tag == 0xFFFE)
        printf("/%d/%lx/%lx", w->valid, (unsigned long)w->mask, (unsigned long)w->sub.Data1);
}

static void ask(Effect &e, bool output, const Wave &beside, const Wave &wish)
{
    Wave *instead = (Wave *)1;
    HRESULT r = output ? e.x->IsOutputFormatSupported(&beside, &wish, &instead) : e.x->IsInputFormatSupported(&beside, &wish, &instead);
    HRESULT silent = output ? e.x->IsOutputFormatSupported(&beside, &wish, 0) : e.x->IsInputFormatSupported(&beside, &wish, 0);
    printf("    ");
    show(&wish);
    printf(" beside ");
    show(&beside);
    printf(": %08lx%s", hex(r), r == silent ? "" : " (differs without a pointer)");
    if (instead != (Wave *)1) {
        printf(" ");
        show(instead);
        printf(" align %d average %lu extra %d", instead->align, (unsigned long)instead->average, instead->extra);
        CoTaskMemFree(instead);
    }
    printf("\n");
}

static void formats(int name, Effect &e)
{
    printf("%s: formats\n", NAMES[name]);
    ask(e, false, floats(2), floats(2));
    ask(e, false, floats(2), floats(1, 44100));
    static const int counts[] = {1, 2, 3, 6, 8};
    for (int i = 0; i < 4; i++)
        for (int j = 0; j < 5; j++)
            ask(e, true, floats(counts[i]), floats(counts[j]));
    static const int rates[] = {999, 1000, 20000, 22000, 48000, 96000, 200000, 200001};
    for (int i = 0; i < 8; i++) {
        ask(e, true, floats(2), floats(2, rates[i]));
        ask(e, true, floats(2, rates[i]), floats(2, rates[i]));
        ask(e, true, floats(2, rates[i]), floats(6));
    }
    const Wave two = floats(2);
    Wave w = wave(1, 65, 999, 16);
    ask(e, true, two, w);
    ask(e, true, w, two);
    static const int widths[] = {8, 12, 16, 20, 24, 32, 64};
    for (int i = 0; i < 7; i++) {
        ask(e, true, two, wave(1, 2, 48000, widths[i]));
        ask(e, true, two, wave(3, 2, 48000, widths[i]));
        ask(e, true, two, wave(0x55, 3, 48000, widths[i]));
    }
    w = two;
    w.align = 4;
    ask(e, true, two, w);
    w = two;
    w.average = 1;
    ask(e, true, two, w);
    w = two;
    w.extra = 7;
    ask(e, true, two, w);
    w = two;
    w.rate = 0;
    ask(e, true, two, w);
    w = floats(1);
    w.channels = 0;
    ask(e, true, two, w);
    static const DWORD masks[] = {0, 1, 3, 7, 0x600, 0x80000001};
    for (int i = 0; i < 6; i++)
        ask(e, true, two, extended(2, 48000, 32, 32, masks[i], 3));
    ask(e, true, two, extended(4, 44100, 16, 16, 0x603, 1));
    ask(e, true, two, extended(8, 48000, 32, 32, 0xFF, 3));
    static const int valids[] = {0, 8, 12, 20, 24, 32};
    for (int i = 0; i < 6; i++) {
        ask(e, true, two, extended(2, 48000, 24, valids[i], 3, 1));
        ask(e, true, two, extended(2, 48000, 32, valids[i], 3, 3));
    }
    ask(e, true, two, extended(2, 48000, 32, 32, 3, 0x55));
    w = extended(2, 48000, 32, 32, 3, 3);
    w.extra = 0;
    ask(e, true, two, w);
}

static void locks(int kind)
{
    printf("%s: LockForProcess", NAMES[kind]);
    static const int pairs[][2] = {{1, 1}, {1, 2}, {2, 1}, {2, 2}, {1, 6}, {2, 6}, {2, 8}, {0, 2}, {2, 0}};
    for (int i = 0; i < 9; i++) {
        Effect e(kind);
        HRESULT r = e.lock(floats(pairs[i][0]), 480, floats(pairs[i][1]), 480);
        printf(" %d>%d %08lx", pairs[i][0], pairs[i][1], hex(r));
    }
    printf("\n ");
    static const int rates[] = {1000, 19999, 20000, 48000, 48001, 200000};
    for (int i = 0; i < 6; i++) {
        Effect e(kind);
        HRESULT r = e.lock(floats(2, rates[i]), 480, floats(2, rates[i]), 480);
        printf(" %d %08lx", rates[i], hex(r));
    }
    Effect e(kind);
    HRESULT a = e.lock(floats(2), 480, floats(2), 240);
    HRESULT b = e.lock(floats(2), 0, floats(2), 0);
    HRESULT c = e.lock(wave(1, 2, 48000, 16), 480, wave(1, 2, 48000, 16), 480);
    HRESULT d = e.lock(floats(2), 480, floats(2), 480);
    HRESULT again = e.lock(floats(1), 480, floats(1), 480);
    e.x->UnlockForProcess();
    HRESULT after = e.lock(floats(2), 480, floats(2), 480);
    printf("\n  frames %08lx none %08lx pcm %08lx, twice %08lx %08lx, after unlock %08lx\n", hex(a), hex(b), hex(c), hex(d), hex(again), hex(after));
}

// -------------------------------------------------------------- meter ----

static void levels(Effect &e, int channels, const char *what, bool is_nan = false)
{
    float peaks[16], means[16];
    for (int i = 0; i < 16; i++)
        peaks[i] = means[i] = -7;
    Levels l = {peaks, means, (UINT32)channels};
    e.p->GetParameters(&l, sizeof l);
    printf("  %s:", what);
    for (int i = 0; i < channels; i++) {
        if (is_nan)
            printf(" %d/%d", peaks[i] != peaks[i], means[i] != means[i]);
        else
            printf(" %08x/%08x", bits(peaks[i]), bits(means[i]));
    }
    printf("%s\n", peaks[channels] == -7 && means[channels] == -7 ? "" : " and too much");
}

static void meter()
{
    printf("meter: levels\n");
    seed = 1;
    static const int frames[] = {1, 7, 128, 441, 480};
    for (int channels = 1; channels <= 8; channels++)
        for (int i = 0; i < 5; i++) {
            Effect e(METER);
            e.lock(floats(channels), frames[i], floats(channels), frames[i]);
            for (int s = 0; s < frames[i] * channels; s++)
                in[s] = noise();
            int flag = e.run(in, in, frames[i]);
            char what[40];
            sprintf(what, "%d channels %d frames flag %d", channels, frames[i], flag);
            levels(e, channels, what);
        }
    Effect e(METER);
    e.lock(floats(2), 480, floats(2), 480);
    levels(e, 2, "before a pass");
    fill(960, 0.75f);
    in[1] = -1;
    e.run(in, in, 480);
    levels(e, 2, "a pass");
    levels(e, 2, "asked again");
    levels(e, 1, "one channel asked");
    fill(960, 0.25f);
    e.run(in, in, 480);
    levels(e, 2, "only the last counts");
    int flag = e.run(in, in, 480, 0);
    printf("  silent flag %d, buffer kept %d\n", flag, in[5] == 0.25f);
    levels(e, 2, "silent");
    e.run(in, in, 480);
    e.run(in, in, 480, 1, FALSE);
    levels(e, 2, "switched off");
    e.run(in, in, 100);
    levels(e, 2, "100 of 480 frames");
    e.run(in, in, 960);
    levels(e, 2, "960 of 480 frames");
    e.x->Reset();
    levels(e, 2, "reset");
    fill(960, 0.5f);
    in[6] = 2e19f;
    in[7] = 1e-30f;
    e.run(in, in, 480);
    levels(e, 2, "2e19");
    fill(960, 1e-38f);
    e.run(in, in, 480);
    levels(e, 2, "1e-38");
    fill(960, 0.5f);
    in[6] = sqrtf(-1.0f);
    e.run(in, in, 480);
    levels(e, 2, "a NaN: NaN or not", true);
    e.run(in, in, 0);
    levels(e, 2, "no frame: NaN or not", true);
    fill(960, 0.5f);
    e.run(in, in, 480);
    float only[2] = {-7, -7};
    Levels l = {only, 0, 2};
    e.p->GetParameters(&l, sizeof l);
    printf("  peaks alone %g %g", only[0], only[1]);
    l.peaks = 0;
    l.means = only;
    e.p->GetParameters(&l, sizeof l);
    printf(", means alone %g %g\n", only[0], only[1]);
    e.x->UnlockForProcess();
    e.lock(floats(2), 480, floats(2), 480);
    levels(e, 2, "locked again");
}

// ------------------------------------------------------------- reverb ----

// The parameters of a reverb, but for the bytes 2.8's leaves unwritten.
static void parameters(Effect &e, int size, bool gaps, const char *what)
{
    BYTE b[80];
    memset(b, 0xCD, sizeof b);
    e.p->GetParameters(b, size);
    if (gaps)
        b[0] = b[1] = b[2] = b[3] = b[13] = 0;
    printf("  %s: ", what);
    for (int i = 0; i < size; i++)
        printf("%02x", b[i]);
    printf(b[size] == 0xCD ? "\n" : " and more\n");
}

// 2.8's heeds neither WetDryMix nor PositionMatrixRight, so it is never dry.
static void reverb(int name, Effect &e, int size)
{
    printf("%s: parameters\n", NAMES[name]);
    bool gaps = name == REVERB28;
    HRESULT r = e.lock(floats(2), 480, floats(2), 480);
    printf("  lock %08lx\n", hex(r));
    parameters(e, size, gaps, "locked");
    BYTE b[64];
    e.p->GetParameters(b, size);
    for (int i = 4; i < 20; i++) // the whole numbers, all still in range
        b[i] = (BYTE)(b[i] ? b[i] - 1 : 0);
    float dry = 0;
    memcpy(b, &dry, 4);
    e.p->SetParameters(b, size);
    parameters(e, size, gaps, "set");
    seed = 5;
    bool same = true;
    int flag = 0;
    for (int pass = 0; pass < 20; pass++) {
        for (int i = 0; i < 960; i++)
            in[i] = noise();
        flag = e.run(in, out, 480);
        for (int i = 0; i < 960; i++)
            same = same && fabsf(out[i] - in[i]) < 1e-6f;
        if (pass == 0)
            parameters(e, size, gaps, "after a pass");
    }
    printf("  dry: the input %d, flag %d\n", same, flag);
}

static void reverb_sound()
{
    printf("reverb: sound\n");
    static const int pairs[][2] = {{1, 1}, {2, 2}, {1, 6}, {2, 6}, {1, 8}, {2, 8}};
    for (int k = 0; k < 6; k++) {
        int from = pairs[k][0], to = pairs[k][1];
        Effect e(REVERB);
        e.lock(floats(from), 480, floats(to), 480);
        // Off: what goes past it.
        for (int i = 0; i < 480 * from; i++)
            in[i] = i % from ? -0.25f : 0.5f;
        int off = e.run(in, out, 480, 1, FALSE);
        printf("  %d>%d off:", from, to);
        for (int c = 0; c < to; c++)
            printf(" %g", out[to * 479 + c] + 0.0f);
        fill(480 * to, 0);
        for (int i = 0; i < 480 * to; i++)
            out[i] = 9;
        int quiet = e.run(in, out, 480, 0, FALSE);
        printf(" flag %d, silent %d kept %d\n", off, quiet, out[5] == 9);
        // The first pass fades in, so the noise comes in the later ones.
        e.run(in, out, 480, 0);
        seed = 7;
        double heard[8] = {0}, loud = 0, late = 0, end = 0;
        int flags = 1;
        for (int pass = 0; pass < 500; pass++) {
            for (int i = 0; i < 480 * from; i++)
                in[i] = pass < 10 ? noise() * 0.5f : 0.0f;
            flags &= e.run(in, out, 480, pass < 10 ? 1 : 0);
            for (int c = 0; c < to; c++)
                for (int i = 0; i < 480; i++)
                    heard[c] += (double)out[i * to + c] * out[i * to + c];
            double now = energy(out, 480 * to);
            loud += pass < 10 ? now : 0;
            late += pass >= 60 && pass < 70 ? now : 0;
            end += pass >= 490 ? now : 0;
        }
        printf("    speakers:");
        for (int c = 0; c < to; c++)
            printf(" %d", heard[c] > 1e-3);
        printf(", flag %d, half a second later 10 to 60 dB quieter %d, at the end 100 dB %d\n", flags, late < loud * 1e-1 && late > loud * 1e-6, end < loud * 1e-10);
    }
}

// ----------------------------------------------------------------- FX ----

static const int SIZES[] = {0, 57, 56, 48, 8, 8, 12};

static void values(Effect &e, int kind, const char *what)
{
    float f[12];
    UINT32 u[2];
    e.p->GetParameters(kind == LIMITER ? (void *)u : (void *)f, SIZES[kind]);
    printf("  %s:", what);
    if (kind == LIMITER)
        printf(" %u %u", u[0], u[1]);
    else
        for (int i = 0; i < SIZES[kind] / 4; i++)
            printf(" %g", f[i]);
    printf("\n");
}

static void fx(int kind)
{
    printf("%s: as an object\n", NAMES[kind]);
    Effect e(kind);
    e.lock(floats(2), 480, floats(2), 480);
    values(e, kind, "locked");
    float f[12];
    UINT32 u[2] = {3, 500};
    for (int i = 0; i < 12; i++)
        f[i] = i % 3 ? 0.5f : 200.0f;
    if (kind == ROOM)
        f[0] = 0.25f;
    if (kind == ECHO)
        f[0] = 0.25f, f[2] = 20;
    e.p->SetParameters(kind == LIMITER ? (void *)u : (void *)f, SIZES[kind]);
    values(e, kind, "set");
    fill(960, 0);
    int flag = e.run(in, in, 480);
    values(e, kind, "after a pass");
    printf("  flag %d", flag);
    if (kind == EQ || kind == LIMITER) {
        fill(960, 0.25f);
        flag = e.run(in, in, 480, 0);
        printf(", silent %d kept %d", flag, in[7] == 0.25f);
        e.run(in, in, 480, 1, FALSE);
        fill(960, 0.25f);
        flag = e.run(in, in, 480, 1, FALSE);
        printf(", off %d kept %d", flag, in[7] == 0.25f);
    }
    printf("\n");
    e.x->UnlockForProcess();
    e.lock(floats(2), 480, floats(2), 480);
    values(e, kind, "locked again");
}

static void echo()
{
    printf("echo: samples\n");
    static const float sets[][3] = {{0.5f, 0.5f, 10}, {0.3f, 0.7f, 3.3f}, {0.9f, 0.31f, 1}, {1, 0.95f, 25}, {0, 0.5f, 100}, {0.5f, 0.5f, 501}, {0.25f, 1, 0.01f}, {0.75f, 0, 499.99f}};
    static const int rates[] = {48000, 44100, 22050, 96000};
    for (int k = 0; k < 8; k++)
        for (int channels = 1; channels <= 6; channels += channels == 1 ? 1 : 4) {
            Effect e(ECHO);
            int rate = rates[k % 4];
            e.lock(floats(channels, rate), 480, floats(channels, rate), 480);
            e.p->SetParameters(sets[k], 12);
            seed = k + 1;
            unsigned h = 2166136261u;
            for (int pass = 0; pass < 60; pass++) {
                for (int i = 0; i < 480 * channels; i++)
                    in[i] = noise();
                // A silent pass is one of zeros, whatever the buffer has.
                e.run(in, in, 480, pass != 20);
                h = hash(h, in, 480 * channels);
                if (pass == 40) // new parameters act at once
                    e.p->SetParameters(sets[(k + 1) % 4], 12);
            }
            printf("  %d channels at %d: %08x, last %08x\n", channels, rate, h, bits(in[479 * channels]));
        }
    // On and off: a pass of fading each, and no memory of before.
    float longest = 50;
    Effect e(ECHO, &longest, 4);
    e.lock(floats(1), 480, floats(1), 480);
    values(e, ECHO, "longest delay 50");
    seed = 99;
    static const int on[] = {1, 1, 1, 0, 0, 1, 1, 1, 0, 1, 1};
    for (int pass = 0; pass < 11; pass++) {
        for (int i = 0; i < 480; i++)
            in[i] = noise();
        e.run(in, in, 480, 1, on[pass]);
        printf("  pass %d on %d: %08x\n", pass, on[pass], hash(2166136261u, in, 480));
    }
    e.x->Reset();
    fill(480, 0);
    e.run(in, in, 480);
    e.run(in, in, 480);
    printf("  after Reset %g\n", energy(in, 480));
    // The longest delay may be more than the 2000 ms of the header; one
    // beyond it wraps around in the line.
    static const float delays[] = {0.5f, 100, 700, 2000, 3000};
    for (int i = 0; i < 5; i++) {
        Effect d(ECHO, &delays[i], 4);
        d.lock(floats(1), 480, floats(1), 480);
        values(d, ECHO, "defaults");
        float late[3] = {1, 0.5f, 1900};
        d.p->SetParameters(late, 12);
        int at = -1;
        for (int pass = -1; pass < 200; pass++) {
            fill(480, 0);
            in[0] = pass ? 0.0f : 1.0f;
            d.run(in, in, 480);
            for (int k = 0; k < 480 && at < 0; k++)
                if (in[k] != 0)
                    at = pass * 480 + k;
        }
        printf("  longest %g ms: 1900 ms are %d frames\n", delays[i], at);
    }
}

static void sounds()
{
    printf("eq, limiter, fx reverb: sound\n");
    Effect flat(EQ), limit(LIMITER), room(ROOM);
    flat.lock(floats(2), 480, floats(2), 480);
    limit.lock(floats(2), 480, floats(2), 480);
    room.lock(floats(2), 480, floats(2), 480);
    seed = 3;
    bool same = true;
    float highest = 0;
    for (int pass = 0; pass < 20; pass++) {
        for (int i = 0; i < 960; i++)
            in[i] = out[i] = noise() * 4;
        flat.run(in, in, 480);
        for (int i = 0; i < 960; i++)
            same = same && fabsf(in[i] - out[i]) < 1e-3f;
        if (pass) {
            limit.run(in, in, 480);
            for (int i = 0; i < 960; i++)
                highest = fabsf(in[i]) > highest ? fabsf(in[i]) : highest;
        } else {
            fill(960, 0);
            limit.run(in, in, 480);
        }
    }
    printf("  a flat EQ changes nothing %d, the limiter keeps within 1 %d\n", same, highest <= 1.0001f && highest > 0.5f);
    // A band's gain, for a sine at its middle and one far above it.
    float bands[12] = {1000, 4, 1, 800, 1, 1, 2000, 1, 1, 10000, 1, 1};
    for (int k = 0; k < 2; k++) {
        flat.p->SetParameters(bands, 48);
        flat.x->Reset();
        int period = k ? 4 : 48;
        double before = 0, after = 0;
        for (int pass = 0; pass < 100; pass++) {
            for (int i = 0; i < 960; i++)
                in[i] = (float)(0.1 * sin(6.283185307179586 * (i / 2 % period) / period));
            before += pass >= 50 ? energy(in, 960) : 0;
            flat.run(in, in, 480);
            after += pass >= 50 ? energy(in, 960) : 0;
        }
        printf("  a band of 12 dB: %.2f dB\n", 10 * log10(after / before));
    }
    // Where a click comes out of the limiter.
    static const int rates[] = {22050, 44100, 48000, 96000};
    for (int k = 0; k < 4; k++) {
        Effect e(LIMITER);
        e.lock(floats(1, rates[k]), 480, floats(1, rates[k]), 480);
        int at = -1;
        for (int pass = -2; pass < 6; pass++) {
            fill(480, 0);
            in[0] = pass ? 0.0f : 0.1f;
            e.run(in, in, 480);
            for (int i = 0; i < 480 && at < 0; i++)
                if (in[i] != 0)
                    at = pass * 480 + i;
        }
        printf("  the limiter's delay at %d: %d\n", rates[k], at);
    }
    double tail = 0, end = 0;
    for (int pass = 0; pass < 600; pass++) {
        for (int i = 0; i < 960; i++)
            in[i] = pass < 10 ? noise() : 0.0f;
        room.run(in, in, 480);
        tail += pass >= 20 && pass < 30 ? energy(in, 960) : 0;
        end += pass >= 590 ? energy(in, 960) : 0;
    }
    printf("  the fx reverb has a tail %d that ends %d\n", tail > 1, end < tail * 1e-9);
}

int main()
{
    HMODULE dll = LoadLibraryA("xaudio2_9.dll");
    create_meter = (Create)(void *)GetProcAddress(dll, "CreateAudioVolumeMeter");
    create_reverb = (Create)(void *)GetProcAddress(dll, "CreateAudioReverb");
    create_reverb28 = (Create)(void *)GetProcAddress(dll, "CreateAudioReverbV2_8");
    create_fx = (CreateFx)(void *)GetProcAddress(dll, "CreateFX");
    if (!create_meter || !create_reverb || !create_reverb28 || !create_fx) {
        printf("exports missing\n");
        return 1;
    }
    // Windows's CreateFX effects work only while an engine, a meter or a
    // reverb is alive.
    Effect alive(METER);
    for (int kind = 0; kind < KINDS; kind++) {
        Effect e(kind);
        describe(kind, e, false);
    }
    IUnknown *none = (IUnknown *)1;
    HRESULT unknown = create_fx(METER7, &none, 0, 0), null = create_meter(0);
    printf("no such effect %08lx, pointer kept %d; no pointer %08lx\n", hex(unknown), none == (IUnknown *)1, hex(null));
    static const int asked[] = {METER, REVERB, EQ, ROOM};
    for (int i = 0; i < 4; i++) {
        Effect e(asked[i]);
        formats(asked[i], e);
    }
    static const int locked[] = {METER, REVERB, EQ, ECHO};
    for (int i = 0; i < 4; i++)
        locks(locked[i]);
    meter();
    {
        Effect e(REVERB), old(REVERB28);
        reverb(REVERB, e, 57);
        reverb(REVERB28, old, 56);
    }
    reverb_sound();
    for (int kind = EQ; kind < KINDS; kind++)
        fx(kind);
    echo();
    sounds();

    // 2.7's two classes, with their own interfaces.
    HMODULE seven = LoadLibraryA("XAudio2_7.dll");
    GetClass get = (GetClass)(void *)GetProcAddress(seven, "DllGetClassObject");
    if (!get) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no XAudio2_7.dll\n");
        return 0;
    }
    for (int i = 0; i < 2; i++) {
        IClassFactory *factory = 0;
        IUnknown *u = 0;
        HRESULT a = get(i ? REVERB7 : METER7, IID_IClassFactory, (void **)&factory);
        HRESULT b = factory ? factory->CreateInstance(0, IID_IUnknown, (void **)&u) : E_FAIL;
        printf("2.7: class %08lx object %08lx\n", hex(a), hex(b));
        if (!u)
            return 0;
        factory->Release();
        Effect e(u, true);
        describe(KINDS + i, e, true);
        ask(e, true, floats(2), floats(6));
        ask(e, true, floats(2), floats(8));
        ask(e, true, floats(1), floats(3));
        if (i)
            reverb(KINDS + i, e, 52);
    }
    return 0;
}
