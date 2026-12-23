/* IAudioMeterInformation, the peaks of the device and of a session. Other
   programs may be playing, so the device's peaks are only checked to be
   from 0 to 1; the session is this program's and plays silence, so its
   peaks are 0.

   Compared: counts against the mix format's channels, errors, the faces the
   device's meter shares with its volume. Not compared: what the hardware
   itself can measure. */
// libs: ole32
#include "helpers/wasapi.h"

/* MinGW's header only names the interface. */
#ifndef __IAudioMeterInformation_INTERFACE_DEFINED__
typedef struct IAudioMeterInformationVtbl {
    HRESULT(STDMETHODCALLTYPE *QueryInterface)(IAudioMeterInformation *, REFIID, void **);
    ULONG(STDMETHODCALLTYPE *AddRef)(IAudioMeterInformation *);
    ULONG(STDMETHODCALLTYPE *Release)(IAudioMeterInformation *);
    HRESULT(STDMETHODCALLTYPE *GetPeakValue)(IAudioMeterInformation *, float *);
    HRESULT(STDMETHODCALLTYPE *GetMeteringChannelCount)(IAudioMeterInformation *, UINT *);
    HRESULT(STDMETHODCALLTYPE *GetChannelsPeakValues)(IAudioMeterInformation *, UINT32, float *);
    HRESULT(STDMETHODCALLTYPE *QueryHardwareSupport)(IAudioMeterInformation *, DWORD *);
} IAudioMeterInformationVtbl;
struct IAudioMeterInformation {
    const IAudioMeterInformationVtbl *lpVtbl;
};
#define IAudioMeterInformation_QueryInterface(m, id, out) (m)->lpVtbl->QueryInterface(m, id, out)
#define IAudioMeterInformation_Release(m) (m)->lpVtbl->Release(m)
#define IAudioMeterInformation_GetPeakValue(m, peak) (m)->lpVtbl->GetPeakValue(m, peak)
#define IAudioMeterInformation_GetMeteringChannelCount(m, count) (m)->lpVtbl->GetMeteringChannelCount(m, count)
#define IAudioMeterInformation_GetChannelsPeakValues(m, count, peaks) (m)->lpVtbl->GetChannelsPeakValues(m, count, peaks)
#define IAudioMeterInformation_QueryHardwareSupport(m, mask) (m)->lpVtbl->QueryHardwareSupport(m, mask)
#endif

static const GUID OWN = {0x0b0e5d10, 0x2201, 0x4222, {0x81, 1, 2, 3, 4, 5, 6, 7}};

static int same_object(IUnknown *a, IUnknown *b)
{
    IUnknown *u1 = NULL, *u2 = NULL;
    IUnknown_QueryInterface(a, &ID_IUnknown, (void **)&u1);
    IUnknown_QueryInterface(b, &ID_IUnknown, (void **)&u2);
    int same = u1 == u2;
    IUnknown_Release(u1);
    IUnknown_Release(u2);
    return same;
}

