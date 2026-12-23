/* Creating DirectSound buffers: CreateSoundBuffer's flags, sizes, wave
   formats (WAVEFORMATEX and WAVEFORMATEXTENSIBLE) and descriptions, with
   the error each mistake gives and what it leaves in the caller's pointer,
   on IDirectSound and on IDirectSound8 (which refuse and fill buffers
   differently); a new buffer's caps, format, contents, controls and
   status; the primary buffer; and DuplicateSoundBuffer.

   Left out: DSSCL_EXCLUSIVE and DSSCL_WRITEPRIMARY (they take the sound
   card from other programs), the undocumented flag 0x2000, calls on
   buffers whose device is gone (they read freed memory on Windows), and
   the positions of playing buffers (timing). Only silence is played. */
// libs: dsound dxguid user32 ole32
#define _CRT_SECURE_NO_WARNINGS
#define COBJMACROS
#include <windows.h>
#include <mmsystem.h>
#include <mmreg.h>
#include <dsound.h>
#include <stdio.h>
#include <string.h>

#ifndef DSBCAPS_TRUEPLAYPOSITION
#define DSBCAPS_TRUEPLAYPOSITION 0x00080000
#endif

#define SUBTYPE(tag) {tag, 0x0000, 0x0010, {0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71}}
static const GUID sub_pcm = SUBTYPE(1), sub_adpcm = SUBTYPE(2), sub_float = SUBTYPE(3);
static const GUID unknown = {0x12345678, 0x1234, 0x1234, {1, 2, 3, 4, 5, 6, 7, 8}};
static const GUID zero;

#define UNTOUCHED ((void *)(ULONG_PTR)0x1111)

/* The two devices the tests use: from DirectSoundCreate and from 8. */
static IDirectSound *dev[2];
static const char *const dev_name[2] = {"DS", "DS8"};

static const char *state(void *p)
{
    return p == UNTOUCHED ? "untouched" : p ? "set" : "NULL";
}

static void show(const char *what, HRESULT h)
{
    printf("%s: %08lx\n", what, (unsigned long)h);
}

static WAVEFORMATEX wave(int tag, int channels, DWORD rate, int bits)
{
    WAVEFORMATEX w;
    memset(&w, 0, sizeof w);
    w.wFormatTag = (WORD)tag;
    w.nChannels = (WORD)channels;
    w.nSamplesPerSec = rate;
    w.wBitsPerSample = (WORD)bits;
    w.nBlockAlign = (WORD)(channels * bits / 8);
    w.nAvgBytesPerSec = rate * w.nBlockAlign;
    return w;
}

static WAVEFORMATEXTENSIBLE wave_ext(int channels, DWORD rate, int bits, int valid, DWORD mask, const GUID *sub)
{
    WAVEFORMATEXTENSIBLE x;
    memset(&x, 0, sizeof x);
    x.Format = wave(WAVE_FORMAT_EXTENSIBLE, channels, rate, bits);
    x.Format.cbSize = 22;
    x.Samples.wValidBitsPerSample = (WORD)valid;
    x.dwChannelMask = mask;
    x.SubFormat = *sub;
    return x;
}

static HRESULT create(int k, DWORD flags, DWORD bytes, void *format, IDirectSoundBuffer **b)
{
    DSBUFFERDESC d;
    memset(&d, 0, sizeof d);
    d.dwSize = sizeof d;
    d.dwFlags = flags;
    d.dwBufferBytes = bytes;
    d.lpwfxFormat = format;
    *b = UNTOUCHED;
    return IDirectSound_CreateSoundBuffer(dev[k], &d, b, NULL);
}

/* One attempt on both devices: "what: result | result". */
static void attempt(const char *what, DWORD flags, DWORD bytes, void *format)
{
    printf("%s:", what);
    for (int k = 0; k < 2; k++) {
        IDirectSoundBuffer *b;
        HRESULT h = create(k, flags, bytes, format, &b);
        printf("%s %08lx ", k ? " |" : "", (unsigned long)h);
        if (h) {
            printf("%s", state(b));
        } else {
            DSBCAPS c;
            memset(&c, 0, sizeof c);
            c.dwSize = sizeof c;
            IDirectSoundBuffer_GetCaps(b, &c);
            printf("%05lx %lu", c.dwFlags, c.dwBufferBytes);
            IDirectSoundBuffer_Release(b);
        }
    }
    printf("\n");
}

static const struct {
    const char *name;
    DWORD flag;
} flags[] = {
    {"PRIMARY", DSBCAPS_PRIMARYBUFFER},
    {"STATIC", DSBCAPS_STATIC},
    {"LOCHARDWARE", DSBCAPS_LOCHARDWARE},
    {"LOCSOFTWARE", DSBCAPS_LOCSOFTWARE},
    {"3D", DSBCAPS_CTRL3D},
    {"FREQUENCY", DSBCAPS_CTRLFREQUENCY},
    {"PAN", DSBCAPS_CTRLPAN},
    {"VOLUME", DSBCAPS_CTRLVOLUME},
    {"NOTIFY", DSBCAPS_CTRLPOSITIONNOTIFY},
    {"FX", DSBCAPS_CTRLFX},
    {"STICKY", DSBCAPS_STICKYFOCUS},
    {"GLOBAL", DSBCAPS_GLOBALFOCUS},
    {"POSITION2", DSBCAPS_GETCURRENTPOSITION2},
    {"MUTE3D", DSBCAPS_MUTE3DATMAXDISTANCE},
    {"LOCDEFER", DSBCAPS_LOCDEFER},
    {"TRUEPLAY", DSBCAPS_TRUEPLAYPOSITION},
};
#define FLAGS (int)(sizeof flags / sizeof flags[0])

