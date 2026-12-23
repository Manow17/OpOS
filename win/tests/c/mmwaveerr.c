/* waveOut's errors: what waveOutOpen refuses and in which order it looks,
   what it leaves in the handle; the capabilities (sizes, ids, open handles);
   headers of wrong sizes, flags and states; positions asked in every
   TIME_*; pitch and playback rate; ids, messages, and every function on
   handles that are not open. Nothing but silence is played. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

#define BAD ((HWAVEOUT)0x1234)

static WAVEFORMATEX good = {WAVE_FORMAT_PCM, 2, 44100, 176400, 4, 16, 0};
static WAVEFORMATEX bad = {WAVE_FORMAT_PCM, 3, 44100, 176400, 4, 16, 0};
static char silence[17640];
static HWAVEOUT h;

static void open_as(const char *what, UINT id, const WAVEFORMATEX *f, DWORD_PTR callback, DWORD flags)
{
    HWAVEOUT out = BAD;
    UINT r = waveOutOpen(&out, id, f, callback, 0, flags);
    printf("  %s: %u, handle %s\n", what, r, out == BAD ? "kept" : out ? "set" : "NULL");
    if (r == 0 && out != BAD) {
        r = waveOutClose(out);
        if (r)
            printf("    close: %u\n", r);
    }
}

static void opening(void)
{
    UINT r;
    HWND gone = (HWND)(ULONG_PTR)0x7654321;
    printf("waveOutOpen\n");
    open_as("device 0", 0, &good, 0, 0);
    open_as("the mapper", WAVE_MAPPER, &good, 0, 0);
    open_as("a query", 0, &good, 0, WAVE_FORMAT_QUERY);
    open_as("device 99", 99, &good, 0, 0);
    open_as("device 99, a query", 99, &good, 0, WAVE_FORMAT_QUERY);
    open_as("device -2", (UINT)-2, &good, 0, 0);
    open_as("device 99, mapped", 99, &good, 0, WAVE_MAPPED);
    open_as("the mapper, mapped", WAVE_MAPPER, &good, 0, WAVE_MAPPED);
    open_as("sync allowed", 0, &good, 0, WAVE_ALLOWSYNC);
    open_as("no format", 0, NULL, 0, 0);
    open_as("no format, a query", 0, NULL, 0, WAVE_FORMAT_QUERY);
    open_as("no format, device 99", 99, NULL, 0, 0);
    open_as("bad format, device 99", 99, &bad, 0, 0);
    open_as("no function", 0, &good, 0, CALLBACK_FUNCTION);
    open_as("no window", 0, &good, 0, CALLBACK_WINDOW);
    open_as("no thread", 0, &good, 0, CALLBACK_THREAD);
    open_as("no event", 0, &good, 0, CALLBACK_EVENT);
    open_as("a window that is none", 0, &good, (DWORD_PTR)gone, CALLBACK_WINDOW);
    open_as("the same, a query", 0, &good, (DWORD_PTR)gone, CALLBACK_WINDOW | WAVE_FORMAT_QUERY);
    open_as("the same, bad format", 0, &bad, (DWORD_PTR)gone, CALLBACK_WINDOW);
    open_as("the same, device 99", 99, &good, (DWORD_PTR)gone, CALLBACK_WINDOW);
    open_as("a callback of no kind", 0, &good, 0x1234, 0);
    open_as("callback kind 6", 0, &good, 0, 0x60000);
    r = waveOutOpen(NULL, 0, &good, 0, 0, 0);
    printf("  nowhere for the handle: %u", r);
    r = waveOutOpen(NULL, 99, &bad, 0, 0, 0);
    printf(", nor a device: %u", r);
    r = waveOutOpen(NULL, 0, &good, 0, 0, WAVE_FORMAT_QUERY);
    printf(", a query: %u\n", r);
}

static void capabilities(void)
{
    static const UINT sizes[] = {0, 1, 40, 52, 80, 84, 200};
    BYTE room[256];
    WAVEOUTCAPSW w;
    WAVEOUTCAPSA a;
    UINT r, ra;
    printf("waveOutGetDevCaps\n");
    for (int i = 0; i < 7; i++) {
        r = waveOutGetDevCapsW(0, (WAVEOUTCAPSW *)room, sizes[i]);
        ra = waveOutGetDevCapsA(0, (WAVEOUTCAPSA *)room, sizes[i]);
        printf("  size %u: %u %u\n", sizes[i], r, ra);
    }
    memset(&a, 0x55, sizeof a);
    waveOutGetDevCapsA(0, &a, 1);
    printf("  one byte alone is written: %s\n", ((BYTE *)&a)[0] != 0x55 && ((BYTE *)&a)[1] == 0x55 ? "yes" : "no");
    for (int i = 0; i < 3; i++) {
        UINT_PTR id = i == 0 ? 0 : i == 1 ? WAVE_MAPPER : (UINT_PTR)-1;
        memset(&w, 0, sizeof w);
        memset(&a, 0, sizeof a);
        r = waveOutGetDevCapsW(id, &w, sizeof w);
        ra = waveOutGetDevCapsA(id, &a, sizeof a);
        printf("  %s: %u %u, formats %lx %lx, channels %u %u, support %lx %lx, a name %d %d\n", i ? "the mapper" : "0", r, ra, (unsigned long)w.dwFormats, (unsigned long)a.dwFormats, w.wChannels, a.wChannels, (unsigned long)w.dwSupport, (unsigned long)a.dwSupport, w.szPname[0] != 0, a.szPname[0] != 0);
    }
    r = waveOutGetDevCapsW(99, &w, sizeof w);
    ra = waveOutGetDevCapsA(99, &a, sizeof a);
    printf("  99: %u %u", r, ra);
    r = waveOutGetDevCapsW(99, NULL, sizeof w);
    ra = waveOutGetDevCapsA(0, NULL, sizeof a);
    printf(", NULL: %u %u", r, ra);
    r = waveOutGetDevCapsW(99, NULL, 0);
    ra = waveOutGetDevCapsA(99, NULL, 0);
    printf(", NULL of 0: %u %u\n", r, ra);
    r = waveOutGetDevCapsW((UINT_PTR)h, &w, sizeof w);
    printf("  an open device: %u, channels %u\n", r, w.wChannels);
}

static WAVEHDR header(DWORD bytes, DWORD flags)
{
    WAVEHDR d;
    memset(&d, 0, sizeof d);
    d.lpData = silence;
    d.dwBufferLength = bytes;
    d.dwFlags = flags;
    return d;
}

static void headers(void)
{
    static const UINT sizes[] = {0, 32, 47, 48, 100};
    static const DWORD flags[] = {0, 1, 3, 4, 8, 0xC, 0x10, 0x1C, 0x1F, 0x20, 0x100, 0x80000000};
    static const DWORD written[] = {0, 0x10, 0x12, 0x22, 0x102};
    WAVEHDR d;
    UINT r, r2, r3;
    printf("headers\n");
    for (int i = 0; i < 5; i++) {
        d = header(4, 0);
        r = waveOutPrepareHeader(h, &d, sizes[i]);
        r2 = waveOutUnprepareHeader(h, &d, sizes[i]);
        d.dwFlags = 0;
        r3 = waveOutWrite(h, &d, sizes[i]);
        printf("  size %u: %u %u, unprepared %u\n", sizes[i], r, r2, r3);
    }
    for (int i = 0; i < 12; i++) {
        d = header(4, flags[i]);
        r = waveOutPrepareHeader(h, &d, sizeof d);
        DWORD after = d.dwFlags;
        r2 = waveOutUnprepareHeader(h, &d, sizeof d);
        printf("  flags %lx: prepared %u, %lx, unprepared %u, %lx\n", (unsigned long)flags[i], r, (unsigned long)after, r2, (unsigned long)d.dwFlags);
    }
    for (int i = 0; i < 5; i++) {
        d = header(4, written[i]);
        r = waveOutWrite(h, &d, sizeof d);
        d = header(4, written[i]);
        r2 = waveOutWrite(BAD, &d, sizeof d);
        printf("  flags %lx: written %u, to a bad handle %u\n", (unsigned long)written[i], r, r2);
    }
    r = waveOutPrepareHeader(h, NULL, sizeof d);
    r2 = waveOutUnprepareHeader(h, NULL, sizeof d);
    r3 = waveOutWrite(h, NULL, sizeof d);
    printf("  NULL: %u %u %u\n", r, r2, r3);
    r = waveOutPrepareHeader(BAD, NULL, sizeof d);
    r2 = waveOutUnprepareHeader(BAD, NULL, sizeof d);
    r3 = waveOutWrite(BAD, NULL, sizeof d);
    printf("  NULL, bad handle: %u %u %u\n", r, r2, r3);
    d = header(4, 0);
    r = waveOutPrepareHeader(BAD, &d, sizeof d);
    r2 = waveOutUnprepareHeader(BAD, &d, sizeof d);
    printf("  bad handle: %u %u", r, r2);
    waveOutPrepareHeader(h, &d, sizeof d);
    r = waveOutPrepareHeader(BAD, &d, sizeof d);
    r2 = waveOutWrite(BAD, &d, sizeof d);
    r3 = waveOutUnprepareHeader(BAD, &d, sizeof d);
    printf(", once prepared: %u %u %u\n", r, r2, r3);
    waveOutUnprepareHeader(h, &d, sizeof d);

    /* A header in the queue of a paused device. */
    d = header(sizeof silence, 0);
    waveOutPrepareHeader(h, &d, sizeof d);
    waveOutPause(h);
    r = waveOutWrite(h, &d, sizeof d);
    printf("  queued: %u, flags %lx", r, (unsigned long)d.dwFlags);
    r = waveOutWrite(h, &d, sizeof d);
    r2 = waveOutUnprepareHeader(h, &d, sizeof d);
    r3 = waveOutPrepareHeader(h, &d, sizeof d);
    printf("; again: written %u, unprepared %u, prepared %u", r, r2, r3);
    r = waveOutClose(h);
    printf(", close %u\n", r);
    r = waveOutReset(h);
    printf("  reset: %u, flags %lx", r, (unsigned long)d.dwFlags);
    r = waveOutUnprepareHeader(h, &d, sizeof d);
    printf(", unprepared %u, flags %lx\n", r, (unsigned long)d.dwFlags);
}

