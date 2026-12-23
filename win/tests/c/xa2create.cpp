/* XAudio2 2.9 and 2.8: making the engine and its voices. Which flags,
   processors and versions the functions take, which interfaces an engine
   has and how it is counted, and which channels, rates, flags, formats and
   ratios each kind of voice may have; what a refused call leaves behind. */
// toolchains: mt md mingw-msvcrt mingw-ucrt
// libs: ole32
#include "helpers/xa2.h"

static const Library *dll;

static IXAudio2 *stopped_engine(void)
{
    IXAudio2 *engine = NULL;
    dll->create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR);
    engine->StopEngine();
    return engine;
}

static void details(IXAudio2Voice *voice)
{
    XAUDIO2_VOICE_DETAILS d;
    voice->GetVoiceDetails(&d);
    printf(", flags %x active %x, %u ch, %u Hz", d.CreationFlags, d.ActiveFlags, d.InputChannels, d.InputSampleRate);
}

/* ---- The engine --------------------------------------------------------- */

static void functions(const char *name, HRESULT result, IXAudio2 *engine)
{
    printf("  %s: %s, %s\n", name, code(result), out_is(engine));
    if (FAILED(result)) return;
    static const struct { const char *name; const GUID *id; } ids[] = {
        {"IUnknown", &ID_Unknown}, {"IXAudio2 2.9", &ID_XAudio2_9}, {"IXAudio2 2.8", &ID_XAudio2_8},
        {"IXAudio2 2.7", &ID_XAudio2_7}, {"IXAudio2Extension", &ID_XAudio2Extension}, {"IXAPO", &ID_XAPO},
    };
    for (size_t i = 0; i < sizeof ids / sizeof *ids; i++) {
        void *got = (void *)1;
        HRESULT r = engine->QueryInterface(*ids[i].id, &got);
        printf("    %-18s %s, %s", ids[i].name, code(r), got == engine ? "the same pointer" : out_is(got));
        if (SUCCEEDED(r)) {
            ULONG left = ((IUnknown *)got)->Release();
            printf(", %lu left", left);
        }
        puts("");
    }
    HRESULT null_out = engine->QueryInterface(ID_Unknown, NULL);
    ULONG more = engine->AddRef(), less = engine->Release();
    printf("    no out pointer %s, AddRef %lu, Release %lu\n", code(null_out), more, less);
    WAVEFORMATEX f = pcm(2, 48000, 16);
    IXAudio2SourceVoice *source = untouched<IXAudio2SourceVoice>();
    IXAudio2SubmixVoice *submix = untouched<IXAudio2SubmixVoice>();
    HRESULT s = engine->CreateSourceVoice(&source, &f), m = engine->CreateSubmixVoice(&submix, 2, 48000);
    printf("    without a master: source %s %s, submix %s %s\n", code(s), out_is(source), code(m), out_is(submix));
    ULONG last = engine->Release();
    printf("    last Release %lu\n", last);
}

