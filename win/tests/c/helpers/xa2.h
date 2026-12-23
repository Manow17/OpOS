/* XAudio2 for the programs that compare OpOS with Windows (xa2*.cpp): the
   interfaces of XAudio2 2.8 and 2.9 as Microsoft's headers lay them out
   (MinGW's own differ from the SDK's, so all four toolchains use these),
   the two DLLs loaded by name, names for the codes, a log that the audio
   thread may write to, and an effect that logs what it is asked.

   Nothing can be heard: `silent_master` ends the graph in an effect that
   writes zeros, at a volume of 2^-20, and the programs' buffers are zeros. */
#pragma once
#include <windows.h>
#include <mmreg.h>
#include <objbase.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <functional>


/* ---- Constants --------------------------------------------------------- */

#define XAUDIO2_COMMIT_NOW 0u
#define XAUDIO2_INVALID_OPSET 0xffffffffu
#define XAUDIO2_LOOP_INFINITE 255u
#define XAUDIO2_DEBUG_ENGINE 0x0001u
#define XAUDIO2_VOICE_NOPITCH 0x0002u
#define XAUDIO2_VOICE_NOSRC 0x0004u
#define XAUDIO2_VOICE_USEFILTER 0x0008u
#define XAUDIO2_PLAY_TAILS 0x0020u
#define XAUDIO2_END_OF_STREAM 0x0040u
#define XAUDIO2_SEND_USEFILTER 0x0080u
#define XAUDIO2_VOICE_NOSAMPLESPLAYED 0x0100u
#define XAUDIO2_STOP_ENGINE_WHEN_IDLE 0x2000u
#define XAUDIO2_1024_QUANTUM 0x8000u
#define XAUDIO2_NO_VIRTUAL_AUDIO_CLIENT 0x10000u
#define XAUDIO2_DEFAULT_PROCESSOR 1u
#define XAUDIO2_MAX_FREQ_RATIO 1024.0f
#define XAUDIO2_E_INVALID_CALL ((HRESULT)0x88960001)
#define XAUDIO2_E_XAPO_CREATION_FAILED ((HRESULT)0x88960003)
#define XAUDIO2_E_DEVICE_INVALIDATED ((HRESULT)0x88960004)
#define XAPO_E_FORMAT_UNSUPPORTED ((HRESULT)0x88970001)

enum { LowPassFilter, BandPassFilter, HighPassFilter, NotchFilter, LowPassOnePoleFilter, HighPassOnePoleFilter };

/* The interfaces an engine may be asked for. */
static const GUID ID_XAudio2_9 = {0x2b02e3cf, 0x2e0b, 0x4ec3, {0xbe, 0x45, 0x1b, 0x2a, 0x3f, 0xe7, 0x21, 0x0d}};
static const GUID ID_XAudio2_8 = {0x60d8dac8, 0x5aa1, 0x4e8e, {0xb5, 0x97, 0x2f, 0x5e, 0x28, 0x83, 0xd4, 0x84}};
static const GUID ID_XAudio2_7 = {0x8bcf1f58, 0x9fe7, 0x4583, {0x8a, 0xc6, 0xe2, 0xad, 0xc4, 0x65, 0xc8, 0xbb}};
static const GUID ID_XAudio2Extension = {0x84ac29bb, 0xd619, 0x44d2, {0xb1, 0x97, 0xe4, 0xac, 0xf7, 0xdf, 0x3e, 0xd6}};
static const GUID ID_Unknown = {0, 0, 0, {0xc0, 0, 0, 0, 0, 0, 0, 0x46}};
static const GUID ID_XAPO = {0xa410b984, 0x9839, 0x4819, {0xa0, 0xbe, 0x28, 0x56, 0xae, 0x6b, 0x3a, 0xdb}};
static const GUID ID_XAPOParameters = {0x26d95c66, 0x80f2, 0x499a, {0xad, 0x54, 0x5a, 0xe7, 0xf0, 0x1c, 0x6d, 0x98}};

/* ---- Structures and interfaces ----------------------------------------- */

