/* XAudio2 2.7, the interface older games use through CoCreateInstance.
   Today's SDK only has 2.8 and later, whose first interface, details and
   states differ, so 2.7 is declared here from its public documentation;
   the slots and structures were checked by calling Windows's xaudio2_7.dll
   (only OnCriticalError and OnVoiceError were never seen called).
   C++ only. Never include it together with the SDK's xaudio2.h or xapo.h.

   What 2.7 has and 2.8 has not: the device list and Initialize in IXAudio2,
   and a device's index for CreateMasteringVoice. What it lacks: a voice's
   ActiveFlags, GetState's flags and GetChannelMask. */
#ifndef OPOS_XAUDIO2_7_H
#define OPOS_XAUDIO2_7_H

#include <windows.h>
#include <mmreg.h>
#include <objbase.h>

static const GUID CLSID_XAudio2 = {0x5A508685, 0xA254, 0x4FBA, {0x9B, 0x82, 0x9A, 0x24, 0xB0, 0x03, 0x06, 0xAF}};
static const GUID CLSID_XAudio2_Debug = {0xDB05EA35, 0x0329, 0x4D4B, {0xA5, 0x3A, 0x6D, 0xEA, 0xD0, 0x3D, 0x38, 0x52}};
static const GUID IID_IXAudio2 = {0x8BCF1F58, 0x9FE7, 0x4583, {0x8A, 0xC6, 0xE2, 0xAD, 0xC4, 0x65, 0xC8, 0xBB}};
/* Effects inside the same DLL, made by its class factory. */
static const GUID CLSID_AudioVolumeMeter = {0xCAC1105F, 0x619B, 0x4D04, {0x83, 0x1A, 0x44, 0xE1, 0xCB, 0xF1, 0x2D, 0x57}};
static const GUID CLSID_AudioReverb = {0x6A93130E, 0x1D53, 0x41D1, {0xA9, 0xCF, 0xE7, 0x58, 0x80, 0x0B, 0xB1, 0x79}};
/* The effect interfaces of that time: later versions gave them new IIDs. */
static const GUID IID_IXAPO = {0xA90BC001, 0xE897, 0xE897, {0x55, 0xE4, 0x9E, 0x47, 0x00, 0x00, 0x00, 0x00}};
static const GUID IID_IXAPOParameters = {0xA90BC001, 0xE897, 0xE897, {0x55, 0xE4, 0x9E, 0x47, 0x00, 0x00, 0x00, 0x01}};

/* Flags: of Initialize, of voices, of Stop, of buffers and of sends. */
#define XAUDIO2_DEBUG_ENGINE 0x0001
#define XAUDIO2_VOICE_NOPITCH 0x0002
#define XAUDIO2_VOICE_NOSRC 0x0004
#define XAUDIO2_VOICE_USEFILTER 0x0008
#define XAUDIO2_VOICE_MUSIC 0x0010
#define XAUDIO2_PLAY_TAILS 0x0020
#define XAUDIO2_END_OF_STREAM 0x0040
#define XAUDIO2_SEND_USEFILTER 0x0080

#define XAUDIO2_COMMIT_NOW 0
#define XAUDIO2_COMMIT_ALL 0
#define XAUDIO2_LOOP_INFINITE 255
#define XAUDIO2_MAX_LOOP_COUNT 254
#define XAUDIO2_MAX_QUEUED_BUFFERS 64
#define XAUDIO2_MAX_BUFFER_BYTES 0x80000000u
#define XAUDIO2_MAX_AUDIO_CHANNELS 64
#define XAUDIO2_MIN_SAMPLE_RATE 1000
#define XAUDIO2_MAX_SAMPLE_RATE 200000
#define XAUDIO2_MAX_VOLUME_LEVEL 16777216.0f
#define XAUDIO2_MAX_FREQ_RATIO 1024.0f
#define XAUDIO2_DEFAULT_FREQ_RATIO 2.0f
#define XAUDIO2_DEFAULT_CHANNELS 0
#define XAUDIO2_DEFAULT_SAMPLERATE 0

