/* The graph of xa2play.cpp and xa27play.cpp, after either version's header.

     a: 16-bit stereo, noise(seed) * 2 --> submix at volume 0.5 --\
     b: 16-bit mono, noise(seed + 1), a matrix of ones -------------> master

   Both begin with one operation set, so that each sample of the recording is
   the sum of the two noises, a quarter as loud, exactly. Each source plays
   its noise from four buffers. */
#pragma once

enum { RATE = 48000, FRAMES = 2 * RATE, BUFFERS = 4 };

static const char *program;

static void must(const char *what, HRESULT h)
{
    if (FAILED(h)) {
        printf("%s: FAILED %s: %08lx\n", program, what, (unsigned long)h);
        ExitProcess(1);
    }
}

/* The noise of the exact tests, a quarter as loud and `gain` times that. */
static short *noise(unsigned long long x, int samples, int gain)
{
    short *out = (short *)malloc(samples * sizeof(short));
    for (int i = 0; i < samples; i++) {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        out[i] = (short)(((short)((x * 0x2545F4914F6CDD1Dull) >> 48) >> 2) * gain);
    }
    return out;
}

static IXAudio2SourceVoice *source(IXAudio2 *engine, IXAudio2Voice *to, const short *samples, int channels)
{
    WAVEFORMATEX f = {WAVE_FORMAT_PCM, (WORD)channels, RATE, (DWORD)(RATE * 2 * channels), (WORD)(2 * channels), 16, 0};
    XAUDIO2_SEND_DESCRIPTOR send = {0, to};
    XAUDIO2_VOICE_SENDS sends = {1, &send};
    IXAudio2SourceVoice *voice = NULL;
    must("CreateSourceVoice", engine->CreateSourceVoice(&voice, &f, 0, 2.0f, NULL, &sends, NULL));
    for (int i = 0; i < BUFFERS; i++) {
        XAUDIO2_BUFFER b;
        memset(&b, 0, sizeof b);
        b.AudioBytes = FRAMES / BUFFERS * f.nBlockAlign;
        b.pAudioData = (const BYTE *)samples + i * b.AudioBytes;
        b.Flags = i == BUFFERS - 1 ? XAUDIO2_END_OF_STREAM : 0;
        must("SubmitSourceBuffer", voice->SubmitSourceBuffer(&b, NULL));
    }
    return voice;
}

/* Plays the graph to its end and lets the engine go. */
static void play(IXAudio2 *engine, IXAudio2Voice *master, unsigned seed)
{
    IXAudio2SubmixVoice *half = NULL;
    must("CreateSubmixVoice", engine->CreateSubmixVoice(&half, 2, RATE, 0, 0, NULL, NULL));
    must("SetVolume", half->SetVolume(0.5f));
    IXAudio2SourceVoice *a = source(engine, half, noise(seed, 2 * FRAMES, 2), 2);
    IXAudio2SourceVoice *b = source(engine, master, noise(seed + 1, FRAMES, 1), 1);
    const float both[2] = {1, 1};
    must("SetOutputMatrix", b->SetOutputMatrix(master, 1, 2, both));
    must("Start", a->Start(0, 1));
    must("Start", b->Start(0, 1));
    must("CommitChanges", engine->CommitChanges(1));
    XAUDIO2_VOICE_STATE state;
    do {
        Sleep(20);
        b->GetState(&state);
    } while (state.BuffersQueued);
    Sleep(200); /* what is on its way to the card */
    XAUDIO2_PERFORMANCE_DATA d;
    engine->GetPerformanceData(&d);
    printf("%s: glitches %u\n", program, (unsigned)d.GlitchesSinceEngineStarted);
    a->DestroyVoice();
    b->DestroyVoice();
    half->DestroyVoice();
    master->DestroyVoice();
    engine->Release();
    printf("%s: done\n", program);
}