#pragma pack(push, 1)
struct XAUDIO2_VOICE_DETAILS { UINT32 CreationFlags, ActiveFlags, InputChannels, InputSampleRate; };
struct XAUDIO2_SEND_DESCRIPTOR { UINT32 Flags; struct IXAudio2Voice *pOutputVoice; };
struct XAUDIO2_VOICE_SENDS { UINT32 SendCount; XAUDIO2_SEND_DESCRIPTOR *pSends; };
struct XAUDIO2_EFFECT_DESCRIPTOR { IUnknown *pEffect; BOOL InitialState; UINT32 OutputChannels; };
struct XAUDIO2_EFFECT_CHAIN { UINT32 EffectCount; XAUDIO2_EFFECT_DESCRIPTOR *pEffectDescriptors; };
struct XAUDIO2_FILTER_PARAMETERS { int Type; float Frequency, OneOverQ; };
struct XAUDIO2_BUFFER {
    UINT32 Flags, AudioBytes;
    const BYTE *pAudioData;
    UINT32 PlayBegin, PlayLength, LoopBegin, LoopLength, LoopCount;
    void *pContext;
};
struct XAUDIO2_BUFFER_WMA { const UINT32 *pDecodedPacketCumulativeBytes; UINT32 PacketCount; };
struct XAUDIO2_VOICE_STATE { void *pCurrentBufferContext; UINT32 BuffersQueued; UINT64 SamplesPlayed; };
struct XAUDIO2_PERFORMANCE_DATA {
    UINT64 AudioCyclesSinceLastQuery, TotalCyclesSinceLastQuery;
    UINT32 MinimumCyclesPerQuantum, MaximumCyclesPerQuantum, MemoryUsageInBytes, CurrentLatencyInSamples, GlitchesSinceEngineStarted;
    UINT32 ActiveSourceVoiceCount, TotalSourceVoiceCount, ActiveSubmixVoiceCount, ActiveResamplerCount, ActiveMatrixMixCount;
    UINT32 ActiveXmaSourceVoices, ActiveXmaStreams;
};
struct XAUDIO2_DEBUG_CONFIGURATION { UINT32 TraceMask, BreakMask; BOOL LogThreadID, LogFileline, LogFunctionName, LogTiming; };
struct XAPO_REGISTRATION_PROPERTIES {
    CLSID clsid;
    WCHAR FriendlyName[256], CopyrightInfo[256];
    UINT32 MajorVersion, MinorVersion, Flags, MinInputBufferCount, MaxInputBufferCount, MinOutputBufferCount, MaxOutputBufferCount;
};
struct XAPO_LOCKFORPROCESS_PARAMETERS { const WAVEFORMATEX *pFormat; UINT32 MaxFrameCount; };
struct XAPO_PROCESS_BUFFER_PARAMETERS { void *pBuffer; int BufferFlags; UINT32 ValidFrameCount; };
#pragma pack(pop)
enum { XAPO_BUFFER_SILENT, XAPO_BUFFER_VALID };
enum {
    XAPO_FLAG_CHANNELS_MUST_MATCH = 1, XAPO_FLAG_FRAMERATE_MUST_MATCH = 2, XAPO_FLAG_BITSPERSAMPLE_MUST_MATCH = 4,
    XAPO_FLAG_BUFFERCOUNT_MUST_MATCH = 8, XAPO_FLAG_INPLACE_SUPPORTED = 16, XAPO_FLAG_INPLACE_REQUIRED = 32
};

#define CALL(result, name) virtual result STDMETHODCALLTYPE name