static void all_flags(void)
{
    WAVEFORMATEX mono = wave(WAVE_FORMAT_PCM, 1, 22050, 16), stereo = wave(WAVE_FORMAT_PCM, 2, 22050, 16);
    printf("== flags (a mono buffer, or the primary), DS | DS8\n");
    attempt("none", 0, 8820, &mono);
    for (int i = 0; i < FLAGS; i++)
        for (int j = i; j < FLAGS; j++) {
            char what[64];
            DWORD f = flags[i].flag | flags[j].flag;
            if (i == j)
                sprintf(what, "%s", flags[i].name);
            else
                sprintf(what, "%s+%s", flags[i].name, flags[j].name);
            if (f & DSBCAPS_PRIMARYBUFFER)
                attempt(what, f, 0, NULL);
            else
                attempt(what, f, 8820, &mono);
        }
    attempt("0x400", 0x400, 8820, &mono);
    attempt("0x800", 0x800, 8820, &mono);
    attempt("0x1000", 0x1000, 8820, &mono);
    attempt("0x100000", 0x100000, 8820, &mono);
    attempt("0x80000000", 0x80000000, 8820, &mono);
    attempt("3D, stereo", DSBCAPS_CTRL3D, 8820, &stereo);
    attempt("3D+MUTE3D+PAN, stereo", DSBCAPS_CTRL3D | DSBCAPS_MUTE3DATMAXDISTANCE | DSBCAPS_CTRLPAN, 8820, &stereo);
    attempt("3D+PAN+PRIMARY", DSBCAPS_CTRL3D | DSBCAPS_CTRLPAN | DSBCAPS_PRIMARYBUFFER, 0, NULL);
    attempt("PRIMARY with a format", DSBCAPS_PRIMARYBUFFER, 0, &stereo);
    attempt("PRIMARY with a size", DSBCAPS_PRIMARYBUFFER, 8820, NULL);
    attempt("no format", 0, 8820, NULL);
}

static void sizes(void)
{
    static const DWORD list[] = {0, 1, 3, 4, 5, 7, 8, 9, 8821, DSBSIZE_MAX + 1u, 0x80000000, 0xffffffff};
    char what[64];
    WAVEFORMATEX w = wave(WAVE_FORMAT_PCM, 2, 22050, 16);
    printf("== sizes, 16-bit stereo\n");
    for (int i = 0; i < (int)(sizeof list / sizeof list[0]); i++) {
        sprintf(what, "%lu bytes", list[i]);
        attempt(what, 0, list[i], &w);
    }
    w = wave(WAVE_FORMAT_PCM, 1, 22050, 8);
    attempt("8-bit mono, 3 bytes", 0, 3, &w);
    attempt("8-bit mono, 5 bytes", 0, 5, &w);
    w = wave(WAVE_FORMAT_PCM, 2, 22050, 24);
    attempt("24-bit stereo, 4 bytes", 0, 4, &w);
    attempt("24-bit stereo, 100 bytes", 0, 100, &w);

    /* An effects buffer holds at least 150 ms, rounded down to a frame. */
    w = wave(WAVE_FORMAT_PCM, 2, 22050, 16);
    attempt("FX 13227 bytes", DSBCAPS_CTRLFX, 13227, &w);
    attempt("FX 13228 bytes", DSBCAPS_CTRLFX, 13228, &w);
    attempt("FX 13229 bytes", DSBCAPS_CTRLFX, 13229, &w);
    attempt("FX 3 bytes", DSBCAPS_CTRLFX, 3, &w);
    w = wave(WAVE_FORMAT_PCM, 1, 8000, 8);
    attempt("FX 8-bit 1199 bytes", DSBCAPS_CTRLFX, 1199, &w);
    attempt("FX 8-bit 1200 bytes", DSBCAPS_CTRLFX, 1200, &w);
    w = wave(WAVE_FORMAT_PCM, 2, 22050, 24);
    attempt("FX 24-bit", DSBCAPS_CTRLFX, 120000, &w);
    attempt("FX 24-bit, 100 bytes", DSBCAPS_CTRLFX, 100, &w);
    w = wave(WAVE_FORMAT_IEEE_FLOAT, 2, 22050, 32);
    attempt("FX float", DSBCAPS_CTRLFX, 120000, &w);
}

