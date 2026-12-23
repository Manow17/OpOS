/* XAudio2 2.7, made through COM as older games do: the class and its
   factory, devices, what each creation call and setter answers (2.7 refuses
   far less than 2.8 and later), default matrices, buffers, the order of the
   callbacks, DestroyVoice's rules, a program's effect and the volume meter.
   Nothing can be heard: buffers are zeros or end in an effect that writes
   zeros, and the mastering voice is at 2^-20. */
// toolchains: mt md mingw-msvcrt mingw-ucrt
// libs: ole32 uuid
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include "helpers/xaudio2_7.h"

static IXAudio2 *engine;
static IXAudio2MasteringVoice *master;
static short zeros[48000 * 2];

/* What the engine's thread and the program's own calls did, in order. */
static CRITICAL_SECTION guard;
static char text[4000];
static int used;
static volatile LONG passes;

static void put(const char *what)
{
    EnterCriticalSection(&guard);
    int n = (int)strlen(what);
    if (used + n + 2 < (int)sizeof text) {
        memcpy(text + used, what, n);
        used += n;
        text[used++] = ' ';
        text[used] = 0;
    }
    LeaveCriticalSection(&guard);
}

static void show(const char *title)
{
    EnterCriticalSection(&guard);
    printf("  %s: %s\n", title, used ? text : "nothing");
    used = 0;
    text[0] = 0;
    LeaveCriticalSection(&guard);
}

static void answer(const char *title, HRESULT h)
{
    printf("  %-34s %08lx\n", title, (unsigned long)h);
}

static WAVEFORMATEX format(int channels, int rate, int bits, int tag = WAVE_FORMAT_PCM)
{
    WAVEFORMATEX f;
    f.wFormatTag = (WORD)tag;
    f.nChannels = (WORD)channels;
    f.nSamplesPerSec = rate;
    f.wBitsPerSample = (WORD)bits;
    f.nBlockAlign = (WORD)(channels * bits / 8);
    f.nAvgBytesPerSec = rate * f.nBlockAlign;
    f.cbSize = 0;
    return f;
}

static XAUDIO2_BUFFER silence(int frames, int context, UINT32 flags = 0)
{
    XAUDIO2_BUFFER b;
    memset(&b, 0, sizeof b);
    b.Flags = flags;
    b.AudioBytes = frames * 4;
    b.pAudioData = (const BYTE *)zeros;
    b.pContext = (void *)(size_t)context;
    return b;
}

/* The first `detailed` passes are logged with everything that is in them. */
struct Listener : IXAudio2VoiceCallback, IXAudio2EngineCallback {
    volatile LONG detailed;
    bool on()
    {
        return detailed > 0;
    }
    void event(const char *name, void *context)
    {
        char t[32];
        sprintf(t, "%s(%d)", name, (int)(size_t)context);
        put(t);
    }
    void STDMETHODCALLTYPE OnProcessingPassStart()
    {
        if (on())
            put("[");
    }
    void STDMETHODCALLTYPE OnProcessingPassEnd()
    {
        if (on()) {
            put("]");
            InterlockedDecrement(&detailed);
        }
        InterlockedIncrement(&passes);
    }
    void STDMETHODCALLTYPE OnCriticalError(HRESULT)
    {
        put("critical");
    }
    void STDMETHODCALLTYPE OnVoiceProcessingPassStart(UINT32 bytes)
    {
        char t[32];
        sprintf(t, "needs%u", (unsigned)bytes);
        if (on())
            put(t);
    }
    void STDMETHODCALLTYPE OnVoiceProcessingPassEnd()
    {
        if (on())
            put("done");
    }
    void STDMETHODCALLTYPE OnStreamEnd()
    {
        put("stream-end");
    }
    void STDMETHODCALLTYPE OnBufferStart(void *context)
    {
        event("start", context);
    }
    void STDMETHODCALLTYPE OnBufferEnd(void *context)
    {
        event("end", context);
    }
    void STDMETHODCALLTYPE OnLoopEnd(void *context)
    {
        event("loop", context);
    }
    void STDMETHODCALLTYPE OnVoiceError(void *context, HRESULT)
    {
        event("error", context);
    }
};
static Listener listener;

/* Lets the engine make at least `count` passes; false after two seconds. */
static bool run(int count)
{
    LONG first = passes;
    engine->StartEngine();
    int waited = 0;
    while (passes - first < count && waited++ < 400)
        Sleep(5);
    engine->StopEngine();
    if (passes - first >= count)
        return true;
    printf("  the engine makes no passes\n");
    return false;
}

static void state(const char *title, IXAudio2SourceVoice *voice, bool samples = true)
{
    XAUDIO2_VOICE_STATE s;
    memset(&s, 0xcc, sizeof s);
    voice->GetState(&s);
    printf("  %s: %u queued, context %d", title, (unsigned)s.BuffersQueued, (int)(size_t)s.pCurrentBufferContext);
    if (samples)
        printf(", %u samples", (unsigned)s.SamplesPlayed);
    printf("\n");
}

static const char *pointer(void *p)
{
    return p == NULL ? "null" : p == (void *)1 ? "untouched" : "set";
}