struct IXAudio2Voice {
    CALL(void, GetVoiceDetails)(XAUDIO2_VOICE_DETAILS *) = 0;
    CALL(HRESULT, SetOutputVoices)(const XAUDIO2_VOICE_SENDS *) = 0;
    CALL(HRESULT, SetEffectChain)(const XAUDIO2_EFFECT_CHAIN *) = 0;
    CALL(HRESULT, EnableEffect)(UINT32 index, UINT32 operation = 0) = 0;
    CALL(HRESULT, DisableEffect)(UINT32 index, UINT32 operation = 0) = 0;
    CALL(void, GetEffectState)(UINT32 index, BOOL *) = 0;
    CALL(HRESULT, SetEffectParameters)(UINT32 index, const void *, UINT32 size, UINT32 operation = 0) = 0;
    CALL(HRESULT, GetEffectParameters)(UINT32 index, void *, UINT32 size) = 0;
    CALL(HRESULT, SetFilterParameters)(const XAUDIO2_FILTER_PARAMETERS *, UINT32 operation = 0) = 0;
    CALL(void, GetFilterParameters)(XAUDIO2_FILTER_PARAMETERS *) = 0;
    CALL(HRESULT, SetOutputFilterParameters)(IXAudio2Voice *to, const XAUDIO2_FILTER_PARAMETERS *, UINT32 operation = 0) = 0;
    CALL(void, GetOutputFilterParameters)(IXAudio2Voice *to, XAUDIO2_FILTER_PARAMETERS *) = 0;
    CALL(HRESULT, SetVolume)(float, UINT32 operation = 0) = 0;
    CALL(void, GetVolume)(float *) = 0;
    CALL(HRESULT, SetChannelVolumes)(UINT32 channels, const float *, UINT32 operation = 0) = 0;
    CALL(void, GetChannelVolumes)(UINT32 channels, float *) = 0;
    CALL(HRESULT, SetOutputMatrix)(IXAudio2Voice *to, UINT32 from, UINT32 into, const float *, UINT32 operation = 0) = 0;
    CALL(void, GetOutputMatrix)(IXAudio2Voice *to, UINT32 from, UINT32 into, float *) = 0;
    CALL(void, DestroyVoice)() = 0;
};
struct IXAudio2SourceVoice : IXAudio2Voice {
    CALL(HRESULT, Start)(UINT32 flags = 0, UINT32 operation = 0) = 0;
    CALL(HRESULT, Stop)(UINT32 flags = 0, UINT32 operation = 0) = 0;
    CALL(HRESULT, SubmitSourceBuffer)(const XAUDIO2_BUFFER *, const XAUDIO2_BUFFER_WMA * = NULL) = 0;
    CALL(HRESULT, FlushSourceBuffers)() = 0;
    CALL(HRESULT, Discontinuity)() = 0;
    CALL(HRESULT, ExitLoop)(UINT32 operation = 0) = 0;
    CALL(void, GetState)(XAUDIO2_VOICE_STATE *, UINT32 flags = 0) = 0;
    CALL(HRESULT, SetFrequencyRatio)(float, UINT32 operation = 0) = 0;
    CALL(void, GetFrequencyRatio)(float *) = 0;
    CALL(HRESULT, SetSourceSampleRate)(UINT32) = 0;
};
struct IXAudio2SubmixVoice : IXAudio2Voice {};
struct IXAudio2MasteringVoice : IXAudio2Voice {
    CALL(HRESULT, GetChannelMask)(DWORD *) = 0;
};
struct IXAudio2EngineCallback {
    CALL(void, OnProcessingPassStart)() = 0;
    CALL(void, OnProcessingPassEnd)() = 0;
    CALL(void, OnCriticalError)(HRESULT) = 0;
};
struct IXAudio2VoiceCallback {
    CALL(void, OnVoiceProcessingPassStart)(UINT32 bytes) = 0;
    CALL(void, OnVoiceProcessingPassEnd)() = 0;
    CALL(void, OnStreamEnd)() = 0;
    CALL(void, OnBufferStart)(void *context) = 0;
    CALL(void, OnBufferEnd)(void *context) = 0;
    CALL(void, OnLoopEnd)(void *context) = 0;
    CALL(void, OnVoiceError)(void *context, HRESULT) = 0;
};
struct IXAudio2 : IUnknown {
    CALL(HRESULT, RegisterForCallbacks)(IXAudio2EngineCallback *) = 0;
    CALL(void, UnregisterForCallbacks)(IXAudio2EngineCallback *) = 0;
    CALL(HRESULT, CreateSourceVoice)(IXAudio2SourceVoice **, const WAVEFORMATEX *, UINT32 flags = 0, float max_ratio = 2.0f, IXAudio2VoiceCallback * = NULL,
                                     const XAUDIO2_VOICE_SENDS * = NULL, const XAUDIO2_EFFECT_CHAIN * = NULL) = 0;
    CALL(HRESULT, CreateSubmixVoice)(IXAudio2SubmixVoice **, UINT32 channels, UINT32 rate, UINT32 flags = 0, UINT32 stage = 0,
                                     const XAUDIO2_VOICE_SENDS * = NULL, const XAUDIO2_EFFECT_CHAIN * = NULL) = 0;
    CALL(HRESULT, CreateMasteringVoice)(IXAudio2MasteringVoice **, UINT32 channels = 0, UINT32 rate = 0, UINT32 flags = 0, LPCWSTR device = NULL,
                                        const XAUDIO2_EFFECT_CHAIN * = NULL, int category = 6 /* AudioCategory_GameEffects */) = 0;
    CALL(HRESULT, StartEngine)() = 0;
    CALL(void, StopEngine)() = 0;
    CALL(HRESULT, CommitChanges)(UINT32 operation) = 0;
    CALL(void, GetPerformanceData)(XAUDIO2_PERFORMANCE_DATA *) = 0;
    CALL(void, SetDebugConfiguration)(const XAUDIO2_DEBUG_CONFIGURATION *, void * = NULL) = 0;
};
struct IXAudio2Extension : IUnknown {
    CALL(void, GetProcessingQuantum)(UINT32 *numerator, UINT32 *denominator) = 0;
    CALL(void, GetProcessor)(UINT32 *) = 0;
};
struct IXAPO : IUnknown {
    CALL(HRESULT, GetRegistrationProperties)(XAPO_REGISTRATION_PROPERTIES **) = 0;
    CALL(HRESULT, IsInputFormatSupported)(const WAVEFORMATEX *output, const WAVEFORMATEX *input, WAVEFORMATEX **) = 0;
    CALL(HRESULT, IsOutputFormatSupported)(const WAVEFORMATEX *input, const WAVEFORMATEX *output, WAVEFORMATEX **) = 0;
    CALL(HRESULT, Initialize)(const void *, UINT32) = 0;
    CALL(void, Reset)() = 0;
    CALL(HRESULT, LockForProcess)(UINT32, const XAPO_LOCKFORPROCESS_PARAMETERS *, UINT32, const XAPO_LOCKFORPROCESS_PARAMETERS *) = 0;
    CALL(void, UnlockForProcess)() = 0;
    CALL(void, Process)(UINT32, const XAPO_PROCESS_BUFFER_PARAMETERS *, UINT32, XAPO_PROCESS_BUFFER_PARAMETERS *, BOOL enabled) = 0;
    CALL(UINT32, CalcInputFrames)(UINT32) = 0;
    CALL(UINT32, CalcOutputFrames)(UINT32) = 0;
};
struct IXAPOParameters : IUnknown {
    CALL(void, SetParameters)(const void *, UINT32) = 0;
    CALL(void, GetParameters)(void *, UINT32) = 0;
};

