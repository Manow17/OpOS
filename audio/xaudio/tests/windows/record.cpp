// Records what XAudio2 mixes and in which order it calls back, without a sound.
//
//   record scene.xs ...     plays each scene, prints the recording
//
// A scene is a list of commands (README.md beside this file); the same scenes
// are replayed on OpOS's own engine by tests/recordings.rs, which compares
// callbacks, states and samples with what this program printed on Windows.
//
// Nothing can be heard: the scenes send everything to effects that write
// zeros, and the mastering voice's volume is 2^-20 besides.
#include <windows.h>
#include <xaudio2.h>
#include <xapo.h>
#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef _MSC_VER
#pragma comment(lib, "xaudio2")
#pragma comment(lib, "ole32")
#endif

enum { WORDS = 80, NAMES = 256, BUFFERS = 4096 };

// ---- The log: filled from the audio thread, printed at the end ----------

static char *log_text;
static size_t log_len;
static const size_t LOG_MAX = 256u << 20;

static LONG pass = -1;
static LONG passes;

// The scene is over once its passes are, though Windows may make some more.
static void say(const char *format, ...) {
    if (pass >= passes) return;
    va_list list;
    va_start(list, format);
    if (log_len + 4096 < LOG_MAX) log_len += vsnprintf(log_text + log_len, 4096, format, list);
    va_end(list);
}

// Samples as the hexadecimal digits of their bits; equal ones as "bits*count".
static void say_samples(const float *samples, UINT32 count) {
    for (UINT32 i = 0; i < count;) {
        UINT32 bits, next, run = 1;
        memcpy(&bits, &samples[i], 4);
        while (i + run < count && (memcpy(&next, &samples[i + run], 4), next == bits)) run++;
        if (run > 1) say(" %x*%u", bits, run);
        else say(" %x", bits);
        i += run;
    }
    say("\n");
}

// ---- Effects ------------------------------------------------------------

// tap:  notes its input, passes it on          zero: notes it, passes on zeros
// gain: multiplies by its parameter (1)        echo: adds the input of the pass before
// sum:  every output channel gets the sum of the input's channels
struct Effect : IXAPO, IXAPOParameters {
    LONG refs = 1;
    char name[32], kind[8];
    UINT32 in_channels = 0, out_channels = 0, frames = 0;
    float gain = 1;
    float *before = nullptr;
    bool had = false, quiet = false;

