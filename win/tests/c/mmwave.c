/* waveOut playing silence: the position, which starts at 0, moves, stands
   still in a pause and is exactly what was written once all is played;
   buffers done in the order written and no sooner than they are played;
   formats from 8-bit mono to 5.1 float; a buffer longer than any ring and
   many short ones; empty buffers; loops of one and of two headers, endless
   ones and waveOutBreakLoop; faster and slower playback; two devices at
   once. Times are only compared with wide bounds. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <mmreg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define RATE 44100u
#define FRAME 4u
#define MS(ms) ((DWORD)(RATE / 100 * (ms) / 10 * FRAME)) /* bytes */

static WAVEFORMATEX format = {WAVE_FORMAT_PCM, 2, RATE, RATE * FRAME, FRAME, 16, 0};
static char silence[1 << 19];
static WAVEHDR d[64];
static HWAVEOUT h;

static const char *yes(int b)
{
    return b ? "yes" : "no";
}

static double now(void)
{
    LARGE_INTEGER c, f;
    QueryPerformanceCounter(&c);
    QueryPerformanceFrequency(&f);
    return c.QuadPart * 1000.0 / f.QuadPart;
}

static DWORD position(HWAVEOUT x)
{
    MMTIME t;
    MMRESULT r;
    t.wType = TIME_BYTES;
    r = waveOutGetPosition(x, &t, sizeof t);
    if (r || t.wType != TIME_BYTES) {
        /* Windows takes the device away when its settings change. */
        printf("  no position: %u\n", r);
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the sound output went away\n");
        exit(1);
    }
    return t.u.cb;
}

static WAVEHDR *ready(int i, DWORD bytes, DWORD flags, DWORD loops)
{
    memset(&d[i], 0, sizeof d[i]);
    d[i].lpData = silence;
    d[i].dwBufferLength = bytes;
    waveOutPrepareHeader(h, &d[i], sizeof d[i]);
    d[i].dwFlags |= flags;
    d[i].dwLoops = loops;
    return &d[i];
}

static void put(int i, DWORD bytes, DWORD flags, DWORD loops)
{
    UINT r = waveOutWrite(h, ready(i, bytes, flags, loops), sizeof(WAVEHDR));
    if (r)
        printf("  waveOutWrite: %u\n", r);
}

/* Waits for a header, then says how long after `since` it was done. */
static double finished(int i, double since)
{
    double begin = now();
    while (!(d[i].dwFlags & WHDR_DONE) && now() - begin < 5000)
        Sleep(1);
    if (!(d[i].dwFlags & WHDR_DONE))
        printf("  header %d was not done\n", i);
    return now() - since;
}

/* Waits until the position is what was written, and prints it. */
static void settled(const char *what, DWORD bytes)
{
    double begin = now();
    while (position(h) != bytes && now() - begin < 2000)
        Sleep(5);
    DWORD p = position(h);
    printf("  %s: position %lu, as written: %s\n", what, (unsigned long)p, yes(p == bytes));
}

