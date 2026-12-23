/* DirectSound buffers' frequency, volume and pan: their ranges, what is
   read back, without the control flags, in a duplicate, and how fast the
   cursor moves at other frequencies. Every buffer holds silence. */
// libs: dsound dxguid user32
#include <windows.h>
#include <mmsystem.h>
#include <dsound.h>
#include <stdio.h>
#include <string.h>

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

static IDirectSoundBuffer *b;

static void frequency(DWORD v)
{
    DWORD now = 77;
    HRESULT h = IDirectSoundBuffer_SetFrequency(b, v);
    HRESULT g = IDirectSoundBuffer_GetFrequency(b, &now);
    printf("SetFrequency(%lu): %08lx, GetFrequency: %08lx %lu\n", v, (unsigned long)h, (unsigned long)g, now);
}

static void volume(LONG v)
{
    LONG now = 77;
    HRESULT h = IDirectSoundBuffer_SetVolume(b, v);
    HRESULT g = IDirectSoundBuffer_GetVolume(b, &now);
    printf("SetVolume(%ld): %08lx, GetVolume: %08lx %ld\n", v, (unsigned long)h, (unsigned long)g, now);
}

static void pan(LONG v)
{
    LONG now = 77;
    HRESULT h = IDirectSoundBuffer_SetPan(b, v);
    HRESULT g = IDirectSoundBuffer_GetPan(b, &now);
    printf("SetPan(%ld): %08lx, GetPan: %08lx %ld\n", v, (unsigned long)h, (unsigned long)g, now);
}

static void all_three(const char *what)
{
    DWORD f = 77;
    LONG v = 77, p = 77;
    HRESULT h1 = IDirectSoundBuffer_GetFrequency(b, &f);
    HRESULT h2 = IDirectSoundBuffer_GetVolume(b, &v);
    HRESULT h3 = IDirectSoundBuffer_GetPan(b, &p);
    printf("%s: frequency %08lx %lu, volume %08lx %ld, pan %08lx %ld\n", what, (unsigned long)h1, f, (unsigned long)h2, v, (unsigned long)h3, p);
}

/* A second buffer that plays at 48000 Hz all the time, to measure the
   first against: a stall of the host's mixer holds up both. */
#define SECOND 192000u /* its bytes in a second */
static IDirectSoundBuffer *clock_buffer;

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

/* The write cursor's speed over 300 ms of a looping buffer, in frames per
   second: within a quarter of `rate` (Windows: within 0.1 %, but the two
   cursors are read one after the other, and a busy machine blurs that). */
static void speed(DWORD rate)
{
    DWORD t0 = 0, t1 = 0, w0 = 0, w1 = 0, size = 0;
    DSBCAPS c;
    memset(&c, 0, sizeof c);
    c.dwSize = sizeof c;
    IDirectSoundBuffer_GetCaps(b, &c);
    size = c.dwBufferBytes;
    Sleep(60);
    IDirectSoundBuffer_GetCurrentPosition(b, NULL, &w0);
    IDirectSoundBuffer_GetCurrentPosition(clock_buffer, NULL, &t0);
    for (int i = 0; i < 100; i++) {
        /* 300 ms of the clock's buffer */
        Sleep(30);
        IDirectSoundBuffer_GetCurrentPosition(b, NULL, &w1);
        IDirectSoundBuffer_GetCurrentPosition(clock_buffer, NULL, &t1);
        if ((t1 + 10 * SECOND - t0) % (10 * SECOND) >= SECOND * 3 / 10)
            break;
    }
    double frames = (double)((w1 + size - w0) % size) / 4;
    double seconds = (double)((t1 + 10 * SECOND - t0) % (10 * SECOND)) / SECOND;
    double got = seconds > 0 ? frames / seconds : 0;
    if (got > rate * 0.75 && got < rate * 1.25)
        printf("moves at %lu frames a second: ok\n", rate);
    else {
        printf("moves at %lu frames a second: far off: %.0f\n", rate, got);
        blame_host();
    }
}

