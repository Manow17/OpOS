/* Which formats waveOutOpen takes: PCM, float and WAVE_FORMAT_EXTENSIBLE of
   many sizes, rates and channels, and formats whose fields do not fit
   together, each asked for with WAVE_FORMAT_QUERY and opened, on device 0
   and through the mapper, with and without WAVE_FORMAT_DIRECT and
   WAVE_MAPPED (their errors differ). Nothing is played.
   Not here, as OpOS answers otherwise: compressed formats, which Windows's
   mapper decodes; rates below 1,000 and above 200,000; nine channels. Nor
   channel masks that do not fit the channels: on Windows it depends on the
   device whether they are refused. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

typedef struct {
    WAVEFORMATEX f;
    BYTE rest[22]; /* wValidBitsPerSample, dwChannelMask, SubFormat */
} format;

#define TAG_FLOAT 3
#define TAG_EXTENSIBLE 0xFFFE

static UINT query(UINT id, const format *f, DWORD flags)
{
    return waveOutOpen(NULL, id, &f->f, 0, 0, flags | WAVE_FORMAT_QUERY);
}

static UINT opened(UINT id, const format *f, DWORD flags)
{
    HWAVEOUT h = (HWAVEOUT)1;
    UINT r = waveOutOpen(&h, id, &f->f, 0, 0, flags);
    if (r == 0) {
        UINT c = waveOutClose(h);
        if (c)
            printf("(close: %u) ", c);
    } else if (h) {
        printf("(handle kept) ");
    }
    return r;
}

static void ask(const char *what, const format *f)
{
    static const struct {
        const char *name;
        UINT id;
        DWORD flags;
    } ways[] = {
        {"mapper", WAVE_MAPPER, 0},
        {"0", 0, 0},
        {"mapper direct", WAVE_MAPPER, WAVE_FORMAT_DIRECT},
        {"0 direct", 0, WAVE_FORMAT_DIRECT},
        {"0 mapped", 0, WAVE_MAPPED},
    };
    printf("%s:", what);
    for (int i = 0; i < 5; i++) {
        UINT q = query(ways[i].id, f, ways[i].flags);
        UINT o = opened(ways[i].id, f, ways[i].flags);
        printf(" %s %u %u%s", ways[i].name, q, o, i < 4 ? "," : "\n");
    }
}

static format plain(WORD tag, WORD channels, DWORD rate, WORD bits)
{
    format f;
    memset(&f, 0, sizeof f);
    f.f.wFormatTag = tag;
    f.f.nChannels = channels;
    f.f.nSamplesPerSec = rate;
    f.f.wBitsPerSample = bits;
    f.f.nBlockAlign = (WORD)(channels * bits / 8);
    f.f.nAvgBytesPerSec = rate * f.f.nBlockAlign;
    return f;
}

static format extensible(WORD sub, WORD channels, WORD bits, WORD valid, DWORD mask)
{
    static const BYTE tail[14] = {0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71};
    format f = plain(TAG_EXTENSIBLE, channels, 48000, bits);
    f.f.cbSize = 22;
    memcpy(f.rest, &valid, 2);
    memcpy(f.rest + 2, &mask, 4);
    memcpy(f.rest + 6, &sub, 2);
    memcpy(f.rest + 8, tail, 14);
    return f;
}