static void engines(void)
{
    puts("making an engine:");
    IXAudio2 *engine = untouched<IXAudio2>();
    HRESULT r = dll->create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR);
    functions("XAudio2Create", r, engine);
    printf("  XAudio2CreateV2_9 is %s\n", dll->create_v29 ? "there" : "missing");
    if (dll->create_v29) {
        engine = untouched<IXAudio2>();
        r = dll->create_v29(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR);
        functions("XAudio2CreateV2_9", r, engine);
    }
    static const DWORD versions[] = {0, 0x06020000, 0x06030000, 0x0A000000, 0x0A000006, 0x0A000010, 0xffffffff};
    for (size_t i = 0; i < sizeof versions / sizeof *versions; i++) {
        engine = untouched<IXAudio2>();
        r = dll->create_with(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR, versions[i]);
        char name[60];
        sprintf(name, "XAudio2CreateWithVersionInfo %08lx", versions[i]);
        functions(name, r, engine);
    }
    HRESULT null_out = dll->create(NULL, 0, XAUDIO2_DEFAULT_PROCESSOR);
    printf("  no out pointer: %s\n", code(null_out));

    printf("  flags taken:");
    for (int bit = -1; bit < 32; bit++) {
        engine = untouched<IXAudio2>();
        r = dll->create(&engine, bit < 0 ? 0 : 1u << bit, XAUDIO2_DEFAULT_PROCESSOR);
        if (SUCCEEDED(r)) {
            printf(" %x", bit < 0 ? 0 : 1u << bit);
            engine->Release();
        } else if (r != XAUDIO2_E_INVALID_CALL || engine != untouched<IXAudio2>())
            printf(" (%x: %s, %s)", 1u << bit, code(r), out_is(engine));
    }
    puts("");
    static const UINT32 processors[] = {0, 1, 2, 3, 0x80, 0x10000001, 0x80000000, 0xffffffff};
    for (size_t i = 0; i < sizeof processors / sizeof *processors; i++) {
        engine = NULL;
        r = dll->create(&engine, i & 1 ? XAUDIO2_1024_QUANTUM : 0, processors[i]);
        printf("  processors %x: %s", processors[i], code(r));
        IXAudio2Extension *extension = NULL;
        if (SUCCEEDED(r) && SUCCEEDED(engine->QueryInterface(ID_XAudio2Extension, (void **)&extension))) {
            UINT32 on = 0, numerator = 0, denominator = 0;
            extension->GetProcessor(&on);
            extension->GetProcessingQuantum(&numerator, &denominator);
            printf(", runs on %x, a pass is %u/%u s", on, numerator, denominator);
            extension->GetProcessor(NULL);
            extension->GetProcessingQuantum(NULL, NULL);
            extension->Release();
        }
        if (SUCCEEDED(r)) engine->Release();
        puts("");
    }
}

/* ---- The mastering voice ------------------------------------------------ */

static void master(UINT32 channels, UINT32 rate, UINT32 flags = 0, LPCWSTR device = NULL, int category = 6)
{
    IXAudio2 *engine = stopped_engine();
    IXAudio2MasteringVoice *voice = untouched<IXAudio2MasteringVoice>();
    HRESULT r = engine->CreateMasteringVoice(&voice, channels, rate, flags, device, NULL, category);
    printf("  %u ch, %u Hz, flags %x%s, category %d: %s", channels, rate, flags, device ? *device ? ", a bad device" : ", an empty device" : "", category, code(r));
    if (SUCCEEDED(r)) {
        /* The device's own channels and rate are not for a test to show. */
        if (channels && rate) {
            details(voice);
            DWORD mask = 0;
            HRESULT m = voice->GetChannelMask(&mask);
            printf(", mask %s %lx", code(m), mask);
        }
        voice->DestroyVoice();
    } else printf(", %s", out_is(voice));
    puts("");
    engine->Release();
}

static void masters(void)
{
    puts("mastering voices:");
    for (UINT32 channels = 1; channels <= 9; channels++) master(channels, 48000);
    master(64, 48000);
    master(65, 48000);
    static const UINT32 rates[] = {999, 1000, 1001, 11025, 22050, 31950, 32050, 44100, 44101, 47999, 96000, 192000, 200000, 200001};
    for (size_t i = 0; i < sizeof rates / sizeof *rates; i++) master(2, rates[i]);
    master(0, 48000);
    master(2, 0);
    master(0, 0);
    for (int bit = 0; bit < 20; bit++) master(2, 48000, 1u << bit);
    master(2, 48000, 0, L"no such device");
    master(2, 48000, 0, L"");
    master(2, 48000, 0, NULL, -1);
    master(2, 48000, 0, NULL, 12);

    IXAudio2 *engine = stopped_engine();
    HRESULT null_out = engine->CreateMasteringVoice(NULL, 2, 48000);
    IXAudio2MasteringVoice *first = silent_master(engine, 2, 48000), *second = untouched<IXAudio2MasteringVoice>();
    HRESULT again = engine->CreateMasteringVoice(&second, 2, 48000);
    printf("  no out pointer: %s; a second one: %s, %s\n", code(null_out), code(again), out_is(second));
    first->DestroyVoice();
    again = engine->CreateMasteringVoice(&second, 2, 48000);
    printf("  after the first is gone: %s\n", code(again));
    second->DestroyVoice();
    engine->Release();

    /* A pass of 1024 samples at 48 kHz: rates are rounded to its own. */
    dll->create(&engine, XAUDIO2_1024_QUANTUM, XAUDIO2_DEFAULT_PROCESSOR);
    engine->StopEngine();
    first = silent_master(engine, 2, 48000);
    static const UINT32 other[] = {1000, 8000, 11025, 24000, 32000, 44100, 48000, 96000};
    printf("  submix rates with passes of 1024:");
    for (size_t i = 0; i < sizeof other / sizeof *other; i++) {
        IXAudio2SubmixVoice *submix = NULL;
        engine->CreateSubmixVoice(&submix, 1, other[i]);
        XAUDIO2_VOICE_DETAILS d;
        submix->GetVoiceDetails(&d);
        printf(" %u -> %u", other[i], d.InputSampleRate);
        submix->DestroyVoice();
    }
    puts("");
    first->DestroyVoice();
    engine->Release();
}