static void positions(void)
{
    static const UINT kinds[] = {0, TIME_MS, TIME_SAMPLES, 3, TIME_BYTES, 5, TIME_SMPTE, TIME_MIDI, TIME_TICKS, 0x7F};
    WAVEHDR d = header(sizeof silence, 0);
    MMTIME t;
    UINT r, r2, r3;
    printf("waveOutGetPosition\n");
    waveOutPrepareHeader(h, &d, sizeof d);
    waveOutWrite(h, &d, sizeof d);
    for (int i = 0; i < 500; i++) {
        t.wType = TIME_BYTES;
        waveOutGetPosition(h, &t, sizeof t);
        if (t.u.cb == sizeof silence && (d.dwFlags & WHDR_DONE))
            break;
        Sleep(10);
    }
    for (int i = 0; i < 10; i++) {
        memset(&t, 0x55, sizeof t);
        t.wType = kinds[i];
        r = waveOutGetPosition(h, &t, sizeof t);
        printf("  type %x: %u, type %x, %lu\n", kinds[i], r, t.wType, (unsigned long)t.u.cb);
    }
    t.wType = TIME_BYTES;
    r = waveOutGetPosition(h, &t, 0);
    r2 = waveOutGetPosition(h, &t, 4);
    r3 = waveOutGetPosition(h, &t, 100);
    printf("  sizes 0, 4, 100: %u %u %u\n", r, r2, r3);
    r = waveOutGetPosition(h, NULL, sizeof t);
    r2 = waveOutGetPosition(BAD, NULL, sizeof t);
    r3 = waveOutGetPosition(BAD, &t, sizeof t);
    printf("  NULL %u, both %u, bad handle %u\n", r, r2, r3);
    waveOutUnprepareHeader(h, &d, sizeof d);
}

