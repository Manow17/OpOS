/* What the WASAPI programs (was*.c) share: the headers in an order every
   toolchain takes, the interface IDs under names of their own, results by
   name, the default device, and a way to initialize a silent stream.

   These programs also run on Windows, on a PC somebody uses: they play
   only silence, change no volume, mute or device, use neither exclusive
   mode nor the communications role, and give every stream
   AUDCLNT_STREAMFLAGS_NOPERSIST (was_init adds it). What depends on the
   PC's sound card (names, buffer sizes, the device's own periods) is
   compared with itself, not printed. */
#ifndef OPOS_WASAPI_H
#define OPOS_WASAPI_H

#define COBJMACROS
#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <audiopolicy.h>
#include <endpointvolume.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
#define AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM 0x80000000
#endif
#ifndef AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
#define AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY 0x08000000
#endif

#define WAS_ID(name, a, b, c, ...) static const GUID name = {a, b, c, {__VA_ARGS__}}
WAS_ID(ID_Enumerator, 0xBCDE0395, 0xE52F, 0x467C, 0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E);
WAS_ID(ID_IUnknown, 0x00000000, 0x0000, 0x0000, 0xC0, 0, 0, 0, 0, 0, 0, 0x46);
WAS_ID(ID_IMarshal, 0x00000003, 0x0000, 0x0000, 0xC0, 0, 0, 0, 0, 0, 0, 0x46);
WAS_ID(ID_IAgileObject, 0x94EA2B94, 0xE9CC, 0x49E0, 0xC0, 0xFF, 0xEE, 0x64, 0xCA, 0x8F, 0x5B, 0x90);
WAS_ID(ID_IMMDeviceEnumerator, 0xA95664D2, 0x9614, 0x4F35, 0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6);
WAS_ID(ID_IMMDeviceCollection, 0x0BD7A1BE, 0x7A1A, 0x44DB, 0x83, 0x97, 0xCC, 0x53, 0x92, 0x38, 0x7B, 0x5E);
WAS_ID(ID_IMMDevice, 0xD666063F, 0x1587, 0x4E43, 0x81, 0xF1, 0xB9, 0x48, 0xE8, 0x07, 0x36, 0x3F);
WAS_ID(ID_IMMEndpoint, 0x1BE09788, 0x6894, 0x4089, 0x85, 0x86, 0x9A, 0x2A, 0x6C, 0x26, 0x5A, 0xC5);
WAS_ID(ID_IMMNotificationClient, 0x7991EEC9, 0x7E89, 0x4D85, 0x83, 0x90, 0x6C, 0x70, 0x3C, 0xEC, 0x60, 0xC0);
WAS_ID(ID_IPropertyStore, 0x886D8EEB, 0x8CF2, 0x4446, 0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99);
WAS_ID(ID_IAudioClient, 0x1CB9AD4C, 0xDBFA, 0x4C32, 0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2);
WAS_ID(ID_IAudioClient2, 0x726778CD, 0xF60A, 0x4EDA, 0x82, 0xDE, 0xE4, 0x76, 0x10, 0xCD, 0x78, 0xAA);
WAS_ID(ID_IAudioClient3, 0x7ED4EE07, 0x8E67, 0x4CD4, 0x8C, 0x1A, 0x2B, 0x7A, 0x59, 0x87, 0xAD, 0x42);
WAS_ID(ID_IAudioRenderClient, 0xF294ACFC, 0x3146, 0x4483, 0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2);
WAS_ID(ID_IAudioCaptureClient, 0xC8ADBD64, 0xE71E, 0x48A0, 0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17);
WAS_ID(ID_IAudioClock, 0xCD63314F, 0x3FBA, 0x4A1B, 0x81, 0x2C, 0xEF, 0x96, 0x35, 0x87, 0x28, 0xE7);
WAS_ID(ID_IAudioClock2, 0x6F49FF73, 0x6727, 0x49AC, 0xA0, 0x08, 0xD9, 0x8C, 0xF5, 0xE7, 0x00, 0x48);
WAS_ID(ID_IAudioClockAdjustment, 0xF6E4C0A0, 0x46D9, 0x4FB8, 0xBE, 0x21, 0x57, 0xA3, 0xEF, 0x2B, 0x62, 0x6C);
WAS_ID(ID_ISimpleAudioVolume, 0x87CE5498, 0x68D6, 0x44E5, 0x92, 0x15, 0x6D, 0xA4, 0x7E, 0xF8, 0x83, 0xD8);
WAS_ID(ID_IAudioStreamVolume, 0x93014887, 0x242D, 0x4068, 0x8A, 0x15, 0xCF, 0x5E, 0x93, 0xB9, 0x0F, 0xE3);
WAS_ID(ID_IChannelAudioVolume, 0x1C158861, 0xB533, 0x4B30, 0xB1, 0xCF, 0xE8, 0x53, 0xE5, 0x1C, 0x59, 0xB8);
WAS_ID(ID_IAudioSessionEvents, 0x24918ACC, 0x64B3, 0x37C1, 0x8C, 0xA9, 0x74, 0xA6, 0x6E, 0x99, 0x57, 0xA8);
WAS_ID(ID_IAudioSessionControl, 0xF4B1A599, 0x7266, 0x4319, 0xA8, 0xCA, 0xE7, 0x0A, 0xCB, 0x11, 0xE8, 0xCD);
WAS_ID(ID_IAudioSessionControl2, 0xBFB7FF88, 0x7239, 0x4FC9, 0x8F, 0xA2, 0x07, 0xC9, 0x50, 0xBE, 0x9C, 0x6D);
WAS_ID(ID_IAudioSessionManager, 0xBFA971F1, 0x4D5E, 0x40BB, 0x93, 0x5E, 0x96, 0x70, 0x39, 0xBF, 0xBE, 0xE4);
WAS_ID(ID_IAudioSessionManager2, 0x77AA99A0, 0x1BD6, 0x484F, 0x8B, 0xC7, 0x2C, 0x65, 0x4C, 0x9A, 0x9B, 0x6F);
WAS_ID(ID_IAudioSessionEnumerator, 0xE2F5BB11, 0x0570, 0x40CA, 0xAC, 0xDD, 0x3A, 0xA0, 0x12, 0x77, 0xDE, 0xE8);
WAS_ID(ID_IAudioSessionNotification, 0x641DD20B, 0x4D41, 0x49CC, 0xAB, 0xA3, 0x17, 0x4B, 0x94, 0x77, 0xBB, 0x08);
WAS_ID(ID_IAudioEndpointVolume, 0x5CDF2C82, 0x841E, 0x4546, 0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A);
WAS_ID(ID_IAudioEndpointVolumeEx, 0x66E11784, 0xF695, 0x4F28, 0xA5, 0x05, 0xA7, 0x08, 0x00, 0x81, 0xA7, 0x8F);
WAS_ID(ID_IAudioEndpointVolumeCallback, 0x657804FA, 0xD6AD, 0x4496, 0x8A, 0x60, 0x35, 0x27, 0x52, 0xAF, 0x4F, 0x89);
WAS_ID(ID_IAudioMeterInformation, 0xC02216F6, 0x8C67, 0x4B5B, 0x9D, 0x00, 0xD0, 0x08, 0xE7, 0x3E, 0x00, 0x64);
WAS_ID(SUB_PCM, 0x00000001, 0x0000, 0x0010, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71);
WAS_ID(SUB_FLOAT, 0x00000003, 0x0000, 0x0010, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71);