    STDMETHOD(QueryInterface)(REFIID id, void **out) {
        if (id == __uuidof(IUnknown) || id == __uuidof(IXAPO)) *out = static_cast<IXAPO *>(this);
        else if (id == __uuidof(IXAPOParameters)) *out = static_cast<IXAPOParameters *>(this);
        else return *out = nullptr, E_NOINTERFACE;
        return AddRef(), S_OK;
    }
    STDMETHOD_(ULONG, AddRef)() { return InterlockedIncrement(&refs); }
    STDMETHOD_(ULONG, Release)() {
        LONG left = InterlockedDecrement(&refs);
        if (!left) free(before), delete this;
        return left;
    }
    STDMETHOD(GetRegistrationProperties)(XAPO_REGISTRATION_PROPERTIES **out) {
        XAPO_REGISTRATION_PROPERTIES *p = (XAPO_REGISTRATION_PROPERTIES *)CoTaskMemAlloc(sizeof *p);
        if (!p) return E_OUTOFMEMORY;
        memset(p, 0, sizeof *p);
        p->clsid.Data1 = 0x1b2c3d4e;
        wcscpy(p->FriendlyName, L"recorder");
        p->MajorVersion = 1;
        p->Flags = XAPO_FLAG_FRAMERATE_MUST_MATCH | XAPO_FLAG_BITSPERSAMPLE_MUST_MATCH |
                   XAPO_FLAG_BUFFERCOUNT_MUST_MATCH | XAPO_FLAG_INPLACE_SUPPORTED;
        p->MinInputBufferCount = p->MaxInputBufferCount = 1;
        p->MinOutputBufferCount = p->MaxOutputBufferCount = 1;
        *out = p;
        return S_OK;
    }
    STDMETHOD(IsInputFormatSupported)(const WAVEFORMATEX *, const WAVEFORMATEX *, WAVEFORMATEX **) { return S_OK; }
    STDMETHOD(IsOutputFormatSupported)(const WAVEFORMATEX *, const WAVEFORMATEX *, WAVEFORMATEX **) { return S_OK; }
    STDMETHOD(Initialize)(const void *, UINT32) { return S_OK; }
    STDMETHOD_(void, Reset)() {
        if (!quiet) say("x %ld reset %s\n", pass, name);
        had = false;
    }
    STDMETHOD(LockForProcess)(UINT32, const XAPO_LOCKFORPROCESS_PARAMETERS *in, UINT32, const XAPO_LOCKFORPROCESS_PARAMETERS *out) {
        in_channels = in->pFormat->nChannels;
        out_channels = out->pFormat->nChannels;
        frames = in->MaxFrameCount;
        before = (float *)calloc(frames * in_channels, 4);
        if (!quiet) say("x %ld lock %s %u %u %lu %u\n", pass, name, in_channels, out_channels, in->pFormat->nSamplesPerSec, frames);
        return S_OK;
    }
    STDMETHOD_(void, UnlockForProcess)() { free(before), before = nullptr; }
    STDMETHOD_(void, Process)(UINT32, const XAPO_PROCESS_BUFFER_PARAMETERS *in, UINT32, XAPO_PROCESS_BUFFER_PARAMETERS *out, BOOL on) {
        UINT32 n = in->ValidFrameCount;
        bool sound = in->BufferFlags == XAPO_BUFFER_VALID;
        const float *from = (const float *)in->pBuffer;
        float *to = (float *)out->pBuffer;
        if (!quiet) {
            say("t %ld %s %u%s%s", pass, name, n, sound ? "" : " silent", on ? "" : " off");
            if (sound) say_samples(from, n * in_channels);
            else say("\n");
        }
        out->ValidFrameCount = n;
        out->BufferFlags = in->BufferFlags;
        if (!strcmp(kind, "zero")) {
            memset(to, 0, n * out_channels * 4);
            out->BufferFlags = XAPO_BUFFER_SILENT;
            return;
        }
        if (!strcmp(kind, "echo") && on) {
            for (UINT32 i = 0; i < n * in_channels; i++) {
                float now = sound ? from[i] : 0, past = had ? before[i] : 0;
                before[i] = now;
                to[i] = now + past;
            }
            out->BufferFlags = sound || had ? XAPO_BUFFER_VALID : XAPO_BUFFER_SILENT;
            had = sound;
            return;
        }
        if (!sound) return;
        if (in_channels == out_channels) {
            float g = !strcmp(kind, "gain") && on ? gain : 1;
            for (UINT32 i = 0; i < n * in_channels; i++) to[i] = from[i] * g;
        } else {
            // Whether in place or not, a frame is read before it is written
            // only when there are fewer channels out than in.
            static float copy[1 << 18];
            memcpy(copy, from, n * in_channels * 4);
            for (UINT32 i = 0; i < n; i++) {
                float sum = 0;
                for (UINT32 c = 0; c < in_channels; c++) sum += copy[i * in_channels + c];
                for (UINT32 c = 0; c < out_channels; c++) to[i * out_channels + c] = sum;
            }
        }
    }
    STDMETHOD_(UINT32, CalcInputFrames)(UINT32 count) { return count; }
    STDMETHOD_(UINT32, CalcOutputFrames)(UINT32 count) { return count; }
    STDMETHOD_(void, SetParameters)(const void *bytes, UINT32 size) {
        if (size == 4) memcpy(&gain, bytes, 4);
        say("x %ld param %s %u\n", pass, name, size);
    }
    STDMETHOD_(void, GetParameters)(void *bytes, UINT32 size) {
        if (size == 4) memcpy(bytes, &gain, 4);
    }
};