static void unknowns(const char *title, IUnknown *object)
{
    static const GUID newer = {0x2B02E3CF, 0x2E0B, 0x4EC3, {0xBE, 0x45, 0x1B, 0x2A, 0x3F, 0xE7, 0x21, 0x0D}};
    const GUID *ids[] = {&IID_IUnknown, &IID_IXAudio2, &newer, &IID_IXAPO, &IID_IXAPOParameters, &IID_IClassFactory};
    const char *names[] = {"IUnknown", "IXAudio2", "2.9's", "IXAPO", "IXAPOParameters", "IClassFactory"};
    printf("  %s:", title);
    for (int i = 0; i < 6; i++) {
        void *p = (void *)1;
        HRESULT h = object->QueryInterface(*ids[i], &p);
        printf(" %s %08lx %s;", names[i], (unsigned long)h, pointer(p));
        if (h == S_OK)
            ((IUnknown *)p)->Release();
    }
    printf("\n");
}

static void classes(void)
{
    printf("classes:\n");
    static const GUID nobody = {0x12345678, 1, 2, {3, 4, 5, 6, 7, 8, 9, 10}};
    void *p = (void *)1;
    HRESULT h = CoCreateInstance(CLSID_XAudio2, NULL, CLSCTX_INPROC_SERVER, nobody, &p);
    printf("  an unknown interface: %08lx %s\n", (unsigned long)h, pointer(p));
    struct Outer : IUnknown {
        HRESULT STDMETHODCALLTYPE QueryInterface(REFIID, void **out)
        {
            *out = NULL;
            return E_NOINTERFACE;
        }
        ULONG STDMETHODCALLTYPE AddRef()
        {
            return 2;
        }
        ULONG STDMETHODCALLTYPE Release()
        {
            return 1;
        }
    } outer;
    p = (void *)1;
    h = CoCreateInstance(CLSID_XAudio2, &outer, CLSCTX_INPROC_SERVER, IID_IUnknown, &p);
    printf("  aggregated: %08lx %s\n", (unsigned long)h, pointer(p));

    HMODULE dll = GetModuleHandleA("xaudio2_7.dll");
    typedef HRESULT(WINAPI * GetClass)(REFCLSID, REFIID, void **);
    GetClass get = dll ? (GetClass)(void *)GetProcAddress(dll, "DllGetClassObject") : NULL;
    printf("  the DLL: %s, DllGetClassObject %s\n", dll ? "loaded" : "not loaded", get ? "found" : "missing");
    if (!get)
        return;
    const GUID *ids[] = {&CLSID_XAudio2, &CLSID_XAudio2_Debug, &CLSID_AudioVolumeMeter, &CLSID_AudioReverb, &nobody};
    const char *names[] = {"XAudio2", "the debug engine", "the volume meter", "the reverb", "an unknown class"};
    for (int i = 0; i < 5; i++) {
        IClassFactory *factory = (IClassFactory *)1;
        h = get(*ids[i], IID_IClassFactory, (void **)&factory);
        printf("  %s: factory %08lx %s\n", names[i], (unsigned long)h, pointer(factory));
        if (h != S_OK)
            continue;
        IUnknown *object = (IUnknown *)1;
        h = factory->CreateInstance(NULL, IID_IUnknown, (void **)&object);
        printf("  made: %08lx\n", (unsigned long)h);
        if (h == S_OK) {
            unknowns("interfaces", object);
            ULONG more = object->AddRef();
            ULONG less = object->Release();
            ULONG last = object->Release();
            printf("  references: %lu, %lu, %lu\n", (unsigned long)more, (unsigned long)less, (unsigned long)last);
        }
        answer("LockServer(TRUE)", factory->LockServer(TRUE));
        answer("LockServer(FALSE)", factory->LockServer(FALSE));
        ULONG left = factory->Release();
        printf("  the factory's last reference: %lu\n", (unsigned long)left);
    }
}

static void devices(void)
{
    printf("devices, before Initialize:\n");
    UINT32 count = 0;
    HRESULT h = engine->GetDeviceCount(&count);
    printf("  GetDeviceCount: %08lx, %s\n", (unsigned long)h, count ? "some" : "none");
    static XAUDIO2_DEVICE_DETAILS d;
    memset(&d, 0xcc, sizeof d);
    h = engine->GetDeviceDetails(0, &d);
    const WAVEFORMATEXTENSIBLE &f = d.OutputFormat;
    int id = 0, name = 0;
    while (id < 256 && d.DeviceID[id])
        id++;
    while (name < 256 && d.DisplayName[name])
        name++;
    printf("  the first: %08lx, %s, id %s, name %s\n", (unsigned long)h, d.Role & DefaultMultimediaDevice ? "the default" : "not the default",
           id && id < 256 ? "given" : "wrong", name && name < 256 ? "given" : "wrong");
    printf("  its format: tag %04x, %u more bytes, %s\n", f.Format.wFormatTag, f.Format.cbSize,
           f.Format.nBlockAlign == f.Format.nChannels * f.Format.wBitsPerSample / 8 && f.Format.nAvgBytesPerSec == f.Format.nSamplesPerSec * f.Format.nBlockAlign ? "consistent" : "inconsistent");
    answer("one past the last", engine->GetDeviceDetails(count, &d));
    answer("device -1", engine->GetDeviceDetails(0xffffffff, &d));
    answer("RegisterForCallbacks", engine->RegisterForCallbacks(&listener));
    answer("StartEngine", engine->StartEngine());
    engine->StopEngine();
}