/* What the session's meter says. A session has channels once it has streams. */
static void session_meter(const char *what, IAudioMeterInformation *m, UINT mix)
{
    UINT count = 99;
    float peak = 9, all[64];
    HRESULT h1 = IAudioMeterInformation_GetMeteringChannelCount(m, &count);
    HRESULT h2 = IAudioMeterInformation_GetPeakValue(m, &peak);
    printf("%s: channels %s, none: %d, the mix's: %d; peak %s %g\n", what, hr(h1), count == 0, count == mix, hr(h2), peak);
    if (count != mix)
        return;
    int silent = 1;
    for (UINT i = 0; i < count; i++)
        all[i] = 9;
    h1 = IAudioMeterInformation_GetChannelsPeakValues(m, count, all);
    for (UINT i = 0; i < count; i++)
        silent &= all[i] == 0;
    h2 = IAudioMeterInformation_GetChannelsPeakValues(m, count + 1, all);
    printf("  every channel %s, silent: %d; one too many %s\n", hr(h1), silent, hr(h2));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (!was_open())
        return 0;
    IAudioClient *client = was_client();
    WAVEFORMATEX *mix = NULL;
    IAudioClient_GetMixFormat(client, &mix);
    UINT channels = mix->nChannels;

    puts("-- the device");
    IAudioMeterInformation *m = NULL;
    HRESULT h = IMMDevice_Activate(was_dev, &ID_IAudioMeterInformation, CLSCTX_ALL, NULL, (void **)&m);
    printf("Activate(IAudioMeterInformation): %s\n", hr(h));
    IAudioEndpointVolume *v = NULL;
    h = IAudioMeterInformation_QueryInterface(m, &ID_IAudioEndpointVolume, (void **)&v);
    printf("IAudioEndpointVolume from it: %s, one object: %d\n", hr(h), h == S_OK && same_object((IUnknown *)m, (IUnknown *)v));
    IAudioEndpointVolume_Release(v);
    UINT count = 0;
    DWORD hardware = 0;
    float peak = 9, all[64];
    HRESULT h1 = IAudioMeterInformation_GetMeteringChannelCount(m, &count);
    HRESULT h2 = IAudioMeterInformation_QueryHardwareSupport(m, &hardware);
    printf("channels %s, the mix's: %d; hardware %s, only known bits: %d\n", hr(h1), count == channels, hr(h2), (hardware & ~7ul) == 0);
    h1 = IAudioMeterInformation_GetPeakValue(m, &peak);
    h2 = IAudioMeterInformation_GetChannelsPeakValues(m, count, all);
    int within = peak >= 0 && peak <= 1;
    for (UINT i = 0; i < count; i++)
        within &= all[i] >= 0 && all[i] <= 1;
    printf("peak %s, every channel %s, all from 0 to 1: %d\n", hr(h1), hr(h2), within);
    h1 = IAudioMeterInformation_GetChannelsPeakValues(m, count + 1, all);
    h2 = IAudioMeterInformation_GetChannelsPeakValues(m, count - 1, all);
    HRESULT h3 = IAudioMeterInformation_GetChannelsPeakValues(m, 0, all);
    printf("one too many %s, one too few %s, none %s\n", hr(h1), hr(h2), hr(h3));
    h1 = IAudioMeterInformation_GetPeakValue(m, NULL);
    h2 = IAudioMeterInformation_GetMeteringChannelCount(m, NULL);
    h3 = IAudioMeterInformation_GetChannelsPeakValues(m, count, NULL);
    HRESULT h4 = IAudioMeterInformation_QueryHardwareSupport(m, NULL);
    printf("without a place: peak %s, channels %s, all %s, hardware %s\n", hr(h1), hr(h2), hr(h3), hr(h4));
    IAudioMeterInformation_Release(m);

    puts("-- a session");
    IAudioSessionManager *manager = NULL;
    IAudioSessionControl *control = NULL;
    IMMDevice_Activate(was_dev, &ID_IAudioSessionManager, CLSCTX_ALL, NULL, (void **)&manager);
    IAudioSessionManager_GetAudioSessionControl(manager, &OWN, AUDCLNT_STREAMFLAGS_NOPERSIST, &control);
    h = IAudioSessionControl_QueryInterface(control, &ID_IAudioMeterInformation, (void **)&m);
    printf("IAudioMeterInformation from its control: %s\n", hr(h));
    session_meter("without a stream", m, channels);
    h = IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_NOPERSIST, 2000000, 0, mix, &OWN);
    printf("Initialize: %s\n", hr(h));
    session_meter("with a stream", m, channels);
    IAudioRenderClient *render = NULL;
    BYTE *data = NULL;
    UINT32 frames = 0;
    IAudioClient_GetService(client, &ID_IAudioRenderClient, (void **)&render);
    IAudioClient_GetBufferSize(client, &frames);
    IAudioRenderClient_GetBuffer(render, frames, &data);
    IAudioRenderClient_ReleaseBuffer(render, frames, AUDCLNT_BUFFERFLAGS_SILENT);
    IAudioClient_Start(client);
    Sleep(60);
    session_meter("playing silence", m, channels);
    IAudioClient_Stop(client);
    session_meter("stopped", m, channels);
    h1 = IAudioMeterInformation_GetPeakValue(m, NULL);
    h2 = IAudioMeterInformation_GetMeteringChannelCount(m, NULL);
    printf("without a place: peak %s, channels %s\n", hr(h1), hr(h2));

    IAudioRenderClient_Release(render);
    IAudioClient_Release(client);
    IAudioMeterInformation_Release(m);
    IAudioSessionControl_Release(control);
    IAudioSessionManager_Release(manager);
    CoTaskMemFree(mix);
    return 0;
}
