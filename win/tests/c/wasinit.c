/* IAudioClient::Initialize: what every method says before it, its flags,
   durations and periods and the buffer sizes that follow, which error comes
   first when two things are wrong, trying again after a failure, a second
   call, and Start, Stop and Reset in every order. Compared with Windows
   where the engine mixes 48 kHz stereo floats every 10 ms. The smallest
   buffer is the engine's own, so it is only compared with the period. Not
   compared: a client after its second Initialize (Windows breaks it). */
// libs: ole32
#include "helpers/wasapi.h"

#define SHOW(call)                       \
    do {                                 \
        HRESULT h_ = (call);             \
        printf("  %s: %s\n", #call, hr(h_)); \
    } while (0)

static WAVEFORMATEX *mix;

/* Initializes a client of its own; the buffer in frames, 0 if it failed. */
static UINT32 size_of(DWORD flags, REFERENCE_TIME duration, REFERENCE_TIME period, const WAVEFORMATEX *w, HRESULT *result)
{
    UINT32 frames = 0;
    IAudioClient *c = was_client();
    *result = was_init(c, flags, duration, period, w);
    IAudioClient_GetBufferSize(c, &frames);
    IAudioClient_Release(c);
    return frames;
}

static void init(const char *what, DWORD flags, REFERENCE_TIME duration, REFERENCE_TIME period, const WAVEFORMATEX *w)
{
    HRESULT h;
    UINT32 frames = size_of(flags, duration, period, w, &h);
    printf("  %s: %s", what, hr(h));
    if (h == S_OK)
        printf(", %u frames", frames);
    printf("\n");
}

static void orders(IAudioClient *c)
{
    SHOW(IAudioClient_Stop(c));
    SHOW(IAudioClient_Reset(c));
    SHOW(IAudioClient_Start(c));
    SHOW(IAudioClient_Start(c));
    SHOW(IAudioClient_Reset(c));
    SHOW(IAudioClient_Stop(c));
    SHOW(IAudioClient_Stop(c));
    SHOW(IAudioClient_Reset(c));
    SHOW(IAudioClient_Reset(c));
    SHOW(IAudioClient_Start(c));
    SHOW(IAudioClient_Stop(c));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;
    IAudioClient *c = was_client();
    REFERENCE_TIME period = 0, least = 0, latency = 77;
    IAudioClient_GetMixFormat(c, &mix);
    IAudioClient_GetDevicePeriod(c, &period, &least);
    if (mix->nSamplesPerSec != 48000 || mix->nChannels != 2 || mix->wBitsPerSample != 32 || period != 100000) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the engine does not mix 48 kHz stereo floats every 10 ms here\n");
        return 0;
    }

    printf("-- before Initialize\n");
    UINT32 n = 77;
    HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL);
    printf("  shortest period not above the usual one: %d\n", least > 0 && least <= period);
    SHOW(IAudioClient_GetDevicePeriod(c, NULL, NULL));
    SHOW(IAudioClient_GetDevicePeriod(c, &period, NULL));
    SHOW(IAudioClient_GetDevicePeriod(c, NULL, &least));
    SHOW(IAudioClient_GetBufferSize(c, &n));
    SHOW(IAudioClient_GetBufferSize(c, NULL));
    SHOW(IAudioClient_GetStreamLatency(c, &latency));
    SHOW(IAudioClient_GetStreamLatency(c, NULL));
    SHOW(IAudioClient_GetCurrentPadding(c, &n));
    SHOW(IAudioClient_GetCurrentPadding(c, NULL));
    printf("  untouched: %d\n", n == 77 && latency == 77);
    SHOW(IAudioClient_Start(c));
    SHOW(IAudioClient_Stop(c));
    SHOW(IAudioClient_Reset(c));
    SHOW(IAudioClient_SetEventHandle(c, ev));
    SHOW(IAudioClient_SetEventHandle(c, NULL));

    printf("-- failing, then again\n");
    WAVEFORMATEX cd = was_format(1, 2, 44100, 16), bad = was_format(1, 2, 48000, 16);
    bad.nBlockAlign = 3;
    SHOW(was_init(c, 0, 1000000, 0, NULL));
    SHOW(was_init(c, 0, 1000000, 0, &cd));
    SHOW(was_init(c, 0, 1000000, 0, &bad));
    SHOW(was_init(c, 0, -1, 0, mix));
    SHOW(was_init(c, 1, 1000000, 0, mix));
    SHOW(IAudioClient_Start(c));
    SHOW(was_init(c, 0, 1000000, 0, mix));
    SHOW(IAudioClient_GetBufferSize(c, &n));
    printf("  %u frames\n", n);
    SHOW(IAudioClient_GetCurrentPadding(c, &n));
    printf("  padding %u\n", n);
    SHOW(IAudioClient_GetStreamLatency(c, &latency));
    printf("  latency below a second: %d\n", latency >= 0 && latency < 10000000);
    SHOW(IAudioClient_GetBufferSize(c, NULL));
    SHOW(IAudioClient_GetStreamLatency(c, NULL));
    SHOW(IAudioClient_GetCurrentPadding(c, NULL));
    SHOW(IAudioClient_SetEventHandle(c, ev));
    printf("-- orders\n");
    orders(c);
    IAudioClient_Release(c);

    printf("-- a second Initialize\n");
    c = was_client();
    SHOW(was_init(c, 0, 1000000, 0, mix));
    SHOW(was_init(c, 0, 1000000, 0, mix));
    SHOW(was_init(c, 0, 1000000, 0, NULL));
    IAudioClient_Release(c);

    printf("-- flags\n");
    init("LOOPBACK", AUDCLNT_STREAMFLAGS_LOOPBACK, 1000000, 0, mix);
    init("EVENTCALLBACK", AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 1000000, 0, mix);
    init("LOOPBACK, EVENTCALLBACK", AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 1000000, 0, mix);
    init("RATEADJUST", AUDCLNT_STREAMFLAGS_RATEADJUST, 1000000, 0, mix);
    init("AUTOCONVERTPCM", AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 1000000, 0, mix);
    init("AUTOCONVERTPCM, SRC_DEFAULT_QUALITY", AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 1000000, 0, mix);
    init("SRC_DEFAULT_QUALITY alone", AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 1000000, 0, mix);
    init("44.1 kHz AUTOCONVERTPCM, SRC_DEFAULT_QUALITY", AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 1000000, 0, &cd);
    init("44.1 kHz AUTOCONVERTPCM, RATEADJUST", AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_RATEADJUST, 1000000, 0, &cd);
    init("44.1 kHz AUTOCONVERTPCM, LOOPBACK", AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_LOOPBACK, 1000000, 0, &cd);
    init("44.1 kHz LOOPBACK", AUDCLNT_STREAMFLAGS_LOOPBACK, 1000000, 0, &cd);
    init("EXPIREWHENUNOWNED", AUDCLNT_SESSIONFLAGS_EXPIREWHENUNOWNED, 1000000, 0, mix);
    init("bit 0", 1, 1000000, 0, mix);

    printf("-- two things wrong\n");
    init("no format, bad flag", 1, 0, 0, NULL);
    init("no format, negative duration", 0, -1, 0, NULL);
    init("bad flag, negative duration", 1, -1, 0, mix);
    init("bad flag, 44.1 kHz", 1, 0, 0, &cd);
    init("bad flag, bad block", 1, 0, 0, &bad);
    init("negative duration, 44.1 kHz", 0, -1, 0, &cd);

    printf("-- durations\n");
    static const REFERENCE_TIME durations[] = {300000, 333333, 500000, 1000000, 1000001, 1234567, 5000000, 10000000, 20000000};
    static const DWORD ways[] = {0, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK};
    HRESULT h, h2, h3;
    for (int i = 0; i < 9; i++) {
        UINT32 polled = size_of(ways[0], durations[i], 0, mix, &h);
        UINT32 waited = size_of(ways[1], durations[i], 0, mix, &h2);
        UINT32 looped = size_of(ways[2], durations[i], 0, mix, &h3);
        printf("  %lld: %s %u, with events %s %u, loopback %s %u\n", durations[i], hr(h), polled, hr(h2), waited, hr(h3), looped);
    }
    static const REFERENCE_TIME short_ones[] = {0, 1, 10000, 100000, 200000};
    UINT32 smallest = size_of(0, 0, 0, mix, &h);
    printf("  0: %s, from two periods to three: %d\n", hr(h), smallest >= 960 && smallest <= 1440);
    for (int i = 0; i < 5; i++) {
        for (int k = 0; k < 3; k++) {
            n = size_of(ways[k], short_ones[i], 0, mix, &h);
            if (h != S_OK || n != smallest)
                printf("  %lld, way %d: %s, %u and not %u\n", short_ones[i], k, hr(h), n, smallest);
        }
    }

    printf("-- periods are not looked at\n");
    static const REFERENCE_TIME periods[] = {1, 50000, 100000, 1000000, -1};
    for (int i = 0; i < 5; i++) {
        n = size_of(0, 1000000, periods[i], mix, &h);
        UINT32 waited = size_of(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 1000000, periods[i], mix, &h2);
        printf("  %lld: %s %u, with events %s %u\n", periods[i], hr(h), n, hr(h2), waited);
    }

    printf("-- converted rates, 123.4567 ms\n");
    static const DWORD rates[] = {8000, 11025, 16000, 22050, 32000, 44100, 88200, 96000, 192000};
    for (int i = 0; i < 9; i++) {
        WAVEFORMATEX w = was_format(1, 1, rates[i], 16);
        n = size_of(AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 1234567, 0, &w, &h);
        UINT32 least_frames = size_of(AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 0, 0, &w, &h2);
        printf("  %lu Hz: %s %u, for 0: %s, from two periods to three: %d\n", rates[i], hr(h), n, hr(h2),
               least_frames >= rates[i] / 50 && least_frames <= rates[i] * 3 / 100);
    }
    CoTaskMemFree(mix);
    return 0;
}