int main(void)
{
    HRESULT h;
    const DWORD controls = DSBCAPS_GLOBALFOCUS | DSBCAPS_CTRLFREQUENCY | DSBCAPS_CTRLVOLUME | DSBCAPS_CTRLPAN;
    device();

    printf("== without the control flags\n");
    b = make(DSBCAPS_GLOBALFOCUS, 19200, 44100, 2, 16);
    frequency(22050);
    frequency(0);
    frequency(99);
    volume(0);
    volume(-100);
    volume(1);
    pan(0);
    pan(100);
    pan(10001);
    h = IDirectSoundBuffer_GetFrequency(b, NULL);
    printf("GetFrequency(NULL): %08lx\n", (unsigned long)h);
    h = IDirectSoundBuffer_GetVolume(b, NULL);
    printf("GetVolume(NULL): %08lx\n", (unsigned long)h);
    h = IDirectSoundBuffer_GetPan(b, NULL);
    printf("GetPan(NULL): %08lx\n", (unsigned long)h);
    IDirectSoundBuffer_Release(b);

    printf("== ranges\n");
    b = make(controls, 19200, 44100, 2, 16);
    all_three("new");
    static const DWORD f[] = { 100, 99, 1, 200000, 200001, 0, 8000, 12345, 0xffffffff, 0 };
    for (int i = 0; i < (int)(sizeof f / sizeof f[0]); i++)
        frequency(f[i]);
    static const LONG v[] = { 0, -1, -9999, -10000, -10001, 1, 100, -600, 0x7fffffff, (LONG)0x80000000, 0 };
    for (int i = 0; i < (int)(sizeof v / sizeof v[0]); i++)
        volume(v[i]);
    static const LONG p[] = { -1, 1, -10000, -10001, 10000, 10001, -300, 0x7fffffff, (LONG)0x80000000, 0 };
    for (int i = 0; i < (int)(sizeof p / sizeof p[0]); i++)
        pan(p[i]);
    h = IDirectSoundBuffer_GetFrequency(b, NULL);
    printf("GetFrequency(NULL): %08lx\n", (unsigned long)h);
    h = IDirectSoundBuffer_GetVolume(b, NULL);
    printf("GetVolume(NULL): %08lx\n", (unsigned long)h);
    h = IDirectSoundBuffer_GetPan(b, NULL);
    printf("GetPan(NULL): %08lx\n", (unsigned long)h);

    printf("== a duplicate\n");
    {
        IDirectSoundBuffer *first = b, *d = NULL;
        WAVEFORMATEX w;
        DWORD pos = 77, s = 77;
        frequency(20000);
        volume(-500);
        pan(-300);
        IDirectSoundBuffer_SetCurrentPosition(b, 400);
        h = IDirectSound8_DuplicateSoundBuffer(ds, b, &d);
        IDirectSoundBuffer_GetCurrentPosition(d, &pos, NULL);
        IDirectSoundBuffer_GetStatus(d, &s);
        printf("DuplicateSoundBuffer: %08lx, position %lu, status %lx\n", (unsigned long)h, pos, s);
        b = d;
        all_three("the duplicate");
        frequency(0);
        volume(-7);
        pan(7);
        b = first;
        all_three("the original");
        h = IDirectSoundBuffer_GetFormat(b, &w, sizeof w, NULL);
        printf("GetFormat: %08lx, %lu Hz\n", (unsigned long)h, w.nSamplesPerSec);
        IDirectSoundBuffer_Release(d);
    }
    IDirectSoundBuffer_Release(b);

    printf("== playing\n");
    b = make(controls | DSBCAPS_GETCURRENTPOSITION2, 192000 * 4, 44100, 2, 16);
    start_clock();
    h = IDirectSoundBuffer_Play(b, 0, 0, DSBPLAY_LOOPING);
    printf("Play: %08lx\n", (unsigned long)h);
    speed(44100);
    frequency(22050);
    speed(22050);
    frequency(88200);
    speed(88200);
    frequency(200000);
    speed(200000);
    frequency(0);
    speed(44100);
    volume(-10000);
    pan(10000);
    speed(44100);
    h = IDirectSoundBuffer_Stop(b);
    printf("Stop: %08lx\n", (unsigned long)h);
    all_three("stopped");
    IDirectSoundBuffer_Release(clock_buffer);
    IDirectSoundBuffer_Release(b);

    printf("== mono\n");
    b = make(controls, 9600, 48000, 1, 8);
    all_three("new");
    pan(-10000);
    frequency(0);
    IDirectSoundBuffer_Release(b);
    IDirectSound8_Release(ds);
    return 0;
}