static void formats(void)
{
    static const DWORD rates[] = {0, 99, 100, 11025, 192000, 200000, 200001};
    static const int bits[] = {0, 4, 8, 12, 16, 20, 24, 32, 64};
    static const int tags[] = {0, 2, 6, 7, 0x55, 0xffff};
    char what[64];
    WAVEFORMATEX w;
    printf("== WAVEFORMATEX\n");
    for (int i = 0; i < 7; i++) {
        w = wave(WAVE_FORMAT_PCM, 2, rates[i], 16);
        sprintf(what, "rate %lu", rates[i]);
        attempt(what, 0, 9600, &w);
    }
    for (int i = 0; i < 9; i++) {
        w = wave(WAVE_FORMAT_PCM, 2, 22050, bits[i]);
        sprintf(what, "PCM, %d bits", bits[i]);
        attempt(what, 0, 9600, &w);
        w = wave(WAVE_FORMAT_IEEE_FLOAT, 1, 22050, bits[i]);
        sprintf(what, "float, %d bits", bits[i]);
        attempt(what, 0, 9600, &w);
    }
    for (int i = 0; i < 9; i++) {
        w = wave(WAVE_FORMAT_PCM, i, 22050, 16);
        sprintf(what, "%d channels", i);
        attempt(what, 0, 9600, &w);
    }
    for (int i = 0; i < 6; i++) {
        w = wave(tags[i], 1, 22050, 16);
        sprintf(what, "tag %#x", tags[i]);
        attempt(what, 0, 9600, &w);
    }
    w = wave(2, 1, 22050, 4);
    w.nBlockAlign = 512;
    w.nAvgBytesPerSec = 11155;
    attempt("ADPCM", 0, 4096, &w);
    attempt("ADPCM, 3 bytes", 0, 3, &w);
    attempt("ADPCM, FX", DSBCAPS_CTRLFX, 4096, &w);
    attempt("ADPCM, LOCHARDWARE", DSBCAPS_LOCHARDWARE, 4096, &w);
    w = wave(2, 6, 48000, 16);
    attempt("tag 2, 6 channels", 0, 9600, &w);
    w = wave(WAVE_FORMAT_PCM, 6, 48000, 16);
    attempt("6 channels, LOCHARDWARE", DSBCAPS_LOCHARDWARE, 9600, &w);
    attempt("6 channels, 3D", DSBCAPS_CTRL3D, 9600, &w);

    static const int aligns[] = {0, 2, 5, 8};
    for (int i = 0; i < 4; i++) {
        w = wave(WAVE_FORMAT_PCM, 2, 50000, 16);
        w.nBlockAlign = (WORD)aligns[i];
        sprintf(what, "nBlockAlign %d", aligns[i]);
        attempt(what, 0, 9600, &w);
    }
    /* nAvgBytesPerSec (200000 here) may be 5% off. */
    static const DWORD averages[] = {0, 189999, 190000, 210000, 210001};
    for (int i = 0; i < 5; i++) {
        w = wave(WAVE_FORMAT_PCM, 2, 50000, 16);
        w.nAvgBytesPerSec = averages[i];
        sprintf(what, "nAvgBytesPerSec %lu", averages[i]);
        attempt(what, 0, 9600, &w);
    }
    w = wave(WAVE_FORMAT_PCM, 2, 22050, 16);
    w.cbSize = 0xffff;
    attempt("cbSize 0xffff", 0, 9600, &w);
}

static void extensible(int channels, int bits, int valid, DWORD mask, const char *sub_name, const GUID *sub)
{
    char what[80];
    WAVEFORMATEXTENSIBLE x = wave_ext(channels, 48000, bits, valid, mask, sub);
    sprintf(what, "%s, %d channels, %d of %d bits, mask %#lx", sub_name, channels, valid, bits, mask);
    attempt(what, 0, 48000, &x);
}

static void extensibles(void)
{
    printf("== WAVEFORMATEXTENSIBLE\n");
    static const struct {
        int bits, valid;
    } depth[] = {{8, 8}, {8, 7}, {16, 16}, {16, 0}, {16, 12}, {16, 17}, {24, 24}, {24, 20}, {24, 16}, {32, 32}, {32, 24}, {32, 20}, {32, 16}, {12, 12}};
    for (int i = 0; i < (int)(sizeof depth / sizeof depth[0]); i++)
        extensible(2, depth[i].bits, depth[i].valid, 3, "PCM", &sub_pcm);
    static const struct {
        int channels;
        DWORD mask;
    } speakers[] = {{1, 0}, {1, 4}, {1, 1}, {1, 3}, {2, 0}, {2, 4}, {2, 0x3f}, {2, 0x80000000}, {3, 7}, {4, 0}, {4, 3}, {4, 0x33}, {4, 0x603}, {4, 0xf0000000}, {4, 0x3f},
                    {6, 0}, {6, 0x3f}, {6, 0x60f}, {6, 0x33}, {6, 0xff}, {8, 0}, {8, 0xff}, {8, 0x63f}, {8, 0x3f}, {8, 0xffffffff}, {10, 0x3ff}};
    for (int i = 0; i < (int)(sizeof speakers / sizeof speakers[0]); i++)
        extensible(speakers[i].channels, 16, 16, speakers[i].mask, "PCM", &sub_pcm);
    extensible(6, 24, 24, 0x3f, "PCM", &sub_pcm);
    extensible(2, 32, 32, 3, "float", &sub_float);
    extensible(6, 32, 0, 0x3f, "float", &sub_float);
    extensible(2, 32, 24, 3, "float", &sub_float);
    extensible(2, 16, 16, 3, "float", &sub_float);
    extensible(2, 16, 16, 3, "ADPCM", &sub_adpcm);
    extensible(2, 16, 16, 3, "unknown", &unknown);
    extensible(2, 16, 17, 3, "unknown", &unknown);
    extensible(6, 16, 16, 0, "unknown", &unknown);
    extensible(6, 16, 16, 3, "unknown", &unknown);
    extensible(2, 16, 16, 3, "GUID_NULL", &zero);

    WAVEFORMATEXTENSIBLE x = wave_ext(2, 48000, 16, 16, 3, &sub_pcm);
    x.Format.cbSize = 0;
    attempt("cbSize 0", 0, 48000, &x);
    x.Format.cbSize = 21;
    attempt("cbSize 21", 0, 48000, &x);
    x = wave_ext(6, 48000, 16, 16, 0x3f, &sub_pcm);
    attempt("5.1 with 3D", DSBCAPS_CTRL3D, 48000, &x);
    attempt("5.1 with FX", DSBCAPS_CTRLFX, 96000, &x);
    attempt("5.1 with the other controls", DSBCAPS_CTRLFREQUENCY | DSBCAPS_CTRLPAN | DSBCAPS_CTRLVOLUME | DSBCAPS_CTRLPOSITIONNOTIFY, 48001, &x);
}