static void source(const char *title, const WAVEFORMATEX *f, UINT32 flags = 0, float ratio = 2)
{
    IXAudio2SourceVoice *v = (IXAudio2SourceVoice *)1;
    HRESULT h = engine->CreateSourceVoice(&v, f, flags, ratio);
    printf("  source, %-24s %08lx %s", title, (unsigned long)h, pointer(v));
    if (h == S_OK) {
        XAUDIO2_VOICE_DETAILS d;
        v->GetVoiceDetails(&d);
        printf(": flags %x, %u channels, %u Hz", (unsigned)d.CreationFlags, (unsigned)d.InputChannels, (unsigned)d.InputSampleRate);
        v->DestroyVoice();
    }
    printf("\n");
}

static void submix(UINT32 channels, UINT32 rate, UINT32 flags = 0, UINT32 stage = 0)
{
    IXAudio2SubmixVoice *v = (IXAudio2SubmixVoice *)1;
    HRESULT h = engine->CreateSubmixVoice(&v, channels, rate, flags, stage);
    printf("  submix, %u channels, %u Hz, flags %x, stage %u: %08lx %s", (unsigned)channels, (unsigned)rate, (unsigned)flags, (unsigned)stage, (unsigned long)h, pointer(v));
    if (h == S_OK) {
        XAUDIO2_VOICE_DETAILS d;
        v->GetVoiceDetails(&d);
        printf(": flags %x, %u channels, %u Hz", (unsigned)d.CreationFlags, (unsigned)d.InputChannels, (unsigned)d.InputSampleRate);
        v->DestroyVoice();
    }
    printf("\n");
}

static void creation(void)
{
    printf("creating voices:\n");
    UINT32 count = 0;
    engine->GetDeviceCount(&count);
    IXAudio2MasteringVoice *m = (IXAudio2MasteringVoice *)1;
    HRESULT h = engine->CreateMasteringVoice(&m, 2, 48000, 0, count);
    printf("  a master on no device: %08lx %s\n", (unsigned long)h, pointer(m));
    h = engine->CreateMasteringVoice(&m, 65, 48000);
    printf("  a master of 65 channels: %08lx %s\n", (unsigned long)h, pointer(m));
    XAUDIO2_VOICE_DETAILS d;
    master->GetVoiceDetails(&d);
    printf("  the master: flags %x, %u channels, %u Hz\n", (unsigned)d.CreationFlags, (unsigned)d.InputChannels, (unsigned)d.InputSampleRate);

    WAVEFORMATEX f;
    static const int bits[] = {8, 16, 24, 32};
    for (int i = 0; i < 4; i++) {
        char t[32];
        sprintf(t, "PCM of %d bits", bits[i]);
        f = format(1, 48000, bits[i]);
        source(t, &f);
    }
    f = format(2, 44100, 32, WAVE_FORMAT_IEEE_FLOAT);
    source("floats", &f);
    f = format(64, 48000, 16);
    source("64 channels", &f);
    f = format(65, 48000, 16);
    source("65 channels", &f);
    f = format(1, 999, 16);
    source("999 Hz", &f);
    f = format(1, 200001, 16);
    source("200001 Hz", &f);
    f = format(1, 48000, 16);
    f.nAvgBytesPerSec = 1;
    source("a wrong byte rate", &f);
    f = format(1, 48000, 16);
    source("music", &f, XAUDIO2_VOICE_MUSIC);
    source("no pitch", &f, XAUDIO2_VOICE_NOPITCH);
    source("no rate conversion", &f, XAUDIO2_VOICE_NOSRC);
    source("a filter", &f, XAUDIO2_VOICE_USEFILTER);
    source("an unknown flag", &f, 0x1000);
    source("a ratio of 0", &f, 0, 0);
    source("a ratio of 2000", &f, 0, 2000);

    WAVEFORMATEXTENSIBLE e;
    memset(&e, 0, sizeof e);
    e.Format = format(2, 48000, 16, WAVE_FORMAT_EXTENSIBLE);
    e.Format.cbSize = 22;
    e.Samples.wValidBitsPerSample = 16;
    static const GUID pcm = {1, 0, 0x10, {0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71}};
    e.SubFormat = pcm;
    static const DWORD masks[] = {3, 0, 1, 7};
    for (int i = 0; i < 4; i++) {
        char t[32];
        sprintf(t, "2 channels, mask %lu", (unsigned long)masks[i]);
        e.dwChannelMask = masks[i];
        source(t, &e.Format);
    }

    submix(1, 48000);
    submix(64, 44100, 0, 7);
    submix(65, 48000);
    submix(2, 999);
    submix(2, 22050);
    submix(2, 47999);
    submix(2, 200001);
    submix(2, 48000, XAUDIO2_VOICE_USEFILTER);
    submix(2, 48000, 0x100);
}

