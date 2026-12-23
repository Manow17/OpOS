/* IAudioClock, IAudioClock2 and IAudioClockAdjustment: the frequency of
   several formats, positions before Start, while it runs, at the end of
   what was written, after Stop, Start and Reset, their times, wrong
   pointers, the sample rates an adjustable stream takes, and how fast the
   clock of one goes that plays at half its rate. Compared with
   Windows on silent streams. Positions while running are compared with the
   times given with them and with what was written, not printed. */
// libs: ole32
#include "helpers/wasapi.h"

#define SHOW(call)                       \
    do {                                 \
        HRESULT h_ = (call);             \
        printf("  %s: %s\n", #call, hr(h_)); \
    } while (0)

/* The performance counter in units of 100 ns, as the clocks give it. */
static UINT64 now(void)
{
    LARGE_INTEGER t, f;
    QueryPerformanceCounter(&t);
    QueryPerformanceFrequency(&f);
    return (UINT64)(t.QuadPart / f.QuadPart) * 10000000 + (UINT64)(t.QuadPart % f.QuadPart) * 10000000 / f.QuadPart;
}

static int near_now(UINT64 t)
{
    UINT64 n = now();
    return (n > t ? n - t : t - n) < 10000000;
}

static void frequency(const char *what, const WAVEFORMATEX *w)
{
    IAudioClient *c = was_client();
    IAudioClock *k = NULL;
    UINT64 f = 0;
    DWORD kind = 77;
    HRESULT h = was_init(c, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 1000000, 0, w);
    HRESULT g = IAudioClient_GetService(c, &ID_IAudioClock, (void **)&k);
    printf("  %s: %s, %s", what, hr(h), hr(g));
    if (k != NULL) {
        h = IAudioClock_GetFrequency(k, &f);
        g = IAudioClock_GetCharacteristics(k, &kind);
        printf(", %s %llu a second, %s %lu", hr(h), f, hr(g), kind);
        IAudioClock_Release(k);
    }
    printf("\n");
    IAudioClient_Release(c);
}

static IAudioClient *c;
static IAudioClock *k;
static IAudioClock2 *k2;
static IAudioRenderClient *r;
static UINT32 size;
static UINT64 per_frame = 1;

/* The position in frames. */
static UINT64 frames(void)
{
    UINT64 p = 0;
    HRESULT h = IAudioClock_GetPosition(k, &p, NULL);
    if (h != S_OK)
        printf("  GetPosition: %s\n", hr(h));
    return p / per_frame;
}

static UINT32 padding(void)
{
    UINT32 n = 0;
    IAudioClient_GetCurrentPadding(c, &n);
    return n;
}

static void fill(UINT32 n)
{
    BYTE *p = NULL;
    HRESULT h = IAudioRenderClient_GetBuffer(r, n, &p);
    HRESULT g = IAudioRenderClient_ReleaseBuffer(r, n, AUDCLNT_BUFFERFLAGS_SILENT);
    printf("  %u frames written: %s, %s\n", n, hr(h), hr(g));
}

/* Half a second of samples at half their rate: a second. */
static void half_rate(void)
{
    WAVEFORMATEX w = was_format(1, 2, 48000, 16);
    IAudioClockAdjustment *a = NULL;
    c = was_client();
    per_frame = w.nBlockAlign;
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_RATEADJUST | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 10000000, 0, &w));
    SHOW(IAudioClient_GetService(c, &ID_IAudioClockAdjustment, (void **)&a));
    SHOW(IAudioClient_GetService(c, &ID_IAudioClock, (void **)&k));
    SHOW(IAudioClient_GetService(c, &ID_IAudioRenderClient, (void **)&r));
    SHOW(IAudioClockAdjustment_SetSampleRate(a, 24000));
    fill(24000);
    printf("  position %llu, padding %u\n", frames(), padding());
    SHOW(IAudioClient_Start(c));
    ULONGLONG t0 = GetTickCount64();
    UINT64 p = 0, t = 0, first = 0, first_t = 0;
    int back = 0;
    while (p < 14400 && GetTickCount64() - t0 < 10000) {
        UINT64 last = p;
        Sleep(5);
        IAudioClock_GetPosition(k, &p, &t);
        p /= per_frame;
        back |= p < last;
        if (first == 0 && p >= 2400) {
            first = p;
            first_t = t;
        }
    }
    UINT64 ms = (t - first_t) / 10000;
    printf("  went back: %d, 24 kHz, within a fifth: %d\n", back, ms != 0 && (p - first) / ms >= 19 && (p - first) / ms <= 28);
    while ((p = frames()) < 24000 && GetTickCount64() - t0 < 10000)
        Sleep(5);
    printf("  at the end %llu, padding %u\n", p, padding());
    SHOW(IAudioClient_Stop(c));
    IAudioRenderClient_Release(r);
    IAudioClock_Release(k);
    IAudioClockAdjustment_Release(a);
    IAudioClient_Release(c);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;

    printf("-- frequencies\n");
    WAVEFORMATEX w = was_format(3, 2, 48000, 32);
    frequency("float, stereo, 48 kHz", &w);
    w = was_format(1, 2, 48000, 16);
    frequency("16 bits, stereo, 48 kHz", &w);
    w = was_format(1, 1, 44100, 16);
    frequency("16 bits, mono, 44.1 kHz", &w);
    w = was_format(1, 1, 8000, 8);
    frequency("8 bits, mono, 8 kHz", &w);
    w = was_format(1, 2, 96000, 24);
    frequency("24 bits, stereo, 96 kHz", &w);

    printf("-- stopped\n");
    w = was_format(3, 2, 48000, 32);
    per_frame = w.nBlockAlign;
    c = was_client();
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 5000000, 0, &w));
    SHOW(IAudioClient_GetService(c, &ID_IAudioClock, (void **)&k));
    SHOW(IAudioClock_QueryInterface(k, &ID_IAudioClock2, (void **)&k2));
    SHOW(IAudioClient_GetService(c, &ID_IAudioRenderClient, (void **)&r));
    IAudioClient_GetBufferSize(c, &size);
    UINT64 p = 77, t = 77, d = 77, dt = 77;
    SHOW(IAudioClock_GetFrequency(k, NULL));
    SHOW(IAudioClock_GetCharacteristics(k, NULL));
    SHOW(IAudioClock_GetPosition(k, NULL, NULL));
    SHOW(IAudioClock_GetPosition(k, NULL, &t));
    SHOW(IAudioClock2_GetDevicePosition(k2, NULL, NULL));
    SHOW(IAudioClock2_GetDevicePosition(k2, NULL, &dt));
    SHOW(IAudioClock_GetPosition(k, &p, NULL));
    printf("  position %llu\n", p);
    SHOW(IAudioClock_GetPosition(k, &p, &t));
    printf("  position %llu, time is now: %d\n", p, near_now(t));
    SHOW(IAudioClock2_GetDevicePosition(k2, &d, &dt));
    printf("  device position %llu\n", d);
    fill(size);
    printf("  position %llu\n", frames());

    printf("-- running\n");
    SHOW(IAudioClient_Start(c));
    ULONGLONG t0 = GetTickCount64();
    UINT64 last = 0, last_t = 0, first = 0, first_t = 0;
    int back = 0, beyond = 0, times = 0;
    while (last < 9600 && GetTickCount64() - t0 < 10000) {
        Sleep(5);
        IAudioClock_GetPosition(k, &p, &t);
        p /= per_frame;
        back |= p < last || t < last_t;
        beyond |= p > size - padding();
        times |= !near_now(t);
        if (first == 0 && p != 0) {
            first = p;
            first_t = t;
        }
        last = p;
        last_t = t;
    }
    /* Frames against time, both from the clock: 48 a millisecond. */
    UINT64 ms = (last_t - first_t) / 10000;
    printf("  got there: %d, went back: %d, ahead of the engine: %d, times off: %d\n", last >= 9600, back, beyond, times);
    printf("  48 kHz, within a fifth: %d\n", ms != 0 && (last - first) / ms >= 38 && (last - first) / ms <= 58);
    SHOW(IAudioClock2_GetDevicePosition(k2, &d, &dt));
    Sleep(100);
    UINT64 d2 = 0;
    SHOW(IAudioClock2_GetDevicePosition(k2, &d2, &dt));
    printf("  device position grows: %d, time is now: %d\n", d2 > d, near_now(dt));

    printf("-- stopped midway\n");
    SHOW(IAudioClient_Stop(c));
    UINT64 stopped = frames();
    UINT32 left = padding();
    Sleep(50);
    printf("  position and padding make what was written: %d\n", stopped + left == size);
    printf("  stands still: %d\n", frames() == stopped && padding() == left);
    SHOW(IAudioClient_Start(c));
    printf("  goes on from there: %d\n", frames() >= stopped);

    printf("-- to the end\n");
    t0 = GetTickCount64();
    while ((p = frames()) < size && GetTickCount64() - t0 < 10000)
        Sleep(5);
    printf("  position %llu, padding %u\n", p, padding());
    Sleep(50);
    printf("  50 ms later %llu\n", frames());
    fill(480);
    t0 = GetTickCount64();
    while ((p = frames()) < size + 480 && GetTickCount64() - t0 < 10000)
        Sleep(5);
    printf("  position %llu\n", p);

    printf("-- Reset\n");
    SHOW(IAudioClient_Stop(c));
    printf("  position %llu\n", frames());
    SHOW(IAudioClient_Reset(c));
    printf("  position %llu\n", frames());
    fill(480);
    printf("  position %llu\n", frames());
    IAudioClock2_Release(k2);
    IAudioClock_Release(k);
    IAudioRenderClient_Release(r);
    IAudioClient_Release(c);

    printf("-- adjusting the rate\n");
    IAudioClockAdjustment *a = (IAudioClockAdjustment *)&a;
    w = was_format(1, 2, 48000, 16);
    c = was_client();
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 1000000, 0, &w));
    SHOW(IAudioClient_GetService(c, &ID_IAudioClockAdjustment, (void **)&a));
    printf("  NULL: %d\n", a == NULL);
    IAudioClient_Release(c);
    static const DWORD rates[] = {48000, 44100};
    for (int i = 0; i < 2; i++) {
        w = was_format(1, 2, rates[i], 16);
        c = was_client();
        SHOW(was_init(c, AUDCLNT_STREAMFLAGS_RATEADJUST | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 1000000, 0, &w));
        SHOW(IAudioClient_GetService(c, &ID_IAudioClockAdjustment, (void **)&a));
        SHOW(IAudioClient_GetService(c, &ID_IAudioClock, (void **)&k));
        const float rate = (float)rates[i];
        const float asked[] = {rate, rate + 0.5f, rate / 2, rate / 2 - 1, rate * 2, rate * 2 + 1, 0, -1, 1e9f};
        for (int j = 0; j < 9; j++) {
            HRESULT h = IAudioClockAdjustment_SetSampleRate(a, asked[j]);
            HRESULT g = IAudioClock_GetFrequency(k, &p);
            IAudioClient_GetBufferSize(c, &size);
            printf("  SetSampleRate(%.1f): %s, frequency %s %llu, %u frames\n", asked[j], hr(h), hr(g), p, size);
        }
        SHOW(IAudioClient_Start(c));
        SHOW(IAudioClockAdjustment_SetSampleRate(a, rate));
        SHOW(IAudioClient_Stop(c));
        IAudioClockAdjustment_Release(a);
        IAudioClock_Release(k);
        IAudioClient_Release(c);
    }
    printf("-- half the rate\n");
    half_rate();
    return 0;
}