#define XAUDIO2_E_INVALID_CALL ((HRESULT)0x88960001)
#define XAUDIO2_E_XMA_DECODER_ERROR ((HRESULT)0x88960002)
#define XAUDIO2_E_XAPO_CREATION_FAILED ((HRESULT)0x88960003)
#define XAUDIO2_E_DEVICE_INVALIDATED ((HRESULT)0x88960004)
#define XAPO_E_FORMAT_UNSUPPORTED ((HRESULT)0x88970001)

typedef UINT32 XAUDIO2_PROCESSOR; /* a mask of processors */
#define XAUDIO2_ANY_PROCESSOR 0xffffffffu
#define XAUDIO2_DEFAULT_PROCESSOR XAUDIO2_ANY_PROCESSOR

#pragma pack(push, 1)

typedef enum XAUDIO2_DEVICE_ROLE {
    NotDefaultDevice = 0x0,
    DefaultConsoleDevice = 0x1,
    DefaultMultimediaDevice = 0x2,
    DefaultCommunicationsDevice = 0x4,
    DefaultGameDevice = 0x8,
    GlobalDefaultDevice = 0xf,
    InvalidDeviceRole = ~GlobalDefaultDevice
} XAUDIO2_DEVICE_ROLE;

typedef struct XAUDIO2_DEVICE_DETAILS {
    WCHAR DeviceID[256];
    WCHAR DisplayName[256];
    XAUDIO2_DEVICE_ROLE Role;
    WAVEFORMATEXTENSIBLE OutputFormat;
} XAUDIO2_DEVICE_DETAILS;

typedef struct XAUDIO2_VOICE_DETAILS {
    UINT32 CreationFlags;
    UINT32 InputChannels;
    UINT32 InputSampleRate;
} XAUDIO2_VOICE_DETAILS;

struct IXAudio2Voice;

typedef struct XAUDIO2_SEND_DESCRIPTOR {
    UINT32 Flags;
    IXAudio2Voice *pOutputVoice;
} XAUDIO2_SEND_DESCRIPTOR;

typedef struct XAUDIO2_VOICE_SENDS {
    UINT32 SendCount;
    XAUDIO2_SEND_DESCRIPTOR *pSends;
} XAUDIO2_VOICE_SENDS;

typedef struct XAUDIO2_EFFECT_DESCRIPTOR {
    IUnknown *pEffect;
    BOOL InitialState;
    UINT32 OutputChannels;
} XAUDIO2_EFFECT_DESCRIPTOR;

typedef struct XAUDIO2_EFFECT_CHAIN {
    UINT32 EffectCount;
    XAUDIO2_EFFECT_DESCRIPTOR *pEffectDescriptors;
} XAUDIO2_EFFECT_CHAIN;

typedef enum XAUDIO2_FILTER_TYPE { LowPassFilter, BandPassFilter, HighPassFilter, NotchFilter } XAUDIO2_FILTER_TYPE;

typedef struct XAUDIO2_FILTER_PARAMETERS {
    XAUDIO2_FILTER_TYPE Type;
    float Frequency;
    float OneOverQ;
} XAUDIO2_FILTER_PARAMETERS;

typedef struct XAUDIO2_BUFFER {
    UINT32 Flags;
    UINT32 AudioBytes;
    const BYTE *pAudioData;
    UINT32 PlayBegin, PlayLength; /* in samples; a length of 0 is all of it */
    UINT32 LoopBegin, LoopLength, LoopCount;
    void *pContext;
} XAUDIO2_BUFFER;

typedef struct XAUDIO2_BUFFER_WMA {
    const UINT32 *pDecodedPacketCumulativeBytes;
    UINT32 PacketCount;
} XAUDIO2_BUFFER_WMA;