static void setters(void)
{
    printf("setters:\n");
    WAVEFORMATEX f = format(2, 48000, 16);
    IXAudio2SourceVoice *v = NULL, *fixed = NULL;
    engine->CreateSourceVoice(&v, &f);
    engine->CreateSourceVoice(&fixed, &f, XAUDIO2_VOICE_NOPITCH);
    if (!v || !fixed)
        return;
    float value = 9;
    v->GetVolume(&value);
    printf("  fresh volume %g", value);
    v->GetFrequencyRatio(&value);
    printf(", ratio %g\n", value);
    static const float volumes[] = {0.25f, -1, 16777216.0f, 33554432.0f};
    for (int i = 0; i < 4; i++) {
        HRESULT h = v->SetVolume(volumes[i]);
        v->GetVolume(&value);
        printf("  volume %.0f/4: %08lx, now %.0f/4\n", volumes[i] * 4, (unsigned long)h, value * 4);
    }
    static const float ratios[] = {0.5f, 2, 3, 0};
    for (int i = 0; i < 4; i++) {
        v->SetFrequencyRatio(1);
        HRESULT h = v->SetFrequencyRatio(ratios[i]);
        v->GetFrequencyRatio(&value);
        printf("  ratio %g: %08lx, now %.7f\n", ratios[i], (unsigned long)h, value);
    }
    answer("a ratio without pitch", fixed->SetFrequencyRatio(1.5f));
    float both[2] = {0.5f, 0.25f}, got[4] = {9, 9, 9, 9};
    answer("two channel volumes", v->SetChannelVolumes(2, both));
    v->GetChannelVolumes(2, got);
    printf("  now %g %g\n", got[0], got[1]);
    float gains[4] = {1, 0.5f, 0.25f, 0.125f};
    answer("a matrix", v->SetOutputMatrix(master, 2, 2, gains));
    v->GetOutputMatrix(NULL, 2, 2, got);
    printf("  now %g %g %g %g\n", got[0], got[1], got[2], got[3]);
    static const UINT32 rates[] = {44100, 999, 200001};
    for (int i = 0; i < 3; i++) {
        HRESULT h = v->SetSourceSampleRate(rates[i]);
        XAUDIO2_VOICE_DETAILS d;
        v->GetVoiceDetails(&d);
        printf("  rate %u: %08lx, now %u\n", (unsigned)rates[i], (unsigned long)h, (unsigned)d.InputSampleRate);
    }
    /* With a buffer queued too, and without pitch; in voices of their own, as
       Windows's 2.7 crashes once one without pitch goes on after it. */
    for (int i = 0; i < 2; i++) {
        IXAudio2SourceVoice *other = NULL;
        engine->CreateSourceVoice(&other, &f, i ? XAUDIO2_VOICE_NOPITCH : 0);
        if (!other)
            return;
        XAUDIO2_BUFFER b = silence(480, 1);
        other->SubmitSourceBuffer(&b);
        HRESULT h = other->SetSourceSampleRate(22050);
        XAUDIO2_VOICE_DETAILS d;
        other->GetVoiceDetails(&d);
        printf("  rate 22050, a buffer queued%s: %08lx, now %u\n", i ? ", no pitch" : "", (unsigned long)h, (unsigned)d.InputSampleRate);
        other->DestroyVoice();
    }
    answer("Start with a flag", v->Start(1));
    answer("Stop with a flag", v->Stop(1));
    answer("Stop playing tails", v->Stop(XAUDIO2_PLAY_TAILS));
    answer("ExitLoop", v->ExitLoop());
    answer("Discontinuity", v->Discontinuity());
    answer("Flush", v->FlushSourceBuffers());
    answer("CommitChanges(all)", engine->CommitChanges(XAUDIO2_COMMIT_ALL));
    answer("CommitChanges(77)", engine->CommitChanges(77));
    answer("no effects", v->SetEffectChain(NULL));

    IXAudio2SourceVoice *filtered = NULL;
    engine->CreateSourceVoice(&filtered, &f, XAUDIO2_VOICE_USEFILTER);
    if (filtered) {
        XAUDIO2_FILTER_PARAMETERS filter = {HighPassFilter, 0, 0};
        filtered->GetFilterParameters(&filter);
        printf("  a voice's fresh filter: type %d, %g, %g\n", (int)filter.Type, filter.Frequency, filter.OneOverQ);
        filtered->DestroyVoice();
    }

    IXAudio2SubmixVoice *near_one = NULL, *far_one = NULL;
    engine->CreateSubmixVoice(&near_one, 2, 48000, 0, 0);
    engine->CreateSubmixVoice(&far_one, 2, 48000, 0, 1);
    if (near_one && far_one) {
        XAUDIO2_SEND_DESCRIPTOR to[2] = {{0, near_one}, {XAUDIO2_SEND_USEFILTER, far_one}};
        XAUDIO2_VOICE_SENDS sends = {2, to};
        answer("sends to two", v->SetOutputVoices(&sends));
        XAUDIO2_FILTER_PARAMETERS filter = {HighPassFilter, 0, 0};
        v->GetOutputFilterParameters(far_one, &filter);
        printf("  a send's fresh filter: type %d, %g, %g\n", (int)filter.Type, filter.Frequency, filter.OneOverQ);
        to[1] = to[0];
        answer("the same twice", v->SetOutputVoices(&sends));
        sends.SendCount = 0;
        answer("none", v->SetOutputVoices(&sends));
        answer("the default", v->SetOutputVoices(NULL));
        near_one->DestroyVoice();
        far_one->DestroyVoice();
    }
    v->DestroyVoice();
    fixed->DestroyVoice();
}

