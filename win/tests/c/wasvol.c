/* The volumes WASAPI gives a program: the session's (ISimpleAudioVolume),
   its channels' (IChannelAudioVolume), a stream's (IAudioStreamVolume) and
   the device's (IAudioEndpointVolume and Ex). Everything is only read, for
   the sound is the user's: no volume and no mute is set, not even wrongly.

   Compared: the volumes of a new session and stream, counts against the
   mix format's channels, errors, and how the device's range, level, scalar
   and step fit together. Not compared: the device's own values, which way
   the scalar bends, and how many channels a sound card sets beyond the
   mix's (Windows tells the card's: six, where the mix has two). */
// libs: ole32 user32
#include "helpers/wasapi.h"

static const GUID OWN = {0x0b0e5d10, 0x2101, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};

/* A callback that only counts its references: nothing here changes a volume. */
typedef struct {
    const IAudioEndpointVolumeCallbackVtbl *table;
    LONG refs;
} Callback;

static HRESULT STDMETHODCALLTYPE cb_query(IAudioEndpointVolumeCallback *This, REFIID id, void **out)
{
    if (!IsEqualGUID(id, &ID_IUnknown) && !IsEqualGUID(id, &ID_IAudioEndpointVolumeCallback)) {
        *out = NULL;
        return E_NOINTERFACE;
    }
    InterlockedIncrement(&((Callback *)This)->refs);
    *out = This;
    return S_OK;
}

static ULONG STDMETHODCALLTYPE cb_add_ref(IAudioEndpointVolumeCallback *This)
{
    return InterlockedIncrement(&((Callback *)This)->refs);
}

static ULONG STDMETHODCALLTYPE cb_release(IAudioEndpointVolumeCallback *This)
{
    return InterlockedDecrement(&((Callback *)This)->refs);
}

static HRESULT STDMETHODCALLTYPE cb_notify(IAudioEndpointVolumeCallback *This, AUDIO_VOLUME_NOTIFICATION_DATA *data)
{
    (void)This;
    (void)data;
    return S_OK;
}

static const IAudioEndpointVolumeCallbackVtbl CALLBACK_TABLE = {cb_query, cb_add_ref, cb_release, cb_notify};

static void session_volumes(const char *what, IUnknown *object, UINT32 mix)
{
    ISimpleAudioVolume *v = NULL;
    IChannelAudioVolume *c = NULL;
    IUnknown_QueryInterface(object, &ID_ISimpleAudioVolume, (void **)&v);
    IUnknown_QueryInterface(object, &ID_IChannelAudioVolume, (void **)&c);
    float volume = 9, all[64], one = 9;
    BOOL mute = 9;
    UINT32 count = 0, full = 0;
    HRESULT h1 = ISimpleAudioVolume_GetMasterVolume(v, &volume);
    HRESULT h2 = ISimpleAudioVolume_GetMute(v, &mute);
    HRESULT h3 = IChannelAudioVolume_GetChannelCount(c, &count);
    printf("%s: volume %s %g, mute %s %d, channels %s, the mix's: %d\n", what, hr(h1), volume, hr(h2), mute, hr(h3), count == mix);
    h1 = IChannelAudioVolume_GetAllVolumes(c, count, all);
    for (UINT32 i = 0; i < count; i++) {
        h2 = IChannelAudioVolume_GetChannelVolume(c, i, &one);
        full += h2 == S_OK && one == 1.0f && all[i] == 1.0f;
    }
    printf("  all volumes %s, every channel full: %d\n", hr(h1), full == count);
    h1 = IChannelAudioVolume_GetChannelVolume(c, count, &one);
    h2 = IChannelAudioVolume_GetAllVolumes(c, count + 1, all);
    h3 = IChannelAudioVolume_GetAllVolumes(c, count - 1, all);
    HRESULT h4 = IChannelAudioVolume_GetAllVolumes(c, 0, all);
    printf("  channel %s past the last; all, one too many %s, one too few %s, none %s\n", hr(h1), hr(h2), hr(h3), hr(h4));
    ISimpleAudioVolume_Release(v);
    IChannelAudioVolume_Release(c);
}

