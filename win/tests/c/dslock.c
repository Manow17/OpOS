/* DirectSound buffers' Lock and Unlock: one part and two (over the end),
   offsets and sizes in and out of range or not on a frame, the flags,
   missing result pointers, what Unlock accepts, locks held at the same
   time, buffers sharing their memory, and locking while playing. Every
   buffer that plays holds silence. */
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
static char *base;

/* Where `p` lies in the buffer, or a word for what is no such place. */
static const char *where(const void *p, char text[24])
{
    if (p == NULL)
        return "NULL";
    if (p == (void *)1)
        return "untouched";
    snprintf(text, 24, "+%ld", (long)((const char *)p - base));
    return text;
}

static void lock(const char *what, DWORD offset, DWORD bytes, DWORD flags)
{
    void *p = (void *)1, *q = (void *)1;
    DWORD n = 77, m = 77;
    char t[2][24];
    HRESULT h = IDirectSoundBuffer_Lock(b, offset, bytes, &p, &n, &q, &m, flags);
    printf("%s: Lock(%lu, %lu, %#lx): %08lx, %s %lu and %s %lu", what, offset, bytes, flags, (unsigned long)h, where(p, t[0]), n, where(q, t[1]), m);
    if (h == DS_OK) {
        h = IDirectSoundBuffer_Unlock(b, p, n, q, m);
        printf(", Unlock %08lx", (unsigned long)h);
    }
    printf("\n");
}

/* Lock and keep. */
static void hold(IDirectSoundBuffer *x, DWORD offset, DWORD bytes)
{
    void *p = NULL, *q = NULL;
    DWORD n = 0, m = 0;
    char t[2][24];
    HRESULT h = IDirectSoundBuffer_Lock(x, offset, bytes, &p, &n, &q, &m, 0);
    printf("  hold(%lu, %lu): %08lx, %s %lu and %s %lu\n", offset, bytes, (unsigned long)h, where(p, t[0]), n, where(q, t[1]), m);
}

/* Unlock by offsets; -1 is a NULL pointer. */
static void drop(IDirectSoundBuffer *x, long o1, DWORD n1, long o2, DWORD n2)
{
    HRESULT h = IDirectSoundBuffer_Unlock(x, o1 < 0 ? NULL : base + o1, n1, o2 < 0 ? NULL : base + o2, n2);
    printf("  Unlock(%ld, %lu, %ld, %lu): %08lx\n", o1, n1, o2, n2, (unsigned long)h);
}

static void fresh(DWORD bytes)
{
    void *p;
    DWORD n;
    if (b)
        IDirectSoundBuffer_Release(b);
    b = make(DSBCAPS_GLOBALFOCUS | DSBCAPS_GETCURRENTPOSITION2, bytes, 44100, 2, 16);
    IDirectSoundBuffer_Lock(b, 0, 0, &p, &n, NULL, NULL, DSBLOCK_ENTIREBUFFER);
    base = p;
    IDirectSoundBuffer_Unlock(b, p, n, NULL, 0);
}

static void contents(WORD bits)
{
    WAVEFORMATEX f = { WAVE_FORMAT_PCM, 1, 22050, 22050u * bits / 8, (WORD)(bits / 8), bits, 0 };
    DSBUFFERDESC d;
    memset(&d, 0, sizeof d);
    d.dwSize = sizeof d;
    d.dwFlags = DSBCAPS_GLOBALFOCUS;
    d.dwBufferBytes = 5000;
    d.lpwfxFormat = &f;
    IDirectSoundBuffer *x = NULL;
    HRESULT h = IDirectSound8_CreateSoundBuffer(ds, &d, &x, NULL);
    void *p;
    DWORD n = 0, zeros = 0;
    IDirectSoundBuffer_Lock(x, 0, 0, &p, &n, NULL, NULL, DSBLOCK_ENTIREBUFFER);
    for (DWORD i = 0; i < n; i++)
        zeros += ((BYTE *)p)[i] == 0;
    IDirectSoundBuffer_Unlock(x, p, n, NULL, 0);
    printf("a new %u-bit buffer: %08lx, %lu bytes, %lu of them 0\n", bits, (unsigned long)h, n, zeros);
    IDirectSoundBuffer_Release(x);
}