typedef struct XAUDIO2_VOICE_STATE {
    void *pCurrentBufferContext;
    UINT32 BuffersQueued;
    UINT64 SamplesPlayed;
} XAUDIO2_VOICE_STATE;

typedef struct XAUDIO2_PERFORMANCE_DATA {
    UINT64 AudioCyclesSinceLastQuery, TotalCyclesSinceLastQuery;
    UINT32 MinimumCyclesPerQuantum, MaximumCyclesPerQuantum;
    UINT32 MemoryUsageInBytes;
    UINT32 CurrentLatencyInSamples;
    UINT32 GlitchesSinceEngineStarted;
    UINT32 ActiveSourceVoiceCount, TotalSourceVoiceCount;
    UINT32 ActiveSubmixVoiceCount;
    UINT32 ActiveResamplerCount, ActiveMatrixMixCount;
    UINT32 ActiveXmaSourceVoices, ActiveXmaStreams;
} XAUDIO2_PERFORMANCE_DATA;

typedef struct XAUDIO2_DEBUG_CONFIGURATION {
    UINT32 TraceMask, BreakMask;
    BOOL LogThreadID, LogFileline, LogFunctionName, LogTiming;
} XAUDIO2_DEBUG_CONFIGURATION;

typedef struct XAUDIO2FX_VOLUMEMETER_LEVELS {
    float *pPeakLevels, *pRMSLevels;
    UINT32 ChannelCount;
} XAUDIO2FX_VOLUMEMETER_LEVELS;

/* The effect interfaces' structures (xapo.h). */
typedef struct XAPO_REGISTRATION_PROPERTIES {
    CLSID clsid;
    WCHAR FriendlyName[256], CopyrightInfo[256];
    UINT32 MajorVersion, MinorVersion;
    UINT32 Flags;
    UINT32 MinInputBufferCount, MaxInputBufferCount;
    UINT32 MinOutputBufferCount, MaxOutputBufferCount;
} XAPO_REGISTRATION_PROPERTIES;

#define XAPO_FLAG_CHANNELS_MUST_MATCH 0x01
#define XAPO_FLAG_FRAMERATE_MUST_MATCH 0x02
#define XAPO_FLAG_BITSPERSAMPLE_MUST_MATCH 0x04
#define XAPO_FLAG_BUFFERCOUNT_MUST_MATCH 0x08
#define XAPO_FLAG_INPLACE_SUPPORTED 0x10
#define XAPO_FLAG_INPLACE_REQUIRED 0x20

typedef struct XAPO_LOCKFORPROCESS_PARAMETERS {
    const WAVEFORMATEX *pFormat;
    UINT32 MaxFrameCount;
} XAPO_LOCKFORPROCESS_PARAMETERS;

typedef enum XAPO_BUFFER_FLAGS { XAPO_BUFFER_SILENT, XAPO_BUFFER_VALID } XAPO_BUFFER_FLAGS;

typedef struct XAPO_PROCESS_BUFFER_PARAMETERS {
    void *pBuffer;
    XAPO_BUFFER_FLAGS BufferFlags;
    UINT32 ValidFrameCount;
} XAPO_PROCESS_BUFFER_PARAMETERS;

#pragma pack(pop)

#define XA_METHOD(type) virtual type STDMETHODCALLTYPE

/* Written by the program; XAudio2 calls them on its own thread. */
struct IXAudio2EngineCallback {
    XA_METHOD(void) OnProcessingPassStart() = 0;
    XA_METHOD(void) OnProcessingPassEnd() = 0;
    XA_METHOD(void) OnCriticalError(HRESULT error) = 0;
};

