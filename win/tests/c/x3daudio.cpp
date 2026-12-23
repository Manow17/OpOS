/* X3DAudio, the mathematics of sounds in space, as xaudio2_9.dll and
   x3daudio1_7.dll export it: the handle, the matrix of every speaker
   layout as a sound goes round, distance curves, cones, the inner radius,
   emitters of several channels, delays, filters, reverb and Doppler. No
   sound device is involved. Results are printed to three digits, with
   inputs whose results are not near a rounding edge: the two DLLs differ
   from each other in the last bits. */
#include <windows.h>
#include <x3daudio.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

typedef HRESULT(__cdecl *Initialize)(UINT32 mask, float speed, BYTE *handle);
typedef void(__cdecl *Calculate)(const BYTE *handle, const X3DAUDIO_LISTENER *listener, const X3DAUDIO_EMITTER *emitter, UINT32 flags,
                                 X3DAUDIO_DSP_SETTINGS *settings);

static Initialize initialize;
static Calculate calculate;

static const float UNTOUCHED = -77.0f;
static const float PI = 3.141592654f; /* MinGW's header has no X3DAUDIO_PI */
static const UINT32 EVERYTHING = 0x7F;

struct Layout {
    const char *name;
    UINT32 mask;
};

static const Layout LAYOUTS[] = {
    {"mono", 0x4},   {"stereo", 0x3}, {"2.1", 0xB},           {"surround", 0x107}, {"quad", 0x33},
    {"4.1", 0x3B},   {"5.1", 0x3F},   {"7.1", 0xFF},          {"5.1 side", 0x60F}, {"7.1 side", 0x63F},
    {"other", 0x603},
};

static UINT32 count_of(UINT32 mask)
{
    UINT32 n = 0;
    for (; mask; mask &= mask - 1)
        n++;
    return n;
}

/* A listener at the origin that looks along z, an emitter before it, and
   what comes out. */
struct Scene {
    BYTE handle[20];
    UINT32 speakers;
    X3DAUDIO_LISTENER listener;
    X3DAUDIO_EMITTER emitter;
    X3DAUDIO_DSP_SETTINGS out;
    float matrix[64];
    float delays[16];

    explicit Scene(UINT32 mask, float speed = 343.5f)
    {
        speakers = count_of(mask);
        initialize(mask, speed, handle);
        memset(&listener, 0, sizeof listener);
        memset(&emitter, 0, sizeof emitter);
        listener.OrientFront.z = listener.OrientTop.y = 1;
        emitter.OrientFront.z = emitter.OrientTop.y = 1;
        emitter.ChannelCount = 1;
        emitter.CurveDistanceScaler = emitter.DopplerScaler = 1;
    }

    void at(float x, float y, float z)
    {
        emitter.Position.x = x;
        emitter.Position.y = y;
        emitter.Position.z = z;
    }

    void run(UINT32 flags)
    {
        for (int i = 0; i < 64; i++)
            matrix[i] = UNTOUCHED;
        for (int i = 0; i < 16; i++)
            delays[i] = UNTOUCHED;
        memset(&out, 0, sizeof out);
        out.pMatrixCoefficients = matrix;
        out.pDelayTimes = delays;
        out.SrcChannelCount = emitter.ChannelCount;
        out.DstChannelCount = speakers;
        out.LPFDirectCoefficient = out.LPFReverbCoefficient = out.ReverbLevel = out.DopplerFactor = UNTOUCHED;
        out.EmitterToListenerAngle = out.EmitterToListenerDistance = UNTOUCHED;
        out.EmitterVelocityComponent = out.ListenerVelocityComponent = UNTOUCHED;
        calculate(handle, &listener, &emitter, flags, &out);
    }
};

static void number(float v)
{
    if (v == UNTOUCHED)
        printf(" -");
    else
        printf(" %.3f", fabsf(v) < 0.0004f ? 0.0 : (double)v);
}

static void numbers(const float *v, UINT32 count)
{
    for (UINT32 i = 0; i < count; i++)
        number(v[i]);
}

static void matrix(const Scene &s)
{
    for (UINT32 i = 0; i < s.speakers; i++) {
        printf(i ? " |" : "");
        numbers(s.matrix + i * s.emitter.ChannelCount, s.emitter.ChannelCount);
    }
    printf("\n");
}