// name=kind[,out channels][,off]
static bool parse_effect(char *text, UINT32 channels, XAUDIO2_EFFECT_DESCRIPTOR *out) {
    char *kind = strchr(text, '=');
    if (!kind) return false;
    *kind++ = 0;
    Effect *effect = new Effect;
    snprintf(effect->name, sizeof effect->name, "%s", text);
    out->pEffect = static_cast<IXAPO *>(effect);
    out->InitialState = TRUE;
    out->OutputChannels = channels;
    char *more = strchr(kind, ',');
    while (more) {
        *more++ = 0;
        char *next = strchr(more, ',');
        if (next) *next = 0;
        if (!strcmp(more, "off")) out->InitialState = FALSE;
        else out->OutputChannels = atoi(more);
        if (next) *next = ',';
        more = next;
    }
    snprintf(effect->kind, sizeof effect->kind, "%s", kind);
    return true;
}

// ---- Voices and callbacks ------------------------------------------------

struct Named;
static void run_hooks(const char *event, const char *voice);

struct Callback : IXAudio2VoiceCallback {
    const char *name = "";
    void note(const char *what, size_t value) {
        say("e %ld %s %s %llu\n", pass, what, name, (unsigned long long)value);
        run_hooks(what, name);
    }
    STDMETHOD_(void, OnVoiceProcessingPassStart)(UINT32 bytes) { note("voice+", bytes); }
    STDMETHOD_(void, OnVoiceProcessingPassEnd)() { note("voice-", 0); }
    STDMETHOD_(void, OnStreamEnd)() { note("stream-", 0); }
    STDMETHOD_(void, OnBufferStart)(void *context) { note("buffer+", (size_t)context); }
    STDMETHOD_(void, OnBufferEnd)(void *context) { note("buffer-", (size_t)context); }
    STDMETHOD_(void, OnLoopEnd)(void *context) { note("loop", (size_t)context); }
    STDMETHOD_(void, OnVoiceError)(void *context, HRESULT error) {
        say("e %ld error %s %08lx\n", pass, name, error);
        (void)context;
    }
};

struct Named {
    char name[16];
    IXAudio2Voice *voice;
    IXAudio2SourceVoice *source;
    Callback callback;
    UINT32 channels;
    WORD tag, bits;
};

static IXAudio2 *engine;
static Named names[NAMES];
static int named;
static Named master;
static void *memory[BUFFERS];
static int allocated;
static HANDLE finished, between;

struct NoVoice {};

static Named *find(const char *name) {
    if (!strcmp(name, "master")) return &master;
    for (int i = named - 1; i >= 0; i--)
        if (!strcmp(names[i].name, name) && names[i].voice) return &names[i];
    throw NoVoice(); // refused when it was made, or destroyed
}

// ---- Commands ------------------------------------------------------------

struct Line {
    char *text;
    int number; // in the scene, for results
    LONG pass; // -1: before the engine starts
    bool stopped; // after the pass, with the engine stopped
    char *event, *voice; // set: runs in the count-th such callback
    int count;
};
static Line lines[4096];
static int line_count;

static int split(char *text, char **words) {
    int count = 0;
    for (char *word = strtok(text, " \t\r\n"); word && count < WORDS; word = strtok(nullptr, " \t\r\n")) words[count++] = word;
    return count;
}

