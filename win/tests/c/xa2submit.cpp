/* XAudio2 2.9: a source voice's queue. Which buffers SubmitSourceBuffer
   takes (sizes, flags, every play and loop region of a short one, ADPCM),
   how many, and what GetState says as they are played, looped, flushed,
   cut by Discontinuity or let out of their loop. */
// toolchains: mt md mingw-msvcrt mingw-ucrt
// libs: ole32
#include "helpers/xa2.h"

static IXAudio2 *engine;
static const WAVEFORMATEX stereo = pcm(2, 48000, 16);
static const UINT32 EOS = XAUDIO2_END_OF_STREAM;

static IXAudio2SourceVoice *source(const WAVEFORMATEX *format = &stereo, UINT32 flags = 0, Heard *heard = NULL)
{
    IXAudio2SourceVoice *voice = NULL;
    HRESULT r = engine->CreateSourceVoice(&voice, format, flags, 2, heard);
    if (FAILED(r)) printf("  (no source: %s)\n", code(r));
    return voice;
}

/* ---- What is taken --------------------------------------------------------- */

static void submit(const char *name, IXAudio2SourceVoice *voice, const XAUDIO2_BUFFER *buffer, const XAUDIO2_BUFFER_WMA *wma = NULL)
{
    HRESULT r = voice->SubmitSourceBuffer(buffer, wma);
    XAUDIO2_VOICE_STATE s;
    voice->GetState(&s);
    printf("  %-34s %s, %u queued\n", name, code(r), s.BuffersQueued);
    voice->FlushSourceBuffers();
}

static void checks(void)
{
    puts("buffers taken:");
    IXAudio2SourceVoice *voice = source();
    char name[60];
    submit("none", voice, NULL);
    static const UINT32 sizes[] = {0, 1, 2, 3, 4, 5, 8, 399996};
    for (size_t i = 0; i < sizeof sizes / sizeof *sizes; i++) {
        XAUDIO2_BUFFER b = zeros(1, sizes[i]);
        sprintf(name, "%u bytes", sizes[i]);
        submit(name, voice, &b);
    }
    XAUDIO2_BUFFER b = zeros(1, 0, EOS);
    submit("0 bytes, end of stream", voice, &b);
    b = zeros(1, 400);
    b.pAudioData = NULL;
    submit("no data", voice, &b);
    b = zeros(1, 400);
    b.pAudioData++;
    submit("data at an odd address", voice, &b);
    printf("  flags taken:");
    for (int bit = -1; bit < 32; bit++) {
        UINT32 flags = bit < 0 ? 0 : 1u << bit;
        b = zeros(1, 400, flags);
        if (SUCCEEDED(voice->SubmitSourceBuffer(&b))) printf(" %x", flags);
        voice->FlushSourceBuffers();
    }
    puts("");
    UINT32 packet = 400;
    XAUDIO2_BUFFER_WMA wma = {&packet, 1};
    b = zeros(1, 400);
    submit("with xWMA packets", voice, &b, &wma);

    printf("  loop counts taken:");
    static const UINT32 counts[] = {0, 1, 2, 253, 254, 255, 256, 0x80000000, 0xffffffff};
    for (size_t i = 0; i < sizeof counts / sizeof *counts; i++) {
        b = zeros(1, 400);
        b.LoopCount = counts[i];
        if (SUCCEEDED(voice->SubmitSourceBuffer(&b))) printf(" %u", counts[i]);
        voice->FlushSourceBuffers();
    }
    puts("");
    b = zeros(1, 400);
    b.PlayBegin = 50, b.PlayLength = 0xffffffff;
    submit("a play region that wraps round", voice, &b);
    b.PlayBegin = 0xffffffff, b.PlayLength = 2;
    submit("the same from its end", voice, &b);
    b = zeros(1, 400);
    b.LoopCount = 1, b.LoopBegin = 50, b.LoopLength = 0xffffffff;
    submit("a loop that wraps round", voice, &b);

    int taken = 0;
    HRESULT r = S_OK;
    for (int i = 1; i <= 70; i++) {
        b = zeros(i, 400);
        r = voice->SubmitSourceBuffer(&b);
        if (SUCCEEDED(r)) taken++;
    }
    XAUDIO2_VOICE_STATE s;
    voice->GetState(&s);
    printf("  70 buffers: %d taken, then %s; %u queued, the first is %d\n", taken, code(r), s.BuffersQueued, (int)(size_t)s.pCurrentBufferContext);
    voice->DestroyVoice();
}