/* ---- Source and submix voices ------------------------------------------- */

static IXAudio2 *graph;

static void source(const char *name, const WAVEFORMATEX *format, UINT32 flags = 0, float ratio = 2)
{
    IXAudio2SourceVoice *voice = untouched<IXAudio2SourceVoice>();
    HRESULT r = graph->CreateSourceVoice(&voice, format, flags, ratio);
    printf("  %-32s %s", name, code(r));
    if (SUCCEEDED(r)) {
        details(voice);
        voice->DestroyVoice();
    } else printf(", %s", out_is(voice));
    puts("");
}

static void plain_formats(void)
{
    char name[80];
    puts("source voices, WAVEFORMATEX:");
    source("no format", NULL);
    static const UINT32 sizes[] = {0, 4, 8, 12, 16, 20, 24, 32, 64};
    for (size_t i = 0; i < sizeof sizes / sizeof *sizes; i++)
        for (WORD tag = 1; tag <= 3; tag += 2) {
            WAVEFORMATEX f = pcm(2, 48000, sizes[i]);
            f.wFormatTag = tag;
            sprintf(name, "tag %u, %u bits", tag, sizes[i]);
            source(name, &f);
        }
    static const UINT32 channels[] = {0, 1, 8, 64, 65};
    for (size_t i = 0; i < sizeof channels / sizeof *channels; i++) {
        WAVEFORMATEX f = pcm(channels[i], 48000, 16);
        sprintf(name, "%u channels", channels[i]);
        source(name, &f);
    }
    static const UINT32 rates[] = {0, 999, 1000, 1001, 11025, 44100, 48001, 199999, 200000, 200001};
    for (size_t i = 0; i < sizeof rates / sizeof *rates; i++) {
        WAVEFORMATEX f = pcm(2, rates[i], 16);
        sprintf(name, "%u Hz", rates[i]);
        source(name, &f);
    }
    struct { WAVEFORMATEX f; BYTE after[64]; } w;
    memset(&w, 0, sizeof w);
    static const WORD aligns[] = {0, 2, 8};
    for (size_t i = 0; i < sizeof aligns / sizeof *aligns; i++) {
        w.f = pcm(2, 48000, 16);
        w.f.nBlockAlign = aligns[i];
        sprintf(name, "nBlockAlign %u for 4", aligns[i]);
        source(name, &w.f);
    }
    for (int off = -1; off <= 1; off++) {
        w.f = pcm(2, 48000, 16);
        w.f.nAvgBytesPerSec += off;
        sprintf(name, "nAvgBytesPerSec %+d", off);
        source(name, &w.f);
    }
    for (WORD extra = 1; extra <= 23; extra += 22) {
        w.f = pcm(2, 48000, 16);
        w.f.cbSize = extra;
        sprintf(name, "cbSize %u", extra);
        source(name, &w.f);
    }
    static const WORD tags[] = {0, 2, 6, 7, 0x11, 0x55, 0x165, 0x166, 0xfffe};
    for (size_t i = 0; i < sizeof tags / sizeof *tags; i++) {
        w.f = pcm(2, 48000, 16);
        w.f.wFormatTag = tags[i];
        sprintf(name, "tag %x, cbSize 0", tags[i]);
        source(name, &w.f);
    }
}