static void rates(void)
{
    static const DWORD tried[] = {0x8000, 0x18000, 0x20000, 0x40000, 0x4000, 0, 0x10000};
    DWORD v = 0;
    UINT r, r2;
    printf("pitch and rate\n");
    r = waveOutGetPitch(h, &v);
    r2 = waveOutSetPitch(h, 0x10000);
    printf("  pitch: %u %u", r, r2);
    r = waveOutGetPitch(h, NULL);
    r2 = waveOutGetPitch(BAD, NULL);
    printf(", NULL %u %u", r, r2);
    r = waveOutGetPitch(BAD, &v);
    r2 = waveOutSetPitch(BAD, 0x10000);
    printf(", bad handle %u %u\n", r, r2);
    r = waveOutGetPlaybackRate(h, &v);
    printf("  rate: %u, %lx\n", r, (unsigned long)v);
    for (int i = 0; i < 7; i++) {
        r = waveOutSetPlaybackRate(h, tried[i]);
        r2 = waveOutGetPlaybackRate(h, &v);
        printf("  rate %lx: %u %u, %lx\n", (unsigned long)tried[i], r, r2, (unsigned long)v);
    }
    r = waveOutGetPlaybackRate(h, NULL);
    r2 = waveOutGetPlaybackRate(BAD, NULL);
    printf("  NULL %u %u", r, r2);
    r = waveOutGetPlaybackRate(BAD, &v);
    r2 = waveOutSetPlaybackRate(BAD, 0x10000);
    printf(", bad handle %u %u\n", r, r2);
}