/* A result by its name, or in hexadecimal. */
static inline const char *hr(HRESULT h)
{
    static char buf[4][16];
    static int next;
    switch ((unsigned long)h) {
    case 0x00000000: return "S_OK";
    case 0x00000001: return "S_FALSE";
    case 0x80004001: return "E_NOTIMPL";
    case 0x80004002: return "E_NOINTERFACE";
    case 0x80004003: return "E_POINTER";
    case 0x80004005: return "E_FAIL";
    case 0x80070005: return "E_ACCESSDENIED";
    case 0x80070006: return "E_HANDLE";
    case 0x8007000E: return "E_OUTOFMEMORY";
    case 0x80070057: return "E_INVALIDARG";
    case 0x80070490: return "E_NOTFOUND";
    case 0x8000000E: return "E_ILLEGAL_METHOD_CALL";
    case 0x80070002: return "ERROR_FILE_NOT_FOUND";
    case 0x80040110: return "CLASS_E_NOAGGREGATION";
    case 0x80040111: return "CLASS_E_CLASSNOTAVAILABLE";
    case 0x800401F0: return "CO_E_NOTINITIALIZED";
    case 0x88890001: return "AUDCLNT_E_NOT_INITIALIZED";
    case 0x88890002: return "AUDCLNT_E_ALREADY_INITIALIZED";
    case 0x88890003: return "AUDCLNT_E_WRONG_ENDPOINT_TYPE";
    case 0x88890004:
        /* No program here expects it. Windows took the device away in the
           middle of 2 runs of 306; the harness believes this line from
           Windows alone. */
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the audio device went away\n");
        return "AUDCLNT_E_DEVICE_INVALIDATED";
    case 0x88890005: return "AUDCLNT_E_NOT_STOPPED";
    case 0x88890006: return "AUDCLNT_E_BUFFER_TOO_LARGE";
    case 0x88890007: return "AUDCLNT_E_OUT_OF_ORDER";
    case 0x88890008: return "AUDCLNT_E_UNSUPPORTED_FORMAT";
    case 0x88890009: return "AUDCLNT_E_INVALID_SIZE";
    case 0x8889000A: return "AUDCLNT_E_DEVICE_IN_USE";
    case 0x8889000B: return "AUDCLNT_E_BUFFER_OPERATION_PENDING";
    case 0x8889000C: return "AUDCLNT_E_THREAD_NOT_REGISTERED";
    case 0x8889000F: return "AUDCLNT_E_ENDPOINT_CREATE_FAILED";
    case 0x88890010: return "AUDCLNT_E_SERVICE_NOT_RUNNING";
    case 0x88890011: return "AUDCLNT_E_EVENTHANDLE_NOT_EXPECTED";
    case 0x88890013: return "AUDCLNT_E_BUFDURATION_PERIOD_NOT_EQUAL";
    case 0x88890014: return "AUDCLNT_E_EVENTHANDLE_NOT_SET";
    case 0x88890015: return "AUDCLNT_E_INCORRECT_BUFFER_SIZE";
    case 0x88890016: return "AUDCLNT_E_BUFFER_SIZE_ERROR";
    case 0x88890018: return "AUDCLNT_E_BUFFER_ERROR";
    case 0x88890020: return "AUDCLNT_E_INVALID_DEVICE_PERIOD";
    case 0x88890021: return "AUDCLNT_E_INVALID_STREAM_FLAG";
    case 0x88890028: return "AUDCLNT_E_ENGINE_PERIODICITY_LOCKED";
    case 0x88890029: return "AUDCLNT_E_ENGINE_FORMAT_LOCKED";
    case 0x08890001: return "AUDCLNT_S_BUFFER_EMPTY";
    case 0x08890002: return "AUDCLNT_S_THREAD_ALREADY_REGISTERED";
    case 0x08890003: return "AUDCLNT_S_POSITION_STALLED";
    }
    next = (next + 1) % 4;
    snprintf(buf[next], sizeof buf[next], "%08lx", (unsigned long)h);
    return buf[next];
}

