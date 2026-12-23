/* XAudio2 2.9: when a program is called back, and what the calls may do.
   The callbacks' order through whole runs (buffers, streams, loops,
   flushes), submitting from inside them, the bytes a voice asks for, the
   order of voices in a pass, engine callbacks registered twice, and
   DestroyVoice: of a voice others send to, from inside a callback, with
   buffers queued. */
// toolchains: mt md mingw-msvcrt mingw-ucrt
// libs: ole32
#include "helpers/xa2.h"

static IXAudio2 *engine;
static IXAudio2MasteringVoice *master;
static const WAVEFORMATEX stereo = pcm(2, 48000, 16);
static const UINT32 EOS = XAUDIO2_END_OF_STREAM;

static IXAudio2SourceVoice *source(Heard *heard, const WAVEFORMATEX *format = &stereo, UINT32 flags = 0, const XAUDIO2_VOICE_SENDS *sends = NULL, const XAUDIO2_EFFECT_CHAIN *chain = NULL)
{
    IXAudio2SourceVoice *voice = NULL;
    HRESULT r = engine->CreateSourceVoice(&voice, format, flags, 2, heard, sends, chain);
    if (FAILED(r)) printf("  (no source: %s)\n", code(r));
    return voice;
}

static HRESULT queue(IXAudio2SourceVoice *voice, int context, UINT32 frames, UINT32 flags = 0, UINT32 loops = 0, UINT32 loop = 0, UINT32 loop_length = 0)
{
    XAUDIO2_BUFFER b = zeros(context, frames * 4, flags);
    b.LoopCount = loops, b.LoopBegin = loop, b.LoopLength = loop_length;
    return voice->SubmitSourceBuffer(&b);
}

/* One voice through a run: `before` queues, `act` acts at a pass's start. */
static void trace(const char *name, int passes, std::function<void(IXAudio2SourceVoice *, Heard &)> before, std::function<void(IXAudio2SourceVoice *, int)> act = nullptr)
{
    printf("%s:\n", name);
    Script script(engine);
    Heard heard("v");
    IXAudio2SourceVoice *v = source(&heard);
    heard.voice = v;
    before(v, heard);
    script.run(passes, [&](int pass) {
        if (act) act(v, pass);
    });
    v->DestroyVoice();
    tell();
}

/* ---- The callbacks' order -------------------------------------------------------- */

static void traces(void)
{
    trace("three buffers of a pass each, the last ends the stream", 5, [](IXAudio2SourceVoice *v, Heard &) {
        queue(v, 1, 480), queue(v, 2, 480), queue(v, 3, 480, EOS), v->Start();
    });
    trace("300 frames, 300 that end the stream, 700", 5, [](IXAudio2SourceVoice *v, Heard &) {
        queue(v, 1, 300), queue(v, 2, 300, EOS), queue(v, 3, 700), v->Start();
    });
    trace("a buffer of 480 played three times", 5, [](IXAudio2SourceVoice *v, Heard &) {
        queue(v, 1, 480, EOS, 2), queue(v, 2, 480), v->Start();
    });
    trace("a loop of 100 frames in 400", 4, [](IXAudio2SourceVoice *v, Heard &) {
        queue(v, 1, 400, EOS, 5, 200, 100), v->Start();
    });
    trace("an endless loop, let out in pass 2", 6, [](IXAudio2SourceVoice *v, Heard &) {
        queue(v, 1, 960, EOS, XAUDIO2_LOOP_INFINITE, 240, 240), v->Start();
    }, [](IXAudio2SourceVoice *v, int pass) {
        if (pass == 2) v->ExitLoop();
    });
    trace("Discontinuity after the second of three", 5, [](IXAudio2SourceVoice *v, Heard &) {
        queue(v, 1, 480), queue(v, 2, 480), v->Discontinuity(), queue(v, 3, 480), v->Start();
    });
    trace("flushed while it plays", 5, [](IXAudio2SourceVoice *v, Heard &) {
        for (int i = 1; i < 5; i++) queue(v, i, 960);
        v->Start();
    }, [](IXAudio2SourceVoice *v, int pass) {
        if (pass == 1) v->FlushSourceBuffers();
    });
    trace("stopped and flushed, then one more", 6, [](IXAudio2SourceVoice *v, Heard &) {
        for (int i = 1; i < 4; i++) queue(v, i, 960);
        v->Start();
    }, [](IXAudio2SourceVoice *v, int pass) {
        if (pass == 1) v->Stop(), v->FlushSourceBuffers();
        if (pass == 3) queue(v, 9, 480, EOS), v->Start();
    });
    trace("flushed and never started", 3, [](IXAudio2SourceVoice *v, Heard &) {
        queue(v, 1, 960), queue(v, 2, 960);
    }, [](IXAudio2SourceVoice *v, int pass) {
        if (pass == 1) v->FlushSourceBuffers();
    });
    trace("flushed while the engine stands", 1, [](IXAudio2SourceVoice *v, Heard &) {
        queue(v, 1, 960), queue(v, 2, 960), v->FlushSourceBuffers();
        say(" flushed\n");
    });
    trace("stopped with its tails, dry", 6, [](IXAudio2SourceVoice *v, Heard &) { queue(v, 1, 480), v->Start(); }, [](IXAudio2SourceVoice *v, int pass) {
        if (pass == 2) v->Stop();
        if (pass == 3) v->Start();
        if (pass == 4) v->Stop(XAUDIO2_PLAY_TAILS);
    });
    trace("the next buffer from OnBufferEnd", 5, [](IXAudio2SourceVoice *v, Heard &h) {
        h.on_end = [v](int n) {
            if (n < 3) say(" (submit %s)", code(queue(v, n + 1, 480)));
        };
        queue(v, 1, 480), v->Start();
    });
    trace("the next buffer from OnBufferStart", 3, [](IXAudio2SourceVoice *v, Heard &h) {
        h.on_start = [v](int n) {
            if (n < 4) queue(v, n + 1, 200);
        };
        queue(v, 1, 200), v->Start();
    });
    int next = 1;
    trace("the next buffer from OnVoiceProcessingPassStart", 4, [&next](IXAudio2SourceVoice *v, Heard &h) {
        h.on_pass = [v, &next] {
            if (next < 4) queue(v, next++, 480);
        };
        v->Start();
    });
    trace("setters and Stop inside callbacks", 4, [](IXAudio2SourceVoice *v, Heard &h) {
        h.on_end = [v](int n) {
            HRESULT volume = v->SetVolume(0.5f), stop = v->Stop();
            say(" (after %d: SetVolume %s, Stop %s)", n, code(volume), code(stop));
        };
        queue(v, 1, 480), queue(v, 2, 960), v->Start();
    });
}

