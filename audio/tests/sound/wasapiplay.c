/* Plays noise through WASAPI. The harness (xtask/src/sound/wasapi.rs) makes
   the same noise and looks for it in the recording. Runs in OpOS only.

     wasapiplay exact      16-bit samples on events, 3 s, then the mix
                           format polled, 2 s
     wasapiplay loopback   2 s, read back from a loopback client
     wasapiplay shared3    IAudioClient3's smallest period, 2 s
     wasapiplay halfrate   1 s of samples at half their rate
     wasapiplay volumes    2 s through every volume there is
     wasapiplay minute     a loop that renders for a minute

   Prints a line "wasapiplay: ..." for every fact a check needs and
   "wasapiplay: done" at the end; what fails is printed with its result
   and ends the program with 1. */
// opos only: it is heard
// libs: ole32
#include "../../../win/tests/c/helpers/wasapi.h"

#define RATE 48000
#define PERIOD 480

static void fail(const char *what, HRESULT h)
{
    printf("wasapiplay: FAILED %s: %s\n", what, hr(h));
    ExitProcess(1);
}

#define MUST(what, call)                                                     \
    do {                                                                     \
        HRESULT h_ = (call);                                                 \
        if (h_ != S_OK)                                                      \
            fail(what, h_);                                                  \
    } while (0)

/* The noise of the exact tests (opos_audio::noise), some low bits cleared. */
static short *noise(unsigned long long seed, int frames, short mask)
{
    short *s = malloc((size_t)frames * 4);
    unsigned long long x = seed;
    if (s == NULL)
        fail("malloc", E_OUTOFMEMORY);
    for (int i = 0; i < 2 * frames; i++) {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        s[i] = (short)((x * 0x2545F4914F6CDD1Dull) >> 48) & mask;
    }
    return s;
}

static double now_ms(void)
{
    LARGE_INTEGER t, f;
    QueryPerformanceCounter(&t);
    QueryPerformanceFrequency(&f);
    return (double)t.QuadPart * 1000.0 / (double)f.QuadPart;
}

/* The stand-ins for a sound card keep time and are heard by nobody. */
static void need_a_card(void)
{
    static const PROPERTYKEY interface_name = {{0x026e516e, 0xb814, 0x414b, {0x83, 0xcd, 0x85, 0x6d, 0x6f, 0xef, 0x48, 0x22}}, 2};
    IPropertyStore *store;
    PROPVARIANT v;
    MUST("OpenPropertyStore", IMMDevice_OpenPropertyStore(was_dev, STGM_READ, &store));
    memset(&v, 0, sizeof v);
    MUST("GetValue", IPropertyStore_GetValue(store, &interface_name, &v));
    printf("wasapiplay: on \"%ls\"\n", v.vt == VT_LPWSTR ? v.pwszVal : L"?");
    if (v.vt == VT_LPWSTR && wcsstr(v.pwszVal, L"No sound card") != NULL) {
        printf("OPOS-WAITS: the kernel's audio, its driver and the mixer (pieces 4 to 6)\n");
        ExitProcess(0);
    }
    CoTaskMemFree(v.pwszVal);
    IPropertyStore_Release(store);
}

typedef struct {
    IAudioClient *client;
    IAudioRenderClient *render;
    IAudioClock *clock;
    HANDLE event; /* NULL: polled */
    UINT32 size;
    int is_float;
} Player;

static void services(Player *p)
{
    MUST("GetBufferSize", IAudioClient_GetBufferSize(p->client, &p->size));
    MUST("GetService(render)", IAudioClient_GetService(p->client, &ID_IAudioRenderClient, (void **)&p->render));
    MUST("GetService(clock)", IAudioClient_GetService(p->client, &ID_IAudioClock, (void **)&p->clock));
    if (p->event != NULL)
        MUST("SetEventHandle", IAudioClient_SetEventHandle(p->client, p->event));
}