static void matrices(void)
{
    printf("default matrices, a row for each output:\n");
    for (int out = 1; out <= 8; out++) {
        IXAudio2SubmixVoice *to = NULL;
        engine->CreateSubmixVoice(&to, out, 48000, 0, 1);
        if (!to)
            continue;
        XAUDIO2_SEND_DESCRIPTOR send = {0, to};
        XAUDIO2_VOICE_SENDS sends = {1, &send};
        for (int in = 1; in <= 8; in++) {
            WAVEFORMATEX f = format(in, 48000, 16);
            IXAudio2SourceVoice *v = NULL;
            float gains[64];
            memset(gains, 0, sizeof gains);
            if (engine->CreateSourceVoice(&v, &f, 0, 2, NULL, &sends) != S_OK)
                continue;
            v->GetOutputMatrix(to, in, out, gains);
            printf("  %d to %d:", in, out);
            for (int i = 0; i < in * out; i++)
                printf("%s%.3f", i && i % in == 0 ? " | " : " ", gains[i]);
            printf("\n");
            v->DestroyVoice();
        }
        to->DestroyVoice();
    }
}

static void submit(const char *title, XAUDIO2_BUFFER b)
{
    WAVEFORMATEX f = format(2, 48000, 16);
    IXAudio2SourceVoice *v = NULL;
    if (engine->CreateSourceVoice(&v, &f, 0, 2, &listener) != S_OK)
        return;
    HRESULT h = v->SubmitSourceBuffer(&b);
    v->Start();
    run(6);
    printf("  %s: %08lx\n", title, (unsigned long)h);
    show("then");
    state("left", v);
    v->DestroyVoice();
}

static void buffers(void)
{
    printf("buffers:\n");
    XAUDIO2_BUFFER b = silence(480, 1, XAUDIO2_END_OF_STREAM);
    submit("one, the stream's last", b);
    submit("one, more may follow", silence(480, 1));
    b.AudioBytes = 1922;
    submit("half a frame too much", b);
    b = silence(0, 1, XAUDIO2_END_OF_STREAM);
    submit("an empty one", b);
    b = silence(480, 1, XAUDIO2_END_OF_STREAM);
    b.LoopBegin = 120;
    b.LoopLength = 120;
    submit("a loop never taken", b);
    b.LoopCount = 3;
    submit("a loop taken three times", b);
    b = silence(480, 1, XAUDIO2_END_OF_STREAM);
    b.PlayBegin = 400;
    b.PlayLength = 40;
    submit("a part", b);
    b.PlayBegin = 480;
    b.PlayLength = 0;
    submit("from its end on", b);

    WAVEFORMATEX f = format(2, 48000, 16);
    IXAudio2SourceVoice *v = NULL;
    engine->CreateSourceVoice(&v, &f, 0, 2, &listener);
    if (!v)
        return;
    int taken = 0;
    b = silence(480, 0);
    while (taken < XAUDIO2_MAX_QUEUED_BUFFERS && v->SubmitSourceBuffer(&b) == S_OK)
        taken++;
    printf("  %d buffers taken\n", taken);
    state("not started", v);
    v->FlushSourceBuffers();
    state("flushed", v);
    show("callbacks of it");
    v->DestroyVoice();
}

static void callbacks(void)
{
    printf("callbacks:\n");
    WAVEFORMATEX f = format(2, 48000, 16);
    IXAudio2SourceVoice *v = NULL;
    engine->CreateSourceVoice(&v, &f, 0, 2, &listener);
    if (!v)
        return;
    XAUDIO2_BUFFER b = silence(480, 1);
    v->SubmitSourceBuffer(&b);
    b = silence(240, 2, XAUDIO2_END_OF_STREAM);
    v->SubmitSourceBuffer(&b);
    v->Start();
    listener.detailed = 4;
    run(5);
    show("four passes");
    state("after the stream", v);

    for (int i = 1; i <= 4; i++) {
        b = silence(100, i, i % 2 ? 0 : XAUDIO2_END_OF_STREAM);
        v->SubmitSourceBuffer(&b);
    }
    run(4);
    show("four short ones");
    b = silence(480, 1);
    v->SubmitSourceBuffer(&b);
    v->Discontinuity();
    b = silence(480, 2);
    v->SubmitSourceBuffer(&b);
    run(5);
    show("a discontinuity between two");
    state("samples since", v);

    b = silence(480, 1, XAUDIO2_END_OF_STREAM);
    b.LoopCount = XAUDIO2_LOOP_INFINITE;
    v->SubmitSourceBuffer(&b);
    run(5);
    state("an endless loop", v, false);
    v->ExitLoop();
    run(4);
    printf("  after ExitLoop: %s\n", strstr(text, "end(1) stream-end") ? "it ended" : "it goes on");
    used = 0;
    text[0] = 0;

    for (int i = 1; i <= 3; i++) {
        b = silence(24000, i);
        v->SubmitSourceBuffer(&b);
    }
    run(2);
    v->FlushSourceBuffers();
    state("flushed while playing", v, false);
    run(2);
    v->Stop();
    v->FlushSourceBuffers();
    run(2);
    show("flushed, then stopped and flushed");
    state("at last", v, false);

    b = silence(480, 7, XAUDIO2_END_OF_STREAM);
    v->SubmitSourceBuffer(&b);
    v->Start(0, 5);
    run(3);
    show("before the commit");
    engine->CommitChanges(5);
    run(4);
    show("after the commit");
    v->DestroyVoice();
}