static void rest(const Scene &s)
{
    printf("filters");
    number(s.out.LPFDirectCoefficient);
    number(s.out.LPFReverbCoefficient);
    printf(", reverb");
    number(s.out.ReverbLevel);
    printf(", doppler");
    number(s.out.DopplerFactor);
    printf(", angle");
    number(s.out.EmitterToListenerAngle);
    printf(", distance");
    number(s.out.EmitterToListenerDistance);
    printf(", velocities");
    number(s.out.EmitterVelocityComponent);
    number(s.out.ListenerVelocityComponent);
    printf("\n");
}

static void handles(void)
{
    static const UINT32 MASKS[] = {0, 0x4, 0x3, 0xB, 0x3F, 0x63F, 0x8, 0xFFFFFFFF};
    printf("handles:\n");
    for (UINT32 mask : MASKS) {
        BYTE bytes[24];
        UINT32 words[6];
        memset(bytes, 0xCC, sizeof bytes);
        initialize(mask, mask == 0x3 ? 1.0f : 343.5f, bytes);
        memcpy(words, bytes, sizeof words);
        printf("  %x: %x %x %x %x %x, after it %x\n", (unsigned)mask, (unsigned)words[0], (unsigned)words[1], (unsigned)words[2],
               (unsigned)words[3], (unsigned)words[4], (unsigned)words[5]);
    }
}

static void fields(void)
{
    printf("what each flag writes:\n");
    for (int bit = 0; bit < 8; bit++) {
        Scene s(0x3);
        s.at(1.1f, 0.4f, 2.3f);
        s.emitter.Velocity.x = 20;
        s.run(1u << bit);
        printf("  %x: matrix", 1u << bit);
        numbers(s.matrix, 3);
        printf(", delays");
        numbers(s.delays, 3);
        printf(", ");
        rest(s);
    }
}

static void round_the_listener(void)
{
    for (const Layout &layout : LAYOUTS) {
        printf("round the listener, %s:\n", layout.name);
        for (int degrees = -170; degrees <= 180; degrees += 25) {
            Scene s(layout.mask);
            float a = (float)degrees * PI / 180;
            s.at(0.9f * sinf(a), 0.3f, 0.9f * cosf(a));
            s.run(X3DAUDIO_CALCULATE_MATRIX | X3DAUDIO_CALCULATE_DELAY);
            printf("  %d: delays", degrees);
            numbers(s.delays, s.speakers < 3 ? s.speakers : 3);
            printf(", matrix");
            matrix(s);
        }
    }
}

static void near_the_listener(void)
{
    static const float DISTANCES[] = {0, 0.21f, 0.97f, 1.37f, 2.6f, 3.3f};
    printf("inner radius:\n");
    for (const Layout &layout : LAYOUTS)
        for (float d : DISTANCES) {
            if (layout.mask != 0x3 && layout.mask != 0x3F && layout.mask != 0x63F)
                continue;
            for (int height = -1; height <= 1; height++) {
                Scene s(layout.mask);
                s.at(d * 0.6f, (float)height, d * 0.8f);
                s.emitter.InnerRadius = 2.9f;
                s.emitter.InnerRadiusAngle = 0.7f;
                s.emitter.CurveDistanceScaler = 10;
                s.run(X3DAUDIO_CALCULATE_MATRIX);
                printf("  %s, %.2f away, %d up:", layout.name, (double)d, height);
                matrix(s);
            }
        }
}

static void curves(void)
{
    static X3DAUDIO_DISTANCE_CURVE_POINT points[] = {{0, 1.2f}, {0.3f, 0.7f}, {0.6f, 0.9f}, {1, 0.2f}};
    static X3DAUDIO_DISTANCE_CURVE curve = {points, 4}, constant = {points + 1, 1};
    static X3DAUDIO_DISTANCE_CURVE *const CURVES[] = {NULL, &curve, &constant};
    static const float DISTANCES[] = {0, 0.4f, 1.1f, 2.9f, 3.7f, 4.6f, 9.7f};
    static const char *const NAMES[] = {"default", "four points", "one point"};
    printf("distance curves:\n");
    for (int c = 0; c < 3; c++)
        for (float d : DISTANCES) {
            Scene s(0xB);
            s.at(d, 0, 0);
            s.emitter.pVolumeCurve = s.emitter.pLFECurve = s.emitter.pLPFDirectCurve = CURVES[c];
            s.emitter.pLPFReverbCurve = s.emitter.pReverbCurve = CURVES[c];
            s.emitter.CurveDistanceScaler = 4;
            s.run(EVERYTHING | X3DAUDIO_CALCULATE_REDIRECT_TO_LFE);
            printf("  %s, %.1f away:", NAMES[c], (double)d);
            matrix(s);
            printf("    ");
            rest(s);
        }
}