/* ---- Names of codes ---------------------------------------------------- */

static inline const char *code(HRESULT value)
{
    static const struct { HRESULT value; const char *name; } known[] = {
        {S_OK, "S_OK"}, {S_FALSE, "S_FALSE"}, {E_INVALIDARG, "E_INVALIDARG"}, {E_POINTER, "E_POINTER"}, {E_NOINTERFACE, "E_NOINTERFACE"},
        {E_FAIL, "E_FAIL"}, {E_OUTOFMEMORY, "E_OUTOFMEMORY"}, {E_NOTIMPL, "E_NOTIMPL"}, {E_ABORT, "E_ABORT"}, {E_UNEXPECTED, "E_UNEXPECTED"},
        {XAUDIO2_E_INVALID_CALL, "XAUDIO2_E_INVALID_CALL"}, {XAUDIO2_E_XAPO_CREATION_FAILED, "XAUDIO2_E_XAPO_CREATION_FAILED"},
        {XAUDIO2_E_DEVICE_INVALIDATED, "XAUDIO2_E_DEVICE_INVALIDATED"}, {XAPO_E_FORMAT_UNSUPPORTED, "XAPO_E_FORMAT_UNSUPPORTED"},
        {CO_E_NOTINITIALIZED, "CO_E_NOTINITIALIZED"}, {(HRESULT)0x80070490, "ERROR_NOT_FOUND"}, {(HRESULT)0x80070002, "ERROR_FILE_NOT_FOUND"},
        {(HRESULT)0x88890004, "AUDCLNT_E_DEVICE_INVALIDATED"}, {(HRESULT)0x88890008, "AUDCLNT_E_UNSUPPORTED_FORMAT"},
    };
    for (size_t i = 0; i < sizeof known / sizeof *known; i++)
        if (known[i].value == value) return known[i].name;
    static char other[8][16];
    static LONG next;
    char *text = other[InterlockedIncrement(&next) & 7];
    sprintf(text, "%08lx", (unsigned long)value);
    return text;
}

/* A float's bits: what a NaN prints as is the runtime's choice. */
static inline unsigned bits(float value)
{
    unsigned out;
    memcpy(&out, &value, 4);
    return out;
}

static inline float from_bits(unsigned value)
{
    float out;
    memcpy(&out, &value, 4);
    return out;
}

/* ---- The DLLs ---------------------------------------------------------- */

typedef HRESULT(WINAPI *Create)(IXAudio2 **, UINT32 flags, UINT32 processor);
typedef HRESULT(WINAPI *CreateWithVersionInfo)(IXAudio2 **, UINT32 flags, UINT32 processor, DWORD version);
struct Library {
    const char *name;
    HMODULE module;
    Create create, create_v29;
    CreateWithVersionInfo create_with;
};

static inline FARPROC entry(HMODULE module, const char *name) { return module ? GetProcAddress(module, name) : NULL; }

static inline Library library(const char *name)
{
    Library l = {name, LoadLibraryA(name), NULL, NULL, NULL};
    l.create = (Create)(void *)entry(l.module, "XAudio2Create");
    l.create_v29 = (Create)(void *)entry(l.module, "XAudio2CreateV2_9");
    l.create_with = (CreateWithVersionInfo)(void *)entry(l.module, "XAudio2CreateWithVersionInfo");
    if (!l.create) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no %s\n", name);
        exit(0);
    }
    return l;
}

/* ---- The log ----------------------------------------------------------- */

