/* IAudioClient2 and 3: SetClientProperties (sizes, categories, wrong
   options, after Initialize), IsOffloadCapable, GetBufferSizeLimits, the
   periods of the engine for several formats, and what
   InitializeSharedAudioStream refuses. Compared with Windows. The periods
   are the sound card's, so only their relations are. No call of
   InitializeSharedAudioStream succeeds here: it does not know
   AUDCLNT_STREAMFLAGS_NOPERSIST, which every stream of these programs has
   on Windows, so each call has it or comes after Initialize. Not asked
   for: the communications, chat and speech categories (they turn other
   programs down). */
// libs: ole32
#include "helpers/wasapi.h"

#define SHOW(call)                       \
    do {                                 \
        HRESULT h_ = (call);             \
        printf("  %s: %s\n", #call, hr(h_)); \
    } while (0)
#define NOPERSIST AUDCLNT_STREAMFLAGS_NOPERSIST

static WAVEFORMATEX *mix;

static IAudioClient3 *client3(void)
{
    IAudioClient3 *c = NULL;
    HRESULT h = IMMDevice_Activate(was_dev, &ID_IAudioClient3, CLSCTX_ALL, NULL, (void **)&c);
    if (h != S_OK)
        printf("Activate(IAudioClient3): %s\n", hr(h));
    return c;
}

static HRESULT properties(UINT32 bytes, int category, int options)
{
    union {
        AudioClientProperties p;
        char room[128];
    } u;
    IAudioClient3 *c = client3();
    memset(&u, 0, sizeof u);
    u.p.cbSize = bytes;
    u.p.eCategory = (AUDIO_STREAM_CATEGORY)category;
    u.p.Options = (AUDCLNT_STREAMOPTIONS)options;
    HRESULT h = IAudioClient3_SetClientProperties(c, &u.p);
    IAudioClient3_Release(c);
    return h;
}

static void periods(IAudioClient3 *c, const char *what, const WAVEFORMATEX *w)
{
    UINT32 usual = 77, step = 77, least = 77, most = 77;
    HRESULT h = IAudioClient3_GetSharedModeEnginePeriod(c, w, &usual, &step, &least, &most);
    printf("  %s: %s", what, hr(h));
    if (h == S_OK)
        printf(", in order: %d, multiples: %d\n", 0 < least && least <= usual && usual <= most, step != 0 && usual % step == 0 && least % step == 0 && most % step == 0);
    else if (w != NULL)
        printf(", %u %u %u %u\n", usual, step, least, most);
    else
        printf("\n");
}

static void refused(const char *what, DWORD flags, UINT32 period, const WAVEFORMATEX *w)
{
    IAudioClient3 *c = client3();
    HRESULT h = IAudioClient3_InitializeSharedAudioStream(c, flags | NOPERSIST, period, w, NULL);
    printf("  %s: %s\n", what, hr(h));
    IAudioClient3_Release(c);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;
    IAudioClient3 *c = client3();
    IAudioClient3_GetMixFormat(c, &mix);
    WAVEFORMATEX whole = was_format(1, mix->nChannels, mix->nSamplesPerSec, 16);
    WAVEFORMATEX slower = was_format(1, mix->nChannels, mix->nSamplesPerSec / 2, 16);

    printf("-- SetClientProperties\n");
    SHOW(IAudioClient3_SetClientProperties(c, NULL));
    static const UINT32 sizes[] = {0, 8, 12, 13, 16, 20, 100};
    for (int i = 0; i < 7; i++)
        printf("  %u bytes: %s\n", sizes[i], hr(properties(sizes[i], 0, 0)));
    static const int categories[] = {0, 1, 2, 4, 5, 6, 7, 10, 11, 99, -1};
    for (int i = 0; i < 11; i++)
        printf("  category %d: %s\n", categories[i], hr(properties(16, categories[i], 0)));
    printf("  options 0x100: %s\n", hr(properties(16, 0, 0x100)));
    AudioClientProperties p;
    memset(&p, 0, sizeof p);
    p.cbSize = sizeof p;
    p.eCategory = AudioCategory_GameEffects;
    SHOW(IAudioClient3_SetClientProperties(c, &p));
    p.eCategory = AudioCategory_Media;
    SHOW(IAudioClient3_SetClientProperties(c, &p));

    printf("-- offload\n");
    BOOL can = 77;
    HRESULT h = IAudioClient3_IsOffloadCapable(c, AudioCategory_Media, &can);
    printf("  IsOffloadCapable(media): %s, TRUE or FALSE: %d\n", hr(h), can == TRUE || can == FALSE);
    SHOW(IAudioClient3_IsOffloadCapable(c, AudioCategory_Media, NULL));
    SHOW(IAudioClient3_IsOffloadCapable(c, (AUDIO_STREAM_CATEGORY)99, &can));
    REFERENCE_TIME least = 77, most = 77;
    SHOW(IAudioClient3_GetBufferSizeLimits(c, mix, TRUE, &least, &most));
    printf("  untouched: %d\n", least == 77 && most == 77);

    printf("-- the engine's periods\n");
    UINT32 usual = 0, a = 77, b = 77, d = 77, now = 77;
    WAVEFORMATEX *current = NULL;
    periods(c, "the mix format", mix);
    periods(c, "16 bits", &whole);
    periods(c, "another rate", &slower);
    periods(c, "NULL", NULL);
    SHOW(IAudioClient3_GetSharedModeEnginePeriod(c, mix, NULL, &a, &b, &d));
    SHOW(IAudioClient3_GetSharedModeEnginePeriod(c, mix, &a, NULL, &b, &d));
    SHOW(IAudioClient3_GetSharedModeEnginePeriod(c, mix, &a, &b, &d, NULL));
    h = IAudioClient3_GetCurrentSharedModeEnginePeriod(c, &current, &now);
    printf("  current: %s, the mix format: %d\n", hr(h), current != NULL && current->cbSize == mix->cbSize && memcmp(current, mix, sizeof *mix + mix->cbSize) == 0);
    CoTaskMemFree(current);
    h = IAudioClient3_GetSharedModeEnginePeriod(c, mix, &usual, &a, &b, &d);
    printf("  the usual one: %s, the current one within its range: %d\n", hr(h), now >= b && now <= d);
    SHOW(IAudioClient3_GetCurrentSharedModeEnginePeriod(c, NULL, &now));
    SHOW(IAudioClient3_GetCurrentSharedModeEnginePeriod(c, &current, NULL));

    printf("-- after Initialize\n");
    UINT32 frames = 0;
    h = was_init((IAudioClient *)c, 0, 1000000, 0, mix);
    printf("  Initialize: %s\n", hr(h));
    SHOW(IAudioClient3_SetClientProperties(c, &p));
    periods(c, "the mix format", mix);
    h = IAudioClient3_GetBufferSize(c, &frames);
    printf("  GetBufferSize: %s, 100 ms: %d\n", hr(h), frames == mix->nSamplesPerSec / 10);
    SHOW(IAudioClient3_Start(c));
    SHOW(IAudioClient3_Stop(c));
    IAudioClient3_Release(c);
    c = client3();
    h = was_init((IAudioClient *)c, 0, 1000000, 0, mix);
    printf("  Initialize: %s\n", hr(h));
    if (h == S_OK)
        SHOW(IAudioClient3_InitializeSharedAudioStream(c, 0, usual, mix, NULL));
    IAudioClient3_Release(c);

    printf("-- InitializeSharedAudioStream with NOPERSIST\n");
    refused("the usual period", 0, usual, mix);
    refused("with events", AUDCLNT_STREAMFLAGS_EVENTCALLBACK, usual, mix);
    refused("no format", 0, usual, NULL);
    refused("period 0", 0, 0, mix);
    refused("another rate", 0, usual, &slower);
    c = client3();
    SHOW(IAudioClient3_InitializeSharedAudioStream(c, NOPERSIST, usual, mix, NULL));
    h = was_init((IAudioClient *)c, 0, 1000000, 0, mix);
    printf("  Initialize after that: %s\n", hr(h));
    IAudioClient3_Release(c);
    CoTaskMemFree(mix);
    return 0;
}