static Player player(int is_float, int events)
{
    Player p;
    WAVEFORMATEX w = is_float ? was_format(3, 2, RATE, 32) : was_format(1, 2, RATE, 16);
    p.client = was_client();
    if (p.client == NULL)
        fail("Activate", E_FAIL);
    p.is_float = is_float;
    p.event = events ? CreateEventW(NULL, FALSE, FALSE, NULL) : NULL;
    MUST("Initialize", was_init(p.client, events ? AUDCLNT_STREAMFLAGS_EVENTCALLBACK : 0, events ? 0 : 1000000, 0, &w));
    services(&p);
    return p;
}

static void close_player(Player *p)
{
    IAudioClock_Release(p->clock);
    IAudioRenderClient_Release(p->render);
    IAudioClient_Release(p->client);
    if (p->event != NULL)
        CloseHandle(p->event);
}

static UINT64 heard(Player *p)
{
    UINT64 at, frequency;
    MUST("GetPosition", IAudioClock_GetPosition(p->clock, &at, NULL));
    MUST("GetFrequency", IAudioClock_GetFrequency(p->clock, &frequency));
    return at * RATE / frequency;
}

/* As much of `s` as fits; the frames written so far. */
static int fill(Player *p, const short *s, int written, int frames)
{
    UINT32 padding;
    BYTE *to;
    MUST("GetCurrentPadding", IAudioClient_GetCurrentPadding(p->client, &padding));
    int n = (int)(p->size - padding);
    if (n > frames - written)
        n = frames - written;
    if (n <= 0)
        return written;
    MUST("GetBuffer", IAudioRenderClient_GetBuffer(p->render, (UINT32)n, &to));
    s += 2 * written;
    if (p->is_float)
        for (int i = 0; i < 2 * n; i++)
            ((float *)to)[i] = (float)s[i] / 32768.0f;
    else
        memcpy(to, s, (size_t)n * 4);
    MUST("ReleaseBuffer", IAudioRenderClient_ReleaseBuffer(p->render, (UINT32)n, 0));
    return written + n;
}

static int by_size(const void *a, const void *b)
{
    float x = *(const float *)a, y = *(const float *)b;
    return x < y ? -1 : x > y;
}

/* How long each period written waits to be heard. */
static float waits[8192];
static int measured;

/* Plays all of `s` and returns when it was heard; `each` runs after every
   wait. */
static void play(Player *p, const short *s, int frames, void (*each)(void))
{
    int written = fill(p, s, 0, frames);
    double start = now_ms(), limit = frames * 1000.0 / RATE + 30000;
    measured = 0;
    MUST("Start", IAudioClient_Start(p->client));
    while (heard(p) < (UINT64)frames) {
        if (now_ms() - start > limit) {
            printf("wasapiplay: %d of %d frames written, %d heard\n", written, frames, (int)heard(p));
            fail("the sound's end", E_FAIL);
        }
        if (p->event == NULL)
            Sleep(20);
        else if (WaitForSingleObject(p->event, 5000) != WAIT_OBJECT_0)
            fail("the event", E_FAIL);
        int before = written;
        written = fill(p, s, written, frames);
        if (written > before && measured < (int)(sizeof waits / sizeof *waits))
            waits[measured++] = (float)(written - (int)heard(p)) * 1000.0f / RATE;
        if (each != NULL)
            each();
    }
    MUST("Stop", IAudioClient_Stop(p->client));
    printf("wasapiplay: played frames=%d in %.0f ms\n", frames, now_ms() - start);
}

static void exact(void)
{
    Player p = player(0, 1);
    play(&p, noise(11, 3 * RATE, -1), 3 * RATE, NULL);
    close_player(&p);
    Sleep(300);
    p = player(1, 0);
    play(&p, noise(12, 2 * RATE, -1), 2 * RATE, NULL);
    close_player(&p);
}

/* ---------------------------------------------------------- loopback ---- */

static IAudioCaptureClient *capture;
static float *caught;
static int caught_frames, caught_room;

