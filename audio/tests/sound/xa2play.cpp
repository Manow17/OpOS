/* Plays through XAudio2 2.9 or 2.8 what the harness
   (xtask/src/sound/xaudio2.rs, players.rs) looks for in the recording. Runs
   in OpOS only.

     xa2play 9     a graph with noise 31 and 32 (xa2graph.h), xaudio2_9.dll
     xa2play 8     the same with noise 33 and 34, xaudio2_8.dll
     xa2play tone  a tone at 44.1 kHz, which 2.9 brings to 48 kHz */
// opos only: it is heard
// libs: ole32
#define _CRT_SECURE_NO_WARNINGS
#include "../../../win/tests/c/helpers/xa2.h"
#include "xa2graph.h"
#include <math.h>

/* 997 Hz at a quarter of full scale for three seconds, in both channels. */
static void tone(IXAudio2 *engine, IXAudio2MasteringVoice *master)
{
    enum { TONE_RATE = 44100, TONE_FRAMES = 3 * TONE_RATE };
    static short samples[TONE_FRAMES][2];
    for (int i = 0; i < TONE_FRAMES; i++)
        samples[i][0] = samples[i][1] = (short)floor(8192 * sin(2 * 3.14159265358979323846 * 997 * i / 44100.0) + 0.5);

    WAVEFORMATEX f = {WAVE_FORMAT_PCM, 2, TONE_RATE, TONE_RATE * 4, 4, 16, 0};
    IXAudio2SourceVoice *voice = NULL;
    XAUDIO2_BUFFER b;
    memset(&b, 0, sizeof b);
    b.Flags = XAUDIO2_END_OF_STREAM;
    b.AudioBytes = sizeof samples;
    b.pAudioData = (const BYTE *)samples;
    must("CreateSourceVoice", engine->CreateSourceVoice(&voice, &f));
    must("SubmitSourceBuffer", voice->SubmitSourceBuffer(&b, NULL));
    must("Start", voice->Start());
    XAUDIO2_VOICE_STATE state;
    do {
        Sleep(20);
        voice->GetState(&state);
    } while (state.BuffersQueued);
    Sleep(200); /* what is on its way to the card */
    voice->DestroyVoice();
    master->DestroyVoice();
    engine->Release();
    printf("%s: done\n", program);
}

int main(int argc, char **argv)
{
    program = "xa2play";
    char what = argc > 1 ? argv[1][0] : '9';
    Library dll = library(what == '8' ? "xaudio2_8.dll" : "xaudio2_9.dll");
    IXAudio2 *engine = NULL;
    IXAudio2MasteringVoice *master = NULL;
    must("XAudio2Create", dll.create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR));
    must("CreateMasteringVoice", engine->CreateMasteringVoice(&master, 2, RATE));
    if (what == 't')
        tone(engine, master);
    else
        play(engine, master, what == '8' ? 33 : 31);
    return 0;
}