/* Lines from any thread, printed when the main thread asks. */
static struct Log {
    CRITICAL_SECTION lock;
    DWORD main;
    bool on;
    size_t len;
    char text[1 << 18];
    Log() : main(GetCurrentThreadId()), on(true), len(0) { InitializeCriticalSection(&lock); }
} lines;

/* Which thread runs: the program's own or one of the engine's. */
static inline const char *who(void) { return GetCurrentThreadId() == lines.main ? "program" : "engine"; }

static inline void say(const char *format, ...)
{
    if (!lines.on) return;
    va_list list;
    va_start(list, format);
    EnterCriticalSection(&lines.lock);
    if (lines.len + 1024 < sizeof lines.text) lines.len += vsprintf(lines.text + lines.len, format, list);
    LeaveCriticalSection(&lines.lock);
    va_end(list);
}

static inline void forget(void)
{
    EnterCriticalSection(&lines.lock);
    lines.len = 0;
    LeaveCriticalSection(&lines.lock);
}

static inline void tell(void)
{
    EnterCriticalSection(&lines.lock);
    fwrite(lines.text, 1, lines.len, stdout);
    lines.len = 0;
    LeaveCriticalSection(&lines.lock);
}

/* ---- Effects ----------------------------------------------------------- */

static inline const char *format_name(const WAVEFORMATEX *f)
{
    static char text[8][160];
    static LONG next;
    char *to = text[InterlockedIncrement(&next) & 7];
    if (!f) return "null";
    int n = sprintf(to, "tag %x, %u ch, %lu Hz, %u bit, block %u, %lu bytes/s, cb %u", f->wFormatTag, f->nChannels, f->nSamplesPerSec, f->wBitsPerSample,
                    f->nBlockAlign, f->nAvgBytesPerSec, f->cbSize);
    if (f->wFormatTag == WAVE_FORMAT_EXTENSIBLE && f->cbSize >= 22) {
        const WAVEFORMATEXTENSIBLE *e = (const WAVEFORMATEXTENSIBLE *)f;
        sprintf(to + n, ", valid %u, mask %lx, sub %lx", e->Samples.wValidBitsPerSample, e->dwChannelMask, e->SubFormat.Data1);
    }
    return to;
}

/* An effect whose answers can be set and whose calls are logged. What it
   lets through is what came in, or zeros. */
struct Effect : IXAPO, IXAPOParameters {
    const char *name;
    LONG refs;
    bool quiet, zero, parameters, log_refs, log_process;
    UINT32 flags;
    HRESULT properties_result, input_result, output_result, lock_result;
    UINT32 in_channels, out_channels, passes;
    char held[64];

    explicit Effect(const char *n)
        : name(n), refs(1), quiet(false), zero(false), parameters(true), log_refs(false), log_process(false),
          flags(XAPO_FLAG_FRAMERATE_MUST_MATCH | XAPO_FLAG_BITSPERSAMPLE_MUST_MATCH | XAPO_FLAG_BUFFERCOUNT_MUST_MATCH | XAPO_FLAG_INPLACE_SUPPORTED),
          properties_result(S_OK), input_result(S_OK), output_result(S_OK), lock_result(S_OK), in_channels(0), out_channels(0), passes(0)
    {
        memset(held, 0, sizeof held);
    }
    virtual ~Effect() {}
    IUnknown *unknown() { return static_cast<IXAPO *>(this); }