static void catch_all(void)
{
    UINT32 n;
    for (;;) {
        BYTE *from;
        DWORD flags;
        MUST("GetNextPacketSize", IAudioCaptureClient_GetNextPacketSize(capture, &n));
        if (n == 0)
            return;
        MUST("capture GetBuffer", IAudioCaptureClient_GetBuffer(capture, &from, &n, &flags, NULL, NULL));
        if (caught_frames + (int)n > caught_room)
            fail("room for what is caught", E_OUTOFMEMORY);
        if (flags & AUDCLNT_BUFFERFLAGS_SILENT)
            memset(caught + 2 * caught_frames, 0, n * 8);
        else
            memcpy(caught + 2 * caught_frames, from, n * 8);
        caught_frames += (int)n;
        MUST("capture ReleaseBuffer", IAudioCaptureClient_ReleaseBuffer(capture, n));
    }
}

static void loopback(void)
{
    const int frames = 2 * RATE;
    const short *s = noise(13, frames, -1);
    IAudioClient *listener = was_client();
    WAVEFORMATEX *mix;
    caught_room = 20 * RATE;
    caught = calloc((size_t)caught_room, 8);
    if (listener == NULL || caught == NULL)
        fail("the listener", E_FAIL);
    MUST("GetMixFormat", IAudioClient_GetMixFormat(listener, &mix));
    MUST("Initialize(loopback)", was_init(listener, AUDCLNT_STREAMFLAGS_LOOPBACK, 5000000, 0, mix));
    MUST("GetService(capture)", IAudioClient_GetService(listener, &ID_IAudioCaptureClient, (void **)&capture));
    MUST("Start(loopback)", IAudioClient_Start(listener));
    Player p = player(0, 1);
    play(&p, s, frames, catch_all);
    for (int i = 0; i < 20; i++) {
        Sleep(10);
        catch_all();
    }
    MUST("Stop(loopback)", IAudioClient_Stop(listener));
    int at = 0, same = 0;
    while (at < caught_frames && caught[2 * at] == 0 && caught[2 * at + 1] == 0)
        at++;
    while (same < frames && at + same < caught_frames && caught[2 * (at + same)] == (float)s[2 * same] / 32768.0f &&
           caught[2 * (at + same) + 1] == (float)s[2 * same + 1] / 32768.0f)
        same++;
    int after = 0;
    for (int i = at + same; i < caught_frames; i++)
        after += caught[2 * i] != 0 || caught[2 * i + 1] != 0;
    printf("wasapiplay: loopback frames=%d caught=%d silent_before=%d exact=%d sounding_after=%d\n", frames, caught_frames, at, same, after);
    IAudioCaptureClient_Release(capture);
    IAudioClient_Release(listener);
    close_player(&p);
}

/* ------------------------------------------------------------- others ---- */

static void shared3(void)
{
    Player p;
    IAudioClient3 *c3;
    WAVEFORMATEX *mix, *now;
    UINT32 usual, step, least, most, period;
    p.client = was_client();
    p.is_float = 1;
    p.event = CreateEventW(NULL, FALSE, FALSE, NULL);
    MUST("QueryInterface(IAudioClient3)", IAudioClient_QueryInterface(p.client, &ID_IAudioClient3, (void **)&c3));
    MUST("GetMixFormat", IAudioClient_GetMixFormat(p.client, &mix));
    MUST("GetSharedModeEnginePeriod", IAudioClient3_GetSharedModeEnginePeriod(c3, mix, &usual, &step, &least, &most));
    MUST("InitializeSharedAudioStream", IAudioClient3_InitializeSharedAudioStream(c3, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, least, mix, NULL));
    MUST("GetCurrentSharedModeEnginePeriod", IAudioClient3_GetCurrentSharedModeEnginePeriod(c3, &now, &period));
    printf("wasapiplay: periods usual=%u step=%u least=%u most=%u now=%u\n", usual, step, least, most, period);
    services(&p);
    play(&p, noise(15, 2 * RATE, -1), 2 * RATE, NULL);
    IAudioClient3_Release(c3);
    close_player(&p);
}

/* The first SetSampleRate counts from the first frame on. Silence follows
   the noise, as its last frames wait in the resampler until more comes. */