/* ---- Bytes asked for ----------------------------------------------------------------- */

static void bytes(void)
{
    puts("bytes asked for, 4000 frames queued at pass 1:");
    static const struct { UINT32 channels, rate, bits, flags; float ratio; } tried[] = {
        {1, 48000, 8, 0, 1}, {2, 48000, 24, 0, 1}, {2, 48000, 32, 0, 1}, {2, 44100, 16, 0, 1}, {2, 22050, 16, 0, 1}, {2, 8000, 16, 0, 1}, {2, 96000, 16, 0, 1},
        {2, 48000, 16, 0, 2}, {2, 48000, 16, 0, 0.5f}, {2, 48000, 16, 0, 1.3f}, {2, 44100, 16, XAUDIO2_VOICE_NOPITCH, 1}, {2, 48000, 16, XAUDIO2_VOICE_NOSRC, 1},
    };
    Script script(engine);
    script.log = false;
    for (size_t i = 0; i < sizeof tried / sizeof *tried; i++) {
        WAVEFORMATEX f = pcm(tried[i].channels, tried[i].rate, tried[i].bits);
        IXAudio2SourceVoice *v = NULL;
        struct Asked : Heard {
            Asked() : Heard("") {}
            CALL(void, OnVoiceProcessingPassStart)(UINT32 needed) { say(" %u", needed); }
            CALL(void, OnVoiceProcessingPassEnd)() {}
            CALL(void, OnBufferStart)(void *) {}
            CALL(void, OnBufferEnd)(void *) {}
        } asked;
        engine->CreateSourceVoice(&v, &f, tried[i].flags, 2, &asked);
        if (!tried[i].flags) v->SetFrequencyRatio(tried[i].ratio);
        v->Start();
        printf("  %u ch, %u Hz, %u bits, flags %x, ratio %g:", tried[i].channels, tried[i].rate, tried[i].bits, tried[i].flags, tried[i].ratio);
        script.run(4, [&](int pass) {
            if (pass != 1) return;
            XAUDIO2_BUFFER b = zeros(1, 4000u * f.nBlockAlign);
            v->SubmitSourceBuffer(&b);
        });
        say("\n");
        tell();
        v->DestroyVoice();
    }
}

/* ---- Several voices, several listeners ------------------------------------------------- */