/* Every region of a buffer of `frames`, in steps of `unit`: a line for each
   play region, on it a group for each LoopBegin, in it a mark for each
   LoopLength, + taken and - refused. */
static void regions(IXAudio2SourceVoice *voice, UINT32 bytes, UINT32 most, UINT32 unit, UINT32 loops)
{
    for (UINT32 begin = 0; begin <= most; begin++)
        for (UINT32 length = 0; length <= most; length++) {
            printf("  play %u, %u, loops %u:", begin * unit, length * unit, loops);
            for (UINT32 loop = 0; loop <= most; loop++) {
                printf(" ");
                for (UINT32 size = 0; size <= most; size++) {
                    XAUDIO2_BUFFER b = zeros(1, bytes);
                    b.PlayBegin = begin * unit, b.PlayLength = length * unit;
                    b.LoopBegin = loop * unit, b.LoopLength = size * unit;
                    b.LoopCount = loops;
                    HRESULT r = voice->SubmitSourceBuffer(&b);
                    printf(r == S_OK ? "+" : r == XAUDIO2_E_INVALID_CALL ? "-" : "?");
                    voice->FlushSourceBuffers();
                }
            }
            puts("");
        }
}

static void all_regions(void)
{
    puts("regions of a buffer of 4 frames:");
    IXAudio2SourceVoice *voice = source();
    regions(voice, 16, 5, 1, 0);
    regions(voice, 16, 5, 1, 1);
    voice->DestroyVoice();

    puts("regions of an ADPCM buffer of 2 blocks of 32 frames, in halves of a block:");
    Adpcm a = adpcm(1, 48000, 32);
    voice = source(&a.format);
    regions(voice, 2u * a.format.nBlockAlign, 5, 16, 0);
    regions(voice, 2u * a.format.nBlockAlign, 5, 16, 1);
    for (int off = -1; off <= 1; off++) {
        char name[40];
        XAUDIO2_BUFFER b = zeros(1, a.format.nBlockAlign + off);
        sprintf(name, "%u bytes of ADPCM", b.AudioBytes);
        submit(name, voice, &b);
    }
    voice->DestroyVoice();
}

/* ---- What GetState says ------------------------------------------------------- */

static void played(const char *name, IXAudio2SourceVoice *voice, Script &script, int passes, std::function<void(int)> act = nullptr)
{
    printf("%s:\n", name);
    say("  queued ");
    say_state(voice);
    voice->Start();
    say("\n");
    script.run(passes, [&](int pass) {
        if (act) act(pass);
        say(" ");
        say_state(voice);
    });
    tell();
    voice->DestroyVoice();
}

static void queue(IXAudio2SourceVoice *voice, int context, UINT32 frames, UINT32 flags = 0, UINT32 loops = 0, UINT32 loop = 0, UINT32 loop_length = 0, UINT32 begin = 0, UINT32 length = 0)
{
    XAUDIO2_BUFFER b = zeros(context, frames * 4, flags);
    b.LoopCount = loops, b.LoopBegin = loop, b.LoopLength = loop_length;
    b.PlayBegin = begin, b.PlayLength = length;
    HRESULT r = voice->SubmitSourceBuffer(&b);
    if (FAILED(r)) say(" (refused: %s)", code(r));
}