static void halfrate(void)
{
    const int frames = RATE + PERIOD;
    short *s = realloc(noise(17, RATE, -1), (size_t)frames * 4);
    WAVEFORMATEX w = was_format(1, 2, RATE, 16);
    IAudioClockAdjustment *rate;
    Player p;
    if (s == NULL)
        fail("realloc", E_OUTOFMEMORY);
    memset(s + 2 * RATE, 0, PERIOD * 4);
    p.client = was_client();
    p.is_float = 0;
    p.event = NULL;
    MUST("Initialize", was_init(p.client, AUDCLNT_STREAMFLAGS_RATEADJUST | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 1000000, 0, &w));
    services(&p);
    MUST("GetService(adjustment)", IAudioClient_GetService(p.client, &ID_IAudioClockAdjustment, (void **)&rate));
    MUST("SetSampleRate", IAudioClockAdjustment_SetSampleRate(rate, RATE / 2));
    play(&p, s, frames, NULL);
    IAudioClockAdjustment_Release(rate);
    close_player(&p);
}

/* Every volume there is, each a power of two, and samples whose low bits
   are zero: so the products are exact. Left: 1/4 (stream) * 1/2 (session)
   * 1/4 (the slider at a half); right: 1/2 (channel) and the last two. */
static void volumes(void)
{
    Player p = player(0, 1);
    IAudioStreamVolume *stream;
    IChannelAudioVolume *channel;
    ISimpleAudioVolume *simple;
    IAudioEndpointVolume *endpoint;
    MUST("GetService(stream)", IAudioClient_GetService(p.client, &ID_IAudioStreamVolume, (void **)&stream));
    MUST("GetService(channel)", IAudioClient_GetService(p.client, &ID_IChannelAudioVolume, (void **)&channel));
    MUST("GetService(simple)", IAudioClient_GetService(p.client, &ID_ISimpleAudioVolume, (void **)&simple));
    MUST("Activate(endpoint)", IMMDevice_Activate(was_dev, &ID_IAudioEndpointVolume, CLSCTX_ALL, NULL, (void **)&endpoint));
    MUST("stream volume", IAudioStreamVolume_SetChannelVolume(stream, 0, 0.25f));
    MUST("channel volume", IChannelAudioVolume_SetChannelVolume(channel, 1, 0.5f, NULL));
    MUST("session volume", ISimpleAudioVolume_SetMasterVolume(simple, 0.5f, NULL));
    MUST("endpoint volume", IAudioEndpointVolume_SetMasterVolumeLevelScalar(endpoint, 0.5f, NULL));
    play(&p, noise(16, 2 * RATE, ~31), 2 * RATE, NULL);
    MUST("endpoint volume back", IAudioEndpointVolume_SetMasterVolumeLevelScalar(endpoint, 1.0f, NULL));
    IAudioEndpointVolume_Release(endpoint);
    ISimpleAudioVolume_Release(simple);
    IChannelAudioVolume_Release(channel);
    IAudioStreamVolume_Release(stream);
    close_player(&p);
}

static void minute(void)
{
    Player p = player(0, 1);
    play(&p, noise(14, 60 * RATE, -1), 60 * RATE, NULL);
    close_player(&p);
    if (measured > 0) {
        qsort(waits, (size_t)measured, sizeof *waits, by_size);
        printf("OPOS-METRIC audio_latency api=wasapi median_ms=%.2f worst_ms=%.2f periods=%d\n", waits[measured / 2], waits[measured - 1], measured);
    }
}

int main(int argc, char **argv)
{
    static const struct {
        const char *name;
        void (*run)(void);
    } modes[] = {{"exact", exact}, {"loopback", loopback}, {"shared3", shared3}, {"halfrate", halfrate}, {"volumes", volumes}, {"minute", minute}};
    setvbuf(stdout, NULL, _IONBF, 0);
    MUST("CoInitializeEx", CoInitializeEx(NULL, COINIT_MULTITHREADED));
    if (!was_open())
        fail("the default device", E_FAIL);
    need_a_card();
    for (int i = 0; i < (int)(sizeof modes / sizeof *modes); i++)
        if (argc == 2 && strcmp(argv[1], modes[i].name) == 0) {
            modes[i].run();
            printf("wasapiplay: done\n");
            return 0;
        }
    printf("wasapiplay: FAILED no such mode\n");
    return 1;
}