struct Named : Effect {
    explicit Named(const char *n) : Effect(n) { quiet = true; }
    CALL(void, Process)(UINT32 ins, const XAPO_PROCESS_BUFFER_PARAMETERS *in, UINT32 outs, XAPO_PROCESS_BUFFER_PARAMETERS *out, BOOL enabled)
    {
        say(" %s", name);
        Effect::Process(ins, in, outs, out, enabled);
    }
};

static void order(void)
{
    puts("the order of voices in a pass (stages in their names):");
    Script script(engine);
    static const struct { const char *name; UINT32 stage; } submixes[] = {{"A0", 0}, {"B0", 0}, {"C1", 1}, {"D0", 0}, {"E2", 2}};
    IXAudio2SubmixVoice *submix[5];
    for (int i = 0; i < 5; i++) {
        Named *effect = new Named(submixes[i].name);
        XAUDIO2_EFFECT_DESCRIPTOR d = {effect->unknown(), TRUE, 2};
        XAUDIO2_EFFECT_CHAIN chain = {1, &d};
        engine->CreateSubmixVoice(&submix[i], 2, 48000, 0, submixes[i].stage, NULL, &chain);
        effect->Release();
    }
    Heard a("a"), b("b"), c("c");
    IXAudio2SourceVoice *one = source(&a), *two = source(&b), *three = source(&c);
    one->Start(), three->Start(), two->Start();
    queue(one, 1, 480), queue(two, 2, 480), queue(three, 3, 480);
    script.run(2);
    one->DestroyVoice(), two->DestroyVoice(), three->DestroyVoice();
    for (int i = 0; i < 5; i++) submix[i]->DestroyVoice();
    tell();
}

struct Listener : IXAudio2EngineCallback {
    const char *name;
    bool leaves;
    explicit Listener(const char *n) : name(n), leaves(false) {}
    CALL(void, OnProcessingPassStart)()
    {
        say(" %s+", name);
        if (leaves) engine->UnregisterForCallbacks(this);
    }
    CALL(void, OnProcessingPassEnd)() { say(" %s-", name); }
    CALL(void, OnCriticalError)(HRESULT) {}
};

static void listeners(void)
{
    puts("engine callbacks (+ a pass's start, - its end):");
    Script script(engine);
    script.log = false;
    Listener p("p"), q("q");
    SHOW("none", engine->RegisterForCallbacks(NULL));
    SHOW("p", engine->RegisterForCallbacks(&p));
    SHOW("p again", engine->RegisterForCallbacks(&p));
    SHOW("q", engine->RegisterForCallbacks(&q));
    script.run(2);
    say("\n");
    tell();
    engine->UnregisterForCallbacks(&p);
    puts("  p taken off once:");
    script.run(2);
    say("\n");
    tell();
    engine->UnregisterForCallbacks(&p);
    engine->UnregisterForCallbacks(&p);
    engine->UnregisterForCallbacks(NULL);
    puts("  and again:");
    script.run(2);
    say("\n");
    tell();
    q.leaves = true;
    puts("  q takes itself off while it is called:");
    script.run(3);
    say("\n");
    tell();
    engine->UnregisterForCallbacks(&q);
    puts("  taken off outside:");
    script.run(1);
    say("\n");
    tell();
}

/* ---- DestroyVoice, the engine's counts ------------------------------------------------------ */

static void counts(const char *what)
{
    XAUDIO2_PERFORMANCE_DATA p;
    engine->GetPerformanceData(&p);
    printf("  %-38s sources %u of %u, submixes %u, resamplers %u, matrices %u, xma %u %u\n", what, p.ActiveSourceVoiceCount, p.TotalSourceVoiceCount, p.ActiveSubmixVoiceCount,
           p.ActiveResamplerCount, p.ActiveMatrixMixCount, p.ActiveXmaSourceVoices, p.ActiveXmaStreams);
}

