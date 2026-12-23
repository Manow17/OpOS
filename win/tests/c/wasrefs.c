/* The audio clients as COM objects: Activate for each version, the
   interfaces QueryInterface finds and which are the same pointer, GetService
   for every IID before and after Initialize (a stream, an adjustable one, a
   loopback), the same service asked for twice, and what lives on when the
   client, the device or the enumerator is released first. Compared with
   Windows on silent streams. Reference counts are only compared where an
   object goes away, and not for a client whose session services were asked
   for: Windows lets go of those on a thread of its own. */
// libs: ole32
#include "helpers/wasapi.h"

#define SHOW(call)                       \
    do {                                 \
        HRESULT h_ = (call);             \
        printf("  %s: %s\n", #call, hr(h_)); \
    } while (0)

static const struct {
    const char *name;
    const GUID *id;
} ids[] = {
    {"IUnknown", &ID_IUnknown},
    {"IAudioClient", &ID_IAudioClient},
    {"IAudioClient2", &ID_IAudioClient2},
    {"IAudioClient3", &ID_IAudioClient3},
    {"IAudioRenderClient", &ID_IAudioRenderClient},
    {"IAudioCaptureClient", &ID_IAudioCaptureClient},
    {"IAudioClock", &ID_IAudioClock},
    {"IAudioClock2", &ID_IAudioClock2},
    {"IAudioClockAdjustment", &ID_IAudioClockAdjustment},
    {"ISimpleAudioVolume", &ID_ISimpleAudioVolume},
    {"IAudioStreamVolume", &ID_IAudioStreamVolume},
    {"IChannelAudioVolume", &ID_IChannelAudioVolume},
    {"IAudioSessionControl", &ID_IAudioSessionControl},
    {"IAudioSessionControl2", &ID_IAudioSessionControl2},
    {"IAudioSessionManager", &ID_IAudioSessionManager},
    {"IAudioMeterInformation", &ID_IAudioMeterInformation},
    {"IAudioEndpointVolume", &ID_IAudioEndpointVolume},
    {"IMMDevice", &ID_IMMDevice},
};
#define COUNT ((int)(sizeof ids / sizeof ids[0]))

static WAVEFORMATEX format;

/* GetService for every IID, twice where there is one. */
static void services(const char *what, IAudioClient *c)
{
    printf("-- services: %s\n", what);
    for (int i = 0; i < COUNT; i++) {
        IUnknown *a = (IUnknown *)&a, *b = NULL;
        HRESULT h = IAudioClient_GetService(c, ids[i].id, (void **)&a);
        printf("  %s: %s", ids[i].name, hr(h));
        if (h != S_OK) {
            printf(", NULL: %d\n", a == NULL);
            continue;
        }
        h = IAudioClient_GetService(c, ids[i].id, (void **)&b);
        printf(", again %s, the same: %d\n", hr(h), a == b);
        IUnknown_Release(b);
        IUnknown_Release(a);
    }
    SHOW(IAudioClient_GetService(c, &ID_IAudioRenderClient, NULL));
}

/* Which of the interfaces of this part an object has. */
static void interfaces(const char *what, IUnknown *u)
{
    IUnknown *self = NULL;
    IUnknown_QueryInterface(u, &ID_IUnknown, (void **)&self);
    printf("  %s:", what);
    for (int i = 1; i < 8; i++) {
        IUnknown *v = (IUnknown *)&v, *who = NULL;
        HRESULT h = IUnknown_QueryInterface(u, ids[i].id, (void **)&v);
        if (h != S_OK) {
            if (h != E_NOINTERFACE || v != NULL)
                printf(" %s %s", ids[i].name, hr(h));
            continue;
        }
        IUnknown_QueryInterface(v, &ID_IUnknown, (void **)&who);
        printf(" %s%s%s", ids[i].name, v == u ? " (same pointer)" : "", who == self ? "" : " (another object!)");
        IUnknown_Release(who);
        IUnknown_Release(v);
    }
    IUnknown *agile = NULL;
    HRESULT h = IUnknown_QueryInterface(u, &ID_IAgileObject, (void **)&agile);
    printf(", IAgileObject %s\n", hr(h));
    if (agile != NULL)
        IUnknown_Release(agile);
    IUnknown_Release(self);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;
    format = was_format(3, 2, 48000, 32);

    printf("-- the versions\n");
    IAudioClient *c = NULL;
    for (int i = 1; i <= 3; i++) {
        HRESULT h = IMMDevice_Activate(was_dev, ids[i].id, CLSCTX_ALL, NULL, (void **)&c);
        printf("  Activate(%s): %s\n", ids[i].name, hr(h));
        interfaces("it is", (IUnknown *)c);
        printf("  released: %lu left\n", IAudioClient_Release(c));
    }
    IAudioClient *other = was_client();
    c = was_client();
    printf("  two clients differ: %d\n", c != other);
    IAudioClient_Release(other);

    services("before Initialize", c);
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 1000000, 0, &format));
    services("a stream", c);
    IAudioClient_Release(c);
    c = was_client();
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_RATEADJUST, 1000000, 0, &format));
    services("an adjustable stream", c);
    IAudioClient_Release(c);
    c = was_client();
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_LOOPBACK, 1000000, 0, &format));
    services("a loopback", c);
    IAudioClient_Release(c);

    printf("-- the services as objects\n");
    IAudioRenderClient *r = NULL;
    IAudioClock *k = NULL;
    c = was_client();
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 1000000, 0, &format));
    SHOW(IAudioClient_GetService(c, &ID_IAudioRenderClient, (void **)&r));
    SHOW(IAudioClient_GetService(c, &ID_IAudioClock, (void **)&k));
    interfaces("render client", (IUnknown *)r);
    interfaces("clock", (IUnknown *)k);

    printf("-- the client released first\n");
    UINT64 f = 0, p = 77, q = 0;
    BYTE *b = NULL;
    SHOW(IAudioRenderClient_GetBuffer(r, 4800, &b));
    SHOW(IAudioRenderClient_ReleaseBuffer(r, 4800, AUDCLNT_BUFFERFLAGS_SILENT));
    SHOW(IAudioClient_Start(c));
    IAudioClient_Release(c);
    SHOW(IAudioClock_GetFrequency(k, &f));
    printf("  frequency %llu\n", f);
    SHOW(IAudioClock_GetPosition(k, &p, NULL));
    ULONGLONG t0 = GetTickCount64();
    do {
        Sleep(10);
        IAudioClock_GetPosition(k, &q, NULL);
    } while (q <= p && GetTickCount64() - t0 < 5000);
    printf("  still plays: %d\n", q > p);
    SHOW(IAudioRenderClient_GetBuffer(r, 0, &b));
    SHOW(IAudioRenderClient_ReleaseBuffer(r, 0, 0));
    printf("  render client released: %lu left\n", IAudioRenderClient_Release(r));
    printf("  clock released: %lu left\n", IAudioClock_Release(k));

    printf("-- the device and the enumerator released first\n");
    c = was_client();
    IMMDevice_Release(was_dev);
    IMMDeviceEnumerator_Release(was_enum);
    SHOW(was_init(c, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 1000000, 0, &format));
    SHOW(IAudioClient_Start(c));
    SHOW(IAudioClient_Stop(c));
    printf("  released: %lu left\n", IAudioClient_Release(c));
    CoUninitialize();
    return 0;
}
