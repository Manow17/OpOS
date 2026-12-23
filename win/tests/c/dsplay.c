/* Playing DirectSound buffers (of silence): the status flags, Play's
   arguments, one-shot and looping buffers and changing between them, the
   end of a one-shot buffer, Stop and going on from there, and the play
   and write cursors, set and read. Also a buffer without
   DSBCAPS_GLOBALFOCUS while the program's window is not in front. */
// libs: dsound dxguid user32
#include <windows.h>
#include <mmsystem.h>
#include <dsound.h>
#include <stdio.h>
#include <string.h>

#ifndef DSBCAPS_TRUEPLAYPOSITION /* MinGW-w64 */
#define DSBCAPS_TRUEPLAYPOSITION 0x00080000
#endif

static IDirectSound8 *ds;

static void device(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    HRESULT h = DirectSoundCreate8(NULL, &ds, NULL);
    if (h == DSERR_NODRIVER) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound device\n");
        ExitProcess(0);
    }
    printf("DirectSoundCreate8: %08lx\n", (unsigned long)h);
    HWND w = CreateWindowA("STATIC", "hidden", WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, NULL, NULL, NULL, NULL);
    h = IDirectSound8_SetCooperativeLevel(ds, w, DSSCL_PRIORITY);
    printf("SetCooperativeLevel: %08lx\n", (unsigned long)h);
}

/* A buffer of silence. */
static IDirectSoundBuffer *make(DWORD flags, DWORD bytes, DWORD rate, WORD channels, WORD bits)
{
    WAVEFORMATEX f;
    memset(&f, 0, sizeof f);
    f.wFormatTag = WAVE_FORMAT_PCM;
    f.nChannels = channels;
    f.nSamplesPerSec = rate;
    f.wBitsPerSample = bits;
    f.nBlockAlign = (WORD)(channels * bits / 8);
    f.nAvgBytesPerSec = rate * f.nBlockAlign;
    DSBUFFERDESC d;
    memset(&d, 0, sizeof d);
    d.dwSize = sizeof d;
    d.dwFlags = flags;
    d.dwBufferBytes = bytes;
    d.lpwfxFormat = &f;
    IDirectSoundBuffer *b = NULL;
    HRESULT h = IDirectSound8_CreateSoundBuffer(ds, &d, &b, NULL);
    if (h != DS_OK) {
        printf("CreateSoundBuffer(%#lx, %lu): %08lx\n", flags, bytes, (unsigned long)h);
        ExitProcess(1);
    }
    void *p;
    DWORD n;
    h = IDirectSoundBuffer_Lock(b, 0, 0, &p, &n, NULL, NULL, DSBLOCK_ENTIREBUFFER);
    if (h != DS_OK) {
        printf("Lock of a new buffer: %08lx\n", (unsigned long)h);
        ExitProcess(1);
    }
    memset(p, bits == 8 ? 0x80 : 0, n);
    IDirectSoundBuffer_Unlock(b, p, n, NULL, 0);
    return b;
}

/* Wait until the write cursor has moved: the buffer is being mixed. */
static void moving(IDirectSoundBuffer *b)
{
    DWORD first = 0, w = 0;
    IDirectSoundBuffer_GetCurrentPosition(b, NULL, &first);
    for (int i = 0; i < 1000; i++) {
        IDirectSoundBuffer_GetCurrentPosition(b, NULL, &w);
        if (w != first)
            return;
        Sleep(2);
    }
    printf("(the cursor does not move)\n");
}

static DWORD status(IDirectSoundBuffer *b)
{
    DWORD s = 0xdead;
    IDirectSoundBuffer_GetStatus(b, &s);
    return s;
}

static void show(const char *what, IDirectSoundBuffer *b)
{
    DWORD p = 77, w = 77;
    HRESULT h = IDirectSoundBuffer_GetCurrentPosition(b, &p, &w);
    DWORD s = status(b);
    printf("%s: status %lx, position %08lx %lu %lu\n", what, s, (unsigned long)h, p, w);
}

static void play(IDirectSoundBuffer *b, DWORD reserved, DWORD priority, DWORD flags)
{
    HRESULT h = IDirectSoundBuffer_Play(b, reserved, priority, flags);
    DWORD s = status(b);
    printf("Play(%lu, %lu, %#lx): %08lx, status %lx\n", reserved, priority, flags, (unsigned long)h, s);
}

