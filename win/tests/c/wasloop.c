/* Loopback: a stream that reads what the output plays, while another of
   this program plays silence: the services it has, packets, their sizes,
   positions and times, GetBuffer and ReleaseBuffer in and out of order,
   Stop and Reset, and a buffer nobody reads until it is full. Compared with
   Windows where the engine mixes 48 kHz stereo floats every 10 ms. The
   samples are not looked at (others may be playing), nor IAudioClock2
   (GetDevicePosition faults there on Windows). */
// libs: ole32
#include "helpers/wasapi.h"

#define SHOW(call)                       \
    do {                                 \
        HRESULT h_ = (call);             \
        printf("  %s: %s\n", #call, hr(h_)); \
    } while (0)

static IAudioClient *player;
static IAudioRenderClient *out;
static UINT32 room;

/* Keeps the player's 500 ms of silence full. */
static void feed(void)
{
    UINT32 n = 0;
    BYTE *p;
    IAudioClient_GetCurrentPadding(player, &n);
    if (n < room && IAudioRenderClient_GetBuffer(out, room - n, &p) == S_OK)
        IAudioRenderClient_ReleaseBuffer(out, room - n, AUDCLNT_BUFFERFLAGS_SILENT);
}

/* The next packet's size, waiting for one up to 5 s. */
static UINT32 next(IAudioCaptureClient *in, HANDLE ev)
{
    UINT32 n = 0;
    ULONGLONG t0 = GetTickCount64();
    while (IAudioCaptureClient_GetNextPacketSize(in, &n) == S_OK && n == 0 && GetTickCount64() - t0 < 5000) {
        feed();
        if (ev != NULL)
            WaitForSingleObject(ev, 100);
        else
            Sleep(5);
    }
    return n;
}

static void packets(const char *what, const WAVEFORMATEX *w, DWORD flags)
{
    printf("-- %s\n", what);
    IAudioClient *c = was_client();
    IAudioCaptureClient *in = NULL;
    HANDLE ev = NULL;
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_LOOPBACK | flags, 5000000, 0, w));
    if (flags & AUDCLNT_STREAMFLAGS_EVENTCALLBACK) {
        ev = CreateEventA(NULL, FALSE, FALSE, NULL);
        SHOW(IAudioClient_SetEventHandle(c, ev));
    }
    SHOW(IAudioClient_GetService(c, &ID_IAudioCaptureClient, (void **)&in));
    if (in == NULL)
        return;
    SHOW(IAudioClient_Start(c));
    int count = 0, failed = 0, same = 1, period = 1, gaps = 0, back = 0, odd = 0;
    UINT64 end = 0, last = 0;
    while (count < 30) {
        UINT32 told = next(in, ev), n = 0;
        BYTE *p = NULL;
        DWORD f = 0;
        UINT64 at = 0, t = 0;
        if (told == 0)
            break;
        failed |= IAudioCaptureClient_GetBuffer(in, &p, &n, &f, &at, &t) != S_OK || p == NULL;
        same &= n == told;
        period &= n == w->nSamplesPerSec / 100;
        odd |= (f & ~7UL) != 0;
        if (count != 0 && !(f & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY)) {
            gaps |= at != end;
            back |= t < last;
        }
        end = at + n;
        last = t;
        failed |= IAudioCaptureClient_ReleaseBuffer(in, n) != S_OK;
        count++;
    }
    printf("  packets: %d, failed: %d, as large as told: %d, unknown flags: %d\n", count, failed, same, odd);
    if (w->nSamplesPerSec == 48000)
        printf("  a period each: %d, gaps not told: %d, times went back: %d\n", period, gaps, back);
    SHOW(IAudioClient_Stop(c));
    SHOW(IAudioClient_Reset(c));
    IAudioCaptureClient_Release(in);
    IAudioClient_Release(c);
    if (ev != NULL)
        CloseHandle(ev);
}

/* 400 ms unread in a buffer of 100 ms: what is read then, up to the first
   packet that does not follow the one before it. */