    CALL(HRESULT, QueryInterface)(REFIID id, void **out)
    {
        const char *what = !memcmp(&id, &ID_Unknown, 16) ? "IUnknown" : !memcmp(&id, &ID_XAPO, 16) ? "IXAPO" : !memcmp(&id, &ID_XAPOParameters, 16) ? "IXAPOParameters" : NULL;
        if (!what) {
            if (!quiet) say("  %s: QueryInterface of {%08lx-...}\n", name, id.Data1);
            *out = NULL;
            return E_NOINTERFACE;
        }
        if (!quiet) say("  %s: QueryInterface %s\n", name, what);
        if (!strcmp(what, "IXAPOParameters")) {
            if (!parameters) return *out = NULL, E_NOINTERFACE;
            *out = static_cast<IXAPOParameters *>(this);
        } else *out = static_cast<IXAPO *>(this);
        AddRef();
        return S_OK;
    }
    CALL(ULONG, AddRef)()
    {
        LONG now = InterlockedIncrement(&refs);
        if (log_refs) say("  %s: AddRef -> %ld\n", name, now);
        return now;
    }
    CALL(ULONG, Release)()
    {
        LONG now = InterlockedDecrement(&refs);
        if (log_refs) say("  %s: Release -> %ld\n", name, now);
        if (!now) delete this;
        return now;
    }
    CALL(HRESULT, GetRegistrationProperties)(XAPO_REGISTRATION_PROPERTIES **out)
    {
        if (!quiet) say("  %s: GetRegistrationProperties\n", name);
        if (FAILED(properties_result)) return *out = NULL, properties_result;
        XAPO_REGISTRATION_PROPERTIES *p = (XAPO_REGISTRATION_PROPERTIES *)CoTaskMemAlloc(sizeof *p);
        memset(p, 0, sizeof *p);
        p->clsid.Data1 = 0x5e7f0a11;
        lstrcpyW(p->FriendlyName, L"logged");
        p->MajorVersion = 1;
        p->Flags = flags;
        p->MinInputBufferCount = p->MaxInputBufferCount = p->MinOutputBufferCount = p->MaxOutputBufferCount = 1;
        *out = p;
        return S_OK;
    }
    CALL(HRESULT, IsInputFormatSupported)(const WAVEFORMATEX *output, const WAVEFORMATEX *input, WAVEFORMATEX **near_one)
    {
        if (!quiet) say("  %s: IsInputFormatSupported(output %s; input %s; nearest %s)\n", name, format_name(output), format_name(input), near_one ? "asked" : "null");
        return input_result;
    }
    CALL(HRESULT, IsOutputFormatSupported)(const WAVEFORMATEX *input, const WAVEFORMATEX *output, WAVEFORMATEX **near_one)
    {
        if (!quiet) say("  %s: IsOutputFormatSupported(input %s; output %s; nearest %s)\n", name, format_name(input), format_name(output), near_one ? "asked" : "null");
        return output_result;
    }
    CALL(HRESULT, Initialize)(const void *, UINT32 size)
    {
        if (!quiet) say("  %s: Initialize %u bytes\n", name, size);
        return S_OK;
    }
    CALL(void, Reset)()
    {
        if (!quiet) say("  %s: Reset (%s thread)\n", name, who());
    }
    CALL(HRESULT, LockForProcess)(UINT32 ins, const XAPO_LOCKFORPROCESS_PARAMETERS *in, UINT32 outs, const XAPO_LOCKFORPROCESS_PARAMETERS *out)
    {
        in_channels = in->pFormat->nChannels;
        out_channels = out->pFormat->nChannels;
        if (!quiet) say("  %s: LockForProcess(%u: %s, %u frames; %u: %s, %u frames)\n", name, ins, format_name(in->pFormat), in->MaxFrameCount, outs, format_name(out->pFormat), out->MaxFrameCount);
        return lock_result;
    }
    CALL(void, UnlockForProcess)()
    {
        if (!quiet) say("  %s: UnlockForProcess (%s thread)\n", name, who());
    }
    CALL(void, Process)(UINT32 ins, const XAPO_PROCESS_BUFFER_PARAMETERS *in, UINT32 outs, XAPO_PROCESS_BUFFER_PARAMETERS *out, BOOL enabled)
    {
        passes++;
        if (log_process)
            say("  %s: Process(%u: %s, %u frames; %u: %s, %u frames, flag %d; %s) on the %s thread\n", name, ins, in->BufferFlags == XAPO_BUFFER_SILENT ? "silent" : "valid", in->ValidFrameCount,
                outs, out->pBuffer == in->pBuffer ? "in place" : "apart", out->ValidFrameCount, out->BufferFlags, enabled ? "enabled" : "disabled", who());
        UINT32 bytes = in->ValidFrameCount * out_channels * 4;
        out->ValidFrameCount = in->ValidFrameCount;
        if (zero || in_channels != out_channels) {
            memset(out->pBuffer, 0, bytes);
            out->BufferFlags = zero ? (int)XAPO_BUFFER_SILENT : in->BufferFlags;
            return;
        }
        if (out->pBuffer != in->pBuffer && in->BufferFlags == XAPO_BUFFER_VALID) memcpy(out->pBuffer, in->pBuffer, bytes);
        out->BufferFlags = in->BufferFlags;
    }
    CALL(UINT32, CalcInputFrames)(UINT32 count)
    {
        if (!quiet) say("  %s: CalcInputFrames %u\n", name, count);
        return count;
    }
    CALL(UINT32, CalcOutputFrames)(UINT32 count)
    {
        if (!quiet) say("  %s: CalcOutputFrames %u\n", name, count);
        return count;
    }
    CALL(void, SetParameters)(const void *bytes, UINT32 size)
    {
        memcpy(held, bytes, size < sizeof held ? size : sizeof held);
        if (!quiet) say("  %s: SetParameters %u bytes, first %u (%s thread)\n", name, size, size ? (unsigned)(BYTE)held[0] : 0u, who());
    }
    CALL(void, GetParameters)(void *bytes, UINT32 size)
    {
        if (!quiet) say("  %s: GetParameters %u bytes (%s thread)\n", name, size, who());
        memcpy(bytes, held, size < sizeof held ? size : sizeof held);
    }
};

