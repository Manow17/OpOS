/* Listen: plays WAV files on the default sound output through WASAPI,
   written the way an ordinary Windows console program is written.

     listen [-l seconds] file.wav ...

   The files play one after the other; with -l each is repeated without a
   gap for so many seconds. It takes 16-bit PCM, mono or stereo, at any
   rate.

   A file is read whole before it plays, so the disk cannot hold the sound
   up. The stream is in shared mode and driven by events: Windows sets one
   each time it has taken some sound, and a thread of the multimedia class
   "Pro Audio" fills the room that made. Samples in a format the sound
   engine takes go to it as they are; others it converts itself
   (AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM).

   What it does goes to standard output ("listen: ..."), what it cannot
   play and why to standard error. Its exit code is 0, or 1 if a file could
   not be played. */
// libs: ole32 avrt
#define COBJMACROS
#include <windows.h>
#include <mmreg.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <avrt.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
#define AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM 0x80000000
#endif
#ifndef AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
#define AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY 0x08000000
#endif

/* In units of 100 ns. */
#define MILLISECOND 10000
#define BUFFER_TIME (200 * MILLISECOND)
/* An event that is this late (ms) will not come. */
#define PATIENCE 5000
#define LONGEST_LOOP 86400

/* The headers only declare these for C. */
static const GUID ENUMERATOR_CLASS = {0xBCDE0395, 0xE52F, 0x467C, {0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E}};
static const GUID ENUMERATOR = {0xA95664D2, 0x9614, 0x4F35, {0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6}};
static const GUID AUDIO_CLIENT = {0x1CB9AD4C, 0xDBFA, 0x4C32, {0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2}};
static const GUID RENDER_CLIENT = {0xF294ACFC, 0x3146, 0x4483, {0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2}};
/* What follows the format's tag in the GUID of an extensible format. */
static const BYTE SUBFORMAT_TAIL[12] = {0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71};

typedef struct {
    BYTE *file;
    WAVEFORMATEX format;
    const BYTE *samples; /* inside `file` */
    UINT32 frames;
} Sound;

typedef struct {
    const Sound *sound;
    UINT64 total, written; /* frames */
    IAudioClient *client;
    IAudioRenderClient *render;
    HANDLE event;
    UINT32 size; /* of the buffer, in frames */
    unsigned dry;
    HRESULT result;
} Stream;

static void say(const char *fmt, ...)
{
    va_list a;
    va_start(a, fmt);
    printf("listen: ");
    vprintf(fmt, a);
    printf("\n");
    va_end(a);
    fflush(stdout);
}

/* Says why file `name` is not played. Always 0. */
static int refuse(const char *name, const char *fmt, ...)
{
    va_list a;
    va_start(a, fmt);
    fprintf(stderr, "listen: %s: ", name);
    vfprintf(stderr, fmt, a);
    fprintf(stderr, "\n");
    va_end(a);
    return 0;
}

/* ----------------------------------------------------------- the file ---- */

/* The whole file in memory, or NULL. */
static BYTE *read_file(const char *name, DWORD *size)
{
    LARGE_INTEGER length;
    BYTE *bytes = NULL;
    HANDLE f = CreateFileA(name, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, FILE_FLAG_SEQUENTIAL_SCAN, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        refuse(name, "cannot be opened (error %lu)", GetLastError());
        return NULL;
    }
    if (!GetFileSizeEx(f, &length)) {
        refuse(name, "cannot be read (error %lu)", GetLastError());
    } else if (length.HighPart != 0 || (bytes = malloc(length.LowPart + (size_t)1)) == NULL) {
        refuse(name, "too large");
    } else if (!ReadFile(f, bytes, length.LowPart, size, NULL)) {
        refuse(name, "cannot be read (error %lu)", GetLastError());
        free(bytes);
        bytes = NULL;
    }
    CloseHandle(f);
    return bytes;
}