static void extensible_formats(void)
{
    char name[80];
    puts("source voices, WAVEFORMATEXTENSIBLE:");
    static const UINT32 sizes[] = {8, 16, 24, 32};
    for (size_t i = 0; i < sizeof sizes / sizeof *sizes; i++)
        for (DWORD sub = 1; sub <= 3; sub += 2) {
            printf("  sub %lu, %u bits, valid bits taken:", sub, sizes[i]);
            for (UINT32 valid = 0; valid <= 33; valid++) {
                WAVEFORMATEXTENSIBLE e = extensible(2, 48000, sizes[i], valid, 3);
                e.SubFormat.Data1 = sub;
                IXAudio2SourceVoice *voice = NULL;
                if (FAILED(graph->CreateSourceVoice(&voice, &e.Format))) continue;
                printf(" %u", valid);
                voice->DestroyVoice();
            }
            puts("");
        }
    static const struct { UINT32 channels; DWORD mask; } masks[] = {
        {2, 0}, {2, 1}, {2, 3}, {2, 7}, {2, 0xc}, {2, 0x3f}, {2, 0x40001}, {2, 0x80000001}, {1, 4}, {1, 0x80000000}, {6, 0x3f}, {6, 0x60f}, {8, 0x63f}, {8, 0xff},
    };
    for (size_t i = 0; i < sizeof masks / sizeof *masks; i++) {
        WAVEFORMATEXTENSIBLE e = extensible(masks[i].channels, 48000, 16, 16, masks[i].mask);
        sprintf(name, "%u channels, mask %lx", masks[i].channels, masks[i].mask);
        source(name, &e.Format);
    }
    WAVEFORMATEXTENSIBLE e = extensible(2, 48000, 16, 16, 3);
    for (WORD extra = 21; extra <= 23; extra++) {
        e.Format.cbSize = extra;
        sprintf(name, "cbSize %u", extra);
        source(name, &e.Format);
    }
    e.Format.cbSize = 22;
    e.SubFormat.Data1 = 2;
    source("sub ADPCM", &e.Format);
    e.SubFormat.Data1 = 1;
    e.SubFormat.Data2 = 1;
    source("another sub GUID", &e.Format);
}

static void adpcm_with(const char *name, const Adpcm &a) { source(name, &a.format); }

static void adpcm_formats(void)
{
    puts("source voices, ADPCM:");
    for (UINT32 channels = 1; channels <= 3; channels++) {
        printf("  %u ch, samples to a block taken:", channels);
        for (UINT32 samples = 2; samples <= 2048; samples += 2) {
            Adpcm a = adpcm(channels, 44100, samples);
            IXAudio2SourceVoice *voice = NULL;
            if (FAILED(graph->CreateSourceVoice(&voice, &a.format))) continue;
            printf(" %u (%u bytes)", samples, a.format.nBlockAlign);
            voice->DestroyVoice();
        }
        puts("");
    }
    Adpcm good = adpcm(2, 44100, 128), a = good;
    adpcm_with("128 samples, stereo", a);
    a.pair[0] = 255;
    adpcm_with("first coefficient changed", a);
    a = good, a.pair[6] = 1;
    adpcm_with("a middle one changed", a);
    a = good, a.pair[13] = 0;
    adpcm_with("the last one changed", a);
    a = good, a.pairs = 8;
    adpcm_with("wNumCoef 8, cbSize 32", a);
    a.format.cbSize = 36, a.pair[14] = 1;
    adpcm_with("wNumCoef 8, cbSize 36", a);
    a = good, a.pairs = 6;
    adpcm_with("wNumCoef 6, cbSize 32", a);
    a.format.cbSize = 28;
    adpcm_with("wNumCoef 6, cbSize 28", a);
    static const WORD extras[] = {0, 4, 28, 31, 33, 36};
    for (size_t i = 0; i < sizeof extras / sizeof *extras; i++) {
        a = good, a.format.cbSize = extras[i];
        char name[40];
        sprintf(name, "wNumCoef 7, cbSize %u", extras[i]);
        adpcm_with(name, a);
    }
    static const WORD samples[] = {0, 1, 2, 64, 126, 127, 129, 130, 256};
    for (size_t i = 0; i < sizeof samples / sizeof *samples; i++) {
        a = good, a.samples = samples[i];
        char name[40];
        sprintf(name, "%u samples in 140 bytes", samples[i]);
        adpcm_with(name, a);
    }
    a = good, a.format.nAvgBytesPerSec = 0;
    adpcm_with("nAvgBytesPerSec 0", a);
    a = good, a.format.wBitsPerSample = 16;
    adpcm_with("16 bits", a);
    a = good, a.format.nSamplesPerSec = 999;
    adpcm_with("999 Hz", a);
}

