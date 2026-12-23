/* IDirectSoundNotify: what SetNotificationPositions accepts (offsets
   outside the buffer, twice in one frame, unsorted, too many, while
   playing) and which events are set, in which order: played to the end,
   looping, stopped, resumed, with another set of offsets, in a duplicate,
   and when a playing buffer or its device is released. Every buffer holds
   silence. The events are numbered in the order they are expected in, so
   that a late look at two of them still names the earlier one first. */
// libs: dsound dxguid user32
#include <windows.h>
#include <mmsystem.h>
#include <dsound.h>
#include <stdio.h>
#include <string.h>

static IDirectSound8 *ds;
static HANDLE event[5];
static IDirectSoundBuffer *b;
static IDirectSoundNotify *n;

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

#define STOP DSBPN_OFFSETSTOP
#define TENTH 19200u /* bytes in 100 ms: 48000 Hz stereo 16-bit */

static void buffer(DWORD bytes)
{
    b = make(DSBCAPS_GLOBALFOCUS | DSBCAPS_CTRLPOSITIONNOTIFY | DSBCAPS_GETCURRENTPOSITION2, bytes, 48000, 2, 16);
    HRESULT h = IDirectSoundBuffer_QueryInterface(b, &IID_IDirectSoundNotify, (void **)&n);
    if (h != DS_OK) {
        printf("QueryInterface: %08lx\n", (unsigned long)h);
        ExitProcess(1);
    }
}

static void done(void)
{
    IDirectSoundNotify_Release(n);
    IDirectSoundBuffer_Release(b);
}

/* Offsets with the events 0, 1, 2...; `order` (digits) puts them in the
   array in another order. */
static void set(const char *order, DWORD o0, DWORD o1, DWORD o2, DWORD o3)
{
    const DWORD o[4] = { o0, o1, o2, o3 };
    DSBPOSITIONNOTIFY p[4];
    DWORD count = (DWORD)strlen(order);
    printf("set(");
    for (DWORD i = 0; i < count; i++) {
        int k = order[i] - '0';
        p[i].dwOffset = o[k];
        p[i].hEventNotify = event[k];
        printf(o[k] == STOP ? "%sstop" : "%s%lu", i ? ", " : "", o[k]);
    }
    HRESULT h = IDirectSoundNotify_SetNotificationPositions(n, count, p);
    printf("): %08lx\n", (unsigned long)h);
}

static void play(DWORD flags)
{
    HRESULT h = IDirectSoundBuffer_Play(b, 0, 0, flags);
    if (h != DS_OK)
        printf("Play: %08lx\n", (unsigned long)h);
}

static void stop(void)
{
    HRESULT h = IDirectSoundBuffer_Stop(b);
    if (h != DS_OK)
        printf("Stop: %08lx\n", (unsigned long)h);
}

/* The next `count` events (each within four seconds), then whether any
   other comes in the next `quiet` milliseconds. */
static void events(const char *what, int count, DWORD quiet)
{
    printf("%s:", what);
    for (int i = 0; i < count; i++) {
        DWORD r = WaitForMultipleObjects(5, event, FALSE, 4000);
        if (r == WAIT_TIMEOUT) {
            printf(" (none)");
            break;
        }
        printf(" %lu", r);
    }
    if (quiet) {
        DWORD r = WaitForMultipleObjects(5, event, FALSE, quiet);
        if (r == WAIT_TIMEOUT)
            printf(", no more");
        else
            printf(", and %lu", r);
    }
    printf("\n");
}