static inline void print_floats(const float *values, int count)
{
    for (int i = 0; i < count; i++) printf(values[i] == values[i] ? " %.9g" : " NaN", values[i]);
}

/* ---- A graph nobody hears ----------------------------------------------- */

/* A mastering voice behind an effect that writes zeros, at 2^-20. NULL: the
   host has no output. */
static inline IXAudio2MasteringVoice *silent_master(IXAudio2 *engine, UINT32 channels, UINT32 rate)
{
    Effect *mute = new Effect("mute");
    mute->quiet = mute->zero = true;
    XAUDIO2_EFFECT_DESCRIPTOR effect = {mute->unknown(), TRUE, channels};
    XAUDIO2_EFFECT_CHAIN chain = {1, &effect};
    IXAudio2MasteringVoice *master = NULL;
    HRESULT result = engine->CreateMasteringVoice(&master, channels, rate, 0, NULL, &chain);
    mute->Release();
    if (FAILED(result)) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no mastering voice (%08lx)\n", (unsigned long)result);
        return NULL;
    }
    master->SetVolume(1.0f / 1048576);
    return master;
}

static inline WAVEFORMATEX pcm(UINT32 channels, UINT32 rate, UINT32 sample_bits)
{
    WAVEFORMATEX f;
    f.wFormatTag = sample_bits == 32 ? WAVE_FORMAT_IEEE_FLOAT : WAVE_FORMAT_PCM;
    f.nChannels = (WORD)channels;
    f.nSamplesPerSec = rate;
    f.wBitsPerSample = (WORD)sample_bits;
    f.nBlockAlign = (WORD)(channels * sample_bits / 8);
    f.nAvgBytesPerSec = rate * f.nBlockAlign;
    f.cbSize = 0;
    return f;
}

/* The same as WAVE_FORMAT_EXTENSIBLE. */
static inline WAVEFORMATEXTENSIBLE extensible(UINT32 channels, UINT32 rate, UINT32 sample_bits, UINT32 valid, DWORD mask)
{
    static const GUID tail = {0, 0, 0x10, {0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71}};
    WAVEFORMATEXTENSIBLE e;
    memset(&e, 0, sizeof e);
    e.Format = pcm(channels, rate, sample_bits);
    e.SubFormat = tail;
    e.SubFormat.Data1 = e.Format.wFormatTag;
    e.Format.wFormatTag = WAVE_FORMAT_EXTENSIBLE;
    e.Format.cbSize = 22;
    e.Samples.wValidBitsPerSample = (WORD)valid;
    e.dwChannelMask = mask;
    return e;
}

/* Microsoft's ADPCM, `samples` to a block. */
struct Adpcm {
    WAVEFORMATEX format;
    WORD samples, pairs;
    short pair[16];
};
static inline Adpcm adpcm(UINT32 channels, UINT32 rate, UINT32 samples)
{
    static const short standard[14] = {256, 0, 512, -256, 0, 0, 192, 64, 240, 0, 460, -208, 392, -232};
    Adpcm a;
    memset(&a, 0, sizeof a);
    a.format.wFormatTag = WAVE_FORMAT_ADPCM;
    a.format.nChannels = (WORD)channels;
    a.format.nSamplesPerSec = rate;
    a.format.nBlockAlign = (WORD)(channels * (7 + (samples - 2) / 2));
    a.format.nAvgBytesPerSec = rate * a.format.nBlockAlign / samples;
    a.format.wBitsPerSample = 4;
    a.format.cbSize = 32;
    a.samples = (WORD)samples;
    a.pairs = 7;
    memcpy(a.pair, standard, sizeof standard);
    return a;
}

/* What became of an out pointer that held 1. */
static inline const char *out_is(const void *p) { return p == (const void *)1 ? "untouched" : p ? "set" : "null"; }
template <class T> static T *untouched(void) { return (T *)(size_t)1; }

/* Counts passes. What a setter changes in a running engine can be read
   after the next one. */
struct Passes : IXAudio2EngineCallback {
    volatile LONG count;
    Passes() : count(0) {}
    CALL(void, OnProcessingPassStart)() {}
    CALL(void, OnProcessingPassEnd)() { InterlockedIncrement(&count); }
    CALL(void, OnCriticalError)(HRESULT error) { say("  critical error %s\n", code(error)); }
    /* Whether `passes` more ended, within three seconds. */
    bool wait(LONG passes = 3)
    {
        LONG from = count;
        for (int i = 0; i < 1500 && count - from < passes; i++) Sleep(2);
        return count - from >= passes;
    }
};