static void others(void)
{
    UINT id = 77, r, r2, r3;
    HWAVEOUT mapped = NULL;
    DWORD one = 7, two = 7;
    printf("ids and messages\n");
    r = waveOutGetID(h, &id);
    printf("  id: %u, %d", r, (int)id);
    waveOutOpen(&mapped, WAVE_MAPPER, &good, 0, 0, 0);
    r = waveOutGetID(mapped, &id);
    printf(", the mapper's %u, %d\n", r, (int)id);
    waveOutClose(mapped);
    id = 77;
    r = waveOutGetID(h, NULL);
    r2 = waveOutGetID(BAD, &id);
    r3 = waveOutGetID(BAD, NULL);
    printf("  id: NULL %u, bad handle %u, both %u, left at %u\n", r, r2, r3, id);
    r = waveOutMessage(h, 0x9999, 0, 0);
    r2 = waveOutMessage(NULL, 0x9999, 0, 0);
    r3 = waveOutMessage(BAD, 0x9999, 0, 0);
    printf("  an unknown message: open %u, device 0 %u, bad %u\n", r, r2, r3);
    r = waveOutMessage((HWAVEOUT)(INT_PTR)-1, 0x2015, (DWORD_PTR)&one, (DWORD_PTR)&two); /* DRVM_MAPPER_PREFERRED_GET */
    printf("  the preferred device: %u, %lu, flags %lu", r, (unsigned long)one, (unsigned long)two);
    r = waveOutMessage((HWAVEOUT)(INT_PTR)-1, 0x2015, 0, 0);
    r2 = waveOutMessage(NULL, 0x2015, (DWORD_PTR)&one, (DWORD_PTR)&two);
    printf("; nowhere to write %u, of device 0 %u\n", r, r2);
}

static void not_open(const char *what, HWAVEOUT x)
{
    UINT id, r[6];
    r[0] = waveOutPause(x);
    r[1] = waveOutRestart(x);
    r[2] = waveOutReset(x);
    r[3] = waveOutBreakLoop(x);
    r[4] = waveOutGetID(x, &id);
    r[5] = waveOutClose(x);
    printf("  %s: %u %u %u %u %u %u\n", what, r[0], r[1], r[2], r[3], r[4], r[5]);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    if (waveOutGetNumDevs() == 0)
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound output here\n");
    opening();
    if (waveOutOpen(&h, 0, &good, 0, 0, 0) != 0)
        return 1;
    capabilities();
    headers();
    positions();
    rates();
    others();
    printf("pause, restart, reset, break, id, close\n");
    UINT r = waveOutClose(h);
    printf("  close: %u\n", r);
    not_open("closed", h);
    not_open("NULL", NULL);
    not_open("bad", BAD);
    not_open("-1", (HWAVEOUT)(INT_PTR)-1);
    return 0;
}