static void descriptions(void)
{
    printf("== descriptions\n");
    WAVEFORMATEX w = wave(WAVE_FORMAT_PCM, 1, 22050, 16), stereo = wave(WAVE_FORMAT_PCM, 2, 22050, 16);
    for (int k = 0; k < 2; k++) {
        DSBUFFERDESC d;
        IDirectSoundBuffer *b;
        HRESULT h;
        static const DWORD list[] = {0, sizeof(DSBUFFERDESC1) - 1, sizeof(DSBUFFERDESC1), sizeof(DSBUFFERDESC1) + 8, sizeof(DSBUFFERDESC), sizeof(DSBUFFERDESC) + 1, 100};
        memset(&d, 0, sizeof d);
        d.dwBufferBytes = 8820;
        d.lpwfxFormat = &w;
        for (int i = 0; i < 7; i++) {
            d.dwSize = list[i];
            b = UNTOUCHED;
            h = IDirectSound_CreateSoundBuffer(dev[k], &d, &b, NULL);
            printf("%s, dwSize %lu: %08lx %s\n", dev_name[k], list[i], (unsigned long)h, state(b));
            if (!h)
                IDirectSoundBuffer_Release(b);
        }
        /* The old description has the old rules, on IDirectSound8 too. */
        static const struct {
            const char *what;
            DWORD flags;
        } old[] = {{"LOCDEFER", DSBCAPS_LOCDEFER}, {"FX", DSBCAPS_CTRLFX}, {"3D+PAN", DSBCAPS_CTRL3D | DSBCAPS_CTRLPAN}, {"3D stereo", DSBCAPS_CTRL3D}};
        d.dwSize = sizeof(DSBUFFERDESC1);
        d.dwBufferBytes = 88200;
        for (int i = 0; i < 4; i++) {
            d.dwFlags = old[i].flags;
            d.lpwfxFormat = i == 3 ? &stereo : &w;
            b = UNTOUCHED;
            h = IDirectSound_CreateSoundBuffer(dev[k], &d, &b, NULL);
            printf("%s, DSBUFFERDESC1, %s: %08lx %s\n", dev_name[k], old[i].what, (unsigned long)h, state(b));
            if (!h)
                IDirectSoundBuffer_Release(b);
        }
        d.dwSize = sizeof d;
        d.lpwfxFormat = &w;
        d.dwFlags = 0;
        d.dwReserved = 7;
        b = UNTOUCHED;
        h = IDirectSound_CreateSoundBuffer(dev[k], &d, &b, NULL);
        printf("%s, dwReserved 7: %08lx %s\n", dev_name[k], (unsigned long)h, state(b));
        d.dwReserved = 0;
        h = IDirectSound_CreateSoundBuffer(dev[k], &d, &b, (IUnknown *)dev[k]);
        printf("%s, outer: %08lx %s\n", dev_name[k], (unsigned long)h, state(b));
        h = IDirectSound_CreateSoundBuffer(dev[k], NULL, &b, (IUnknown *)dev[k]);
        printf("%s, no description, outer: %08lx %s\n", dev_name[k], (unsigned long)h, state(b));
        show("no pointer", IDirectSound_CreateSoundBuffer(dev[k], &d, NULL, NULL));

        static const struct {
            const char *what;
            const GUID *guid;
        } algorithms[] = {
            {"DEFAULT", &zero},
            {"NO_VIRTUALIZATION", &DS3DALG_NO_VIRTUALIZATION},
            {"HRTF_FULL", &DS3DALG_HRTF_FULL},
            {"HRTF_LIGHT", &DS3DALG_HRTF_LIGHT},
            {"unknown", &unknown},
        };
        for (int i = 0; i < 15; i++) {
            d.dwFlags = i < 5 ? 0 : i < 10 ? DSBCAPS_CTRL3D : DSBCAPS_PRIMARYBUFFER;
            d.dwBufferBytes = i < 10 ? 8820 : 0;
            d.lpwfxFormat = i < 10 ? &w : NULL;
            d.guid3DAlgorithm = *algorithms[i % 5].guid;
            b = UNTOUCHED;
            h = IDirectSound_CreateSoundBuffer(dev[k], &d, &b, NULL);
            printf("%s, 3D algorithm %s, flags %#lx: %08lx %s\n", dev_name[k], algorithms[i % 5].what, d.dwFlags, (unsigned long)h, state(b));
            if (SUCCEEDED(h))
                IDirectSoundBuffer_Release(b);
        }
    }
}

static void values(const char *what, IDirectSoundBuffer *b)
{
    DWORD play = 77, write = 77, rate = 77, status = 77;
    LONG volume = 77, pan = 77;
    HRESULT p = IDirectSoundBuffer_GetCurrentPosition(b, &play, &write);
    HRESULT f = IDirectSoundBuffer_GetFrequency(b, &rate);
    HRESULT v = IDirectSoundBuffer_GetVolume(b, &volume);
    HRESULT n = IDirectSoundBuffer_GetPan(b, &pan);
    HRESULT s = IDirectSoundBuffer_GetStatus(b, &status);
    printf("%s: position %08lx %lu %lu, frequency %08lx %lu, volume %08lx %ld, pan %08lx %ld, status %08lx %lx\n", what, (unsigned long)p, play, write,
           (unsigned long)f, rate, (unsigned long)v, volume, (unsigned long)n, pan, (unsigned long)s, status);
}