int main(void)
{
    char what[64];
    format f;
    setvbuf(stdout, NULL, _IONBF, 0);
    if (waveOutGetNumDevs() == 0)
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound output here\n");

    static const WORD bits[] = {0, 4, 8, 12, 16, 17, 24, 32, 40, 64};
    for (int i = 0; i < 10; i++)
        for (WORD channels = 1; channels <= 2; channels++) {
            sprintf(what, "PCM of %u bits, %u channels", bits[i], channels);
            f = plain(WAVE_FORMAT_PCM, channels, 48000, bits[i]);
            ask(what, &f);
        }
    static const DWORD rates[] = {0, 1000, 8000, 11025, 22050, 44100, 96000, 192000};
    for (int i = 0; i < 8; i++) {
        sprintf(what, "PCM at %lu", (unsigned long)rates[i]);
        f = plain(WAVE_FORMAT_PCM, 2, rates[i], 16);
        ask(what, &f);
    }
    for (WORD channels = 0; channels <= 9; channels += 3) {
        sprintf(what, "PCM of %u channels", channels);
        f = plain(WAVE_FORMAT_PCM, channels, 48000, 16);
        ask(what, &f);
    }
    f = plain(WAVE_FORMAT_PCM, 2, 48000, 16);
    f.f.nBlockAlign = 3;
    ask("PCM, block of 3", &f);
    f.f.nBlockAlign = 0;
    ask("PCM, block of 0", &f);
    f = plain(WAVE_FORMAT_PCM, 2, 48000, 16);
    f.f.nAvgBytesPerSec = 1;
    ask("PCM, 1 byte a second", &f);
    f.f.cbSize = 1000;
    ask("PCM, cbSize 1000", &f);

    static const WORD floats[] = {8, 16, 24, 32, 64};
    for (int i = 0; i < 5; i++) {
        sprintf(what, "float of %u bits", floats[i]);
        f = plain(TAG_FLOAT, 2, 48000, floats[i]);
        ask(what, &f);
    }
    f = plain(TAG_FLOAT, 1, 44100, 32);
    ask("float mono", &f);
    f = plain(TAG_FLOAT, 6, 48000, 32);
    ask("float of 6 channels", &f);
    f = plain(TAG_FLOAT, 2, 48000, 32);
    f.f.nAvgBytesPerSec = 0;
    ask("float, 0 bytes a second", &f);
    f = plain(TAG_FLOAT, 2, 48000, 32);
    f.f.cbSize = 22;
    ask("float, cbSize 22", &f);
    f = plain(TAG_FLOAT, 0, 48000, 32);
    ask("float of 0 channels", &f);

    static const struct {
        const char *what;
        WORD sub, channels, bits, valid;
        DWORD mask;
    } ext[] = {
        {"8 bits", 1, 2, 8, 8, 3},
        {"16 bits", 1, 2, 16, 16, 3},
        {"24 bits", 1, 2, 24, 24, 3},
        {"32 bits", 1, 2, 32, 32, 3},
        {"float", 3, 2, 32, 32, 3},
        {"float of 64 bits", 3, 2, 64, 64, 3},
        {"float of 16 bits", 3, 2, 16, 16, 3},
        {"12 bits", 1, 2, 12, 12, 3},
        {"64 bits", 1, 2, 64, 64, 3},
        {"24 in 32", 1, 2, 32, 24, 3},
        {"20 in 32", 1, 2, 32, 20, 3},
        {"16 in 32", 1, 2, 32, 16, 3},
        {"20 in 24", 1, 2, 24, 20, 3},
        {"12 in 16", 1, 2, 16, 12, 3},
        {"0 in 16", 1, 2, 16, 0, 3},
        {"33 in 32", 1, 2, 32, 33, 3},
        {"float, 24 in 32", 3, 2, 32, 24, 3},
        {"no channels", 1, 0, 16, 16, 0},
        {"mono, no mask", 1, 1, 16, 16, 0},
        {"stereo, no mask", 1, 2, 16, 16, 0},
        {"4 channels", 1, 4, 16, 16, 0},
        {"5.1", 1, 6, 16, 16, 0x3F},
        {"5.1 float", 3, 6, 32, 32, 0x3F},
        {"7.1", 1, 8, 16, 16, 0x63F},
        {"subformat 0", 0, 2, 16, 16, 3},
        {"subformat 2", 2, 2, 16, 16, 3},
    };
    for (int i = 0; i < (int)(sizeof ext / sizeof *ext); i++) {
        sprintf(what, "extensible, %s", ext[i].what);
        f = extensible(ext[i].sub, ext[i].channels, ext[i].bits, ext[i].valid, ext[i].mask);
        ask(what, &f);
    }
    f = extensible(1, 2, 16, 16, 3);
    f.f.cbSize = 21;
    ask("extensible, cbSize 21", &f);
    f.f.cbSize = 0;
    ask("extensible, cbSize 0", &f);
    f = extensible(1, 2, 16, 16, 3);
    f.f.nAvgBytesPerSec = 0;
    ask("extensible, 0 bytes a second", &f);
    f = extensible(1, 2, 16, 16, 3);
    f.f.nBlockAlign = 3;
    ask("extensible, block of 3", &f);
    f = extensible(1, 2, 16, 16, 3);
    f.rest[8] = 1;
    ask("extensible, another GUID", &f);

    f = plain(0, 2, 48000, 16);
    ask("tag 0", &f);
    f = plain(0x9999, 2, 48000, 16);
    ask("tag 0x9999", &f);
    f.f.nBlockAlign = 0;
    ask("tag 0x9999, block of 0", &f);
    memset(&f, 0, sizeof f);
    ask("zeros", &f);
    return 0;
}