struct IXAudio2VoiceCallback {
    XA_METHOD(void) OnVoiceProcessingPassStart(UINT32 bytes_required) = 0;
    XA_METHOD(void) OnVoiceProcessingPassEnd() = 0;
    XA_METHOD(void) OnStreamEnd() = 0;
    XA_METHOD(void) OnBufferStart(void *context) = 0;
    XA_METHOD(void) OnBufferEnd(void *context) = 0;
    XA_METHOD(void) OnLoopEnd(void *context) = 0;
    XA_METHOD(void) OnVoiceError(void *context, HRESULT error) = 0;
};

/* Voices are not COM objects: no IUnknown, ended by DestroyVoice. */
struct IXAudio2Voice {
    XA_METHOD(void) GetVoiceDetails(XAUDIO2_VOICE_DETAILS *details) = 0;
    XA_METHOD(HRESULT) SetOutputVoices(const XAUDIO2_VOICE_SENDS *sends) = 0;
    XA_METHOD(HRESULT) SetEffectChain(const XAUDIO2_EFFECT_CHAIN *chain) = 0;
    XA_METHOD(HRESULT) EnableEffect(UINT32 index, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(HRESULT) DisableEffect(UINT32 index, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(void) GetEffectState(UINT32 index, BOOL *enabled) = 0;
    XA_METHOD(HRESULT) SetEffectParameters(UINT32 index, const void *data, UINT32 bytes, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(HRESULT) GetEffectParameters(UINT32 index, void *data, UINT32 bytes) = 0;
    XA_METHOD(HRESULT) SetFilterParameters(const XAUDIO2_FILTER_PARAMETERS *filter, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(void) GetFilterParameters(XAUDIO2_FILTER_PARAMETERS *filter) = 0;
    XA_METHOD(HRESULT) SetOutputFilterParameters(IXAudio2Voice *to, const XAUDIO2_FILTER_PARAMETERS *filter, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(void) GetOutputFilterParameters(IXAudio2Voice *to, XAUDIO2_FILTER_PARAMETERS *filter) = 0;
    XA_METHOD(HRESULT) SetVolume(float volume, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(void) GetVolume(float *volume) = 0;
    XA_METHOD(HRESULT) SetChannelVolumes(UINT32 channels, const float *volumes, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(void) GetChannelVolumes(UINT32 channels, float *volumes) = 0;
    XA_METHOD(HRESULT) SetOutputMatrix(IXAudio2Voice *to, UINT32 from_channels, UINT32 to_channels, const float *matrix, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(void) GetOutputMatrix(IXAudio2Voice *to, UINT32 from_channels, UINT32 to_channels, float *matrix) = 0;
    XA_METHOD(void) DestroyVoice() = 0;
};

struct IXAudio2SourceVoice : IXAudio2Voice {
    XA_METHOD(HRESULT) Start(UINT32 flags = 0, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(HRESULT) Stop(UINT32 flags = 0, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(HRESULT) SubmitSourceBuffer(const XAUDIO2_BUFFER *buffer, const XAUDIO2_BUFFER_WMA *wma = NULL) = 0;
    XA_METHOD(HRESULT) FlushSourceBuffers() = 0;
    XA_METHOD(HRESULT) Discontinuity() = 0;
    XA_METHOD(HRESULT) ExitLoop(UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(void) GetState(XAUDIO2_VOICE_STATE *state) = 0;
    XA_METHOD(HRESULT) SetFrequencyRatio(float ratio, UINT32 operation = XAUDIO2_COMMIT_NOW) = 0;
    XA_METHOD(void) GetFrequencyRatio(float *ratio) = 0;
    XA_METHOD(HRESULT) SetSourceSampleRate(UINT32 rate) = 0;
};

struct IXAudio2SubmixVoice : IXAudio2Voice {};
struct IXAudio2MasteringVoice : IXAudio2Voice {};

struct IXAudio2 : IUnknown {
    XA_METHOD(HRESULT) GetDeviceCount(UINT32 *count) = 0;
    XA_METHOD(HRESULT) GetDeviceDetails(UINT32 index, XAUDIO2_DEVICE_DETAILS *details) = 0;
    XA_METHOD(HRESULT) Initialize(UINT32 flags = 0, XAUDIO2_PROCESSOR processor = XAUDIO2_DEFAULT_PROCESSOR) = 0;
    XA_METHOD(HRESULT) RegisterForCallbacks(IXAudio2EngineCallback *callback) = 0;
    XA_METHOD(void) UnregisterForCallbacks(IXAudio2EngineCallback *callback) = 0;
    XA_METHOD(HRESULT) CreateSourceVoice(IXAudio2SourceVoice **voice, const WAVEFORMATEX *format, UINT32 flags = 0, float max_ratio = XAUDIO2_DEFAULT_FREQ_RATIO,
                                         IXAudio2VoiceCallback *callback = NULL, const XAUDIO2_VOICE_SENDS *sends = NULL, const XAUDIO2_EFFECT_CHAIN *chain = NULL) = 0;
    XA_METHOD(HRESULT) CreateSubmixVoice(IXAudio2SubmixVoice **voice, UINT32 channels, UINT32 rate, UINT32 flags = 0, UINT32 stage = 0,
                                         const XAUDIO2_VOICE_SENDS *sends = NULL, const XAUDIO2_EFFECT_CHAIN *chain = NULL) = 0;
    XA_METHOD(HRESULT) CreateMasteringVoice(IXAudio2MasteringVoice **voice, UINT32 channels = XAUDIO2_DEFAULT_CHANNELS, UINT32 rate = XAUDIO2_DEFAULT_SAMPLERATE,
                                            UINT32 flags = 0, UINT32 device = 0, const XAUDIO2_EFFECT_CHAIN *chain = NULL) = 0;
    XA_METHOD(HRESULT) StartEngine() = 0;
    XA_METHOD(void) StopEngine() = 0;
    XA_METHOD(HRESULT) CommitChanges(UINT32 operation) = 0;
    XA_METHOD(void) GetPerformanceData(XAUDIO2_PERFORMANCE_DATA *data) = 0;
    XA_METHOD(void) SetDebugConfiguration(const XAUDIO2_DEBUG_CONFIGURATION *configuration, void *reserved = NULL) = 0;
};

/* An effect of a voice's chain. */
struct IXAPO : IUnknown {
    XA_METHOD(HRESULT) GetRegistrationProperties(XAPO_REGISTRATION_PROPERTIES **properties) = 0;
    XA_METHOD(HRESULT) IsInputFormatSupported(const WAVEFORMATEX *output, const WAVEFORMATEX *wanted, WAVEFORMATEX **nearest) = 0;
    XA_METHOD(HRESULT) IsOutputFormatSupported(const WAVEFORMATEX *input, const WAVEFORMATEX *wanted, WAVEFORMATEX **nearest) = 0;
    XA_METHOD(HRESULT) Initialize(const void *data, UINT32 bytes) = 0;
    XA_METHOD(void) Reset() = 0;
    XA_METHOD(HRESULT) LockForProcess(UINT32 inputs, const XAPO_LOCKFORPROCESS_PARAMETERS *input, UINT32 outputs, const XAPO_LOCKFORPROCESS_PARAMETERS *output) = 0;
    XA_METHOD(void) UnlockForProcess() = 0;
    XA_METHOD(void) Process(UINT32 inputs, const XAPO_PROCESS_BUFFER_PARAMETERS *input, UINT32 outputs, XAPO_PROCESS_BUFFER_PARAMETERS *output, BOOL enabled) = 0;
    XA_METHOD(UINT32) CalcInputFrames(UINT32 output_frames) = 0;
    XA_METHOD(UINT32) CalcOutputFrames(UINT32 input_frames) = 0;
};

struct IXAPOParameters : IUnknown {
    XA_METHOD(void) SetParameters(const void *data, UINT32 bytes) = 0;
    XA_METHOD(void) GetParameters(void *data, UINT32 bytes) = 0;
};

#undef XA_METHOD
#endif