static void stream_volumes(const char *what, IAudioClient *client, UINT32 mix)
{
    IAudioStreamVolume *v = NULL;
    HRESULT h = IAudioClient_GetService(client, &ID_IAudioStreamVolume, (void **)&v);
    printf("%s: GetService(IAudioStreamVolume) %s\n", what, hr(h));
    if (h != S_OK)
        return;
    float all[64], one = 9;
    UINT32 count = 0, full = 0;
    HRESULT h1 = IAudioStreamVolume_GetChannelCount(v, &count);
    HRESULT h2 = IAudioStreamVolume_GetAllVolumes(v, count, all);
    for (UINT32 i = 0; i < count; i++) {
        HRESULT h3 = IAudioStreamVolume_GetChannelVolume(v, i, &one);
        full += h3 == S_OK && one == 1.0f && all[i] == 1.0f;
    }
    printf("  channels %s, the mix's: %d; all volumes %s, every channel full: %d\n", hr(h1), count == mix, hr(h2), full == count);
    h1 = IAudioStreamVolume_GetChannelVolume(v, count, &one);
    h2 = IAudioStreamVolume_GetAllVolumes(v, count + 1, all);
    HRESULT h3 = IAudioStreamVolume_GetAllVolumes(v, count - 1, all);
    printf("  channel %s past the last; all, one too many %s, one too few %s\n", hr(h1), hr(h2), hr(h3));
    h1 = IAudioStreamVolume_GetChannelCount(v, NULL);
    h2 = IAudioStreamVolume_GetChannelVolume(v, 0, NULL);
    h3 = IAudioStreamVolume_GetAllVolumes(v, count, NULL);
    printf("  without a place: count %s, channel %s, all %s\n", hr(h1), hr(h2), hr(h3));
    IAudioStreamVolume_Release(v);
}

static int in_opos(void)
{
    HMODULE m = GetModuleHandleA("win32u.dll");
    return m && GetProcAddress(m, "OpOpenDisplay");
}