static void cones(void)
{
    static X3DAUDIO_CONE ears = {1.1f, 3.9f, 1.4f, 0.43f, 0.07f, 0.35f, 0.9f, 0.59f};
    static X3DAUDIO_CONE mouth = {0.8f, 4.4f, 1.7f, 0.34f, 0.92f, 0.45f, 1.2f, 0.65f};
    printf("cones:\n");
    for (int which = 1; which < 4; which++)
        for (int degrees = 0; degrees <= 180; degrees += 20) {
            Scene s(0x3F);
            float a = (float)degrees * PI / 180;
            s.at(0.8f * sinf(a), 0, 0.8f * cosf(a));
            s.emitter.OrientFront.z = 0;
            s.emitter.OrientFront.x = -1;
            s.listener.pCone = which & 1 ? &ears : NULL;
            s.emitter.pCone = which & 2 ? &mouth : NULL;
            s.run(EVERYTHING | X3DAUDIO_CALCULATE_REDIRECT_TO_LFE);
            printf("  %s%s, %d:", which & 1 ? "listener" : "", which & 2 ? "emitter" : "", degrees);
            matrix(s);
            printf("    ");
            rest(s);
        }
}

static void several_channels(void)
{
    static float azimuths[] = {5.6f, 0.7f, 0, 2 * PI, 3.9f, 2.4f};
    static const UINT32 FLAGS[] = {0, X3DAUDIO_CALCULATE_ZEROCENTER, X3DAUDIO_CALCULATE_REDIRECT_TO_LFE};
    printf("several channels:\n");
    for (UINT32 channels = 2; channels <= 6; channels += 2)
        for (UINT32 flags : FLAGS) {
            Scene s(0x3F);
            s.at(0.7f, 0.2f, 1.6f);
            s.emitter.ChannelCount = channels;
            s.emitter.pChannelAzimuths = azimuths;
            s.emitter.ChannelRadius = 1.3f;
            s.run(X3DAUDIO_CALCULATE_MATRIX | flags);
            printf("  %u, flags %x:", (unsigned)channels, (unsigned)flags);
            matrix(s);
        }
}

/* A listener that is turned and moved, and velocities. */
static void moving(void)
{
    static const float SCALERS[] = {0, 1, 2.5f, 40};
    printf("moving:\n");
    for (float scaler : SCALERS) {
        Scene s(0x63F, 300);
        s.listener.OrientFront.x = 0.6f;
        s.listener.OrientFront.z = 0.8f;
        s.listener.Position.x = -2.2f;
        s.listener.Velocity.z = 31;
        s.at(3.1f, -1.4f, 5.7f);
        s.emitter.Velocity.x = -18;
        s.emitter.Velocity.y = 9;
        s.emitter.DopplerScaler = scaler;
        s.emitter.CurveDistanceScaler = 3;
        s.run(EVERYTHING);
        printf("  scaler %.1f: ", (double)scaler);
        rest(s);
        printf("    delays");
        numbers(s.delays, 3);
        printf(", matrix");
        matrix(s);
    }
}

static void all_of(const char *dll)
{
    HMODULE module = LoadLibraryA(dll);
    if (!module) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: %s is not there\n", dll);
        printf("%s: not there\n", dll);
        return;
    }
    initialize = (Initialize)(void *)GetProcAddress(module, "X3DAudioInitialize");
    calculate = (Calculate)(void *)GetProcAddress(module, "X3DAudioCalculate");
    printf("%s: %s\n", dll, initialize && calculate ? "found" : "exports missing");
    if (!initialize || !calculate)
        return;
    handles();
    fields();
    round_the_listener();
    near_the_listener();
    curves();
    cones();
    several_channels();
    moving();
}

int main(void)
{
    all_of("xaudio2_9.dll");
    all_of("x3daudio1_7.dll");
    return 0;
}