// Sample i of a generator, as a 32-bit full-scale integer.
//   noise:seed   const:value   imp:at[,value]   ramp:step   wave:period (triangle)
struct Generator {
    char kind[16];
    long long a = 0, b = 1 << 30;
    UINT32 state = 0;
    explicit Generator(const char *text) {
        snprintf(kind, sizeof kind, "%s", text);
        char *colon = strchr(kind, ':');
        if (colon) *colon = 0;
        sscanf(strchr(text, ':') ? strchr(text, ':') + 1 : "0", "%lld,%lld", &a, &b);
        state = (UINT32)a * 2654435761u + 1;
    }
    INT32 at(UINT32 i) {
        if (!strcmp(kind, "noise")) {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            return (INT32)state;
        }
        if (!strcmp(kind, "const")) return (INT32)a;
        if (!strcmp(kind, "imp")) return i == (UINT32)a ? (INT32)b : 0;
        if (!strcmp(kind, "ramp")) return (INT32)(UINT32)((unsigned long long)i * (unsigned long long)a);
        if (!strcmp(kind, "wave")) {
            long long at = i % a * 4 * b / a; // 0 .. 4b
            return (INT32)(at < b ? at : at < 3 * b ? 2 * b - at : at - 4 * b);
        }
        fprintf(stderr, "no generator %s\n", kind);
        exit(2);
    }
};

static BYTE *generate(const char *text, WORD tag, WORD bits, UINT32 count) {
    Generator g(text);
    BYTE *bytes = (BYTE *)malloc((size_t)count * bits / 8 + 16);
    if (allocated == BUFFERS) exit(3);
    memory[allocated++] = bytes;
    for (UINT32 i = 0; i < count; i++) {
        INT32 value = g.at(i);
        BYTE *to = bytes + (size_t)i * bits / 8;
        if (tag == WAVE_FORMAT_IEEE_FLOAT) {
            float f = (float)value / 2147483648.0f;
            memcpy(to, &f, 4);
        } else if (bits == 8) to[0] = (BYTE)((value >> 24) + 128);
        else for (int k = 0; k < bits / 8; k++) to[k] = (BYTE)((UINT32)value >> (32 - bits + 8 * k));
    }
    return bytes;
}

