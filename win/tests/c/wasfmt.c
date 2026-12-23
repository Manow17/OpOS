/* IAudioClient's formats in shared mode: for a table of formats (integers
   and floats, plain and extensible, rates, channels, wrong headers) what
   IsFormatSupported says and proposes, and what Initialize says to the same
   format as it is, with AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM and with
   AUDCLNT_STREAMFLAGS_RATEADJUST, and how many frames 100 ms are then.
   Compared with Windows where the engine mixes 48 kHz stereo floats. Not
   compared: headers where Windows's two answers contradict each other
   (IsFormatSupported looks at less than Initialize does). */
// libs: ole32
#include "helpers/wasapi.h"

static WAVEFORMATEX *mix;

/* The proposal, told by how it compares with the mix format. */
static const char *proposal(const WAVEFORMATEX *w)
{
    if (w == NULL)
        return "none";
    if (w->cbSize == mix->cbSize && memcmp(w, mix, sizeof *w + w->cbSize) == 0)
        return "the mix format";
    return "another";
}

/* Initialize alone, as it is and with the flags that convert. */
static void opened(const WAVEFORMATEX *w)
{
    static const DWORD flags[] = {0, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_RATEADJUST};
    static const char *const names[] = {"as it is", "converted", "adjusted"};
    for (int i = 0; i < 3; i++) {
        UINT32 frames = 0;
        IAudioClient *c = was_client();
        HRESULT h = was_init(c, flags[i], 1000000, 0, w);
        printf("  %s: %s", names[i], hr(h));
        if (h == S_OK) {
            h = IAudioClient_GetBufferSize(c, &frames);
            printf(", %s, %u frames", hr(h), frames);
        }
        printf("\n");
        IAudioClient_Release(c);
    }
}

static void one(const char *what, const WAVEFORMATEX *w)
{
    IAudioClient *c = was_client();
    WAVEFORMATEX *closest = (WAVEFORMATEX *)&closest;
    HRESULT h = IAudioClient_IsFormatSupported(c, AUDCLNT_SHAREMODE_SHARED, w, &closest);
    printf("%s: %s, proposes %s\n", what, hr(h), proposal(closest));
    CoTaskMemFree(closest);
    IAudioClient_Release(c);
    opened(w);
}

/* A format of which IsFormatSupported said one thing on a PC and two hours
   later another, while Initialize never changed its mind. */
static void moody(const char *what, const WAVEFORMATEX *w)
{
    printf("%s\n", what);
    opened(w);
}

static void plain(WORD tag, WORD channels, DWORD rate, WORD bits)
{
    char what[64];
    WAVEFORMATEX w = was_format(tag, channels, rate, bits);
    snprintf(what, sizeof what, "%s, %d channels, %lu Hz, %d bits", tag == 3 ? "float" : "pcm", channels, rate, bits);
    one(what, &w);
}

