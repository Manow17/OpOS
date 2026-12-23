/* What XAudio2 2.9 mixes, bit for bit, and in which order it calls back:
   the recording program of the engine (audio/xaudio/tests/windows/record.cpp)
   on some graphs of its own, whose commands are explained there. Nothing can
   be heard: its last effect writes zeros. */
// toolchains: mt md mingw-msvcrt mingw-ucrt
// libs: ole32
#ifdef __MINGW32__
/* The runtime's printf and not MinGW's own, which needs mbrlen. */
#include <cstddef> /* which asks for its own */
#undef __USE_MINGW_ANSI_STDIO
#define __USE_MINGW_ANSI_STDIO 0
/* As the SDK names it. */
#define XAPO_LOCKFORPROCESS_PARAMETERS XAPO_LOCKFORPROCESS_BUFFER_PARAMETERS
#endif
#define XAudio2Create create_by_header
#include <xaudio2.h>
#undef XAudio2Create

/* The DLL by its name, as the import libraries differ. On one processor, as
   Microsoft's header has it: given several, which MinGW's header does,
   Windows mixes the source voices side by side, in no order. */
static HRESULT XAudio2Create(IXAudio2 **engine, UINT32 flags, XAUDIO2_PROCESSOR)
{
    typedef HRESULT(WINAPI * Create)(IXAudio2 **, UINT32, XAUDIO2_PROCESSOR);
    HMODULE dll = LoadLibraryA("xaudio2_9.dll");
    Create create = dll ? (Create)(void *)GetProcAddress(dll, "XAudio2Create") : NULL;
    return create ? create(engine, flags, (XAUDIO2_PROCESSOR)1) : E_NOTIMPL;
}

#define main record
#include "../../../audio/xaudio/tests/windows/record.cpp"
#undef main

static const char scenes[] =
    /* A mix of everything that is exact: formats, gains, matrices, stages. */
    "scene mix\npasses 6\n"
    "master 2 48000 out=tap\n"
    "submix late 2 48000 2 0\n"
    "submix early 2 48000 1 0 half=gain > late\n"
    "source a s16 2 48000 0 2 > early\n"
    "source b f32 1 48000 0 2 > early late\n"
    "source c s24 6 48000 0 2\n"
    "source d u8 2 48000 0 2 > late\n"
    "param early 0 0.5\nvolume a 0.75\nchannels d 0.25 0.5\nmatrix b late 1 2 0.3 -0.7\n"
    "submit a 1 noise:1 1000\nsubmit a 2 noise:2 1000 eos\n"
    "submit b 3 noise:3 700 loop=100,300,2 eos\n"
    "submit c 4 noise:4 2000 play=17,1500\nsubmit d 5 noise:5 2400\n"
    "start a op=1\nstart b op=1\nstart c op=1\nstart d op=1\ncommit 1\n"
    "@2 volume late 0.125\n@3 stop c\n@4 flush d\n@4 state a\n"
    /* A source that is slower, faster and filtered. */
    "\nscene rates\npasses 6\n"
    "master 2 48000 out=tap\n"
    "source a s16 2 44100 0 4 out=tap\n"
    "source b s16 1 22050 8 4 out=tap\n"
    "submit a 1 noise:6 6000\nsubmit b 2 wave:100 4000\n"
    "filter b 0 0.3 0.8\nratio a 1.25\nstart a\nstart b\n"
    "@3 ratio a 0.5\n@3 filter b 2 0.6 1\n@5 state a\n@5 state b\n";

int main(void)
{
    char file[] = "xa2scenes.tmp";
    FILE *out = fopen(file, "wb");
    if (!out) return 1;
    fwrite(scenes, 1, sizeof scenes - 1, out);
    fclose(out);
    char *args[] = {file, file};
    int code = record(2, args);
    remove(file);
    return code;
}
