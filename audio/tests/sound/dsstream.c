/* Plays noise through DirectSound. The harness (xtask/src/sound/dsound.rs)
   makes the same noise and looks for it in the recording. Runs in OpOS
   only.

     dsstream stream   3 s through a looping buffer of 400 ms that is
                       refilled a quarter at a time, on notifications
     dsstream sides    two static buffers of 1 s at once, one panned to
                       the left and one to the right

   Prints "dsstream: late" when a quarter was refilled after its turn had
   come again, and "dsstream: done" at the end; what fails is printed with
   its result and ends the program with 1. */
// opos only: it is heard
// libs: dsound user32
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <mmsystem.h>
#include <dsound.h>
#include <stdio.h>
#include <string.h>

#define RATE 48000
#define QUARTER 4800 /* frames */
#define SECONDS 3

static void must(const char *what, HRESULT h)
{
    if (h != DS_OK) {
        printf("dsstream: FAILED %s: %08lx\n", what, (unsigned long)h);
        ExitProcess(1);
    }
}

/* The noise of the exact tests. */
static void noise(unsigned long long *x, short *to, int samples)
{
    for (int i = 0; i < samples; i++) {
        *x ^= *x >> 12;
        *x ^= *x << 25;
        *x ^= *x >> 27;
        to[i] = (short)((*x * 0x2545F4914F6CDD1Dull) >> 48);
    }
}

/* The stand-in for a sound card keeps time and is heard by nobody. */
static BOOL CALLBACK need_a_card(GUID *id, const wchar_t *name, const wchar_t *module, void *context)
{
    (void)module;
    (void)context;
    if (id == NULL)
        return TRUE;
    printf("dsstream: on \"%ls\"\n", name);
    if (wcsncmp(name, L"No sound card", 13) == 0) {
        printf("OPOS-WAITS: the kernel's audio, its driver and the mixer (pieces 4 to 6)\n");
        fflush(stdout);
        ExitProcess(0);
    }
    return FALSE;
}

static IDirectSoundBuffer *buffer(IDirectSound8 *ds, int channels, DWORD bytes, DWORD flags)
{
    WAVEFORMATEX w = {WAVE_FORMAT_PCM, (WORD)channels, RATE, RATE * 2 * channels, (WORD)(2 * channels), 16, 0};
    DSBUFFERDESC d;
    IDirectSoundBuffer *b;
    memset(&d, 0, sizeof d);
    d.dwSize = sizeof d;
    d.dwFlags = DSBCAPS_GLOBALFOCUS | DSBCAPS_GETCURRENTPOSITION2 | flags;
    d.dwBufferBytes = bytes;
    d.lpwfxFormat = &w;
    must("CreateSoundBuffer", IDirectSound8_CreateSoundBuffer(ds, &d, &b, NULL));
    return b;
}

/* Fills a part of the buffer with the next noise, or with silence. */
static void fill(IDirectSoundBuffer *b, DWORD at, DWORD bytes, unsigned long long *x)
{
    void *p1, *p2;
    DWORD n1, n2;
    must("Lock", IDirectSoundBuffer_Lock(b, at, bytes, &p1, &n1, &p2, &n2, 0));
    if (x != NULL)
        noise(x, p1, (int)(n1 / 2));
    else
        memset(p1, 0, n1);
    must("Unlock", IDirectSoundBuffer_Unlock(b, p1, n1, p2, n2));
}

static void stream(IDirectSound8 *ds)
{
    enum { PART = QUARTER * 4, PARTS = SECONDS * RATE / QUARTER };
    IDirectSoundBuffer *b = buffer(ds, 2, 4 * PART, DSBCAPS_CTRLPOSITIONNOTIFY);
    IDirectSoundNotify *notify;
    DSBPOSITIONNOTIFY ends[4];
    unsigned long long x = 21;
    for (int k = 0; k < 4; k++) {
        ends[k].dwOffset = (DWORD)(k + 1) * PART - 4; /* the last frame of the quarter */
        ends[k].hEventNotify = CreateEventW(NULL, FALSE, FALSE, NULL);
        fill(b, (DWORD)k * PART, PART, &x);
    }
    must("QueryInterface", IDirectSoundBuffer_QueryInterface(b, &IID_IDirectSoundNotify, (void **)&notify));
    must("SetNotificationPositions", IDirectSoundNotify_SetNotificationPositions(notify, 4, ends));
    must("Play", IDirectSoundBuffer_Play(b, 0, 0, DSBPLAY_LOOPING));
    /* Quarter k has been played: its place takes the one four later. The
       last four are silence, and by then all of the noise was heard. */
    for (int k = 0; k < PARTS; k++) {
        DWORD play;
        if (WaitForSingleObject(ends[k % 4].hEventNotify, 5000) != WAIT_OBJECT_0)
            must("waiting for a notification", E_FAIL);
        fill(b, (DWORD)(k % 4) * PART, PART, k + 4 < PARTS ? &x : NULL);
        must("GetCurrentPosition", IDirectSoundBuffer_GetCurrentPosition(b, &play, NULL));
        if ((play / PART + 4 - (DWORD)k % 4) % 4 != 1)
            printf("dsstream: late: quarter %d, the cursor at %lu\n", k, play);
    }
    must("Stop", IDirectSoundBuffer_Stop(b));
    IDirectSoundNotify_Release(notify);
    IDirectSoundBuffer_Release(b);
}

static void sides(IDirectSound8 *ds)
{
    IDirectSoundBuffer *b[2];
    for (int k = 0; k < 2; k++) {
        unsigned long long x = 22 + k;
        b[k] = buffer(ds, 1, RATE * 2, DSBCAPS_CTRLPAN);
        fill(b[k], 0, RATE * 2, &x);
        must("SetPan", IDirectSoundBuffer_SetPan(b[k], k == 0 ? DSBPAN_LEFT : DSBPAN_RIGHT));
    }
    for (int k = 0; k < 2; k++)
        must("Play", IDirectSoundBuffer_Play(b[k], 0, 0, 0));
    for (int k = 0; k < 2; k++) {
        DWORD status = DSBSTATUS_PLAYING;
        for (int i = 0; i < 500 && status != 0; i++) {
            Sleep(10);
            must("GetStatus", IDirectSoundBuffer_GetStatus(b[k], &status));
        }
        if (status != 0)
            must("waiting for the end", E_FAIL);
    }
    Sleep(100); /* what was mixed last is still on its way out */
    for (int k = 0; k < 2; k++)
        IDirectSoundBuffer_Release(b[k]);
}

int main(int argc, char **argv)
{
    IDirectSound8 *ds;
    must("DirectSoundEnumerateW", DirectSoundEnumerateW(need_a_card, NULL));
    must("DirectSoundCreate8", DirectSoundCreate8(NULL, &ds, NULL));
    must("SetCooperativeLevel", IDirectSound8_SetCooperativeLevel(ds, GetDesktopWindow(), DSSCL_PRIORITY));
    if (argc > 1 && strcmp(argv[1], "sides") == 0)
        sides(ds);
    else
        stream(ds);
    IDirectSound8_Release(ds);
    printf("dsstream: done\n");
    return 0;
}