static void extended(const GUID *sub, WORD channels, DWORD rate, WORD bits, WORD valid, DWORD mask)
{
    char what[96];
    WAVEFORMATEXTENSIBLE x = was_formatx(sub, channels, rate, bits, valid, mask);
    snprintf(what, sizeof what, "extensible %s, %d channels (%#lx), %lu Hz, %d bits in %d", sub == &SUB_FLOAT ? "float" : "pcm", channels, mask, rate,
             valid, bits);
    one(what, &x.Format);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;
    IAudioClient *c = was_client();
    HRESULT h = IAudioClient_GetMixFormat(c, &mix);
    if (h != S_OK || mix->nSamplesPerSec != 48000 || mix->nChannels != 2 || mix->wBitsPerSample != 32) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the engine does not mix 48 kHz stereo floats here\n");
        return 0;
    }
    const WAVEFORMATEXTENSIBLE *m = (const WAVEFORMATEXTENSIBLE *)mix;
    printf("mix format: tag %#x, block %d, %lu bytes/s, cbSize %d\n", mix->wFormatTag, mix->nBlockAlign, mix->nAvgBytesPerSec, mix->cbSize);
    printf("  valid bits %d, speakers %#lx, float: %d\n", m->Samples.wValidBitsPerSample, m->dwChannelMask, memcmp(&m->SubFormat, &SUB_FLOAT, sizeof(GUID)) == 0);

    printf("-- pointers\n");
    WAVEFORMATEX *closest = (WAVEFORMATEX *)&closest;
    h = IAudioClient_GetMixFormat(c, NULL);
    printf("GetMixFormat(NULL): %s\n", hr(h));
    h = IAudioClient_IsFormatSupported(c, AUDCLNT_SHAREMODE_SHARED, NULL, &closest);
    printf("IsFormatSupported(NULL, &closest): %s, closest NULL: %d\n", hr(h), closest == NULL);
    h = IAudioClient_IsFormatSupported(c, AUDCLNT_SHAREMODE_SHARED, mix, NULL);
    printf("IsFormatSupported(mix, NULL): %s\n", hr(h));
    IAudioClient_Release(c);

    printf("-- samples\n");
    one("the mix format", mix);
    plain(1, 2, 48000, 8);
    plain(1, 2, 48000, 16);
    plain(1, 2, 48000, 24);
    plain(1, 2, 48000, 32);
    plain(3, 2, 48000, 32);
    plain(1, 2, 48000, 12);
    extended(&SUB_PCM, 2, 48000, 16, 16, 3);
    extended(&SUB_PCM, 2, 48000, 24, 24, 3);
    extended(&SUB_PCM, 2, 48000, 32, 24, 3);
    extended(&SUB_PCM, 2, 48000, 32, 32, 3);
    extended(&SUB_PCM, 2, 48000, 16, 12, 3);
    extended(&SUB_PCM, 2, 48000, 16, 24, 3);
    extended(&SUB_FLOAT, 2, 48000, 32, 32, 3);
    extended(&SUB_FLOAT, 2, 48000, 32, 32, 0);
    WAVEFORMATEX w = was_format(3, 2, 48000, 64);
    moody("float, 64 bits", &w);
    WAVEFORMATEXTENSIBLE x = was_formatx(&SUB_FLOAT, 2, 48000, 32, 24, 3);
    moody("extensible float, 24 bits in 32", &x.Format);

    printf("-- rates\n");
    static const DWORD rates[] = {8000, 11025, 22050, 44100, 96000, 192000, 768000};
    for (int i = 0; i < 7; i++)
        plain(1, 2, rates[i], 16);
    plain(3, 2, 44100, 32);
    extended(&SUB_FLOAT, 2, 44100, 32, 32, 3);

    printf("-- channels\n");
    w = was_format(1, 0, 48000, 16);
    moody("pcm, 0 channels", &w);
    plain(1, 1, 48000, 16);
    plain(1, 1, 11025, 8);
    plain(3, 1, 48000, 32);
    plain(1, 4, 48000, 16);
    plain(3, 8, 48000, 32);
    extended(&SUB_FLOAT, 1, 48000, 32, 32, 4);
    extended(&SUB_FLOAT, 4, 48000, 32, 32, 0x33);
    extended(&SUB_FLOAT, 6, 48000, 32, 32, 0x3f);
    extended(&SUB_FLOAT, 8, 48000, 32, 32, 0x63f);
    extended(&SUB_PCM, 6, 44100, 16, 16, 0x3f);

    printf("-- headers\n");
    w = was_format(3, 2, 48000, 32);
    w.nBlockAlign = 4;
    moody("float, block of one channel", &w);
    w = was_format(3, 2, 48000, 32);
    w.nAvgBytesPerSec = 0;
    moody("float, 0 bytes/s", &w);
    w = was_format(1, 2, 48000, 16);
    w.nAvgBytesPerSec = 1;
    one("pcm, 1 byte/s", &w);
    w = was_format(1, 2, 48000, 16);
    w.wFormatTag = 0;
    moody("tag 0", &w);
    w = was_format(6, 2, 48000, 8);
    moody("A-law", &w);
    x = was_formatx(&SUB_FLOAT, 2, 48000, 32, 32, 3);
    x.Format.cbSize = 0;
    one("extensible, cbSize 0", &x.Format);
    GUID other = SUB_PCM;
    other.Data1 = 2;
    x = was_formatx(&other, 2, 48000, 16, 16, 3);
    moody("extensible, unknown samples", &x.Format);
    CoTaskMemFree(mix);
    return 0;
}