/* The enumerator and the default render device. Without a device, or
   without sound at all, says on Windows that this run compares nothing. */
static IMMDeviceEnumerator *was_enum;
static IMMDevice *was_dev;
static inline int was_open(void)
{
    HRESULT h = CoCreateInstance(&ID_Enumerator, NULL, CLSCTX_ALL, &ID_IMMDeviceEnumerator, (void **)&was_enum);
    if (h == S_OK)
        h = IMMDeviceEnumerator_GetDefaultAudioEndpoint(was_enum, eRender, eConsole, &was_dev);
    if (h == S_OK)
        return 1;
    fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: no sound output here (%s)\n", hr(h));
    return 0;
}

/* A fresh client of the default device. */
static inline IAudioClient *was_client(void)
{
    IAudioClient *c = NULL;
    HRESULT h = IMMDevice_Activate(was_dev, &ID_IAudioClient, CLSCTX_ALL, NULL, (void **)&c);
    if (h != S_OK)
        printf("Activate(IAudioClient): %s\n", hr(h));
    return c;
}

/* Initialize in shared mode, never kept by Windows. */
static inline HRESULT was_init(IAudioClient *c, DWORD flags, REFERENCE_TIME duration, REFERENCE_TIME period, const WAVEFORMATEX *w)
{
    return IAudioClient_Initialize(c, AUDCLNT_SHAREMODE_SHARED, flags | AUDCLNT_STREAMFLAGS_NOPERSIST, duration, period, w, NULL);
}

/* A plain format: `tag` is 1 for integers, 3 for floats. */
static inline WAVEFORMATEX was_format(WORD tag, WORD channels, DWORD rate, WORD bits)
{
    WAVEFORMATEX w;
    w.wFormatTag = tag;
    w.nChannels = channels;
    w.nSamplesPerSec = rate;
    w.wBitsPerSample = bits;
    w.nBlockAlign = (WORD)(channels * ((bits + 7) / 8));
    w.nAvgBytesPerSec = rate * w.nBlockAlign;
    w.cbSize = 0;
    return w;
}

/* The same as WAVEFORMATEXTENSIBLE; `mask` 0 leaves the speakers open. */
static inline WAVEFORMATEXTENSIBLE was_formatx(const GUID *sub, WORD channels, DWORD rate, WORD bits, WORD valid, DWORD mask)
{
    WAVEFORMATEXTENSIBLE x;
    x.Format = was_format(WAVE_FORMAT_EXTENSIBLE, channels, rate, bits);
    x.Format.cbSize = 22;
    x.Samples.wValidBitsPerSample = valid;
    x.dwChannelMask = mask;
    x.SubFormat = *sub;
    return x;
}

#endif