static void performance(void)
{
    puts("performance data, a pass after each change:");
    Passes passes;
    engine->RegisterForCallbacks(&passes);
    engine->StartEngine();
    passes.wait();
    counts("a master");
    IXAudio2SubmixVoice *plain = NULL, *slow = NULL;
    engine->CreateSubmixVoice(&plain, 2, 48000);
    passes.wait();
    counts("a submix of 48000 Hz");
    engine->CreateSubmixVoice(&slow, 6, 44100);
    passes.wait();
    counts("one of 44100 Hz");
    WAVEFORMATEX other = pcm(2, 44100, 16);
    IXAudio2SourceVoice *one = source(NULL), *two = source(NULL, &other);
    passes.wait();
    counts("two sources");
    one->Start();
    passes.wait();
    counts("one started, dry");
    queue(two, 1, 90000), two->Start();
    passes.wait();
    counts("the other playing");
    one->Stop(), two->Stop();
    passes.wait();
    counts("both stopped");
    engine->StopEngine();
    one->DestroyVoice(), two->DestroyVoice(), plain->DestroyVoice(), slow->DestroyVoice();
    engine->StartEngine();
    passes.wait();
    counts("all gone");
    engine->GetPerformanceData(NULL);
    XAUDIO2_DEBUG_CONFIGURATION debug = {0, 0, FALSE, FALSE, FALSE, FALSE};
    engine->SetDebugConfiguration(&debug);
    engine->SetDebugConfiguration(NULL);
    HRESULT running = engine->StartEngine();
    engine->StopEngine();
    LONG now = passes.count;
    engine->StopEngine();
    Sleep(40);
    printf("  StartEngine while it runs %s; %s pass after StopEngine\n", code(running), passes.count == now ? "no" : "a");
    engine->UnregisterForCallbacks(&passes);
}

static void destroying(void)
{
    puts("DestroyVoice:");
    IXAudio2SubmixVoice *to = NULL, *from = NULL;
    engine->CreateSubmixVoice(&to, 2, 48000, 0, 1);
    XAUDIO2_SEND_DESCRIPTOR send = {0, to};
    XAUDIO2_VOICE_SENDS list = {1, &send}, none = {0, NULL};
    engine->CreateSubmixVoice(&from, 2, 48000, 0, 0, &list);
    IXAudio2SourceVoice *voice = source(NULL, &stereo, 0, &list);
    float volume = 0;
    to->DestroyVoice();
    HRESULT set = to->SetVolume(0.5f);
    to->GetVolume(&volume);
    printf("  a submix that two voices send to: still there, SetVolume %s, %g\n", code(set), volume);
    counts("so");
    from->DestroyVoice();
    to->DestroyVoice();
    counts("one of them gone");
    voice->SetOutputVoices(&none);
    to->DestroyVoice();
    counts("the other sends to nobody");

    IXAudio2MasteringVoice *second = untouched<IXAudio2MasteringVoice>();
    voice->SetOutputVoices(NULL);
    master->DestroyVoice();
    HRESULT made = engine->CreateMasteringVoice(&second, 2, 48000);
    printf("  a master with a source sending to it: a second one %s\n", code(made));
    voice->SetOutputVoices(&none);
    master->DestroyVoice();
    IXAudio2SourceVoice *orphan = untouched<IXAudio2SourceVoice>();
    HRESULT no_master = engine->CreateSourceVoice(&orphan, &stereo), back = voice->SetOutputVoices(NULL);
    printf("  with none sending: CreateSourceVoice %s, SetOutputVoices(NULL) %s\n", code(no_master), code(back));
    master = silent_master(engine, 2, 48000);
    back = voice->SetOutputVoices(NULL);
    printf("  a new master: %s, SetOutputVoices(NULL) %s\n", master ? "made" : "refused", code(back));
    voice->DestroyVoice();

    puts("DestroyVoice with buffers queued calls nothing:");
    Heard heard("v");
    heard.tell_passes = false;
    voice = source(&heard);
    queue(voice, 1, 48000), queue(voice, 2, 48000), voice->Start();
    Script script(engine);
    script.run(2);
    voice->DestroyVoice();
    say("  destroyed\n");
    tell();

    puts("DestroyVoice and CreateSourceVoice inside a callback:");
    Heard inner("v");
    inner.tell_passes = false;
    voice = source(&inner);
    inner.on_end = [&](int) {
        voice->DestroyVoice();
        say(" (destroyed)");
        IXAudio2SourceVoice *nested = untouched<IXAudio2SourceVoice>();
        HRESULT r = engine->CreateSourceVoice(&nested, &stereo);
        say(" (created: %s, %s)", code(r), out_is(nested));
    };
    queue(voice, 1, 480), queue(voice, 2, 48000), voice->Start();
    script.run(3, [&](int) { say_state(voice); });
    tell();
    voice->DestroyVoice();
}

int main(void)
{
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    Library nine = library("xaudio2_9.dll");
    HRESULT r = nine.create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR);
    if (FAILED(r)) return printf("no engine: %s\n", code(r)), 1;
    engine->StopEngine();
    master = silent_master(engine, 2, 48000);
    if (!master) return 0;
    traces();
    bytes();
    order();
    listeners();
    performance();
    destroying();
    master->DestroyVoice();
    ULONG left = engine->Release();
    printf("released: %lu\n", left);
    CoUninitialize();
    return 0;
}