int main(void)
{
    void *p, *q;
    DWORD n, m;
    HRESULT h;
    device();
    contents(16);
    contents(8);

    printf("== parts\n");
    fresh(1000);
    lock("start", 0, 100, 0);
    lock("middle", 100, 200, 0);
    lock("over the end", 900, 200, 0);
    lock("to the end", 900, 100, 0);
    lock("all", 0, 1000, 0);
    lock("all from 100", 100, 1000, 0);
    lock("last frame", 996, 4, 0);
    lock("at the end", 1000, 10, 0);
    lock("past the end", 1004, 10, 0);
    lock("nothing", 0, 0, 0);
    lock("nothing at 100", 100, 0, 0);
    lock("nothing at the end", 1000, 0, 0);
    lock("too much", 0, 1001, 0);
    lock("far too much", 0, 0xffffffff, 0);
    lock("half a frame", 0, 10, 0);
    lock("a byte", 0, 1, 0);
    lock("odd offset", 3, 8, 0);
    lock("odd, over the end", 997, 10, 0);
    lock("last byte", 999, 1, 0);

    printf("== flags\n");
    lock("from the write cursor", 0, 100, DSBLOCK_FROMWRITECURSOR);
    lock("its offset ignored", 5000, 100, DSBLOCK_FROMWRITECURSOR);
    lock("nothing from there", 0, 0, DSBLOCK_FROMWRITECURSOR);
    lock("too much from there", 0, 1001, DSBLOCK_FROMWRITECURSOR);
    lock("entire", 0, 0, DSBLOCK_ENTIREBUFFER);
    lock("entire, bytes ignored", 0, 5000, DSBLOCK_ENTIREBUFFER);
    lock("entire from 100", 100, 100, DSBLOCK_ENTIREBUFFER);
    lock("entire past the end", 5000, 0, DSBLOCK_ENTIREBUFFER);
    lock("both flags", 100, 100, DSBLOCK_FROMWRITECURSOR | DSBLOCK_ENTIREBUFFER);
    lock("unknown flag", 0, 100, 4);
    lock("unknown flag", 0, 100, 0x80000000);
    h = IDirectSoundBuffer_SetCurrentPosition(b, 500);
    printf("SetCurrentPosition(500): %08lx\n", (unsigned long)h);
    lock("from the write cursor", 0, 100, DSBLOCK_FROMWRITECURSOR);
    lock("over the end from there", 77, 600, DSBLOCK_FROMWRITECURSOR);
    lock("both flags", 0, 0, DSBLOCK_FROMWRITECURSOR | DSBLOCK_ENTIREBUFFER);

    printf("== missing results\n");
    {
        char t[2][24];
        fresh(1000);
        p = q = (void *)1;
        n = m = 77;
        h = IDirectSoundBuffer_Lock(b, 0, 100, NULL, &n, &q, &m, 0);
        printf("no pointer: %08lx, %lu, %s %lu\n", (unsigned long)h, n, where(q, t[1]), m);
        h = IDirectSoundBuffer_Lock(b, 0, 100, &p, NULL, &q, &m, 0);
        printf("no size: %08lx, %s, %s %lu\n", (unsigned long)h, where(p, t[0]), where(q, t[1]), m);
        h = IDirectSoundBuffer_Lock(b, 0, 100, &p, &n, NULL, &m, 0);
        printf("no second pointer: %08lx, %s %lu, %lu\n", (unsigned long)h, where(p, t[0]), n, m);
        drop(b, 0, 100, -1, 0);
        h = IDirectSoundBuffer_Lock(b, 0, 100, &p, &n, &q, NULL, 0);
        printf("no second size: %08lx, %s %lu, %s\n", (unsigned long)h, where(p, t[0]), n, where(q, t[1]));
        drop(b, 0, 100, -1, 0);
        h = IDirectSoundBuffer_Lock(b, 0, 100, &p, &n, NULL, NULL, 0);
        printf("neither: %08lx, %s %lu\n", (unsigned long)h, where(p, t[0]), n);
        drop(b, 0, 100, -1, 0);
        h = IDirectSoundBuffer_Lock(b, 900, 200, &p, &n, NULL, NULL, 0);
        printf("neither, over the end: %08lx, %s %lu\n", (unsigned long)h, where(p, t[0]), n);
    }

    printf("== Unlock\n");
    fresh(1000);
    drop(b, 0, 100, -1, 0);
    drop(b, -1, 0, -1, 0);
    drop(b, -1, 100, -1, 0);
    drop(b, -1, 0, -1, 100);
    drop(b, 0, 0, -1, 0);
    hold(b, 900, 200);
    drop(b, 900, 100, 0, 100);
    drop(b, 900, 100, 0, 100);
    hold(b, 100, 200);
    drop(b, 104, 100, -1, 0);
    drop(b, 100, 20, -1, 0);
    drop(b, 100, 200, -1, 0);
    hold(b, 100, 200);
    drop(b, 100, 0, -1, 0);
    drop(b, 100, 200, -1, 0);
    hold(b, 100, 200);
    drop(b, 100, 5000, -1, 0);
    drop(b, 100, 200, -1, 0);
    hold(b, 900, 200);
    drop(b, 900, 100, -1, 0);
    hold(b, 900, 100);
    drop(b, 0, 100, 900, 100);

    printf("== two at once\n");
    fresh(1000);
    hold(b, 100, 100);
    hold(b, 200, 100);
    hold(b, 0, 100);
    hold(b, 99, 2);
    hold(b, 150, 10);
    hold(b, 50, 300);
    hold(b, 300, 100);
    drop(b, 100, 100, 300, 100);
    hold(b, 100, 100);
    hold(b, 400, 600);
    drop(b, 400, 600, 0, 100);
    lock("while others hold parts", 400, 700, 0);

    printf("== shared memory\n");
    {
        IDirectSoundBuffer *d = NULL;
        fresh(1000);
        h = IDirectSound8_DuplicateSoundBuffer(ds, b, &d);
        printf("DuplicateSoundBuffer: %08lx\n", (unsigned long)h);
        hold(d, 0, 1000);
        base[8] = 42; /* never played */
        drop(b, 0, 1000, -1, 0);
        hold(b, 0, 100);
        drop(d, 0, 1000, -1, 0);
        hold(b, 0, 100);
        printf("  the original sees %d\n", base[8]);
        base[8] = 0;
        hold(d, 0, 100);
        drop(b, 0, 100, -1, 0);
        IDirectSoundBuffer_Release(b);
        b = NULL;
        hold(d, 0, 100);
        drop(d, 0, 100, -1, 0);
        IDirectSoundBuffer_Release(d);
    }

    printf("== playing\n");
    fresh(176400);
    hold(b, 0, 400);
    h = IDirectSoundBuffer_Play(b, 0, 0, DSBPLAY_LOOPING);
    printf("Play with a lock held: %08lx\n", (unsigned long)h);
    drop(b, 0, 400, -1, 0);
    lock("start", 0, 400, 0);
    lock("all", 0, 176400, 0);
    lock("entire", 0, 0, DSBLOCK_ENTIREBUFFER);
    lock("over the end", 176000, 800, 0);
    for (int i = 0; i < 3; i++) {
        /* The part begins at the write cursor: between the one read
           before the lock and the one read after it. */
        DWORD before = 0, after = 0;
        Sleep(60);
        IDirectSoundBuffer_GetCurrentPosition(b, NULL, &before);
        h = IDirectSoundBuffer_Lock(b, 0, 176400, &p, &n, &q, &m, DSBLOCK_FROMWRITECURSOR);
        IDirectSoundBuffer_GetCurrentPosition(b, NULL, &after);
        DWORD at = (DWORD)((char *)p - base);
        BOOL ok = (at + 176400 - before) % 176400 <= (after + 176400 - before) % 176400;
        printf("from the write cursor: %08lx, ", (unsigned long)h);
        if (ok)
            printf("ok");
        else
            printf("far off: %lu, not in %lu..%lu", at, before, after);
        printf(", %lu bytes in all\n", n + m);
        IDirectSoundBuffer_Unlock(b, p, n, q, m);
    }
    h = IDirectSoundBuffer_Stop(b);
    printf("Stop: %08lx\n", (unsigned long)h);
    IDirectSoundBuffer_Release(b);
    IDirectSound8_Release(ds);
    return 0;
}