/* Finds the format and the samples among the file's chunks, which may come
   in any order. A data chunk that says it is longer than the file (one
   whose writer was stopped, say) is what there is of it. */
static int find_chunks(const char *name, Sound *s, DWORD size, WAVEFORMATEXTENSIBLE *format, DWORD *bytes)
{
    DWORD at = 12, length;
    int formats = 0;
    memset(format, 0, sizeof *format);
    if (size < 12 || memcmp(s->file, "RIFF", 4) != 0 || memcmp(s->file + 8, "WAVE", 4) != 0)
        return refuse(name, "not a WAV file");
    while (size - at >= 8) {
        const BYTE *chunk = s->file + at;
        memcpy(&length, chunk + 4, 4);
        at += 8;
        if (memcmp(chunk, "fmt ", 4) == 0) {
            if (length < sizeof(PCMWAVEFORMAT) || length > size - at)
                return refuse(name, "its format chunk is cut short");
            memcpy(format, chunk + 8, min(length, sizeof *format));
            formats++;
        } else if (memcmp(chunk, "data", 4) == 0 && s->samples == NULL) {
            s->samples = chunk + 8;
            *bytes = min(length, size - at);
        }
        if (length >= size - at)
            break;
        at += length + (length & 1);
    }
    if (formats == 0)
        return refuse(name, "it has no format chunk");
    if (s->samples == NULL)
        return refuse(name, "it has no data chunk");
    return 1;
}

/* Reads a file and checks that it can be played. */
static int load(const char *name, Sound *s)
{
    DWORD size = 0, bytes = 0;
    WAVEFORMATEXTENSIBLE x;
    WAVEFORMATEX *w = &x.Format;
    DWORD tag;
    memset(s, 0, sizeof *s);
    s->file = read_file(name, &size);
    if (s->file == NULL || !find_chunks(name, s, size, &x, &bytes))
        return 0;
    tag = w->wFormatTag;
    if (tag == WAVE_FORMAT_EXTENSIBLE && memcmp((const BYTE *)&x.SubFormat + 4, SUBFORMAT_TAIL, sizeof SUBFORMAT_TAIL) == 0)
        tag = x.SubFormat.Data1;
    if (tag != WAVE_FORMAT_PCM)
        return refuse(name, "its samples are of format %lu, and only PCM (1) can be played", tag);
    if (w->wBitsPerSample != 16)
        return refuse(name, "its samples have %d bits, and only 16 can be played", w->wBitsPerSample);
    if (w->nChannels != 1 && w->nChannels != 2)
        return refuse(name, "it has %d channels, and only 1 or 2 can be played", w->nChannels);
    if (w->nBlockAlign != 2 * w->nChannels || w->nSamplesPerSec == 0)
        return refuse(name, "its format contradicts itself");
    s->frames = bytes / w->nBlockAlign;
    if (s->frames == 0)
        return refuse(name, "it has no samples");
    s->format.wFormatTag = WAVE_FORMAT_PCM;
    s->format.nChannels = w->nChannels;
    s->format.nSamplesPerSec = w->nSamplesPerSec;
    s->format.nAvgBytesPerSec = w->nSamplesPerSec * w->nBlockAlign;
    s->format.nBlockAlign = w->nBlockAlign;
    s->format.wBitsPerSample = 16;
    return 1;
}

/* ---------------------------------------------------------- the stream ---- */

static HRESULT open_client(Stream *s)
{
    IMMDeviceEnumerator *devices = NULL;
    IMMDevice *device = NULL;
    HRESULT h = CoCreateInstance(&ENUMERATOR_CLASS, NULL, CLSCTX_ALL, &ENUMERATOR, (void **)&devices);
    if (SUCCEEDED(h))
        h = IMMDeviceEnumerator_GetDefaultAudioEndpoint(devices, eRender, eMultimedia, &device);
    if (SUCCEEDED(h))
        h = IMMDevice_Activate(device, &AUDIO_CLIENT, CLSCTX_ALL, NULL, (void **)&s->client);
    if (device != NULL)
        IMMDevice_Release(device);
    if (devices != NULL)
        IMMDeviceEnumerator_Release(devices);
    return h;
}