static void show_format(const char *what, IDirectSoundBuffer *b)
{
    union {
        WAVEFORMATEXTENSIBLE x;
        BYTE raw[64];
    } u;
    DWORD got = 0;
    memset(&u, 0, sizeof u);
    HRESULT h = IDirectSoundBuffer_GetFormat(b, &u.x.Format, sizeof u, &got);
    WAVEFORMATEX *w = &u.x.Format;
    printf("%s: %08lx, %lu bytes: tag %#x, %d channels, %lu Hz, %lu bytes/s, align %d, %d bits, cbSize %d\n", what, (unsigned long)h, got, w->wFormatTag,
           w->nChannels, w->nSamplesPerSec, w->nAvgBytesPerSec, w->nBlockAlign, w->wBitsPerSample, w->cbSize);
}

static void get_format(const char *what, IDirectSoundBuffer *b)
{
    static const DWORD list[] = {0, 14, 16, 17, 18, 39, 40, 60};
    DWORD got = 77;
    HRESULT h = IDirectSoundBuffer_GetFormat(b, NULL, 0, &got);
    printf("GetFormat, %s, asking the size: %08lx %lu\n", what, (unsigned long)h, got);
    got = 77;
    h = IDirectSoundBuffer_GetFormat(b, NULL, 100, &got);
    printf("NULL, 100: %08lx %lu\n", (unsigned long)h, got);
    show("NULL, 0, NULL", IDirectSoundBuffer_GetFormat(b, NULL, 0, NULL));
    for (int i = 0; i < 8; i++) {
        BYTE raw[64];
        int last = -1;
        memset(raw, 0xee, sizeof raw);
        got = 77;
        h = IDirectSoundBuffer_GetFormat(b, (WAVEFORMATEX *)raw, list[i], &got);
        for (int j = 0; j < 64; j++)
            if (raw[j] != 0xee)
                last = j;
        printf("size %lu: %08lx %lu, wrote up to byte %d\n", list[i], (unsigned long)h, got, last);
    }
    BYTE raw[64];
    show("no size wanted", IDirectSoundBuffer_GetFormat(b, (WAVEFORMATEX *)raw, sizeof raw, NULL));
}

static void contents(const char *what, IDirectSoundBuffer *b)
{
    void *p, *q;
    DWORD n, m, zeros = 0, middles = 0;
    HRESULT h = IDirectSoundBuffer_Lock(b, 0, 0, &p, &n, &q, &m, DSBLOCK_ENTIREBUFFER);
    if (h) {
        show("Lock", h);
        return;
    }
    for (DWORD i = 0; i < n; i++) {
        zeros += ((BYTE *)p)[i] == 0;
        middles += ((BYTE *)p)[i] == 0x80;
    }
    printf("%s: %lu + %lu bytes, %lu are 0 and %lu are 0x80\n", what, n, m, zeros, middles);
    IDirectSoundBuffer_Unlock(b, p, n, q, m);
}

static void controls(const char *what, IDirectSoundBuffer *b)
{
    static const DWORD rates[] = {1, 99, 100, 30000, 200000, 200001};
    static const LONG volumes[] = {1, 10000, -10000, -600, -10001};
    static const LONG pans[] = {10001, 10000, -10000, -300, -10001};
    char call[64];
    values(what, b);
    for (int i = 0; i < 6; i++) {
        sprintf(call, "SetFrequency(%lu)", rates[i]);
        show(call, IDirectSoundBuffer_SetFrequency(b, rates[i]));
    }
    for (int i = 0; i < 5; i++) {
        sprintf(call, "SetVolume(%ld)", volumes[i]);
        show(call, IDirectSoundBuffer_SetVolume(b, volumes[i]));
    }
    for (int i = 0; i < 5; i++) {
        sprintf(call, "SetPan(%ld)", pans[i]);
        show(call, IDirectSoundBuffer_SetPan(b, pans[i]));
    }
    values("then", b);
    show("SetFrequency(DSBFREQUENCY_ORIGINAL)", IDirectSoundBuffer_SetFrequency(b, DSBFREQUENCY_ORIGINAL));
    values("then", b);
    show("GetFrequency(NULL)", IDirectSoundBuffer_GetFrequency(b, NULL));
    show("GetVolume(NULL)", IDirectSoundBuffer_GetVolume(b, NULL));
    show("GetPan(NULL)", IDirectSoundBuffer_GetPan(b, NULL));
    show("GetStatus(NULL)", IDirectSoundBuffer_GetStatus(b, NULL));
    show("GetCurrentPosition(NULL, NULL)", IDirectSoundBuffer_GetCurrentPosition(b, NULL, NULL));
}