static void device_volume(UINT32 mix)
{
    IAudioEndpointVolume *first = NULL;
    IAudioEndpointVolumeEx *v = NULL;
    HRESULT h = IMMDevice_Activate(was_dev, &ID_IAudioEndpointVolume, CLSCTX_ALL, NULL, (void **)&first);
    printf("Activate(IAudioEndpointVolume): %s\n", hr(h));
    h = IAudioEndpointVolume_QueryInterface(first, &ID_IAudioEndpointVolumeEx, (void **)&v);
    printf("IAudioEndpointVolumeEx: %s, the same pointer: %d\n", hr(h), (void *)v == (void *)first);
    IAudioEndpointVolume_Release(first);

    float low = 9, high = 9, by = 9, level = 9, scalar = 9;
    UINT count = 0, step = 0, steps = 0;
    BOOL mute = 9;
    DWORD hardware = 0;
    HRESULT h1 = IAudioEndpointVolumeEx_GetVolumeRange(v, &low, &high, &by);
    HRESULT h2 = IAudioEndpointVolumeEx_GetMasterVolumeLevel(v, &level);
    HRESULT h3 = IAudioEndpointVolumeEx_GetMasterVolumeLevelScalar(v, &scalar);
    HRESULT h4 = IAudioEndpointVolumeEx_GetVolumeStepInfo(v, &step, &steps);
    printf("range %s, rises: %d, in steps: %d; level %s, within it: %d; scalar %s, 0 to 1: %d\n", hr(h1), low < high, by > 0, hr(h2),
           level >= low && level <= high, hr(h3), scalar >= 0 && scalar <= 1);
    double near_step = scalar * (steps - 1.0) - step;
    printf("steps %s, several: %d, now at the one nearest to the scalar: %d\n", hr(h4), steps > 1, near_step > -0.51 && near_step < 0.51);
    h1 = IAudioEndpointVolumeEx_GetMute(v, &mute);
    h2 = IAudioEndpointVolumeEx_QueryHardwareSupport(v, &hardware);
    h3 = IAudioEndpointVolumeEx_GetChannelCount(v, &count);
    printf("mute %s, 0 or 1: %d; hardware %s, only known bits: %d; channels %s, the mix's: %d\n", hr(h1), mute == 0 || mute == 1, hr(h2),
           (hardware & ~7ul) == 0, hr(h3), in_opos() ? count == mix : count >= mix);
    int within = 1;
    for (UINT i = 0; i < count; i++) {
        float l = 99, s = 99, a = 99, b = 99, c = 99;
        h1 = IAudioEndpointVolumeEx_GetChannelVolumeLevel(v, i, &l);
        h2 = IAudioEndpointVolumeEx_GetChannelVolumeLevelScalar(v, i, &s);
        h3 = IAudioEndpointVolumeEx_GetVolumeRangeChannel(v, i, &a, &b, &c);
        within &= h1 == S_OK && h2 == S_OK && h3 == S_OK && l >= a && l <= b && s >= 0 && s <= 1 && c > 0;
    }
    printf("every channel within its range: %d\n", within);
    float x, y, z;
    h1 = IAudioEndpointVolumeEx_GetChannelVolumeLevel(v, count, &x);
    h2 = IAudioEndpointVolumeEx_GetChannelVolumeLevelScalar(v, count, &x);
    h3 = IAudioEndpointVolumeEx_GetVolumeRangeChannel(v, count, &x, &y, &z);
    printf("past the last channel: level %s, scalar %s, range %s\n", hr(h1), hr(h2), hr(h3));
    h1 = IAudioEndpointVolumeEx_GetVolumeRange(v, NULL, &y, &z);
    h2 = IAudioEndpointVolumeEx_GetVolumeStepInfo(v, NULL, NULL);
    h3 = IAudioEndpointVolumeEx_GetChannelCount(v, NULL);
    printf("without a place: range %s, steps %s, channels %s", hr(h1), hr(h2), hr(h3));
    h1 = IAudioEndpointVolumeEx_GetMasterVolumeLevel(v, NULL);
    h2 = IAudioEndpointVolumeEx_GetMasterVolumeLevelScalar(v, NULL);
    h3 = IAudioEndpointVolumeEx_GetMute(v, NULL);
    printf(", level %s, scalar %s, mute %s\n", hr(h1), hr(h2), hr(h3));

    puts("-- its callbacks");
    Callback a = {&CALLBACK_TABLE, 1}, b = {&CALLBACK_TABLE, 1};
    IAudioEndpointVolumeCallback *pa = (IAudioEndpointVolumeCallback *)&a, *pb = (IAudioEndpointVolumeCallback *)&b;
    h1 = IAudioEndpointVolumeEx_RegisterControlChangeNotify(v, NULL);
    h2 = IAudioEndpointVolumeEx_UnregisterControlChangeNotify(v, NULL);
    printf("none: register %s, unregister %s\n", hr(h1), hr(h2));
    h = IAudioEndpointVolumeEx_RegisterControlChangeNotify(v, pa);
    printf("register: %s, references %ld\n", hr(h), a.refs);
    h = IAudioEndpointVolumeEx_UnregisterControlChangeNotify(v, pb);
    printf("unregister one never registered: %s, references %ld\n", hr(h), b.refs);
    h = IAudioEndpointVolumeEx_UnregisterControlChangeNotify(v, pa);
    printf("unregister: %s, references %ld\n", hr(h), a.refs);
    IAudioEndpointVolumeEx_RegisterControlChangeNotify(v, pb);
    ULONG left = IAudioEndpointVolumeEx_Release(v);
    printf("released while one is registered: %lu, references %ld\n", left, b.refs);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;
    IAudioClient *client = was_client(), *mono = was_client();
    WAVEFORMATEX *mix = NULL;
    IAudioClient_GetMixFormat(client, &mix);

    puts("-- a session without a stream");
    IAudioSessionManager *manager = NULL;
    IMMDevice_Activate(was_dev, &ID_IAudioSessionManager, CLSCTX_ALL, NULL, (void **)&manager);
    ISimpleAudioVolume *v = NULL;
    HRESULT h = IAudioSessionManager_GetSimpleAudioVolume(manager, &OWN, AUDCLNT_STREAMFLAGS_NOPERSIST, &v);
    printf("GetSimpleAudioVolume: %s\n", hr(h));
    session_volumes("by the manager", (IUnknown *)v, mix->nChannels);

    puts("-- streams");
    IAudioStreamVolume *none = NULL;
    h = IAudioClient_GetService(client, &ID_IAudioStreamVolume, (void **)&none);
    printf("GetService before Initialize: %s\n", hr(h));
    h = IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST, 2000000, 0, mix, &OWN);
    printf("Initialize with the mix format: %s\n", hr(h));
    stream_volumes("mix format", client, mix->nChannels);
    WAVEFORMATEX one = was_format(WAVE_FORMAT_PCM, 1, 44100, 16);
    h = IAudioClient_Initialize(mono, AUDCLNT_SHAREMODE_SHARED,
                                AUDCLNT_STREAMFLAGS_NOPERSIST | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 2000000, 0,
                                &one, &OWN);
    printf("Initialize with one channel, converted: %s\n", hr(h));
    stream_volumes("one channel", mono, mix->nChannels);
    IUnknown *service = NULL;
    h = IAudioClient_GetService(mono, &ID_ISimpleAudioVolume, (void **)&service);
    printf("GetService(ISimpleAudioVolume): %s\n", hr(h));
    session_volumes("by the client", service, mix->nChannels);
    IUnknown *channels = NULL, *u1 = NULL, *u2 = NULL;
    h = IAudioClient_GetService(mono, &ID_IChannelAudioVolume, (void **)&channels);
    IUnknown_QueryInterface(service, &ID_IUnknown, (void **)&u1);
    IUnknown_QueryInterface(channels, &ID_IUnknown, (void **)&u2);
    printf("GetService(IChannelAudioVolume): %s, a face of the same object: %d\n", hr(h), u1 == u2);
    IUnknown_Release(u1);
    IUnknown_Release(u2);
    IUnknown_Release(channels);
    IUnknown_Release(service);

    puts("-- the device");
    // (win32u.dll is there once user32.dll is.)
    GetDesktopWindow();
    device_volume(mix->nChannels);

    IAudioClient_Release(client);
    IAudioClient_Release(mono);
    ISimpleAudioVolume_Release(v);
    IAudioSessionManager_Release(manager);
    CoTaskMemFree(mix);
    return 0;
}