static void stop(IDirectSoundBuffer *b)
{
    HRESULT h = IDirectSoundBuffer_Stop(b);
    DWORD s = status(b);
    printf("Stop: %08lx, status %lx\n", (unsigned long)h, s);
}

static void seek(IDirectSoundBuffer *b, DWORD to)
{
    HRESULT h = IDirectSoundBuffer_SetCurrentPosition(b, to);
    printf("SetCurrentPosition(%lu): %08lx\n", to, (unsigned long)h);
}

#define SECOND 192000u /* bytes, 48000 Hz stereo 16-bit */

/* The clock for playing times: ten seconds of silence, looping. A stall
   of the host's mixer (1.4 s was seen once) holds it up as much as the
   buffer that is timed. */
static IDirectSoundBuffer *clock_buffer;

static LARGE_INTEGER clock_started;
static DWORD clock_first;

static void start_clock(void)
{
    clock_buffer = make(DSBCAPS_GLOBALFOCUS, 10 * SECOND, 48000, 2, 16);
    IDirectSoundBuffer_Play(clock_buffer, 0, 0, DSBPLAY_LOOPING);
    moving(clock_buffer);
    IDirectSoundBuffer_GetCurrentPosition(clock_buffer, NULL, &clock_first);
    QueryPerformanceCounter(&clock_started);
}

/* After a value that is far off: did the mixer as a whole keep time since
   the start? When other programs disturb the host's sound device it stalls
   or jumps, and this run says nothing about DirectSound. (Only Windows may
   say so: from OpOS the line is a difference.) */
static void blame_host(void)
{
    LARGE_INTEGER f, t;
    DWORD w = 0;
    IDirectSoundBuffer_GetCurrentPosition(clock_buffer, NULL, &w);
    QueryPerformanceCounter(&t);
    QueryPerformanceFrequency(&f);
    long wall = (long)((t.QuadPart - clock_started.QuadPart) * 1000 / f.QuadPart);
    long mixed = (long)((w + 10 * SECOND - clock_first) % (10 * SECOND) / (SECOND / 1000));
    if (mixed < wall - 100 || mixed > wall + 100)
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the host's sound device was disturbed (%ld ms mixed in %ld ms)\n", mixed, wall);
}

/* `value` in `low`..`high`, whose bounds leave room for a busy machine. */
static void within(const char *what, DWORD value, DWORD low, DWORD high)
{
    if (value >= low && value <= high)
        printf("%s: ok\n", what);
    else {
        printf("%s: far off: %lu\n", what, value);
        blame_host();
    }
}

/* Milliseconds since the position `from` of that buffer. */
static DWORD since(DWORD from)
{
    DWORD w = 0;
    IDirectSoundBuffer_GetCurrentPosition(clock_buffer, NULL, &w);
    return (w + 10 * SECOND - from) % (10 * SECOND) / (SECOND / 1000);
}

static DWORD now(void)
{
    DWORD w = 0;
    IDirectSoundBuffer_GetCurrentPosition(clock_buffer, NULL, &w);
    return w;
}

/* The time from `from` until the buffer ends by itself. */
static DWORD until_end(IDirectSoundBuffer *b, DWORD from)
{
    DWORD t = GetTickCount();
    while ((status(b) & DSBSTATUS_PLAYING) && GetTickCount() - t < 5000)
        Sleep(1);
    DWORD ms = since(from);
    Sleep(20);
    return ms;
}

#define FLAGS (DSBCAPS_GLOBALFOCUS | DSBCAPS_GETCURRENTPOSITION2)

static void one_shot(const char *what, DWORD flags)
{
    /* Windows takes 198 to 200 ms. */
    IDirectSoundBuffer *b = make(flags, SECOND / 5, 48000, 2, 16);
    printf("%s\n", what);
    show("new", b);
    DWORD t = GetTickCount(), from = now();
    play(b, 0, 0, 0);
    within("200 ms last", until_end(b, from), 150, 900);
    /* The same by the system's clock, which can only be later. */
    printf("not less by the clock: %s\n", GetTickCount() - t >= 150 ? "ok" : "far off");
    show("ended", b);
    stop(b);
    from = now();
    play(b, 0, 0, 0);
    within("again", until_end(b, from), 150, 900);
    show("ended", b);
    IDirectSoundBuffer_Release(b);
}