static void new_buffer(int k)
{
    WAVEFORMATEX w = wave(WAVE_FORMAT_PCM, 2, 22050, 16), eight = wave(WAVE_FORMAT_PCM, 1, 11025, 8), mono = wave(WAVE_FORMAT_PCM, 1, 22050, 16);
    IDirectSoundBuffer *b;
    printf("== a new buffer, %s\n", dev_name[k]);
    create(k, 0, 8820, &w, &b);
    controls("no controls", b);
    IDirectSoundBuffer_Release(b);
    create(k, DSBCAPS_CTRLFREQUENCY | DSBCAPS_CTRLPAN | DSBCAPS_CTRLVOLUME, 8820, &w, &b);
    controls("all controls", b);
    static const DWORD list[] = {0, sizeof(DSBCAPS) - 1, sizeof(DSBCAPS), sizeof(DSBCAPS) + 1, sizeof(DSBCAPS) + 4};
    for (int i = 0; i < 5; i++) {
        DSBCAPS c;
        memset(&c, 0x11, sizeof c);
        c.dwSize = list[i];
        HRESULT h = IDirectSoundBuffer_GetCaps(b, &c);
        printf("GetCaps, dwSize %lu: %08lx, flags %lx bytes %lu rate %lu CPU %lu\n", list[i], (unsigned long)h, c.dwFlags, c.dwBufferBytes, c.dwUnlockTransferRate,
               c.dwPlayCpuOverhead);
    }
    show("GetCaps(NULL)", IDirectSoundBuffer_GetCaps(b, NULL));
    DSBUFFERDESC d;
    memset(&d, 0, sizeof d);
    d.dwSize = sizeof d;
    show("Initialize, an empty description", IDirectSoundBuffer_Initialize(b, dev[k], &d));
    d.dwBufferBytes = 8820;
    d.lpwfxFormat = &w;
    show("Initialize", IDirectSoundBuffer_Initialize(b, dev[k], &d));
    show("Initialize(NULL)", IDirectSoundBuffer_Initialize(b, NULL, &d));
    show("Initialize(, NULL)", IDirectSoundBuffer_Initialize(b, dev[k], NULL));
    show("SetFormat", IDirectSoundBuffer_SetFormat(b, &w));
    show("SetFormat(NULL)", IDirectSoundBuffer_SetFormat(b, NULL));
    show("Restore", IDirectSoundBuffer_Restore(b));
    show("Stop", IDirectSoundBuffer_Stop(b));
    static const DWORD positions[] = {100, 102, 8819, 8820};
    for (int i = 0; i < 4; i++) {
        DWORD play = 77, write = 77;
        HRESULT h = IDirectSoundBuffer_SetCurrentPosition(b, positions[i]);
        IDirectSoundBuffer_GetCurrentPosition(b, &play, &write);
        printf("SetCurrentPosition(%lu): %08lx, now %lu %lu\n", positions[i], (unsigned long)h, play, write);
    }
    contents("16-bit contents", b);
    get_format("16-bit stereo", b);
    IDirectSoundBuffer_Release(b);
    create(k, 0, 1000, &eight, &b);
    contents("8-bit contents", b);
    IDirectSoundBuffer_Release(b);
    WAVEFORMATEXTENSIBLE x = wave_ext(6, 48000, 24, 24, 0x3f, &sub_pcm);
    create(k, 0, 18000, &x, &b);
    contents("24-bit contents", b);
    get_format("extensible", b);
    show_format("the format", b);
    IDirectSoundBuffer_Release(b);
    w.cbSize = 5;
    w.nAvgBytesPerSec += 100;
    create(k, 0, 8820, &w, &b);
    show_format("given cbSize 5 and 100 bytes/s too many", b);
    IDirectSoundBuffer_Release(b);

    /* A deferred buffer gets its place when it plays (silence). */
    create(k, DSBCAPS_LOCDEFER | DSBCAPS_GLOBALFOCUS, 44100, &mono, &b);
    DWORD s = 77;
    IDirectSoundBuffer_GetStatus(b, &s);
    printf("LOCDEFER, new: status %lx\n", s);
    if (k) {
        IDirectSoundBuffer8 *b8 = (IDirectSoundBuffer8 *)b;
        show("AcquireResources", IDirectSoundBuffer8_AcquireResources(b8, 0, 0, NULL));
        IDirectSoundBuffer_GetStatus(b, &s);
        printf("then: status %lx\n", s);
        show("AcquireResources(1)", IDirectSoundBuffer8_AcquireResources(b8, 1, 0, NULL));
    }
    show("Play", IDirectSoundBuffer_Play(b, 0, 0, DSBPLAY_LOOPING));
    IDirectSoundBuffer_GetStatus(b, &s);
    printf("playing: status %lx\n", s);
    show("Stop", IDirectSoundBuffer_Stop(b));
    IDirectSoundBuffer_GetStatus(b, &s);
    printf("stopped: status %lx\n", s);
    IDirectSoundBuffer_Release(b);
}

static void set_format(IDirectSoundBuffer *b, const char *what, void *w)
{
    HRESULT h = IDirectSoundBuffer_SetFormat(b, w);
    printf("SetFormat(%s): %08lx; ", what, (unsigned long)h);
    show_format("format", b);
}

