/* What WASAPI tells of the output that plays: another one is chosen, as the
   Sound page does, and chosen back, while a client listens and a stream of
   silence runs. Nothing in WASAPI chooses an output, so this program asks
   the kernel itself (\Device\Audio\Control). Runs in OpOS only.

   Prints "wasapidevs: done" at the end, or what is wrong and ends with 1. */
// opos only: it chooses the output
// libs: ole32
#include "../../../win/tests/c/helpers/wasapi.h"
#include "helpers/audiodev.h"

static int wrong;
#define CHECK(ok)                                                            \
    do {                                                                     \
        if (!(ok)) {                                                         \
            printf("wasapidevs: WRONG at line %d: %s\n", __LINE__, #ok);     \
            wrong = 1;                                                       \
        }                                                                    \
    } while (0)

/* ------------------------------------------------------------ the client -- */

static CRITICAL_SECTION guard;
static struct {
    int defaults, others;
    int roles; /* a bit for each */
    WCHAR id[80];
} seen;

static HRESULT STDMETHODCALLTYPE query(IMMNotificationClient *t, REFIID iid, void **out)
{
    (void)iid;
    *out = t;
    return S_OK;
}
static ULONG STDMETHODCALLTYPE count(IMMNotificationClient *t) { (void)t; return 2; }
static HRESULT STDMETHODCALLTYPE state(IMMNotificationClient *t, LPCWSTR id, DWORD s)
{
    (void)t, (void)id, (void)s;
    seen.others++;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE came_or_went(IMMNotificationClient *t, LPCWSTR id)
{
    (void)t, (void)id;
    seen.others++;
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE chosen(IMMNotificationClient *t, EDataFlow flow, ERole role, LPCWSTR id)
{
    (void)t;
    EnterCriticalSection(&guard);
    seen.defaults++;
    if (flow == eRender)
        seen.roles |= 1 << role;
    lstrcpynW(seen.id, id ? id : L"", 80);
    LeaveCriticalSection(&guard);
    return S_OK;
}
static HRESULT STDMETHODCALLTYPE value(IMMNotificationClient *t, LPCWSTR id, const PROPERTYKEY key)
{
    (void)t, (void)id, (void)key;
    return S_OK;
}
static IMMNotificationClientVtbl table = {query, count, count, state, came_or_went, came_or_went, chosen, value};
static IMMNotificationClient client = {&table};

static int defaults(void)
{
    EnterCriticalSection(&guard);
    int n = seen.defaults;
    LeaveCriticalSection(&guard);
    return n;
}

static int is_default(const WCHAR *id)
{
    IMMDevice *d;
    WCHAR *now = NULL;
    int same = 0;
    if (IMMDeviceEnumerator_GetDefaultAudioEndpoint(was_enum, eRender, eConsole, &d) == S_OK) {
        if (IMMDevice_GetId(d, &now) == S_OK)
            same = lstrcmpW(id, now) == 0;
        CoTaskMemFree(now);
        IMMDevice_Release(d);
    }
    return same;
}

/* Chooses an output; the client hears of it once for each role. */
static void choose(UINT32 id, int listening)
{
    int before = defaults();
    seen.roles = 0;
    CHECK(audio_ask(SET_OUTPUT, &id, 4, NULL, 0) == 0);
    for (int i = 0; i < 100 && defaults() < before + 3 && (listening || i < 10); i++)
        Sleep(50);
    Sleep(100); /* one too many? */
    CHECK(defaults() == before + (listening ? 3 : 0));
    if (listening) {
        CHECK(seen.roles == 7);
        CHECK(is_default(seen.id));
    }
}

int main(void)
{
    static Outputs all;
    UINT32 levels[8], first, second = DEFAULT, padding = 0;
    WCHAR *id = NULL;
    setvbuf(stdout, NULL, _IONBF, 0);
    InitializeCriticalSection(&guard);
    if (!audio_open() || audio_ask(OUTPUTS, NULL, 0, &all, sizeof all) != 0) {
        printf("OPOS-WAITS: the kernel's audio (piece 5)\n");
        return 0;
    }
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    CHECK(audio_ask(LEVELS, NULL, 0, levels, sizeof levels) == 0);
    first = levels[5]; /* what plays now */
    for (UINT32 i = 0; i < all.count; i++)
        if (all.outputs[i].id != first)
            second = all.outputs[i].id;
    if (second == DEFAULT) {
        printf("OPOS-WAITS: a second output (pieces 4 and 5)\n");
        return 0;
    }
    if (!was_open())
        return 1;
    CHECK(IMMDevice_GetId(was_dev, &id) == S_OK && is_default(id));

    /* A stream on the output that is left goes on. */
    IAudioClient *c = was_client();
    WAVEFORMATEX *mix;
    IAudioRenderClient *r;
    BYTE *data;
    CHECK(IAudioClient_GetMixFormat(c, &mix) == S_OK);
    CHECK(was_init(c, 0, 10000000, 0, mix) == S_OK);
    CHECK(IAudioClient_GetService(c, &ID_IAudioRenderClient, (void **)&r) == S_OK);
    CHECK(IAudioRenderClient_GetBuffer(r, 48000, &data) == S_OK);
    CHECK(IAudioRenderClient_ReleaseBuffer(r, 48000, AUDCLNT_BUFFERFLAGS_SILENT) == S_OK);
    CHECK(IAudioClient_Start(c) == S_OK);

    CHECK(IMMDeviceEnumerator_RegisterEndpointNotificationCallback(was_enum, &client) == S_OK);
    choose(second, 1);
    CHECK(!is_default(id));
    choose(first, 1);
    CHECK(is_default(id));
    CHECK(seen.others == 0);
    CHECK(IMMDeviceEnumerator_UnregisterEndpointNotificationCallback(was_enum, &client) == S_OK);
    choose(second, 0);
    choose(DEFAULT, 0);
    Sleep(1000);
    CHECK(IAudioClient_GetCurrentPadding(c, &padding) == S_OK && padding == 0);
    CHECK(IAudioClient_Stop(c) == S_OK);
    printf(wrong ? "wasapidevs: something was wrong\n" : "wasapidevs: done\n");
    return wrong;
}