static void destroying(void)
{
    printf("DestroyVoice:\n");
    WAVEFORMATEX f = format(2, 48000, 16);
    IXAudio2SubmixVoice *to = NULL;
    IXAudio2SourceVoice *v = NULL;
    engine->CreateSubmixVoice(&to, 2, 48000);
    if (!to)
        return;
    XAUDIO2_SEND_DESCRIPTOR send = {0, to};
    XAUDIO2_VOICE_SENDS sends = {1, &send};
    engine->CreateSourceVoice(&v, &f, 0, 2, &listener, &sends);
    if (!v)
        return;
    /* A voice that another one sends to stays; so does the master. */
    to->DestroyVoice();
    master->DestroyVoice();
    XAUDIO2_VOICE_DETAILS d = {9, 9, 9};
    to->GetVoiceDetails(&d);
    printf("  a submix in use: still %u channels\n", (unsigned)d.InputChannels);
    XAUDIO2_BUFFER b = silence(480, 1, XAUDIO2_END_OF_STREAM);
    v->SubmitSourceBuffer(&b);
    v->Start();
    run(4);
    show("its source still plays");
    b = silence(24000, 2, XAUDIO2_END_OF_STREAM);
    v->SubmitSourceBuffer(&b);
    run(2);
    v->DestroyVoice();
    run(2);
    show("a playing source destroyed");
    to->DestroyVoice();
}

/* Logs what XAudio2 asks of it and writes zeros. */
struct Quiet : IXAPO, IXAPOParameters {
    LONG references;
    UINT32 channels;
    int processed;
    bool logged;
    Quiet() : references(1), channels(0), processed(0), logged(true) {}
    void log(const char *what)
    {
        if (logged)
            put(what);
    }
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID id, void **out)
    {
        if (id == IID_IXAPO || id == IID_IUnknown)
            *out = static_cast<IXAPO *>(this);
        else if (id == IID_IXAPOParameters)
            *out = static_cast<IXAPOParameters *>(this);
        else {
            *out = NULL;
            log("QI(other)");
            return E_NOINTERFACE;
        }
        log(id == IID_IUnknown ? "QI(IUnknown)" : id == IID_IXAPO ? "QI(IXAPO)" : "QI(IXAPOParameters)");
        references++;
        return S_OK;
    }
    ULONG STDMETHODCALLTYPE AddRef()
    {
        log("AddRef");
        return ++references;
    }
    ULONG STDMETHODCALLTYPE Release()
    {
        log("Release");
        return --references;
    }
    HRESULT STDMETHODCALLTYPE GetRegistrationProperties(XAPO_REGISTRATION_PROPERTIES **out)
    {
        log("properties");
        XAPO_REGISTRATION_PROPERTIES *p = (XAPO_REGISTRATION_PROPERTIES *)CoTaskMemAlloc(sizeof *p);
        if (!p)
            return E_OUTOFMEMORY;
        memset(p, 0, sizeof *p);
        p->MajorVersion = 1;
        p->Flags = XAPO_FLAG_FRAMERATE_MUST_MATCH | XAPO_FLAG_BITSPERSAMPLE_MUST_MATCH | XAPO_FLAG_BUFFERCOUNT_MUST_MATCH | XAPO_FLAG_INPLACE_SUPPORTED;
        p->MinInputBufferCount = p->MaxInputBufferCount = p->MinOutputBufferCount = p->MaxOutputBufferCount = 1;
        *out = p;
        return S_OK;
    }
    HRESULT STDMETHODCALLTYPE IsInputFormatSupported(const WAVEFORMATEX *, const WAVEFORMATEX *, WAVEFORMATEX **)
    {
        log("input?");
        return S_OK;
    }
    HRESULT STDMETHODCALLTYPE IsOutputFormatSupported(const WAVEFORMATEX *, const WAVEFORMATEX *, WAVEFORMATEX **)
    {
        log("output?");
        return S_OK;
    }
    HRESULT STDMETHODCALLTYPE Initialize(const void *, UINT32)
    {
        log("Initialize");
        return S_OK;
    }
    void STDMETHODCALLTYPE Reset()
    {
        log("Reset");
    }
    HRESULT STDMETHODCALLTYPE LockForProcess(UINT32 inputs, const XAPO_LOCKFORPROCESS_PARAMETERS *in, UINT32 outputs, const XAPO_LOCKFORPROCESS_PARAMETERS *out)
    {
        const WAVEFORMATEXTENSIBLE *a = (const WAVEFORMATEXTENSIBLE *)in->pFormat, *b = (const WAVEFORMATEXTENSIBLE *)out->pFormat;
        char t[160];
        sprintf(t, "lock(%u,%u: %u to %u channels, tag %04x, mask %lx to %lx, %u bits, %lu Hz, %u frames)", (unsigned)inputs, (unsigned)outputs, a->Format.nChannels, b->Format.nChannels,
                a->Format.wFormatTag, (unsigned long)a->dwChannelMask, (unsigned long)b->dwChannelMask, a->Format.wBitsPerSample, (unsigned long)a->Format.nSamplesPerSec, (unsigned)in->MaxFrameCount);
        log(t);
        channels = b->Format.nChannels;
        return S_OK;
    }
    void STDMETHODCALLTYPE UnlockForProcess()
    {
        log("unlock");
    }
    void STDMETHODCALLTYPE Process(UINT32, const XAPO_PROCESS_BUFFER_PARAMETERS *in, UINT32, XAPO_PROCESS_BUFFER_PARAMETERS *out, BOOL enabled)
    {
        if (processed++ == 0) {
            char t[80];
            sprintf(t, "process(%s, %u frames, %s)", in->BufferFlags == XAPO_BUFFER_VALID ? "sound" : "silence", (unsigned)in->ValidFrameCount, enabled ? "on" : "off");
            log(t);
        }
        memset(out->pBuffer, 0, in->ValidFrameCount * channels * sizeof(float));
        out->ValidFrameCount = in->ValidFrameCount;
        out->BufferFlags = XAPO_BUFFER_SILENT;
    }
    UINT32 STDMETHODCALLTYPE CalcInputFrames(UINT32 n)
    {
        log("input frames");
        return n;
    }
    UINT32 STDMETHODCALLTYPE CalcOutputFrames(UINT32 n)
    {
        log("output frames");
        return n;
    }
    void STDMETHODCALLTYPE SetParameters(const void *data, UINT32 bytes)
    {
        char t[48];
        sprintf(t, "set(%u bytes, first %d)", (unsigned)bytes, *(const BYTE *)data);
        log(t);
    }
    void STDMETHODCALLTYPE GetParameters(void *data, UINT32 bytes)
    {
        log("get");
        memset(data, 5, bytes);
    }
};