/* A stream that takes the sound's samples as they are in the file. */
static HRESULT open_stream(Stream *s)
{
    const WAVEFORMATEX *format = &s->sound->format;
    WAVEFORMATEX *closest = NULL;
    DWORD flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_NOPERSIST;
    HRESULT h = open_client(s);
    if (FAILED(h))
        return h;
    if (IAudioClient_IsFormatSupported(s->client, AUDCLNT_SHAREMODE_SHARED, format, &closest) != S_OK)
        flags |= AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    CoTaskMemFree(closest);
    s->event = CreateEventW(NULL, FALSE, FALSE, NULL);
    if (s->event == NULL)
        return HRESULT_FROM_WIN32(GetLastError());
    h = IAudioClient_Initialize(s->client, AUDCLNT_SHAREMODE_SHARED, flags, BUFFER_TIME, 0, format, NULL);
    if (SUCCEEDED(h))
        h = IAudioClient_SetEventHandle(s->client, s->event);
    if (SUCCEEDED(h))
        h = IAudioClient_GetBufferSize(s->client, &s->size);
    if (SUCCEEDED(h))
        h = IAudioClient_GetService(s->client, &RENDER_CLIENT, (void **)&s->render);
    return h;
}

static void close_stream(Stream *s)
{
    if (s->render != NULL)
        IAudioRenderClient_Release(s->render);
    if (s->client != NULL)
        IAudioClient_Release(s->client);
    if (s->event != NULL)
        CloseHandle(s->event);
}

/* Writes as much of the sound as there is room for, from its start again
   where it ends. */
static HRESULT fill(Stream *s)
{
    const Sound *sound = s->sound;
    UINT32 padding, room, block = sound->format.nBlockAlign;
    BYTE *to;
    HRESULT h = IAudioClient_GetCurrentPadding(s->client, &padding);
    if (FAILED(h))
        return h;
    if (padding == 0 && s->written > 0)
        s->dry++;
    room = (UINT32)min(s->size - padding, s->total - s->written);
    if (room == 0)
        return S_OK;
    h = IAudioRenderClient_GetBuffer(s->render, room, &to);
    if (FAILED(h))
        return h;
    for (UINT32 left = room; left > 0;) {
        UINT32 at = (UINT32)(s->written % sound->frames);
        UINT32 n = min(left, sound->frames - at);
        memcpy(to, sound->samples + (size_t)at * block, (size_t)n * block);
        to += (size_t)n * block;
        s->written += n;
        left -= n;
    }
    return IAudioRenderClient_ReleaseBuffer(s->render, room, 0);
}

static HRESULT wait_for_room(Stream *s)
{
    return WaitForSingleObject(s->event, PATIENCE) == WAIT_OBJECT_0 ? S_OK : HRESULT_FROM_WIN32(ERROR_TIMEOUT);
}

/* Waits until all that was written has been heard: until the engine has
   taken it, and then as long as it is on its way to the speakers. */
static HRESULT drain(Stream *s)
{
    REFERENCE_TIME period = 0, latency = 0;
    UINT32 padding = 0;
    HRESULT h;
    do {
        h = wait_for_room(s);
        if (SUCCEEDED(h))
            h = IAudioClient_GetCurrentPadding(s->client, &padding);
        if (FAILED(h))
            return h;
    } while (padding > 0);
    IAudioClient_GetDevicePeriod(s->client, &period, NULL);
    IAudioClient_GetStreamLatency(s->client, &latency);
    Sleep((DWORD)((latency + 2 * period) / MILLISECOND) + 1);
    return S_OK;
}