static void states(void)
{
    puts("the state at the start of each pass (first context, buffers, frames played):");
    Script script(engine);
    IXAudio2SourceVoice *v = source();
    queue(v, 1, 300), queue(v, 2, 300), queue(v, 3, 1000);
    played("300, 300 and 1000 frames", v, script, 6);

    v = source();
    queue(v, 1, 300), queue(v, 2, 300, EOS), queue(v, 3, 1000);
    played("the second ends the stream", v, script, 6);

    v = source();
    queue(v, 1, 1000, 0, 0, 0, 0, 100, 700), queue(v, 2, 480, EOS);
    played("frames 100 to 800 of 1000, then 480", v, script, 5);

    v = source();
    queue(v, 1, 1000, EOS, 2, 200, 400), queue(v, 2, 480);
    played("a loop of 400 frames, twice more", v, script, 7);

    v = source();
    queue(v, 1, 1000, EOS, 255, 200, 400), queue(v, 2, 480);
    played("for ever, ExitLoop in pass 3", v, script, 8, [&](int pass) {
        if (pass == 3) say(" ExitLoop %s", code(v->ExitLoop()));
    });

    v = source();
    queue(v, 1, 960, EOS, 255);
    say("  ExitLoop %s before it starts\n", code(v->ExitLoop()));
    played("for ever, ExitLoop too early", v, script, 5);

    v = source();
    queue(v, 1, 960), queue(v, 2, 960), queue(v, 3, 960);
    played("flushed in pass 1", v, script, 5, [&](int pass) {
        if (pass == 1) say(" Flush %s", code(v->FlushSourceBuffers()));
    });

    v = source();
    queue(v, 1, 960), queue(v, 2, 960), queue(v, 3, 960);
    played("stopped and flushed in pass 1, one more in 3", v, script, 6, [&](int pass) {
        if (pass == 1) v->Stop(), v->FlushSourceBuffers();
        if (pass == 3) queue(v, 4, 480, EOS), v->Start();
    });

    v = source();
    queue(v, 1, 480), queue(v, 2, 480);
    say("  Discontinuity %s\n", code(v->Discontinuity()));
    queue(v, 3, 960);
    played("Discontinuity after the second", v, script, 6);

    v = source();
    queue(v, 1, 960);
    played("stopped from pass 1 to 3", v, script, 6, [&](int pass) {
        if (pass == 1) v->Stop();
        if (pass == 3) v->Start();
    });

    v = source();
    queue(v, 1, 960), queue(v, 2, 480, EOS);
    v->SetFrequencyRatio(0.5f);
    played("at ratio 0.5", v, script, 8);

    v = source();
    queue(v, 1, 2400, EOS);
    v->SetFrequencyRatio(2);
    played("at ratio 2", v, script, 5);

    v = source(&stereo, XAUDIO2_VOICE_NOSRC);
    queue(v, 1, 700), queue(v, 2, 700, EOS);
    played("NOSRC", v, script, 5);

    Adpcm a = adpcm(2, 48000, 128);
    v = source(&a.format, XAUDIO2_VOICE_NOPITCH);
    XAUDIO2_BUFFER b = zeros(1, 8u * a.format.nBlockAlign);
    b.PlayBegin = 128, b.PlayLength = 640;
    v->SubmitSourceBuffer(&b);
    b = zeros(2, 4u * a.format.nBlockAlign, EOS);
    v->SubmitSourceBuffer(&b);
    played("ADPCM, blocks 1 to 6 of 8, then 4", v, script, 5);

    /* The frames may be left out: then only the rest is told. */
    v = source();
    queue(v, 7, 480);
    XAUDIO2_VOICE_STATE s;
    memset(&s, 0, sizeof s);
    v->GetState(&s, XAUDIO2_VOICE_NOSAMPLESPLAYED);
    printf("without SamplesPlayed: first %d, %u queued\n", (int)(size_t)s.pCurrentBufferContext, s.BuffersQueued);
    v->DestroyVoice();
}

static void starts(void)
{
    puts("Start and Stop:");
    IXAudio2SourceVoice *v = source();
    SHOW("Start", v->Start());
    SHOW("Start again", v->Start());
    SHOW("Start, flags 1", v->Start(1));
    SHOW("Start in no set", v->Start(0, XAUDIO2_INVALID_OPSET));
    SHOW("Stop, flags 1", v->Stop(1));
    SHOW("Stop, play tails", v->Stop(XAUDIO2_PLAY_TAILS));
    SHOW("Stop", v->Stop());
    SHOW("Stop again", v->Stop());
    SHOW("Discontinuity with nothing", v->Discontinuity());
    SHOW("ExitLoop with nothing", v->ExitLoop());
    SHOW("ExitLoop in no set", v->ExitLoop(XAUDIO2_INVALID_OPSET));
    SHOW("FlushSourceBuffers with nothing", v->FlushSourceBuffers());
    v->DestroyVoice();
}

int main(void)
{
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    Library nine = library("xaudio2_9.dll");
    HRESULT r = nine.create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR);
    if (FAILED(r)) return printf("no engine: %s\n", code(r)), 1;
    engine->StopEngine();
    IXAudio2MasteringVoice *master = silent_master(engine, 2, 48000);
    if (!master) return 0;
    checks();
    all_regions();
    starts();
    states();
    master->DestroyVoice();
    ULONG left = engine->Release();
    printf("released: %lu\n", left);
    CoUninitialize();
    return 0;
}
