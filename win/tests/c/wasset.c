/* What sets a volume in WASAPI, and who hears of it: the session's volume
   and mute, the channels', a stream's, the device's (scalar, decibels,
   steps, mute, channels), the values read back through other objects, the
   callbacks with their contexts, and what is out of range. And
   IAudioClient3's own way to initialize, which cannot be told to leave
   nothing in the registry.

   Expected is what Microsoft's documentation says; nothing here can be
   tried on a PC somebody uses. Prints only what is wrong, ends with 1 then. */
// opos only: it sets volumes
// libs: ole32
#include "helpers/wasapi.h"
#include <math.h>

static int wrong;

static void check(int ok, const char *what, int line)
{
    if (!ok) {
        fprintf(stderr, "line %d: %s\n", line, what);
        wrong = 1;
    }
}
#define CHECK(ok) check((ok) != 0, #ok, __LINE__)
#define GIVES(want, call)                                                    \
    do {                                                                     \
        HRESULT h_ = (call);                                                 \
        if (h_ != (want)) {                                                  \
            fprintf(stderr, "line %d: %s: %s\n", __LINE__, #call, hr(h_));   \
            wrong = 1;                                                       \
        }                                                                    \
    } while (0)

static int near_to(float a, float b)
{
    return fabsf(a - b) < 0.0005f;
}

static const GUID MINE = {0x51c1d8a2, 0x77b0, 0x4c5e, {0x9d, 0x11, 0x2f, 0x60, 0x3e, 0x8a, 0x14, 0x07}};
static const GUID SESSION = {0x3a7e0f14, 0x0c6b, 0x4d29, {0x8b, 0x52, 0x90, 0x4d, 0x7c, 0x21, 0xfe, 0x33}};

/* ------------------------------------------------------- the callbacks ---- */

static CRITICAL_SECTION guard;
static HANDLE called;
static struct {
    int simple, channel, notify;
    float volume, channels[2], master;
    int mute, master_mute, changed, count;
    int mine;       /* the last context was MINE */
    DWORD thread;
} seen;

static HRESULT STDMETHODCALLTYPE cb_query(IAudioSessionEvents *t, REFIID iid, void **out)
{
    (void)iid;
    *out = t;
    return S_OK;
}
static ULONG STDMETHODCALLTYPE cb_ref(IAudioSessionEvents *t) { (void)t; return 2; }
static HRESULT STDMETHODCALLTYPE cb_name(IAudioSessionEvents *t, LPCWSTR n, LPCGUID c) { (void)t; (void)n; (void)c; return S_OK; }
static HRESULT STDMETHODCALLTYPE cb_group(IAudioSessionEvents *t, LPCGUID g, LPCGUID c) { (void)t; (void)g; (void)c; return S_OK; }
static HRESULT STDMETHODCALLTYPE cb_state(IAudioSessionEvents *t, AudioSessionState s) { (void)t; (void)s; return S_OK; }
static HRESULT STDMETHODCALLTYPE cb_gone(IAudioSessionEvents *t, AudioSessionDisconnectReason r) { (void)t; (void)r; return S_OK; }

static void note_context(LPCGUID c)
{
    seen.mine = c != NULL && IsEqualGUID(c, &MINE);
    seen.thread = GetCurrentThreadId();
}

static HRESULT STDMETHODCALLTYPE cb_simple(IAudioSessionEvents *t, float v, BOOL m, LPCGUID c)
{
    (void)t;
    EnterCriticalSection(&guard);
    seen.simple++;
    seen.volume = v;
    seen.mute = m;
    note_context(c);
    LeaveCriticalSection(&guard);
    SetEvent(called);
    return S_OK;
}

static HRESULT STDMETHODCALLTYPE cb_channel(IAudioSessionEvents *t, DWORD n, float *v, DWORD changed, LPCGUID c)
{
    (void)t;
    EnterCriticalSection(&guard);
    seen.channel++;
    seen.count = (int)n;
    seen.changed = (int)changed;
    for (DWORD i = 0; i < n && i < 2; i++)
        seen.channels[i] = v[i];
    note_context(c);
    LeaveCriticalSection(&guard);
    SetEvent(called);
    return S_OK;
}

static IAudioSessionEventsVtbl session_table = {cb_query, cb_ref, cb_ref, cb_name, cb_name, cb_simple, cb_channel, cb_group, cb_state, cb_gone};
static IAudioSessionEvents session_events = {&session_table};

static HRESULT STDMETHODCALLTYPE ep_query(IAudioEndpointVolumeCallback *t, REFIID iid, void **out)
{
    (void)iid;
    *out = t;
    return S_OK;
}
static ULONG STDMETHODCALLTYPE ep_ref(IAudioEndpointVolumeCallback *t) { (void)t; return 2; }
static HRESULT STDMETHODCALLTYPE ep_notify(IAudioEndpointVolumeCallback *t, PAUDIO_VOLUME_NOTIFICATION_DATA d)
{
    (void)t;
    EnterCriticalSection(&guard);
    seen.notify++;
    seen.master = d->fMasterVolume;
    seen.master_mute = d->bMuted;
    seen.count = (int)d->nChannels;
    note_context(&d->guidEventContext);
    LeaveCriticalSection(&guard);
    SetEvent(called);
    return S_OK;
}
static IAudioEndpointVolumeCallbackVtbl endpoint_table = {ep_query, ep_ref, ep_ref, ep_notify};
static IAudioEndpointVolumeCallback endpoint_events = {&endpoint_table};

/* Waits until `*n` is `want` (5 s at most), then a little for one too many. */
static int came(const int *n, int want)
{
    for (int i = 0; i < 100; i++) {
        EnterCriticalSection(&guard);
        int have = *n;
        LeaveCriticalSection(&guard);
        if (have >= want)
            break;
        WaitForSingleObject(called, 50);
    }
    Sleep(50);
    EnterCriticalSection(&guard);
    int have = *n;
    LeaveCriticalSection(&guard);
    return have == want;
}

/* ----------------------------------------------------------- sessions ---- */

static void sessions(IAudioSessionManager *m)
{
    ISimpleAudioVolume *v, *other;
    IAudioSessionControl *c;
    IChannelAudioVolume *ch;
    ISimpleAudioVolume *own;
    float f = -1, before = -1, two[2] = {0.5f, 0.25f}, back[2];
    BOOL mute = 7;
    /* Open before any is set: a new one may start as the program's last. */
    GIVES(S_OK, IAudioSessionManager_GetSimpleAudioVolume(m, NULL, 0, &own));
    GIVES(S_OK, ISimpleAudioVolume_GetMasterVolume(own, &before));
    CHECK(before != 0.25f);
    GIVES(S_OK, IAudioSessionManager_GetSimpleAudioVolume(m, &SESSION, 0, &v));
    GIVES(S_OK, IAudioSessionManager_GetSimpleAudioVolume(m, &SESSION, 0, &other));
    GIVES(S_OK, IAudioSessionManager_GetAudioSessionControl(m, &SESSION, 0, &c));
    GIVES(S_OK, IAudioSessionControl_QueryInterface(c, &ID_IChannelAudioVolume, (void **)&ch));
    GIVES(S_OK, IAudioSessionControl_RegisterAudioSessionNotification(c, &session_events));

    GIVES(S_OK, ISimpleAudioVolume_SetMasterVolume(v, 0.25f, &MINE));
    GIVES(S_OK, ISimpleAudioVolume_GetMasterVolume(other, &f));
    CHECK(f == 0.25f);
    CHECK(came(&seen.simple, 1));
    CHECK(seen.volume == 0.25f && !seen.mute && seen.mine && seen.thread != GetCurrentThreadId());
    GIVES(S_OK, ISimpleAudioVolume_SetMasterVolume(v, 0.25f, &MINE)); /* no change */
    CHECK(came(&seen.simple, 1));
    GIVES(S_OK, ISimpleAudioVolume_SetMute(other, TRUE, NULL));
    CHECK(came(&seen.simple, 2));
    CHECK(seen.volume == 0.25f && seen.mute && !seen.mine);
    GIVES(S_OK, ISimpleAudioVolume_GetMute(v, &mute));
    CHECK(mute == TRUE);
    GIVES(S_OK, ISimpleAudioVolume_SetMute(v, FALSE, NULL));
    CHECK(came(&seen.simple, 3));
    GIVES(E_INVALIDARG, ISimpleAudioVolume_SetMasterVolume(v, 1.5f, NULL));
    GIVES(E_INVALIDARG, ISimpleAudioVolume_SetMasterVolume(v, -0.1f, NULL));
    GIVES(S_OK, ISimpleAudioVolume_GetMasterVolume(v, &f));
    CHECK(f == 0.25f);

    GIVES(S_OK, IChannelAudioVolume_SetAllVolumes(ch, 2, two, &MINE));
    CHECK(came(&seen.channel, 1));
    CHECK(seen.count == 2 && seen.channels[0] == 0.5f && seen.channels[1] == 0.25f && seen.mine);
    GIVES(S_OK, IChannelAudioVolume_SetChannelVolume(ch, 1, 0.75f, NULL));
    CHECK(came(&seen.channel, 2));
    CHECK(seen.channels[0] == 0.5f && seen.channels[1] == 0.75f && seen.changed == 1 && !seen.mine);
    GIVES(S_OK, IChannelAudioVolume_GetAllVolumes(ch, 2, back));
    CHECK(back[0] == 0.5f && back[1] == 0.75f);
    GIVES(E_INVALIDARG, IChannelAudioVolume_SetChannelVolume(ch, 2, 0.5f, NULL));
    GIVES(E_INVALIDARG, IChannelAudioVolume_SetChannelVolume(ch, 0, 1.01f, NULL));
    GIVES(E_INVALIDARG, IChannelAudioVolume_SetAllVolumes(ch, 1, two, NULL));

    /* Another session is left alone. */
    GIVES(S_OK, ISimpleAudioVolume_GetMasterVolume(own, &f));
    CHECK(f == before);
    ISimpleAudioVolume_Release(own);

    GIVES(S_OK, IAudioSessionControl_UnregisterAudioSessionNotification(c, &session_events));
    GIVES(S_OK, ISimpleAudioVolume_SetMasterVolume(v, 1.0f, NULL));
    CHECK(came(&seen.simple, 3));
    IChannelAudioVolume_Release(ch);
    IAudioSessionControl_Release(c);
    ISimpleAudioVolume_Release(other);
    ISimpleAudioVolume_Release(v);
}

/* -------------------------------------------------------- the device's ---- */

static void endpoint(void)
{
    IAudioEndpointVolume *v, *other;
    float f, low, high, step;
    UINT at, steps;
    BOOL mute;
    GIVES(S_OK, IMMDevice_Activate(was_dev, &ID_IAudioEndpointVolume, CLSCTX_ALL, NULL, (void **)&v));
    GIVES(S_OK, IMMDevice_Activate(was_dev, &ID_IAudioEndpointVolume, CLSCTX_ALL, NULL, (void **)&other));
    IAudioEndpointVolume_SetMute(v, FALSE, NULL);
    GIVES(S_OK, IAudioEndpointVolume_SetMasterVolumeLevelScalar(v, 1.0f, NULL));
    Sleep(500); /* what these changed has been told */
    GIVES(S_OK, IAudioEndpointVolume_RegisterControlChangeNotify(v, &endpoint_events));

    GIVES(S_OK, IAudioEndpointVolume_SetMasterVolumeLevelScalar(other, 0.5f, &MINE));
    CHECK(came(&seen.notify, 1));
    CHECK(near_to(seen.master, 0.5f) && !seen.master_mute && seen.mine && seen.count == 2 && seen.thread != GetCurrentThreadId());
    GIVES(S_OK, IAudioEndpointVolume_GetMasterVolumeLevelScalar(v, &f));
    CHECK(near_to(f, 0.5f));
    /* The slider's square is the factor: a half is -12.04 dB. */
    GIVES(S_OK, IAudioEndpointVolume_GetMasterVolumeLevel(v, &f));
    CHECK(fabsf(f + 12.041f) < 0.01f);
    GIVES(S_OK, IAudioEndpointVolume_GetVolumeStepInfo(v, &at, &steps));
    CHECK(steps == 51 && at == 25);
    GIVES(S_OK, IAudioEndpointVolume_VolumeStepUp(v, NULL));
    CHECK(came(&seen.notify, 2));
    CHECK(near_to(seen.master, 0.52f) && !seen.mine);
    GIVES(S_OK, IAudioEndpointVolume_VolumeStepDown(v, NULL));
    GIVES(S_OK, IAudioEndpointVolume_VolumeStepDown(v, NULL));
    CHECK(came(&seen.notify, 4));
    GIVES(S_OK, IAudioEndpointVolume_GetVolumeStepInfo(v, &at, &steps));
    CHECK(at == 24);

    GIVES(S_OK, IAudioEndpointVolume_GetVolumeRange(v, &low, &high, &step));
    CHECK(low < -68.0f && high == 0.0f && step > 0);
    GIVES(S_OK, IAudioEndpointVolume_SetMasterVolumeLevel(v, -6.0206f, NULL));
    GIVES(S_OK, IAudioEndpointVolume_GetMasterVolumeLevelScalar(v, &f));
    CHECK(near_to(f, 0.70711f));
    GIVES(S_OK, IAudioEndpointVolume_SetMasterVolumeLevel(v, low, NULL));
    GIVES(S_OK, IAudioEndpointVolume_GetMasterVolumeLevelScalar(v, &f));
    CHECK(f == 0.0f);
    GIVES(S_OK, IAudioEndpointVolume_GetMasterVolumeLevel(v, &f));
    CHECK(f == low);
    GIVES(E_INVALIDARG, IAudioEndpointVolume_SetMasterVolumeLevel(v, high + 1, NULL));
    GIVES(E_INVALIDARG, IAudioEndpointVolume_SetMasterVolumeLevel(v, low - 1, NULL));
    GIVES(E_INVALIDARG, IAudioEndpointVolume_SetMasterVolumeLevelScalar(v, 1.01f, NULL));
    GIVES(E_INVALIDARG, IAudioEndpointVolume_SetMasterVolumeLevelScalar(v, -0.01f, NULL));
    GIVES(S_OK, IAudioEndpointVolume_VolumeStepDown(v, NULL)); /* at the bottom */
    GIVES(S_OK, IAudioEndpointVolume_SetMasterVolumeLevelScalar(v, 1.0f, NULL));
    GIVES(S_OK, IAudioEndpointVolume_VolumeStepUp(v, NULL)); /* at the top */
    GIVES(S_OK, IAudioEndpointVolume_GetMasterVolumeLevel(v, &f));
    CHECK(f == 0.0f);

    GIVES(S_OK, IAudioEndpointVolume_SetMute(v, TRUE, NULL));
    GIVES(S_FALSE, IAudioEndpointVolume_SetMute(other, TRUE, NULL)); /* it is */
    GIVES(S_OK, IAudioEndpointVolume_GetMute(other, &mute));
    CHECK(mute == TRUE);
    GIVES(S_OK, IAudioEndpointVolume_GetMasterVolumeLevelScalar(v, &f));
    CHECK(f == 1.0f);
    GIVES(S_OK, IAudioEndpointVolume_SetMute(v, FALSE, NULL));
    GIVES(E_INVALIDARG, IAudioEndpointVolume_SetChannelVolumeLevelScalar(v, 2, 0.5f, NULL));
    GIVES(S_OK, IAudioEndpointVolume_UnregisterControlChangeNotify(v, &endpoint_events));
    IAudioEndpointVolume_Release(other);
    IAudioEndpointVolume_Release(v);
}

/* ------------------------------------------------------------- clients ---- */

static void stream_volume(void)
{
    IAudioClient *c = was_client();
    IAudioStreamVolume *v;
    WAVEFORMATEX *mix;
    UINT32 n = 0;
    float two[2] = {0.25f, 1.0f}, back[2] = {0, 0}, f = 0;
    GIVES(S_OK, IAudioClient_GetMixFormat(c, &mix));
    GIVES(S_OK, was_init(c, 0, 1000000, 0, mix));
    GIVES(S_OK, IAudioClient_GetService(c, &ID_IAudioStreamVolume, (void **)&v));
    GIVES(S_OK, IAudioStreamVolume_GetChannelCount(v, &n));
    CHECK(n == 2);
    GIVES(S_OK, IAudioStreamVolume_SetAllVolumes(v, 2, two));
    GIVES(S_OK, IAudioStreamVolume_SetChannelVolume(v, 1, 0.5f));
    GIVES(S_OK, IAudioStreamVolume_GetAllVolumes(v, 2, back));
    CHECK(back[0] == 0.25f && back[1] == 0.5f);
    GIVES(S_OK, IAudioStreamVolume_GetChannelVolume(v, 1, &f));
    CHECK(f == 0.5f);
    GIVES(E_INVALIDARG, IAudioStreamVolume_SetChannelVolume(v, 2, 0.5f));
    GIVES(E_INVALIDARG, IAudioStreamVolume_SetChannelVolume(v, 0, 1.5f));
    GIVES(E_INVALIDARG, IAudioStreamVolume_SetAllVolumes(v, 1, two));
    IAudioStreamVolume_Release(v);
    IAudioClient_Release(c);
    CoTaskMemFree(mix);
}

static void client3(void)
{
    IAudioClient *c = was_client();
    IAudioClient3 *c3;
    WAVEFORMATEX *mix, *now = NULL, other = was_format(1, 2, 44100, 16);
    UINT32 usual, step, least, most, period = 0, size = 0;
    HANDLE event = CreateEventW(NULL, FALSE, FALSE, NULL);
    GIVES(S_OK, IAudioClient_QueryInterface(c, &ID_IAudioClient3, (void **)&c3));
    GIVES(S_OK, IAudioClient3_GetMixFormat(c3, &mix));
    GIVES(S_OK, IAudioClient3_GetSharedModeEnginePeriod(c3, mix, &usual, &step, &least, &most));
    CHECK(usual == 480 && step > 0 && least <= usual && usual <= most);
    GIVES(AUDCLNT_E_INVALID_DEVICE_PERIOD, IAudioClient3_InitializeSharedAudioStream(c3, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, most + 1, mix, NULL));
    GIVES(AUDCLNT_E_UNSUPPORTED_FORMAT, IAudioClient3_InitializeSharedAudioStream(c3, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, usual, &other, NULL));
    GIVES(S_OK, IAudioClient3_InitializeSharedAudioStream(c3, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, usual, mix, NULL));
    GIVES(AUDCLNT_E_ALREADY_INITIALIZED, IAudioClient3_InitializeSharedAudioStream(c3, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, usual, mix, NULL));
    GIVES(S_OK, IAudioClient3_GetCurrentSharedModeEnginePeriod(c3, &now, &period));
    CHECK(period == usual && now != NULL && now->nSamplesPerSec == mix->nSamplesPerSec);
    GIVES(S_OK, IAudioClient3_GetBufferSize(c3, &size));
    CHECK(size >= usual);
    GIVES(S_OK, IAudioClient3_SetEventHandle(c3, event));
    GIVES(S_OK, IAudioClient3_Start(c3));
    for (int i = 0; i < 5; i++)
        CHECK(WaitForSingleObject(event, 5000) == WAIT_OBJECT_0);
    GIVES(S_OK, IAudioClient3_Stop(c3));
    IAudioClient3_Release(c3);
    IAudioClient_Release(c);
    CoTaskMemFree(now);
    CoTaskMemFree(mix);
    CloseHandle(event);
}

int main(void)
{
    IAudioSessionManager *m;
    setvbuf(stderr, NULL, _IONBF, 0);
    InitializeCriticalSection(&guard);
    called = CreateEventW(NULL, FALSE, FALSE, NULL);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 1;
    if (IMMDevice_Activate(was_dev, &ID_IAudioSessionManager, CLSCTX_ALL, NULL, (void **)&m) != S_OK) {
        fprintf(stderr, "no session manager\n");
        return 1;
    }
    sessions(m);
    endpoint();
    stream_volume();
    client3();
    IAudioSessionManager_Release(m);
    CoUninitialize();
    printf("volumes set, read back and told of: %d\n", !wrong);
    return wrong;
}