static void primary(int k, DWORD level)
{
    IDirectSoundBuffer *b, *c;
    DSBCAPS caps;
    printf("== the primary buffer, %s, level %lu\n", dev_name[k], level);
    /* A device of its own: the primary's state stays with the device. */
    IDirectSound *kept = dev[k];
    if (k)
        DirectSoundCreate8(NULL, (void *)&dev[k], NULL);
    else
        DirectSoundCreate(NULL, &dev[k], NULL);
    if (level)
        IDirectSound_SetCooperativeLevel(dev[k], GetDesktopWindow(), level);
    HRESULT h = create(k, DSBCAPS_PRIMARYBUFFER, 0, NULL, &b);
    memset(&caps, 0, sizeof caps);
    caps.dwSize = sizeof caps;
    IDirectSoundBuffer_GetCaps(b, &caps);
    printf("created: %08lx, flags %lx, %lu bytes\n", (unsigned long)h, caps.dwFlags, caps.dwBufferBytes);
    show_format("format", b);
    values("new", b);
    h = create(k, DSBCAPS_PRIMARYBUFFER | DSBCAPS_CTRL3D | DSBCAPS_CTRLVOLUME, 0, NULL, &c);
    IDirectSoundBuffer_GetCaps(c, &caps);
    printf("another, 3D and volume: %08lx, the same: %s, flags %lx\n", (unsigned long)h, b == c ? "yes" : "no", caps.dwFlags);
    IDirectSoundBuffer_Release(c);

    WAVEFORMATEX cd = wave(WAVE_FORMAT_PCM, 2, 44100, 16), slow = wave(WAVE_FORMAT_PCM, 2, 99, 16), flt = wave(WAVE_FORMAT_IEEE_FLOAT, 2, 48000, 32),
                 mono = wave(WAVE_FORMAT_PCM, 1, 11025, 8), adpcm = wave(2, 2, 48000, 16), six = wave(WAVE_FORMAT_PCM, 6, 48000, 16);
    WAVEFORMATEXTENSIBLE x = wave_ext(6, 48000, 16, 16, 0x3f, &sub_pcm);
    set_format(b, "44100 Hz", &cd);
    set_format(b, "99 Hz", &slow);
    show("SetFormat(NULL)", IDirectSoundBuffer_SetFormat(b, NULL));
    if (level == DSSCL_PRIORITY) {
        set_format(b, "8-bit mono", &mono);
        set_format(b, "float", &flt);
        set_format(b, "tag 2", &adpcm);
        set_format(b, "6 channels, not extensible", &six);
        set_format(b, "5.1", &x);
        cd.cbSize = 9;
        set_format(b, "cbSize 9", &cd);
    }

    void *p = UNTOUCHED, *q = UNTOUCHED;
    DWORD n = 77, m = 77;
    h = IDirectSoundBuffer_Lock(b, 0, 100, &p, &n, &q, &m, 0);
    printf("Lock: %08lx, %s %lu, %s %lu\n", (unsigned long)h, state(p), n, state(q), m);
    show("Unlock", IDirectSoundBuffer_Unlock(b, UNTOUCHED, 10, NULL, 0));
    show("SetCurrentPosition(0)", IDirectSoundBuffer_SetCurrentPosition(b, 0));
    show("SetFrequency", IDirectSoundBuffer_SetFrequency(b, 22050));
    show("Restore", IDirectSoundBuffer_Restore(b));
    show("Stop", IDirectSoundBuffer_Stop(b));
    show("Play(0)", IDirectSoundBuffer_Play(b, 0, 0, 0));
    show("Play(LOOPING), priority 1", IDirectSoundBuffer_Play(b, 0, 1, DSBPLAY_LOOPING));
    show("Play(LOOPING), reserved 1", IDirectSoundBuffer_Play(b, 1, 0, DSBPLAY_LOOPING));
    show("Play(LOOPING | 0x20)", IDirectSoundBuffer_Play(b, 0, 0, DSBPLAY_LOOPING | 0x20));
    show("Play(LOOPING)", IDirectSoundBuffer_Play(b, 0, 0, DSBPLAY_LOOPING));
    values("playing", b);
    show("Play(LOOPING) again", IDirectSoundBuffer_Play(b, 0, 0, DSBPLAY_LOOPING));
    show("Play(0) while playing", IDirectSoundBuffer_Play(b, 0, 0, 0));

    /* Released and created again it is as it was, with new flags. */
    ULONG r = IDirectSoundBuffer_Release(b);
    h = create(k, DSBCAPS_PRIMARYBUFFER | DSBCAPS_CTRL3D | DSBCAPS_CTRLVOLUME | DSBCAPS_CTRLPAN, 0, NULL, &b);
    IDirectSoundBuffer_GetCaps(b, &caps);
    printf("released: %lu, created again: %08lx, flags %lx\n", r, (unsigned long)h, caps.dwFlags);
    show_format("format", b);
    values("still", b);
    show("Stop", IDirectSoundBuffer_Stop(b));
    values("stopped", b);
    c = UNTOUCHED;
    h = IDirectSound_DuplicateSoundBuffer(dev[k], b, &c);
    printf("DuplicateSoundBuffer: %08lx %s\n", (unsigned long)h, state(c));
    if (level == DSSCL_PRIORITY) {
        IDirectSound_SetCooperativeLevel(dev[k], GetDesktopWindow(), DSSCL_NORMAL);
        show_format("format, back at NORMAL", b);
    }
    IDirectSoundBuffer_Release(b);
    IDirectSound_Release(dev[k]);
    dev[k] = kept;
}

/* Reads the byte at `at`, after writing it if `set` is not negative. */
static int poke(IDirectSoundBuffer *b, DWORD at, int set)
{
    void *p, *q;
    DWORD n, m;
    if (IDirectSoundBuffer_Lock(b, at, 4, &p, &n, &q, &m, 0))
        return -1;
    if (set >= 0)
        *(BYTE *)p = (BYTE)set;
    int v = *(BYTE *)p;
    IDirectSoundBuffer_Unlock(b, p, n, q, m);
    return v;
}