static IDirectSoundBuffer *remade(IDirectSoundBuffer *b, DWORD bytes)
{
    IDirectSoundBuffer_Release(b);
    return make(FLAGS, bytes, 48000, 2, 16);
}

int main(void)
{
    DWORD p, w, s;
    HRESULT h;
    IDirectSoundBuffer *b;
    device();
    start_clock();

    printf("== one-shot\n");
    one_shot("global focus", FLAGS);
    one_shot("not in front", DSBCAPS_GETCURRENTPOSITION2);

    printf("== looping\n");
    b = make(FLAGS, SECOND / 10, 48000, 2, 16);
    play(b, 0, 0, DSBPLAY_LOOPING);
    moving(b);
    Sleep(300);
    s = status(b);
    printf("300 ms later: status %lx\n", s);
    play(b, 0, 0, DSBPLAY_LOOPING);
    p = now();
    play(b, 0, 0, 0);
    within("one-shot from now on, ends", until_end(b, p), 0, 900);
    show("ended", b);
    /* Asked for just after the write cursor wrapped, also in the very pass
       that brought it to 0, a whole round follows: Windows goes on from the
       write cursor to the end. */
    b = remade(b, SECOND / 4);
    play(b, 0, 0, DSBPLAY_LOOPING);
    for (int i = 0; i < 3; i++) {
        DWORD before;
        w = 0;
        p = GetTickCount();
        do {
            Sleep(1);
            before = w;
            IDirectSoundBuffer_GetCurrentPosition(b, NULL, &w);
        } while (w >= before && GetTickCount() - p < 5000);
        IDirectSoundBuffer_Play(b, 0, 0, 0);
        IDirectSoundBuffer_GetCurrentPosition(b, NULL, &w);
        DWORD left = (SECOND / 4 - w) / (SECOND / 1000), from = now();
        within("one-shot after the wrap, not cut short", until_end(b, from) + 1000 - left, 950, 1700);
        IDirectSoundBuffer_Play(b, 0, 0, DSBPLAY_LOOPING);
    }
    stop(b);
    b = remade(b, SECOND / 10);
    play(b, 0, 0, 0);
    moving(b);
    play(b, 0, 0, DSBPLAY_LOOPING);
    Sleep(300);
    s = status(b);
    printf("looping from now on: status %lx\n", s);
    stop(b);
    stop(b);
    IDirectSoundBuffer_Release(b);

    printf("== arguments\n");
    b = make(FLAGS, SECOND, 48000, 2, 16);
    play(b, 1, 0, 0);
    play(b, 0, 1, 0);
    play(b, 0, 0xffffffff, 0);
    play(b, 0, 0, DSBPLAY_LOCHARDWARE);
    play(b, 0, 0, DSBPLAY_LOCSOFTWARE);
    play(b, 0, 0, DSBPLAY_TERMINATEBY_TIME);
    play(b, 0, 0, DSBPLAY_TERMINATEBY_DISTANCE);
    play(b, 0, 0, DSBPLAY_TERMINATEBY_PRIORITY);
    play(b, 0, 0, 0x40);
    play(b, 0, 0, 0x80000000);
    h = IDirectSoundBuffer_GetStatus(b, NULL);
    printf("GetStatus(NULL): %08lx\n", (unsigned long)h);
    h = IDirectSoundBuffer_GetCurrentPosition(b, NULL, NULL);
    printf("GetCurrentPosition(NULL, NULL): %08lx\n", (unsigned long)h);
    h = IDirectSoundBuffer_Restore(b);
    printf("Restore: %08lx\n", (unsigned long)h);

    printf("== the position, stopped\n");
    {
        static const DWORD to[] = { 0, 1, 3, 4, 7, 8, 1001, SECOND - 4, SECOND - 1, SECOND, SECOND + 1, 0xffffffff };
        for (int i = 0; i < (int)(sizeof to / sizeof to[0]); i++) {
            seek(b, to[i]);
            show(" now", b);
        }
    }

    printf("== the cursors, playing\n");
    seek(b, 96000);
    play(b, 0, 0, DSBPLAY_LOOPING);
    p = 0;
    IDirectSoundBuffer_GetCurrentPosition(b, &p, NULL);
    within("the play cursor starts there", (p + SECOND - 96000) % SECOND, 0, SECOND / 2);
    moving(b);
    Sleep(200);
    IDirectSoundBuffer_GetCurrentPosition(b, &p, &w);
    /* Windows: 30 ms, always. */
    within("the write cursor is ahead by", (w + SECOND - p) % SECOND, 4, SECOND / 10);
    printf("on frames: %lu %lu\n", p % 4, w % 4);
    seek(b, SECOND);
    seek(b, 48002);
    IDirectSoundBuffer_GetCurrentPosition(b, &p, NULL);
    within("moved to 48000", (p + SECOND - 48000) % SECOND, 0, SECOND / 2);
    moving(b);
    Sleep(100);
    s = status(b);
    printf("still playing: status %lx\n", s);
    IDirectSoundBuffer_GetCurrentPosition(b, NULL, &w);
    stop(b);
    IDirectSoundBuffer_GetCurrentPosition(b, &p, &s);
    printf("stopped, the cursors are together: %s\n", p == s ? "yes" : "no");
    /* ... where the write cursor was. */
    within("where the write cursor was", (p + SECOND - w) % SECOND, 0, SECOND / 4);
    Sleep(50);
    IDirectSoundBuffer_GetCurrentPosition(b, &w, NULL);
    printf("and they stay: %s\n", w == p ? "yes" : "no");
    play(b, 0, 0, 0);
    IDirectSoundBuffer_GetCurrentPosition(b, &w, NULL);
    within("Play goes on from there", (w + SECOND - p) % SECOND, 0, SECOND / 2);
    moving(b);
    h = IDirectSoundBuffer_Restore(b);
    s = status(b);
    printf("Restore, playing: %08lx, status %lx\n", (unsigned long)h, s);
    stop(b);
    seek(b, SECOND * 9 / 10);
    p = now();
    play(b, 0, 0, 0);
    within("the last 100 ms", until_end(b, p), 50, 800);
    show("ended", b);
    IDirectSoundBuffer_Release(b);

    printf("== DSBCAPS_TRUEPLAYPOSITION\n");
    b = make(DSBCAPS_GLOBALFOCUS | DSBCAPS_TRUEPLAYPOSITION, SECOND, 48000, 2, 16);
    play(b, 0, 0, DSBPLAY_LOOPING);
    moving(b);
    Sleep(200);
    IDirectSoundBuffer_GetCurrentPosition(b, &p, &w);
    /* Windows: 30 to 41 ms. */
    within("the write cursor is ahead by", (w + SECOND - p) % SECOND, 4, SECOND / 5);
    stop(b);
    IDirectSoundBuffer_GetCurrentPosition(b, &p, &w);
    printf("stopped, the cursors are together: %s\n", p == w ? "yes" : "no");
    IDirectSoundBuffer_Release(b);

    printf("== DSBCAPS_LOCDEFER\n");
    b = make(FLAGS | DSBCAPS_LOCDEFER, SECOND, 48000, 2, 16);
    show("new", b);
    play(b, 0, 1, 0);
    stop(b);
    play(b, 0, 0xffffffff, DSBPLAY_LOOPING);
    stop(b);
    play(b, 0, 0, DSBPLAY_LOCSOFTWARE);
    play(b, 0, 0, DSBPLAY_TERMINATEBY_TIME);
    play(b, 0, 0, DSBPLAY_TERMINATEBY_DISTANCE);
    play(b, 0, 0, DSBPLAY_TERMINATEBY_PRIORITY);
    play(b, 0, 0, DSBPLAY_TERMINATEBY_TIME | DSBPLAY_TERMINATEBY_PRIORITY);
    play(b, 0, 0, DSBPLAY_TERMINATEBY_TIME | DSBPLAY_TERMINATEBY_DISTANCE);
    play(b, 0, 0, 0x80);
    stop(b);
    IDirectSoundBuffer_Release(b);
    IDirectSoundBuffer_Release(clock_buffer);
    IDirectSound8_Release(ds);
    return 0;
}