static void effects(void)
{
    printf("a program's effect:\n");
    static Quiet quiet;
    WAVEFORMATEX f = format(1, 44100, 16);
    XAUDIO2_EFFECT_DESCRIPTOR d = {static_cast<IXAPO *>(&quiet), TRUE, 2};
    XAUDIO2_EFFECT_CHAIN chain = {1, &d};
    IXAudio2SourceVoice *v = NULL;
    answer("a source with it", engine->CreateSourceVoice(&v, &f, 0, 2, NULL, NULL, &chain));
    show("asked");
    if (!v)
        return;
    XAUDIO2_BUFFER b = silence(12000, 1);
    v->SubmitSourceBuffer(&b);
    v->Start();
    run(3);
    show("playing");
    BYTE data[8] = {7, 0, 0, 0, 0, 0, 0, 0};
    answer("SetEffectParameters", v->SetEffectParameters(0, data, sizeof data));
    run(3);
    show("asked");
    answer("GetEffectParameters", v->GetEffectParameters(0, data, sizeof data));
    printf("  read %d\n", data[0]);
    show("asked");
    BOOL on = 9;
    v->GetEffectState(0, &on);
    printf("  enabled %d", on);
    HRESULT h = v->DisableEffect(0);
    v->GetEffectState(0, &on);
    printf(", DisableEffect %08lx, enabled %d\n", (unsigned long)h, on);
    quiet.processed = 0;
    run(3);
    show("disabled");
    answer("no effects", v->SetEffectChain(NULL));
    show("asked");
    v->DestroyVoice();
    printf("  its references: %ld\n", (long)quiet.references);
}

