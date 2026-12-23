/* IAudioRenderClient: GetBuffer and ReleaseBuffer in and out of order, too
   large, partly and with flags, the padding that follows, Reset while a
   buffer is held, a full buffer that plays until it is empty, and a loop
   that keeps the buffer full. Compared with Windows on a silent stream of
   floats at 48 kHz; how fast it plays only within wide bounds. */
// libs: ole32
#include "helpers/wasapi.h"

#define SHOW(call)                       \
    do {                                 \
        HRESULT h_ = (call);             \
        printf("  %s: %s\n", #call, hr(h_)); \
    } while (0)
#define FRAME 8

static IAudioClient *c;
static IAudioRenderClient *r;
static UINT32 size;

static void open(REFERENCE_TIME duration)
{
    WAVEFORMATEX w = was_format(3, 2, 48000, 32);
    c = was_client();
    HRESULT h = was_init(c, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, duration, 0, &w);
    HRESULT g = IAudioClient_GetService(c, &ID_IAudioRenderClient, (void **)&r);
    IAudioClient_GetBufferSize(c, &size);
    printf("  opened: %s, %s, %u frames\n", hr(h), hr(g), size);
}

static UINT32 padding(void)
{
    UINT32 n = 0xFFFFFFFF;
    IAudioClient_GetCurrentPadding(c, &n);
    return n;
}

/* GetBuffer; what it gives is filled with silence. */
static void get(const char *what, UINT32 frames)
{
    BYTE *p = (BYTE *)&p;
    HRESULT h = IAudioRenderClient_GetBuffer(r, frames, &p);
    if (h != S_OK) {
        printf("  GetBuffer(%s): %s, pointer NULL: %d\n", what, hr(h), p == NULL);
        return;
    }
    printf("  GetBuffer(%s): S_OK\n", what);
    if (frames != 0)
        memset(p, 0, (size_t)frames * FRAME);
}

static void release(UINT32 frames, DWORD flags)
{
    HRESULT h = IAudioRenderClient_ReleaseBuffer(r, frames, flags);
    UINT32 n = padding();
    printf("  ReleaseBuffer(%u, %lu): %s, padding %u\n", frames, flags, hr(h), n);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;

    printf("-- nothing held\n");
    open(1000000);
    SHOW(IAudioRenderClient_GetBuffer(r, 10, NULL));
    SHOW(IAudioRenderClient_GetBuffer(r, size + 1, NULL));
    release(0, 0);
    release(10, 0);
    get("one too many", size + 1);
    get("0xFFFFFFFF", 0xFFFFFFFF);
    get("0", 0);
    release(1, 0);
    release(0, 0);
    get("0", 0);
    get("5, after 0", 5);
    release(0, 0);

    printf("-- one held\n");
    get("100", 100);
    get("100 again", 100);
    get("0", 0);
    get("one too many", size + 1);
    SHOW(IAudioRenderClient_GetBuffer(r, 1, NULL));
    release(101, 0);
    release(100, 0);
    release(100, 0);
    get("100", 100);
    release(40, 0);
    get("100", 100);
    release(0, 0);
    release(0, 0);

    printf("-- flags\n");
    get("10", 10);
    release(10, AUDCLNT_BUFFERFLAGS_SILENT);
    static const DWORD wrong[] = {AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, 8, 3};
    for (int i = 0; i < 4; i++) {
        get("10", 10);
        release(10, wrong[i]);
        release(0, 0);
    }

    printf("-- filled\n");
    UINT32 room = size - padding();
    get("one more than there is room", room + 1);
    get("all the room", room);
    release(room, AUDCLNT_BUFFERFLAGS_SILENT);
    get("1", 1);
    get("0", 0);
    release(0, 0);

    printf("-- Reset, Start and Stop with a buffer held\n");
    SHOW(IAudioClient_Reset(c));
    printf("  padding %u\n", padding());
    get("100", 100);
    SHOW(IAudioClient_Reset(c));
    SHOW(IAudioClient_Start(c));
    SHOW(IAudioClient_Stop(c));
    SHOW(IAudioClient_Reset(c));
    release(100, AUDCLNT_BUFFERFLAGS_SILENT);
    SHOW(IAudioClient_Reset(c));
    printf("  padding %u\n", padding());
    IAudioRenderClient_Release(r);
    IAudioClient_Release(c);

    printf("-- played to the end\n");
    open(2000000);
    get("all", size);
    release(size, 0);
    Sleep(50);
    printf("  waits for Start: %d\n", padding() == size);
    ULONGLONG t0 = GetTickCount64();
    SHOW(IAudioClient_Start(c));
    UINT32 last = size, n = size;
    int grew = 0;
    while (n != 0 && GetTickCount64() - t0 < 10000) {
        Sleep(5);
        n = padding();
        grew |= n > last;
        last = n;
    }
    ULONGLONG took = GetTickCount64() - t0;
    printf("  empty: %d, never grew: %d, not before 100 ms: %d\n", n == 0, !grew, took >= 100);
    Sleep(50);
    printf("  stays empty: %d\n", padding() == 0);
    get("all, running", size);
    release(size, 0);
    SHOW(IAudioClient_Stop(c));
    n = padding();
    Sleep(50);
    printf("  stopped, nothing moves: %d\n", padding() == n);
    SHOW(IAudioClient_Reset(c));
    printf("  padding %u\n", padding());

    printf("-- kept full, a second of it\n");
    UINT32 written = 0, most = 0;
    int failed = 0;
    t0 = GetTickCount64();
    SHOW(IAudioClient_Start(c));
    while (written < 48000 && GetTickCount64() - t0 < 30000) {
        BYTE *p = NULL;
        n = padding();
        if (n > most)
            most = n;
        room = size - n;
        if (room != 0) {
            failed |= IAudioRenderClient_GetBuffer(r, room, &p) != S_OK;
            if (p != NULL)
                memset(p, 0, (size_t)room * FRAME);
            failed |= IAudioRenderClient_ReleaseBuffer(r, room, 0) != S_OK;
            written += room;
        }
        Sleep(10);
    }
    printf("  written: %d, failed: %d, padding never above the size: %d\n", written >= 48000, failed, most <= size);
    SHOW(IAudioClient_Stop(c));
    IAudioRenderClient_Release(r);
    IAudioClient_Release(c);
    return 0;
}