static void playing(void)
{
    double begin;
    DWORD p, q;
    int late, back = 0, early = 0;
    printf("one buffer\n");
    printf("  at first: %lu\n", (unsigned long)position(h));
    begin = now();
    put(0, MS(300), 0, 0);
    p = 0;
    late = 0;
    while (!(d[0].dwFlags & WHDR_DONE) && now() - begin < 5000) {
        q = position(h);
        back |= q < p;
        late |= q > 0 && q < MS(300);
        early |= q / FRAME > (now() - begin + 20) * RATE / 1000;
        p = q;
        Sleep(1);
    }
    printf("  went back: %s, moved: %s, ahead of the clock: %s\n", yes(back), yes(late), yes(early));
    printf("  not done too soon: %s, flags %lx\n", yes(finished(0, begin) > 270), (unsigned long)d[0].dwFlags);
    settled("one", MS(300));

    printf("many buffers\n");
    waveOutReset(h);
    printf("  after a reset: %lu\n", (unsigned long)position(h));
    begin = now();
    for (int i = 0; i < 40; i++)
        put(i, MS(10), 0, 0);
    int in_order = 1;
    for (int i = 0; i < 40; i++) {
        /* When one is done, those before it are. */
        finished(i, 0);
        for (int j = 39; j > 0; j--)
            if ((d[j].dwFlags & WHDR_DONE) && !(d[j - 1].dwFlags & WHDR_DONE))
                in_order = 0;
    }
    printf("  in order: %s, not too soon: %s\n", yes(in_order), yes(now() - begin > 360));
    settled("forty", 40 * MS(10));

    printf("empty buffers\n");
    waveOutReset(h);
    put(0, 0, 0, 0);
    put(1, MS(20), 0, 0);
    put(2, 0, 0, 0);
    put(3, MS(20), 0, 0);
    finished(0, 0);
    finished(1, 0);
    finished(2, 0);
    finished(3, 0);
    settled("two of four", MS(40));

    printf("a header written again, not prepared again\n");
    waveOutReset(h);
    put(0, MS(20), 0, 0);
    finished(0, 0);
    printf("  %u", waveOutWrite(h, &d[0], sizeof d[0]));
    finished(0, 0);
    printf(", flags %lx\n", (unsigned long)d[0].dwFlags);
    settled("twice", MS(40));
}

static void pausing(void)
{
    DWORD p, q;
    double begin;
    UINT r;
    printf("a pause\n");
    waveOutReset(h);
    begin = now();
    put(0, MS(500), 0, 0);
    while (position(h) == 0 && now() - begin < 3000)
        Sleep(5);
    r = waveOutPause(h);
    p = position(h);
    Sleep(150);
    q = position(h);
    printf("  pause: %u, inside the buffer: %s, stands still: %s, done: %s\n", r, yes(p > 0 && p < MS(500)), yes(p == q), yes(d[0].dwFlags & WHDR_DONE));
    r = waveOutPause(h);
    printf("  again: %u", r);
    begin = now();
    r = waveOutRestart(h);
    double took = finished(0, begin);
    printf(", restart: %u, the rest was played: %s\n", r, yes(took > (MS(500) - q) / (RATE * FRAME / 1000.0) - 40));
    settled("all", MS(500));
    r = waveOutRestart(h);
    printf("  restart without a pause: %u\n", r);

    printf("a pause before the first buffer\n");
    waveOutReset(h);
    waveOutPause(h);
    put(0, MS(50), 0, 0);
    Sleep(200);
    printf("  position %lu, flags %lx\n", (unsigned long)position(h), (unsigned long)d[0].dwFlags);
    waveOutRestart(h);
    finished(0, 0);
    settled("restarted", MS(50));
}