static HRESULT command(char *text) {
    char copy[2048];
    snprintf(copy, sizeof copy, "%s", text);
    char *w[WORDS] = {};
    // strtok is not re-entrant, so all words are cut before anything runs.
    int n = split(copy, w);
    // "op=k" at the end of a setter
    UINT32 op = 0;
    if (n && !strncmp(w[n - 1], "op=", 3)) op = strtoul(w[--n] + 3, nullptr, 0);
    const char *what = w[0];
#define F(i) (float)atof(w[i])
#define U(i) (UINT32)strtoul(w[i], nullptr, 0)

    if (!strcmp(what, "submix") || !strcmp(what, "source")) {
        // submix name channels rate stage flags [effects] [> sends]
        // source name format channels rate flags ratio [effects] [> sends]
        bool source = !strcmp(what, "source");
        if (named == NAMES) exit(3);
        Named *v = &names[named++];
        memset(v->name, 0, sizeof v->name);
        snprintf(v->name, sizeof v->name, "%s", w[1]);
        v->callback.name = v->name;
        v->channels = U(source ? 3 : 2);
        XAUDIO2_EFFECT_DESCRIPTOR effects[8];
        XAUDIO2_SEND_DESCRIPTOR sends[16];
        UINT32 effect_count = 0, send_count = 0;
        bool sending = false;
        UINT32 channels = v->channels;
        for (int i = source ? 7 : 6; i < n; i++) {
            if (!strcmp(w[i], ">")) sending = true;
            else if (sending) {
                char *colon = strchr(w[i], ':');
                if (colon) *colon = 0;
                sends[send_count].Flags = colon ? XAUDIO2_SEND_USEFILTER : 0;
                sends[send_count++].pOutputVoice = find(w[i])->voice;
            } else {
                parse_effect(w[i], channels, &effects[effect_count]);
                channels = effects[effect_count++].OutputChannels;
            }
        }
        XAUDIO2_EFFECT_CHAIN chain = {effect_count, effects};
        XAUDIO2_VOICE_SENDS list = {send_count, send_count ? sends : nullptr};
        HRESULT result;
        if (source) {
            WAVEFORMATEXTENSIBLE wide = {};
            WAVEFORMATEX &format = wide.Format;
            v->tag = w[2][0] == 'f' ? WAVE_FORMAT_IEEE_FLOAT : WAVE_FORMAT_PCM;
            v->bits = (WORD)atoi(w[2] + 1);
            format.wFormatTag = v->tag;
            format.nChannels = (WORD)v->channels;
            format.nSamplesPerSec = U(4);
            format.wBitsPerSample = v->bits;
            format.nBlockAlign = (WORD)(v->channels * v->bits / 8);
            format.nAvgBytesPerSec = format.nSamplesPerSec * format.nBlockAlign;
            if (char *mask = strchr(w[2], '/')) { // s16/3f: a format with a channel mask
                wide.SubFormat = {format.wFormatTag, 0, 0x10, {0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71}};
                wide.dwChannelMask = strtoul(mask + 1, nullptr, 16);
                wide.Samples.wValidBitsPerSample = format.wBitsPerSample;
                format.wFormatTag = WAVE_FORMAT_EXTENSIBLE;
                format.cbSize = 22;
            }
            result = engine->CreateSourceVoice(&v->source, &format, U(5), F(6), &v->callback, sending ? &list : nullptr, effect_count ? &chain : nullptr);
            v->voice = v->source;
        } else {
            IXAudio2SubmixVoice *submix = nullptr;
            result = engine->CreateSubmixVoice(&submix, v->channels, U(3), U(5), U(4), sending ? &list : nullptr, effect_count ? &chain : nullptr);
            v->voice = submix;
        }
        if (FAILED(result)) v->voice = nullptr, v->source = nullptr;
        for (UINT32 i = 0; i < effect_count; i++) effects[i].pEffect->Release();
        return result;
    }
    if (!strcmp(what, "commit")) return engine->CommitChanges(U(1));
    if (!strcmp(what, "note")) return say("# %s\n", w[1]), S_OK;
    if (!strcmp(what, "routes")) { // routes voice [to[:]] ... | default
        XAUDIO2_SEND_DESCRIPTOR sends[16];
        XAUDIO2_VOICE_SENDS list = {0, sends};
        if (n == 3 && !strcmp(w[2], "default")) return find(w[1])->voice->SetOutputVoices(nullptr);
        for (int i = 2; i < n; i++) {
            char *colon = strchr(w[i], ':');
            if (colon) *colon = 0;
            sends[list.SendCount].Flags = colon ? XAUDIO2_SEND_USEFILTER : 0;
            sends[list.SendCount++].pOutputVoice = find(w[i])->voice;
        }
        if (!list.SendCount) list.pSends = nullptr;
        return find(w[1])->voice->SetOutputVoices(&list);
    }

    Named *v = find(w[1]);
    if (!strcmp(what, "matrix")) { // matrix voice to|- from into gains...
        float gains[WORDS];
        for (int i = 5; i < n; i++) gains[i - 5] = F(i);
        return v->voice->SetOutputMatrix(w[2][0] == '-' ? nullptr : find(w[2])->voice, U(3), U(4), gains, op);
    }
    if (!strcmp(what, "getmatrix")) { // getmatrix voice to from into
        static float gains[64 * 64];
        for (float &g : gains) g = -1;
        v->voice->GetOutputMatrix(find(w[2])->voice, U(3), U(4), gains);
        say("m %s %s", w[1], w[2]);
        say_samples(gains, U(3) * U(4));
        return S_OK;
    }
    if (!strcmp(what, "getfilter")) { // getfilter voice [to]
        XAUDIO2_FILTER_PARAMETERS filter = {};
        if (n > 2) v->voice->GetOutputFilterParameters(find(w[2])->voice, &filter);
        else v->voice->GetFilterParameters(&filter);
        float shown[] = {(float)filter.Type, filter.Frequency, filter.OneOverQ};
        say("f %s %s", w[1], n > 2 ? w[2] : "-");
        say_samples(shown, 3);
        return S_OK;
    }
    if (!strcmp(what, "volume")) return v->voice->SetVolume(F(2), op);
    if (!strcmp(what, "channels")) {
        float gains[WORDS];
        for (int i = 2; i < n; i++) gains[i - 2] = F(i);
        return v->voice->SetChannelVolumes(n - 2, gains, op);
    }
    if (!strcmp(what, "filter")) { // filter voice kind frequency 1/q
        XAUDIO2_FILTER_PARAMETERS p = {(XAUDIO2_FILTER_TYPE)U(2), F(3), F(4)};
        return v->voice->SetFilterParameters(&p, op);
    }
    if (!strcmp(what, "sendfilter")) { // sendfilter voice to kind frequency 1/q
        XAUDIO2_FILTER_PARAMETERS p = {(XAUDIO2_FILTER_TYPE)U(3), F(4), F(5)};
        return v->voice->SetOutputFilterParameters(w[2][0] == '-' ? nullptr : find(w[2])->voice, &p, op);
    }
    if (!strcmp(what, "effect")) // effect voice index on|off
        return !strcmp(w[3], "on") ? v->voice->EnableEffect(U(2), op) : v->voice->DisableEffect(U(2), op);
    if (!strcmp(what, "chain")) { // chain voice [effects]
        XAUDIO2_EFFECT_DESCRIPTOR effects[8];
        UINT32 count = 0, channels = v->channels;
        for (int i = 2; i < n; i++) {
            parse_effect(w[i], channels, &effects[count]);
            channels = effects[count++].OutputChannels;
        }
        XAUDIO2_EFFECT_CHAIN chain = {count, effects};
        HRESULT result = v->voice->SetEffectChain(count ? &chain : nullptr);
        for (UINT32 i = 0; i < count; i++) effects[i].pEffect->Release();
        return result;
    }
    if (!strcmp(what, "param")) { // param voice index value
        float value = F(3);
        return v->voice->SetEffectParameters(U(2), &value, 4, op);
    }
    if (!strcmp(what, "destroy")) {
        v->voice->DestroyVoice();
        v->voice = nullptr, v->source = nullptr;
        return S_OK;
    }
    if (!v->source) {
        fprintf(stderr, "not a source: %s\n", text);
        exit(2);
    }
    if (!strcmp(what, "ratio")) return v->source->SetFrequencyRatio(F(2), op);
    if (!strcmp(what, "rate")) return v->source->SetSourceSampleRate(U(2));
    if (!strcmp(what, "start")) return v->source->Start(0, op);
    if (!strcmp(what, "stop")) return v->source->Stop(n > 2 && !strcmp(w[2], "tails") ? XAUDIO2_PLAY_TAILS : 0, op);
    if (!strcmp(what, "exitloop")) return v->source->ExitLoop(op);
    if (!strcmp(what, "flush")) return v->source->FlushSourceBuffers();
    if (!strcmp(what, "eos")) return v->source->Discontinuity();
    if (!strcmp(what, "state")) {
        XAUDIO2_VOICE_STATE s;
        v->source->GetState(&s);
        say("s %ld %s %llu %u %llu\n", pass, w[1], (unsigned long long)(size_t)s.pCurrentBufferContext, s.BuffersQueued, (unsigned long long)s.SamplesPlayed);
        return S_OK;
    }
    if (!strcmp(what, "submit")) {
        // submit voice context generator frames [eos] [play=begin,length] [loop=begin,length,count] [bytes=n]
        XAUDIO2_BUFFER b = {};
        UINT32 frames = U(4);
        b.pContext = (void *)(size_t)U(2);
        b.AudioBytes = frames * v->channels * v->bits / 8;
        b.pAudioData = generate(w[3], v->tag, v->bits, frames * v->channels);
        for (int i = 5; i < n; i++) {
            if (!strcmp(w[i], "eos")) b.Flags = XAUDIO2_END_OF_STREAM;
            else if (!strncmp(w[i], "play=", 5)) sscanf(w[i] + 5, "%u,%u", &b.PlayBegin, &b.PlayLength);
            else if (!strncmp(w[i], "loop=", 5)) sscanf(w[i] + 5, "%u,%u,%u", &b.LoopBegin, &b.LoopLength, &b.LoopCount);
            else if (!strncmp(w[i], "bytes=", 6)) b.AudioBytes = strtoul(w[i] + 6, nullptr, 0);
        }
        return v->source->SubmitSourceBuffer(&b);
    }
    fprintf(stderr, "no command: %s\n", text);
    exit(2);
}