static void flags_and_ratios(void)
{
    char name[60];
    puts("source voices, flags and ratios:");
    WAVEFORMATEX same = pcm(2, 48000, 16), other = pcm(2, 44100, 16);
    for (int bit = 0; bit < 18; bit++) {
        sprintf(name, "flags %x", 1u << bit);
        source(name, &same, 1u << bit);
    }
    for (UINT32 flags = 6; flags <= 14; flags += 2) {
        sprintf(name, "flags %x", flags);
        source(name, &same, flags);
    }
    source("NOPITCH, 44100 Hz", &other, XAUDIO2_VOICE_NOPITCH);
    source("NOSRC, 44100 Hz", &other, XAUDIO2_VOICE_NOSRC);
    static const unsigned ratios[] = {0, 0xbf800000, 0x3a7fffff, 0x3a800000, 0x3f000000, 0x44800000, 0x44800001, 0x7f800000, 0x7fc00000};
    for (size_t i = 0; i < sizeof ratios / sizeof *ratios; i++) {
        sprintf(name, "MaxFrequencyRatio %08x", ratios[i]);
        source(name, &same, 0, from_bits(ratios[i]));
    }
    source("NOPITCH, ratio 0", &same, XAUDIO2_VOICE_NOPITCH, 0);
    HRESULT null_out = graph->CreateSourceVoice(NULL, &same);
    printf("  no out pointer: %s\n", code(null_out));
}

static void submix(UINT32 channels, UINT32 rate, UINT32 flags = 0, UINT32 stage = 0)
{
    IXAudio2SubmixVoice *voice = untouched<IXAudio2SubmixVoice>();
    HRESULT r = graph->CreateSubmixVoice(&voice, channels, rate, flags, stage);
    printf("  %u ch, %u Hz, flags %x, stage %u: %s", channels, rate, flags, stage, code(r));
    if (SUCCEEDED(r)) {
        details(voice);
        voice->DestroyVoice();
    } else printf(", %s", out_is(voice));
    puts("");
}

static void submixes(void)
{
    puts("submix voices:");
    static const UINT32 channels[] = {0, 1, 64, 65};
    for (size_t i = 0; i < sizeof channels / sizeof *channels; i++) submix(channels[i], 48000);
    static const UINT32 rates[] = {999, 1000, 1001, 11025, 22050, 31901, 31999, 32001, 32099, 44100, 44199, 200000, 200001};
    for (size_t i = 0; i < sizeof rates / sizeof *rates; i++) submix(2, rates[i]);
    for (int bit = 0; bit < 18; bit++) submix(2, 48000, 1u << bit);
    submix(2, 48000, 0, 1);
    submix(2, 48000, 0, 0xffffffff);
    HRESULT null_out = graph->CreateSubmixVoice(NULL, 2, 48000);
    printf("  no out pointer: %s\n", code(null_out));
}

int main(void)
{
    Library nine = library("xaudio2_9.dll"), eight = library("xaudio2_8.dll");
    printf("xaudio2_8.dll's functions are xaudio2_9.dll's: %s\n", eight.create == nine.create && eight.create_with == nine.create_with ? "yes" : "no");
    /* An engine needs no COM. */
    IXAudio2 *early = untouched<IXAudio2>();
    HRESULT r = nine.create(&early, 0, XAUDIO2_DEFAULT_PROCESSOR);
    printf("without CoInitialize: %s\n", code(r));
    early->Release();
    CoInitializeEx(NULL, COINIT_MULTITHREADED);

    const Library *both[2] = {&nine, &eight};
    for (int i = 0; i < 2; i++) {
        dll = both[i];
        printf("== %s\n", dll->name);
        graph = stopped_engine();
        IXAudio2MasteringVoice *quiet = silent_master(graph, 2, 48000);
        if (!quiet) return 0;
        engines();
        if (i == 0) masters();
        plain_formats();
        if (i == 0) {
            extensible_formats();
            adpcm_formats();
            flags_and_ratios();
            submixes();
        }
        quiet->DestroyVoice();
        ULONG left = graph->Release();
        printf("released: %lu\n", left);
    }
    CoUninitialize();
    return 0;
}