static void looping(void)
{
    static const DWORD loops[] = {0, 1, 2, 5};
    double begin;
    UINT r;
    printf("loops\n");
    for (int i = 0; i < 4; i++) {
        DWORD times = loops[i] ? loops[i] : 1;
        waveOutReset(h);
        begin = now();
        put(0, MS(40), WHDR_BEGINLOOP | WHDR_ENDLOOP, loops[i]);
        double took = finished(0, begin);
        printf("  %lu times: not too soon %s, flags %lx, dwLoops %lu\n", (unsigned long)loops[i], yes(took > times * 40 - 30), (unsigned long)d[0].dwFlags, (unsigned long)d[0].dwLoops);
        settled("then", times * MS(40));
    }

    printf("a loop of two headers between two others\n");
    waveOutReset(h);
    begin = now();
    put(0, MS(50), 0, 0);
    put(1, MS(50), WHDR_BEGINLOOP, 3);
    put(2, MS(50), WHDR_ENDLOOP, 0);
    put(3, MS(50), 0, 0);
    finished(0, begin);
    double first = finished(1, begin);
    double second = finished(2, begin);
    double last = finished(3, begin);
    printf("  each after its last time: %s %s %s\n", yes(first > 270), yes(second > 320), yes(last > 370));
    settled("eight", 8 * MS(50));

    printf("a loop that begins and does not end\n");
    waveOutReset(h);
    put(0, MS(20), WHDR_BEGINLOOP, 3);
    put(1, MS(20), 0, 0);
    Sleep(200);
    printf("  flags %lx %lx, position %lu", (unsigned long)d[0].dwFlags, (unsigned long)d[1].dwFlags, (unsigned long)position(h));
    r = waveOutClose(h);
    printf(", close %u\n", r);
    waveOutReset(h);
    printf("  reset: flags %lx %lx\n", (unsigned long)d[0].dwFlags, (unsigned long)d[1].dwFlags);

    printf("loops that begin where another one has not ended\n");
    for (int i = 0; i < 3; i++) {
        waveOutReset(h);
        put(0, MS(20), WHDR_BEGINLOOP, i ? 3 : 1);
        if (i == 2) {
            Sleep(100);
            printf("  break: %u\n", waveOutBreakLoop(h));
        }
        put(1, MS(20), WHDR_BEGINLOOP | WHDR_ENDLOOP, 4);
        finished(0, 0);
        finished(1, 0);
        settled(i == 0 ? "one time" : i == 1 ? "three times" : "broken", (i == 1 ? 9 : 5) * MS(20));
    }

    printf("one that ends and does not begin\n");
    waveOutReset(h);
    put(0, MS(20), WHDR_ENDLOOP, 3);
    finished(0, 0);
    settled("once", MS(20));

    printf("an endless one\n");
    waveOutReset(h);
    put(0, MS(50), WHDR_BEGINLOOP | WHDR_ENDLOOP, 0xFFFFFFFF);
    put(1, MS(50), 0, 0);
    Sleep(250);
    begin = now();
    while (position(h) <= MS(50) && now() - begin < 3000)
        Sleep(5);
    printf("  more than once: %s, done: %s", yes(position(h) > MS(50)), yes(d[0].dwFlags & WHDR_DONE));
    r = waveOutBreakLoop(h);
    printf(", break: %u\n", r);
    finished(0, 0);
    finished(1, 0);
    begin = now();
    DWORD p = position(h), q;
    for (;;) {
        Sleep(50);
        q = position(h);
        if (q == p || now() - begin > 2000)
            break;
        p = q;
    }
    printf("  whole buffers were played: %s, dwLoops %lx\n", yes(p % MS(50) == 0 && p >= 3 * MS(50)), (unsigned long)d[0].dwLoops);
    r = waveOutBreakLoop(h);
    printf("  break without a loop: %u\n", r);
}

static void speeds(void)
{
    static const DWORD rates[] = {0x20000, 0x8000};
    printf("playback rates\n");
    for (int i = 0; i < 2; i++) {
        waveOutReset(h);
        UINT r = waveOutSetPlaybackRate(h, rates[i]);
        double begin = now();
        /* Two seconds take one, or a fifth of a second twice that. */
        DWORD bytes = i ? MS(200) : MS(2000);
        put(0, bytes, 0, 0);
        double took = finished(0, begin);
        printf("  %lx: %u, not too soon %s, not too late %s\n", (unsigned long)rates[i], r, yes(took > (i ? 360 : 900)), yes(i || took < 1700));
        settled("then", bytes);
    }
    waveOutSetPlaybackRate(h, 0x10000);
}