static void unread(const WAVEFORMATEX *w)
{
    printf("-- 400 ms unread\n");
    IAudioClient *c = was_client();
    IAudioCaptureClient *in = NULL;
    UINT32 size = 0, waiting = 0, n = 0, before = 0;
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_LOOPBACK, 1000000, 0, w));
    SHOW(IAudioClient_GetService(c, &ID_IAudioCaptureClient, (void **)&in));
    IAudioClient_GetBufferSize(c, &size);
    SHOW(IAudioClient_Start(c));
    for (int i = 0; i < 8; i++) {
        Sleep(50);
        feed();
    }
    SHOW(IAudioClient_GetCurrentPadding(c, &waiting));
    printf("  a buffer of %u frames, %u waiting\n", size, waiting);
    UINT64 at = 0, end = 0;
    DWORD f = 0;
    while (before < 10 * size && next(in, NULL) != 0) {
        BYTE *p = NULL;
        if (IAudioCaptureClient_GetBuffer(in, &p, &n, &f, &at, NULL) != S_OK)
            break;
        IAudioCaptureClient_ReleaseBuffer(in, n);
        if (before != 0 && at != end)
            break;
        before += n;
        end = at + n;
    }
    printf("  frames in a row: %u, then missing 200 ms at least: %d, told of: %d\n", before, at >= end + 9600, (f & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY) != 0);
    SHOW(IAudioClient_Stop(c));
    IAudioCaptureClient_Release(in);
    IAudioClient_Release(c);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;
    WAVEFORMATEX *mix = NULL, w = was_format(3, 2, 48000, 32), whole = was_format(1, 2, 48000, 16), cd = was_format(1, 1, 44100, 16);
    REFERENCE_TIME period = 0;
    player = was_client();
    IAudioClient_GetMixFormat(player, &mix);
    IAudioClient_GetDevicePeriod(player, &period, NULL);
    if (mix->nSamplesPerSec != 48000 || mix->nChannels != 2 || mix->wBitsPerSample != 32 || period != 100000) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the engine does not mix 48 kHz stereo floats every 10 ms here\n");
        return 0;
    }
    CoTaskMemFree(mix);
    SHOW(was_init(player, 0, 5000000, 0, &w));
    SHOW(IAudioClient_GetService(player, &ID_IAudioRenderClient, (void **)&out));
    IAudioClient_GetBufferSize(player, &room);
    feed();
    SHOW(IAudioClient_Start(player));

    printf("-- stopped\n");
    IAudioClient *c = was_client();
    IAudioCaptureClient *in = NULL;
    IAudioRenderClient *wrong = NULL;
    SHOW(IAudioClient_GetService(player, &ID_IAudioCaptureClient, (void **)&in));
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_LOOPBACK, 5000000, 0, &w));
    SHOW(IAudioClient_GetService(c, &ID_IAudioRenderClient, (void **)&wrong));
    SHOW(IAudioClient_GetService(c, &ID_IAudioCaptureClient, (void **)&in));
    UINT32 n = 77, m = 77;
    DWORD f = 0;
    BYTE *p = (BYTE *)&p;
    SHOW(IAudioCaptureClient_GetNextPacketSize(in, NULL));
    SHOW(IAudioCaptureClient_GetNextPacketSize(in, &n));
    printf("  next %u\n", n);
    n = 77;
    SHOW(IAudioCaptureClient_GetBuffer(in, &p, &n, &f, NULL, NULL));
    printf("  %u frames, data NULL: %d\n", n, p == NULL);
    SHOW(IAudioCaptureClient_ReleaseBuffer(in, 0));
    SHOW(IAudioCaptureClient_ReleaseBuffer(in, 10));

    printf("-- one packet\n");
    SHOW(IAudioClient_Start(c));
    printf("  one comes: %d\n", next(in, NULL) != 0);
    SHOW(IAudioCaptureClient_GetBuffer(in, NULL, &n, &f, NULL, NULL));
    SHOW(IAudioCaptureClient_GetBuffer(in, &p, NULL, &f, NULL, NULL));
    SHOW(IAudioCaptureClient_GetBuffer(in, &p, &n, NULL, NULL, NULL));
    SHOW(IAudioCaptureClient_GetBuffer(in, &p, &n, &f, NULL, NULL));
    SHOW(IAudioCaptureClient_GetBuffer(in, &p, &m, &f, NULL, NULL));
    SHOW(IAudioCaptureClient_ReleaseBuffer(in, n - 1));
    SHOW(IAudioCaptureClient_ReleaseBuffer(in, n + 1));
    SHOW(IAudioCaptureClient_ReleaseBuffer(in, 0));
    SHOW(IAudioCaptureClient_GetBuffer(in, &p, &m, &f, NULL, NULL));
    printf("  the same packet again: %d\n", m == n);
    SHOW(IAudioClient_Reset(c));
    SHOW(IAudioClient_Stop(c));
    SHOW(IAudioClient_Reset(c));
    SHOW(IAudioCaptureClient_ReleaseBuffer(in, m));
    SHOW(IAudioCaptureClient_ReleaseBuffer(in, m));
    SHOW(IAudioClient_Reset(c));
    SHOW(IAudioCaptureClient_GetNextPacketSize(in, &n));
    SHOW(IAudioClient_GetCurrentPadding(c, &m));
    printf("  next %u, padding %u\n", n, m);
    IAudioCaptureClient_Release(in);
    IAudioClient_Release(c);

    packets("the mix format", &w, 0);
    packets("with events", &w, AUDCLNT_STREAMFLAGS_EVENTCALLBACK);
    packets("16 bits", &whole, 0);
    packets("mono at 44.1 kHz, converted", &cd, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY);
    unread(&w);
    SHOW(IAudioClient_Stop(player));
    IAudioRenderClient_Release(out);
    IAudioClient_Release(player);
    return 0;
}