/* ---- Runs pass by pass ---------------------------------------------------- */

/* Runs the engine for a number of passes and acts at the start of chosen
   ones, on the engine's thread: what happens does not depend on when. The
   engine stands before and after. */
struct Script : IXAudio2EngineCallback {
    IXAudio2 *engine;
    HANDLE done;
    volatile LONG pass, last;
    bool log;
    std::function<void(int)> act;
    explicit Script(IXAudio2 *e) : engine(e), done(CreateEventA(NULL, FALSE, FALSE, NULL)), pass(0), last(-1), log(true) { engine->RegisterForCallbacks(this); }
    ~Script()
    {
        engine->UnregisterForCallbacks(this);
        CloseHandle(done);
    }
    CALL(void, OnProcessingPassStart)()
    {
        if (pass > last) return;
        if (pass == last) {
            /* What the passes until StopEngine do is not told. */
            lines.on = false;
            SetEvent(done);
            pass = pass + 1;
            return;
        }
        if (log) say("  pass %ld:", pass);
        if (act) act(pass);
    }
    CALL(void, OnProcessingPassEnd)()
    {
        if (pass >= last) return;
        if (log) say("\n");
        pass = pass + 1;
    }
    CALL(void, OnCriticalError)(HRESULT error) { say(" critical error %s", code(error)); }

    void run(int passes, std::function<void(int)> what = nullptr)
    {
        act = what;
        pass = 0;
        last = passes;
        engine->StartEngine();
        bool ended = WaitForSingleObject(done, 5000) == WAIT_OBJECT_0;
        engine->StopEngine();
        last = -1;
        act = nullptr;
        lines.on = true;
        if (!ended) say("  the passes did not come\n");
    }
};

/* A voice's state: the first buffer's context, how many there are, the
   frames played. */
static inline void say_state(IXAudio2SourceVoice *voice)
{
    XAUDIO2_VOICE_STATE s;
    memset(&s, 0xcc, sizeof s);
    voice->GetState(&s);
    say("{%d, %u queued, %u played}", (int)(size_t)s.pCurrentBufferContext, s.BuffersQueued, (unsigned)s.SamplesPlayed);
}

/* A source voice's callbacks, logged; with `voice` set also its state. */
struct Heard : IXAudio2VoiceCallback {
    const char *name;
    IXAudio2SourceVoice *voice;
    bool tell_passes;
    std::function<void()> on_pass, on_pass_end;
    std::function<void(int)> on_start, on_end;
    explicit Heard(const char *n) : name(n), voice(NULL), tell_passes(true) {}
    void event(const char *what, void *context)
    {
        say(" %s %s", name, what);
        if (context) say(" %d", (int)(size_t)context);
        if (GetCurrentThreadId() == lines.main) say(" (program thread)");
        if (voice) say_state(voice);
    }
    CALL(void, OnVoiceProcessingPassStart)(UINT32 bytes)
    {
        if (tell_passes) say(" %s [%u", name, bytes);
        if (on_pass) on_pass();
    }
    CALL(void, OnVoiceProcessingPassEnd)()
    {
        if (on_pass_end) on_pass_end();
        if (!tell_passes) return;
        say(" %s]", name);
        if (voice) say_state(voice);
    }
    CALL(void, OnStreamEnd)() { event("stream end", NULL); }
    CALL(void, OnBufferStart)(void *context)
    {
        event("start", context);
        if (on_start) on_start((int)(size_t)context);
    }
    CALL(void, OnBufferEnd)(void *context)
    {
        event("end", context);
        if (on_end) on_end((int)(size_t)context);
    }
    CALL(void, OnLoopEnd)(void *context) { event("loop end", context); }
    CALL(void, OnVoiceError)(void *context, HRESULT error)
    {
        event("error", context);
        say(" %s", code(error));
    }
};

/* A buffer of `bytes` zeros. */
static inline XAUDIO2_BUFFER zeros(int context, UINT32 bytes, UINT32 flags = 0)
{
    static BYTE nothing[400000];
    XAUDIO2_BUFFER b;
    memset(&b, 0, sizeof b);
    b.Flags = flags;
    b.AudioBytes = bytes;
    b.pAudioData = nothing;
    b.pContext = (void *)(size_t)context;
    return b;
}

/* Calls, keeps the answer, then prints (MSVC evaluates printf's arguments
   from right to left). */
#define SHOW(what, call)                                  \
    do {                                                  \
        HRESULT result_ = (call);                         \
        printf("  %-46s %s\n", what, code(result_));      \
    } while (0)