static void formats(void)
{
    static const GUID pcm = {1, 0, 0x10, {0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71}};
    static const struct {
        const char *what;
        WORD tag, channels, bits;
        DWORD rate, mask;
    } kinds[] = {
        {"8-bit mono", 1, 1, 8, 11025, 0},
        {"8-bit stereo", 1, 2, 8, 22050, 0},
        {"16-bit mono", 1, 1, 16, 8000, 0},
        {"24-bit stereo", 1, 2, 24, 48000, 0},
        {"32-bit stereo", 1, 2, 32, 96000, 0},
        {"float stereo", 3, 2, 32, 48000, 0},
        {"24-bit extensible", 1, 2, 24, 48000, 3},
        {"5.1 float", 3, 6, 32, 48000, 0x3F},
        {"7.1", 1, 8, 16, 48000, 0x63F},
    };
    printf("formats\n");
    for (int i = 0; i < 9; i++) {
        WAVEFORMATEXTENSIBLE f;
        memset(&f, 0, sizeof f);
        f.Format.wFormatTag = kinds[i].mask ? WAVE_FORMAT_EXTENSIBLE : kinds[i].tag;
        f.Format.nChannels = kinds[i].channels;
        f.Format.nSamplesPerSec = kinds[i].rate;
        f.Format.wBitsPerSample = kinds[i].bits;
        f.Format.nBlockAlign = (WORD)(kinds[i].channels * kinds[i].bits / 8);
        f.Format.nAvgBytesPerSec = kinds[i].rate * f.Format.nBlockAlign;
        if (kinds[i].mask) {
            f.Format.cbSize = 22;
            f.Samples.wValidBitsPerSample = kinds[i].bits;
            f.dwChannelMask = kinds[i].mask;
            f.SubFormat = pcm;
            f.SubFormat.Data1 = kinds[i].tag;
        }
        memset(silence, kinds[i].bits == 8 ? 0x80 : 0, sizeof silence);
        UINT r = waveOutOpen(&h, WAVE_MAPPER, &f.Format, 0, 0, 0);
        printf("  %s: %u\n", kinds[i].what, r);
        if (r)
            continue;
        DWORD bytes = kinds[i].rate / 20 * f.Format.nBlockAlign;
        put(0, bytes, 0, 0);
        put(1, bytes, 0, 0);
        finished(0, 0);
        finished(1, 0);
        settled("two", 2 * bytes);
        r = waveOutClose(h);
        if (r)
            printf("  close: %u\n", r);
    }
    memset(silence, 0, sizeof silence);
}

static void together(void)
{
    HWAVEOUT x[2];
    WAVEHDR e[2];
    UINT r, r2;
    printf("two devices at once\n");
    r = waveOutOpen(&x[0], 0, &format, 0, 0, 0);
    r2 = waveOutOpen(&x[1], WAVE_MAPPER, &format, 0, 0, 0);
    printf("  open: %u %u, two handles: %s\n", r, r2, yes(x[0] != x[1]));
    memset(e, 0, sizeof e);
    for (int i = 0; i < 2; i++) {
        e[i].lpData = silence;
        e[i].dwBufferLength = MS(100) * (i + 1);
        waveOutPrepareHeader(x[i], &e[i], sizeof e[i]);
        waveOutWrite(x[i], &e[i], sizeof e[i]);
    }
    double begin = now();
    while (now() - begin < 5000 && (position(x[0]) != MS(100) || position(x[1]) != MS(200) || !(e[0].dwFlags & e[1].dwFlags & WHDR_DONE)))
        Sleep(5);
    printf("  positions %lu %lu, flags %lx %lx\n", (unsigned long)position(x[0]), (unsigned long)position(x[1]), (unsigned long)e[0].dwFlags, (unsigned long)e[1].dwFlags);
    r = waveOutClose(x[0]);
    r2 = waveOutClose(x[1]);
    printf("  close: %u %u\n", r, r2);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    if (waveOutGetNumDevs() == 0)
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound output here\n");
    if (waveOutOpen(&h, 0, &format, 0, 0, 0) != 0) {
        printf("waveOutOpen failed\n");
        return 1;
    }
    playing();
    pausing();
    looping();
    speeds();
    UINT r = waveOutClose(h);
    printf("close: %u\n", r);
    formats();
    together();
    return 0;
}