static void duplicates(int k)
{
    WAVEFORMATEX w = wave(WAVE_FORMAT_PCM, 2, 48000, 16), mono = wave(WAVE_FORMAT_PCM, 1, 22050, 16);
    IDirectSoundBuffer *a, *b = UNTOUCHED, *c;
    DSBCAPS caps;
    printf("== duplicates, %s\n", dev_name[k]);
    create(k, DSBCAPS_CTRLFREQUENCY | DSBCAPS_CTRLPAN | DSBCAPS_CTRLVOLUME | DSBCAPS_CTRLPOSITIONNOTIFY, 9600, &w, &a);
    IDirectSoundBuffer_SetVolume(a, -600);
    IDirectSoundBuffer_SetPan(a, -300);
    IDirectSoundBuffer_SetFrequency(a, 30000);
    IDirectSoundBuffer_SetCurrentPosition(a, 400);
    values("the original", a);
    HRESULT h = IDirectSound_DuplicateSoundBuffer(dev[k], a, &b);
    memset(&caps, 0, sizeof caps);
    caps.dwSize = sizeof caps;
    IDirectSoundBuffer_GetCaps(b, &caps);
    printf("DuplicateSoundBuffer: %08lx, flags %lx, %lu bytes\n", (unsigned long)h, caps.dwFlags, caps.dwBufferBytes);
    show_format("its format", b);
    values("the duplicate", b);
    poke(a, 8, 0x33);
    poke(b, 12, 0x44);
    printf("the duplicate reads %#x, the original %#x\n", poke(b, 8, -1), poke(a, 12, -1));
    IDirectSoundBuffer_SetVolume(b, -100);
    IDirectSoundBuffer_SetFrequency(b, 100);
    values("the original after changes to the duplicate", a);
    h = IDirectSound_DuplicateSoundBuffer(dev[k], b, &c);
    printf("a duplicate of the duplicate: %08lx\n", (unsigned long)h);
    values("it", c);
    ULONG r = IDirectSoundBuffer_Release(a);
    printf("the original released: %lu, the others read %#x %#x\n", r, poke(b, 8, -1), poke(c, 12, -1));
    r = IDirectSoundBuffer_Release(b);
    printf("the first duplicate released: %lu, the last reads %#x\n", r, poke(c, 8, -1));
    show_format("its format", c);
    IDirectSoundBuffer_Release(c);

    /* Of a playing one (silence): the duplicate is stopped. */
    create(k, DSBCAPS_GLOBALFOCUS, 9600, &w, &a);
    show("Play", IDirectSoundBuffer_Play(a, 0, 0, DSBPLAY_LOOPING));
    h = IDirectSound_DuplicateSoundBuffer(dev[k], a, &b);
    printf("a duplicate of a playing one: %08lx\n", (unsigned long)h);
    values("it", b);
    IDirectSoundBuffer_Stop(a);
    IDirectSoundBuffer_Release(b);
    show("no pointer", IDirectSound_DuplicateSoundBuffer(dev[k], a, NULL));
    b = UNTOUCHED;
    h = IDirectSound_DuplicateSoundBuffer(dev[k], NULL, &b);
    printf("no buffer: %08lx %s\n", (unsigned long)h, state(b));
    b = UNTOUCHED;
    h = IDirectSound_DuplicateSoundBuffer(dev[!k], a, &b);
    printf("another device's buffer: %08lx %s\n", (unsigned long)h, state(b));
    IDirectSoundBuffer_Release(a);

    create(k, DSBCAPS_CTRL3D, 8820, &mono, &a);
    IDirectSound3DBuffer *p;
    IDirectSoundBuffer_QueryInterface(a, &IID_IDirectSound3DBuffer, (void **)&p);
    IDirectSound3DBuffer_SetPosition(p, 1, 2, 3, DS3D_IMMEDIATE);
    IDirectSound3DBuffer_SetMinDistance(p, 4, DS3D_IMMEDIATE);
    IDirectSound3DBuffer_SetMode(p, DS3DMODE_HEADRELATIVE, DS3D_IMMEDIATE);
    IDirectSound3DBuffer_Release(p);
    h = IDirectSound_DuplicateSoundBuffer(dev[k], a, &b);
    IDirectSoundBuffer_QueryInterface(b, &IID_IDirectSound3DBuffer, (void **)&p);
    DS3DBUFFER all;
    memset(&all, 0, sizeof all);
    all.dwSize = sizeof all;
    IDirectSound3DBuffer_GetAllParameters(p, &all);
    printf("a 3D one: %08lx, position %g %g %g, distances %g %g, mode %lu\n", (unsigned long)h, all.vPosition.x, all.vPosition.y, all.vPosition.z, all.flMinDistance,
           all.flMaxDistance, all.dwMode);
    IDirectSound3DBuffer_Release(p);
    IDirectSoundBuffer_Release(a);
    IDirectSoundBuffer_Release(b);
    if (k) {
        create(k, DSBCAPS_CTRLFX, 96000, &w, &a);
        b = UNTOUCHED;
        h = IDirectSound_DuplicateSoundBuffer(dev[k], a, &b);
        printf("one with effects: %08lx %s\n", (unsigned long)h, state(b));
        IDirectSoundBuffer_Release(a);
    }
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    HRESULT h = DirectSoundCreate8(NULL, (void *)&dev[1], NULL);
    if (h == DSERR_NODRIVER) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound device\n");
        return 0;
    }
    DirectSoundCreate(NULL, &dev[0], NULL);

    /* Creating needs no cooperative level; playing does. */
    WAVEFORMATEX w = wave(WAVE_FORMAT_PCM, 2, 22050, 16);
    IDirectSoundBuffer *b;
    printf("== before SetCooperativeLevel\n");
    for (int k = 0; k < 2; k++) {
        h = create(k, 0, 8820, &w, &b);
        printf("%s: create %08lx, ", dev_name[k], (unsigned long)h);
        show("Play", IDirectSoundBuffer_Play(b, 0, 0, 0));
        IDirectSoundBuffer_Release(b);
        IDirectSound_SetCooperativeLevel(dev[k], GetDesktopWindow(), DSSCL_NORMAL);
    }
    all_flags();
    sizes();
    formats();
    extensibles();
    descriptions();
    for (int k = 0; k < 2; k++) {
        new_buffer(k);
        for (DWORD level = 0; level <= DSSCL_PRIORITY; level++)
            primary(k, level);
        duplicates(k);
    }
    IDirectSound_Release(dev[0]);
    IDirectSound_Release(dev[1]);
    return 0;
}