static DWORD WINAPI render_thread(LPVOID stream)
{
    Stream *s = stream;
    DWORD index = 0;
    HANDLE task;
    HRESULT h = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(h)) {
        s->result = h;
        return 0;
    }
    /* Without it the sound still plays, only less safely. */
    task = AvSetMmThreadCharacteristicsW(L"Pro Audio", &index);
    h = fill(s);
    if (SUCCEEDED(h))
        h = IAudioClient_Start(s->client);
    while (SUCCEEDED(h) && s->written < s->total) {
        h = wait_for_room(s);
        if (SUCCEEDED(h))
            h = fill(s);
    }
    if (SUCCEEDED(h))
        h = drain(s);
    IAudioClient_Stop(s->client);
    if (task != NULL)
        AvRevertMmThreadCharacteristics(task);
    CoUninitialize();
    s->result = h;
    return 0;
}

static HRESULT run_stream(Stream *s)
{
    HANDLE thread = CreateThread(NULL, 0, render_thread, s, 0, NULL);
    if (thread == NULL)
        return HRESULT_FROM_WIN32(GetLastError());
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    return s->result;
}

/* ------------------------------------------------------------ playing ---- */

static int cannot_play(const char *name, HRESULT h)
{
    if (h == HRESULT_FROM_WIN32(ERROR_NOT_FOUND))
        return refuse(name, "there is no sound output");
    if (h == AUDCLNT_E_DEVICE_INVALIDATED)
        return refuse(name, "the sound output went away");
    if (h == AUDCLNT_E_DEVICE_IN_USE)
        return refuse(name, "another program has the sound output to itself");
    if (h == HRESULT_FROM_WIN32(ERROR_TIMEOUT))
        return refuse(name, "the sound output stands still");
    return refuse(name, "cannot be played (error 0x%08lX)", (unsigned long)h);
}

static int play_sound(const char *name, const Sound *sound, DWORD seconds)
{
    const WAVEFORMATEX *w = &sound->format;
    Stream s;
    HRESULT h;
    memset(&s, 0, sizeof s);
    s.sound = sound;
    s.total = seconds != 0 ? (UINT64)seconds * w->nSamplesPerSec : sound->frames;
    say("%s: %lu Hz, %s, 16 bits, %.3f s (%u frames)", name, w->nSamplesPerSec, w->nChannels == 1 ? "mono" : "stereo",
        (double)sound->frames / w->nSamplesPerSec, sound->frames);
    h = open_stream(&s);
    if (SUCCEEDED(h)) {
        if (seconds != 0)
            say("playing for %lu s", seconds);
        else
            say("playing");
        h = run_stream(&s);
    }
    close_stream(&s);
    if (s.dry > 0)
        say("the buffer ran dry %u time%s", s.dry, s.dry == 1 ? "" : "s");
    if (FAILED(h))
        return cannot_play(name, h);
    say("done");
    return 1;
}

static int play_file(const char *name, DWORD seconds)
{
    Sound sound;
    int played = load(name, &sound) && play_sound(name, &sound, seconds);
    free(sound.file);
    return played;
}

static int usage(void)
{
    fprintf(stderr, "usage: listen [-l seconds] file.wav ...\n"
                    "  -l seconds  repeat each file for so long (1 to %d)\n", LONGEST_LOOP);
    return 1;
}

int main(int argc, char **argv)
{
    int first = 1, failed = 0;
    DWORD seconds = 0;
    HRESULT h;
    if (argc > 1 && strcmp(argv[1], "-l") == 0) {
        char *end = "";
        if (argc > 2)
            seconds = strtoul(argv[2], &end, 10);
        if (*end != 0 || seconds < 1 || seconds > LONGEST_LOOP)
            return usage();
        first = 3;
    }
    if (first >= argc)
        return usage();
    h = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (FAILED(h)) {
        fprintf(stderr, "listen: COM cannot be used (error 0x%08lX)\n", (unsigned long)h);
        return 1;
    }
    for (int i = first; i < argc; i++)
        failed |= !play_file(argv[i], seconds);
    CoUninitialize();
    return failed;
}