static void run_line(Line &line) {
    try {
        HRESULT result = command(line.text);
        if (result != S_OK) say("r %d %08lx\n", line.number, result);
    } catch (NoVoice) {
        say("r %d no voice\n", line.number);
    }
}

static void run_hooks(const char *event, const char *voice) {
    for (int i = 0; i < line_count; i++) {
        Line &line = lines[i];
        if (line.event && !strcmp(line.event, event) && !strcmp(line.voice, voice) && --line.count == 0) run_line(line);
    }
}

struct EngineCallback : IXAudio2EngineCallback {
    STDMETHOD_(void, OnProcessingPassStart)() {
        pass++;
        say("e %ld pass+\n", pass);
        for (int i = 0; i < line_count; i++)
            if (!lines[i].event && !lines[i].stopped && lines[i].pass == pass) run_line(lines[i]);
    }
    STDMETHOD_(void, OnProcessingPassEnd)() {
        say("e %ld pass-\n", pass);
        for (int i = 0; i < line_count; i++)
            if (lines[i].stopped && lines[i].pass == pass) {
                SetEvent(between);
                Sleep(4); // time for StopEngine to be called before the next pass
                break;
            }
        if (pass + 1 >= passes) SetEvent(finished);
    }
    STDMETHOD_(void, OnCriticalError)(HRESULT error) {
        say("e %ld critical %08lx\n", pass, error);
        SetEvent(finished);
    }
};