int main(void)
{
    HRESULT h;
    device();
    for (int i = 0; i < 5; i++)
        event[i] = CreateEventA(NULL, FALSE, FALSE, NULL);

    printf("== arguments\n");
    b = make(DSBCAPS_GLOBALFOCUS, TENTH, 48000, 2, 16);
    n = (void *)1;
    h = IDirectSoundBuffer_QueryInterface(b, &IID_IDirectSoundNotify, (void **)&n);
    printf("without DSBCAPS_CTRLPOSITIONNOTIFY: %08lx, %s\n", (unsigned long)h, n ? "a pointer" : "NULL");
    IDirectSoundBuffer_Release(b);
    buffer(TENTH);
    set("0", 0, 0, 0, 0);
    set("0", 1, 0, 0, 0);
    set("0", TENTH - 1, 0, 0, 0);
    set("0", TENTH, 0, 0, 0);
    set("0", 0xfffffffe, 0, 0, 0);
    set("0", STOP, 0, 0, 0);
    set("01", 0, 4, 0, 0);
    set("01", 0, 0, 0, 0);
    set("01", 0, 3, 0, 0);
    set("01", 3, 4, 0, 0);
    set("01", 8, 4, 0, 0);
    set("01", STOP, 0, 0, 0);
    set("01", STOP, STOP, 0, 0);
    set("012", 0, STOP, 100, 0);
    set("012", 100, 200, 100, 0);
    set("012", 100, 200, TENTH, 0);
    h = IDirectSoundNotify_SetNotificationPositions(n, 0, NULL);
    printf("none, NULL: %08lx\n", (unsigned long)h);
    h = IDirectSoundNotify_SetNotificationPositions(n, 1, NULL);
    printf("one, NULL: %08lx\n", (unsigned long)h);
    {
        static DSBPOSITIONNOTIFY p[DSBNOTIFICATIONS_MAX + 1];
        p[0].dwOffset = 0;
        h = IDirectSoundNotify_SetNotificationPositions(n, 1, p);
        printf("no event: %08lx\n", (unsigned long)h);
        IDirectSoundNotify_Release(n);
        IDirectSoundBuffer_Release(b);
        buffer(4 * (DSBNOTIFICATIONS_MAX + 1));
        for (DWORD i = 0; i <= DSBNOTIFICATIONS_MAX; i++) {
            p[i].dwOffset = 4 * i;
            p[i].hEventNotify = event[0];
        }
        h = IDirectSoundNotify_SetNotificationPositions(n, 1000, p);
        printf("1000: %08lx\n", (unsigned long)h);
        h = IDirectSoundNotify_SetNotificationPositions(n, DSBNOTIFICATIONS_MAX, p);
        printf("DSBNOTIFICATIONS_MAX: %08lx\n", (unsigned long)h);
        h = IDirectSoundNotify_SetNotificationPositions(n, DSBNOTIFICATIONS_MAX + 1, p);
        printf("one more: %08lx\n", (unsigned long)h);
    }
    done();

    printf("== to the end\n");
    buffer(TENTH * 2);
    set("0123", 0, TENTH, TENTH * 2 - 4, STOP);
    play(0);
    events("played", 4, 50);
    play(0);
    events("played again", 4, 50);
    stop();
    events("Stop after the end", 0, 50);
    set("3120", 0, TENTH / 2 + 1, TENTH + 2, STOP);
    play(0);
    events("another order", 4, 50);

    printf("== replaced\n");
    set("1", 0, TENTH, 0, 0);
    set("01", 0, 0, 0, 0);
    set("0", TENTH * 2, 0, 0, 0);
    play(0);
    events("the last set that was accepted", 1, 200);
    h = IDirectSoundNotify_SetNotificationPositions(n, 0, NULL);
    printf("none: %08lx\n", (unsigned long)h);
    play(0);
    events("none", 0, 300);
    done();

    printf("== stopped\n");
    buffer(TENTH * 4);
    set("012", TENTH / 2, TENTH * 7 / 2, STOP, 0);
    play(0);
    events("played", 1, 0);
    stop();
    {
        DWORD r = WaitForSingleObject(event[2], 0);
        printf("stop's event when Stop returns: %s\n", r == WAIT_OBJECT_0 ? "set" : "not set");
    }
    events("after Stop", 0, 50);
    stop();
    events("Stop again", 0, 50);
    play(0);
    events("resumed", 2, 50);
    h = IDirectSoundBuffer_SetCurrentPosition(b, TENTH);
    events("moved while stopped", 0, 50);
    IDirectSoundBuffer_SetCurrentPosition(b, 0);
    done();

    printf("== looping\n");
    buffer(TENTH * 6);
    set("012", 0, TENTH * 2, TENTH * 4, 0);
    play(DSBPLAY_LOOPING);
    events("two rounds", 6, 0);
    set("0", 0, 0, 0, 0);
    set("0", TENTH * 6, 0, 0, 0);
    h = IDirectSoundNotify_SetNotificationPositions(n, 0, NULL);
    printf("none, playing: %08lx\n", (unsigned long)h);
    stop();

    printf("== a duplicate\n");
    {
        IDirectSoundBuffer *first = b, *d = NULL;
        IDirectSoundNotify *first_n = n;
        for (int i = 0; i < 5; i++)
            ResetEvent(event[i]);
        IDirectSoundBuffer_SetCurrentPosition(b, 0);
        h = IDirectSound8_DuplicateSoundBuffer(ds, b, &d);
        printf("DuplicateSoundBuffer: %08lx\n", (unsigned long)h);
        b = d;
        h = IDirectSoundBuffer_QueryInterface(d, &IID_IDirectSoundNotify, (void **)&n);
        printf("QueryInterface: %08lx\n", (unsigned long)h);
        play(0);
        events("it has no offsets", 0, 300);
        done();
        b = first;
        n = first_n;
    }
    done();

    printf("== one event, a manual one, and where the cursor is\n");
    {
        HANDLE manual = CreateEventA(NULL, TRUE, FALSE, NULL);
        DSBPOSITIONNOTIFY p[3] = { { 0, event[0] }, { TENTH * 2, event[0] }, { TENTH * 4, manual } };
        DWORD at = 0;
        buffer(TENTH * 8);
        h = IDirectSoundNotify_SetNotificationPositions(n, 3, p);
        printf("set: %08lx\n", (unsigned long)h);
        play(0);
        events("the same event twice", 2, 0);
        DWORD r = WaitForSingleObject(manual, 4000);
        IDirectSoundBuffer_GetCurrentPosition(b, &at, NULL);
        /* Windows sets the event as the play cursor passes the offset:
           10 ms steps; up to 250 ms late here. */
        if (at >= TENTH * 4 && at <= TENTH * 13 / 2)
            printf("the play cursor has passed the offset: ok\n");
        else
            printf("the play cursor has passed the offset: far off: %lu\n", at);
        DWORD r2 = WaitForSingleObject(manual, 0);
        printf("the manual event: %lu, stays set: %lu\n", r, r2);
        stop();
        done();
    }

    printf("== released\n");
    buffer(TENTH * 2);
    set("01", 0, STOP, 0, 0);
    done();
    events("a stopped buffer", 0, 50);
    buffer(TENTH * 10);
    set("01", 0, STOP, 0, 0);
    play(DSBPLAY_LOOPING);
    events("playing", 1, 0);
    done();
    events("a playing buffer", 1, 0);
    for (int i = 0; i < 5; i++)
        ResetEvent(event[i]);
    buffer(TENTH * 10);
    set("01", 0, STOP, 0, 0);
    play(DSBPLAY_LOOPING);
    events("playing", 1, 0);
    IDirectSound8_Release(ds);
    events("the device", 1, 0);
    return 0;
}