static void meter(void)
{
    printf("the volume meter:\n");
    IUnknown *object = NULL;
    HRESULT h = CoCreateInstance(CLSID_AudioVolumeMeter, NULL, CLSCTX_INPROC_SERVER, IID_IUnknown, (void **)&object);
    answer("made", h);
    if (h != S_OK)
        return;
    IXAPO *effect = NULL;
    object->QueryInterface(IID_IXAPO, (void **)&effect);
    XAPO_REGISTRATION_PROPERTIES *p = NULL;
    if (effect && effect->GetRegistrationProperties(&p) == S_OK) {
        printf("  '%ls', version %u.%u, flags %x\n", p->FriendlyName, (unsigned)p->MajorVersion, (unsigned)p->MinorVersion, (unsigned)p->Flags);
        CoTaskMemFree(p);
    }
    if (effect)
        effect->Release();

    /* The meter hears the sound; the effect after it writes zeros. */
    static Quiet quiet;
    quiet.logged = false;
    static float sound[4800 * 2];
    for (int i = 0; i < 4800; i++) {
        sound[2 * i] = i % 2 ? 0.5f : -0.5f;
        sound[2 * i + 1] = i % 4 ? 0.0f : 0.25f;
    }
    XAUDIO2_EFFECT_DESCRIPTOR d[2] = {{object, TRUE, 2}, {static_cast<IXAPO *>(&quiet), TRUE, 2}};
    XAUDIO2_EFFECT_CHAIN chain = {2, d};
    IXAudio2SubmixVoice *to = NULL;
    answer("a submix with it", engine->CreateSubmixVoice(&to, 2, 48000, 0, 0, NULL, &chain));
    if (to) {
        XAUDIO2_SEND_DESCRIPTOR send = {0, to};
        XAUDIO2_VOICE_SENDS sends = {1, &send};
        WAVEFORMATEX f = format(2, 48000, 32, WAVE_FORMAT_IEEE_FLOAT);
        IXAudio2SourceVoice *v = NULL;
        engine->CreateSourceVoice(&v, &f, 0, 2, NULL, &sends);
        float peak[2] = {9, 9}, rms[2] = {9, 9};
        XAUDIO2FX_VOLUMEMETER_LEVELS levels = {peak, rms, 2};
        h = to->GetEffectParameters(0, &levels, sizeof levels);
        printf("  before: %08lx, peaks %.4f %.4f, RMS %.4f %.4f\n", (unsigned long)h, peak[0], peak[1], rms[0], rms[1]);
        if (v) {
            XAUDIO2_BUFFER b = silence(0, 1);
            b.AudioBytes = sizeof sound;
            b.pAudioData = (const BYTE *)sound;
            b.LoopCount = XAUDIO2_LOOP_INFINITE;
            v->SubmitSourceBuffer(&b);
            v->Start();
            run(4);
            h = to->GetEffectParameters(0, &levels, sizeof levels);
            printf("  playing: %08lx, peaks %.4f %.4f, RMS %.4f %.4f\n", (unsigned long)h, peak[0], peak[1], rms[0], rms[1]);
            v->DestroyVoice();
        }
        to->DestroyVoice();
    }
    ULONG left = object->Release();
    printf("  its last reference: %lu\n", (unsigned long)left);
}

/* More than one mastering voice: 2.7 lets them be. In an engine of their own
   that ends with them, as Windows's fails once one of them is destroyed. */
static void masters(void)
{
    printf("more mastering voices:\n");
    IXAudio2 *other = NULL;
    CoCreateInstance(CLSID_XAudio2, NULL, CLSCTX_INPROC_SERVER, IID_IXAudio2, (void **)&other);
    if (!other)
        return;
    other->Initialize(0, XAUDIO2_DEFAULT_PROCESSOR);
    other->StopEngine();
    for (int i = 1; i <= 4; i++) {
        IXAudio2MasteringVoice *voice = NULL;
        HRESULT h = other->CreateMasteringVoice(&voice, 2, 48000);
        printf("  %d: %08lx %s\n", i, (unsigned long)h, pointer(voice));
        if (voice)
            voice->SetVolume(1.0f / 1048576);
    }
    printf("  references: %lu\n", (unsigned long)other->Release());
}

int main(void)
{
    InitializeCriticalSection(&guard);
    printf("creating it:\n");
    void *early = (void *)1;
    HRESULT h = CoCreateInstance(CLSID_XAudio2, NULL, CLSCTX_INPROC_SERVER, IID_IXAudio2, &early);
    printf("  before CoInitialize: %08lx %s\n", (unsigned long)h, pointer(early));
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    h = CoCreateInstance(CLSID_XAudio2, NULL, CLSCTX_INPROC_SERVER, IID_IXAudio2, (void **)&engine);
    if (h == REGDB_E_CLASSNOTREG) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: XAudio2 2.7 (DirectX's June 2010 runtime) is not installed\n");
        return 0;
    }
    answer("after it", h);
    if (h != S_OK)
        return 1;
    UINT32 count = 0;
    engine->GetDeviceCount(&count);
    if (count == 0) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound output\n");
        return 0;
    }
    classes();
    devices();
    answer("Initialize", engine->Initialize(0, XAUDIO2_DEFAULT_PROCESSOR));
    h = engine->CreateMasteringVoice(&master, 2, 48000);
    if (h != S_OK) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no mastering voice (%08lx)\n", (unsigned long)h);
        return 0;
    }
    master->SetVolume(1.0f / 1048576);
    engine->StopEngine();
    creation();
    setters();
    matrices();
    buffers();
    callbacks();
    destroying();
    effects();
    meter();
    engine->UnregisterForCallbacks(&listener);
    printf("the end:\n");
    XAUDIO2_PERFORMANCE_DATA data;
    engine->GetPerformanceData(&data);
    printf("  sources left: %u\n", (unsigned)data.TotalSourceVoiceCount);
    ULONG more = engine->AddRef();
    ULONG less = engine->Release();
    /* The mastering voice is still there: the last Release ends it. */
    ULONG last = engine->Release();
    printf("  references: %lu, %lu, %lu\n", (unsigned long)more, (unsigned long)less, (unsigned long)last);
    masters();
    CoUninitialize();
    return 0;
}