// ---- A scene -------------------------------------------------------------

// Lines: "scene name", "passes n", "master channels rate [effects]" once; then
// commands. "@n command" runs at the start of pass n, "!n command" after pass n
// with the engine stopped, "on event voice count command" in that voice's
// count-th such callback, others before the engine starts. '#' begins a comment.
static void play(char *text) {
    static char *kept[4096];
    int count = 0, number = 0;
    for (char *next = text; next && *next;) {
        char *line = next;
        next = strchr(line, '\n');
        if (next) *next++ = 0;
        kept[count++] = line;
        if (count == 4096) exit(3);
    }
    line_count = named = allocated = 0;
    pass = -1;
    passes = 10;
    log_len = 0;
    char scene[64] = "?";
    char master_line[512] = "2 48000";
    for (int i = 0; i < count; i++) {
        number++;
        char *hash = strchr(kept[i], '#');
        if (hash) *hash = 0;
        char *line = kept[i] + strspn(kept[i], " \t\r");
        size_t len = strlen(line);
        while (len && strchr(" \t\r", line[len - 1])) line[--len] = 0;
        if (!len) continue;
        if (sscanf(line, "scene %63s", scene) == 1 || sscanf(line, "passes %ld", &passes) == 1) continue;
        if (!strncmp(line, "master ", 7)) {
            snprintf(master_line, sizeof master_line, "%s", line + 7);
            continue;
        }
        Line &l = lines[line_count++];
        l = Line{line, number, -1, false, nullptr, nullptr, 0};
        if (line[0] == '@' || line[0] == '!') {
            l.stopped = line[0] == '!';
            l.pass = strtol(line + 1, &l.text, 10);
            l.text += strspn(l.text, " ");
        } else if (!strncmp(line, "on ", 3)) {
            l.event = strtok(line + 3, " ");
            l.voice = strtok(nullptr, " ");
            l.count = atoi(strtok(nullptr, " "));
            l.text = strtok(nullptr, "");
        }
    }

    HRESULT result = XAudio2Create(&engine, 0, XAUDIO2_DEFAULT_PROCESSOR);
    if (FAILED(result)) printf("OPOS-CTEST-NOT-COMPARED: XAudio2Create %08lx\n", result), exit(1);
    engine->StopEngine();
    EngineCallback callback;
    engine->RegisterForCallbacks(&callback);

    char *w[WORDS];
    int n = split(master_line, w);
    XAUDIO2_EFFECT_DESCRIPTOR effects[9];
    UINT32 effect_count = 0;
    master.channels = atoi(w[0]);
    for (int i = 2; i < n; i++) parse_effect(w[i], master.channels, &effects[effect_count++]);
    // The last effect is this program's own, and writes zeros.
    char mute[] = "mute=zero";
    parse_effect(mute, master.channels, &effects[effect_count]);
    static_cast<Effect *>(static_cast<IXAPO *>(effects[effect_count++].pEffect))->quiet = true;
    XAUDIO2_EFFECT_CHAIN chain = {effect_count, effects};
    IXAudio2MasteringVoice *mastering;
    result = engine->CreateMasteringVoice(&mastering, master.channels, atoi(w[1]), 0, nullptr, &chain);
    for (UINT32 i = 0; i < effect_count; i++) effects[i].pEffect->Release();
    if (FAILED(result)) printf("OPOS-CTEST-NOT-COMPARED: CreateMasteringVoice %08lx\n", result), exit(1);
    mastering->SetVolume(1.0f / 1048576);
    master.voice = mastering;

    for (int i = 0; i < line_count; i++)
        if (!lines[i].event && lines[i].pass < 0) run_line(lines[i]);
    finished = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    between = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    if (passes > 0) {
        engine->StartEngine();
        HANDLE both[2] = {finished, between};
        while (WaitForMultipleObjects(2, both, FALSE, 10000 + passes * 20) == WAIT_OBJECT_0 + 1) {
            LONG after = pass;
            engine->StopEngine();
            if (pass != after) say("# late: a pass ran before the engine stopped\n");
            for (int i = 0; i < line_count; i++)
                if (lines[i].stopped && lines[i].pass == after) run_line(lines[i]);
            engine->StartEngine();
        }
        engine->StopEngine();
    }
    size_t end = log_len; // what DestroyVoice does is not part of the scene
    for (int round = 0; round < 2; round++) // sources first: nothing may send to a voice that goes
        for (int i = named - 1; i >= 0; i--)
            if (names[i].voice && (round || names[i].source)) names[i].voice->DestroyVoice(), names[i].voice = nullptr, names[i].source = nullptr;
    mastering->DestroyVoice();
    engine->UnregisterForCallbacks(&callback);
    engine->Release();
    CloseHandle(finished);
    CloseHandle(between);
    for (int i = 0; i < allocated; i++) free(memory[i]);
    printf("scene %s\n", scene);
    fwrite(log_text, 1, end, stdout);
    printf("end\n");
    fflush(stdout);
}

int main(int argc, char **argv) {
    CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    log_text = (char *)malloc(LOG_MAX);
    for (int i = 1; i < argc; i++) {
        FILE *file = fopen(argv[i], "rb");
        if (!file) return fprintf(stderr, "cannot read %s\n", argv[i]), 2;
        static char text[1 << 20];
        size_t len = fread(text, 1, sizeof text - 1, file);
        text[len] = 0;
        fclose(file);
        // A file may hold several scenes, each from its "scene" line on.
        char *start = strstr(text, "scene ");
        while (start) {
            char *next = strstr(start + 1, "\nscene ");
            if (next) *next++ = 0;
            play(start);
            start = next;
        }
    }
    return 0;
}
