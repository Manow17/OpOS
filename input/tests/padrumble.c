/* Rumble on USB controllers, from XInput and from DirectInput's force
   feedback to the bytes on the wire. The test harness plays them
   (harness.h), the models given as arguments, and says what the motors do:
   a constant force and what changes it while it plays, a fast wave, a force
   that ends by itself, one that ends because its program gives the device
   up, and one whose controller is pulled out and plugged back. Of a
   controller without motors both say that it has none.
   (What becomes of a force on two motors is win/dinput8/core's force.rs.)
   Runs in the controllers' step (`cargo xtask pads`), in OpOS only. */
// libs: dinput8 user32
#include "../../win/tests/c/helpers/dinp.h"
#include "harness.h"
#include <xinput.h>

typedef DWORD (WINAPI *GET)(DWORD, XINPUT_STATE *);
typedef DWORD (WINAPI *SET)(DWORD, XINPUT_VIBRATION *);
typedef DWORD (WINAPI *CAPS)(DWORD, DWORD, XINPUT_CAPABILITIES *);
static GET xinput_get;
static SET xinput_set;
static CAPS xinput_caps;
static DWORD user;
static const char *model;
static int failures;

#define CHECK(ok, ...) \
    do { \
        if (!(ok) && ++failures <= 40) { \
            printf("%s, line %d: ", model, __LINE__); \
            printf(__VA_ARGS__); \
            printf("\n"); \
        } \
    } while (0)
#define OK(call) \
    do { \
        HRESULT hr_ = (call); \
        CHECK(hr_ == DI_OK, "%s: %08lx", #call, (unsigned long)hr_); \
    } while (0)

/* The motors that XInput's speeds ask for. */
#define MOTORS(low, high) CHECK(motors_do(model, low, high), "so not %u %u", (unsigned)(low), (unsigned)(high))
/* Those of a force of `amount` out of 10,000: a slow one's is on the low
   motor and a quarter of it on the high one, a fast one's the reverse. */
#define SPEED(amount) ((amount) * 65535u / 10000)
#define SLOW(amount) MOTORS(SPEED(amount), SPEED((amount) / 4))
#define FAST(amount) MOTORS(SPEED((amount) / 4), SPEED(amount))

static int connected(void)
{
    XINPUT_STATE s;
    for (user = 0; user < XUSER_MAX_COUNT; user++)
        if (xinput_get(user, &s) == ERROR_SUCCESS)
            return 1;
    return 0;
}

static void xinput(DWORD low, DWORD high)
{
    XINPUT_VIBRATION v = {(WORD)low, (WORD)high};
    DWORD r = xinput_set(user, &v);
    CHECK(r == ERROR_SUCCESS, "XInputSetState: %lu", r);
}

static BOOL CALLBACK first(LPCDIDEVICEINSTANCEA i, void *found)
{
    *(GUID *)found = i->guidInstance;
    return DIENUM_STOP;
}

/* The only controller, acquired for this program alone as forces need it. */
static IDirectInputDevice8A *direct_open(void)
{
    IDirectInput8A *di = dp_a();
    IDirectInputDevice8A *d;
    GUID id = {0};
    if (!di)
        return NULL;
    IDirectInput8_EnumDevices(di, DI8DEVCLASS_GAMECTRL, first, &id, DIEDFL_ATTACHEDONLY);
    d = dp_dev(di, &id);
    IDirectInput8_Release(di);
    if (!d)
        return NULL;
    OK(IDirectInputDevice8_SetDataFormat(d, &c_dfDIJoystick2));
    OK(IDirectInputDevice8_SetCooperativeLevel(d, dp_window("padrumble"), DISCL_EXCLUSIVE | DISCL_BACKGROUND));
    OK(IDirectInputDevice8_Acquire(d));
    return d;
}

/* An effect of `ms` milliseconds (INFINITE: until it is stopped) on both
   axes, with the parameters of its kind. */
static HRESULT effect(IDirectInputDevice8A *d, const GUID *kind, DWORD ms, void *force, DWORD size, IDirectInputEffect **e)
{
    DWORD axes[2] = {DIJOFS_X, DIJOFS_Y};
    LONG direction[2] = {1, 0};
    DIEFFECT p = {sizeof p};
    p.dwFlags = DIEFF_CARTESIAN | DIEFF_OBJECTOFFSETS;
    p.dwDuration = ms == INFINITE ? INFINITE : ms * 1000;
    p.dwGain = DI_FFNOMINALMAX;
    p.dwTriggerButton = DIEB_NOTRIGGER;
    p.cAxes = 2;
    p.rgdwAxes = axes;
    p.rglDirection = direction;
    p.cbTypeSpecificParams = size;
    p.lpvTypeSpecificParams = force;
    *e = NULL;
    return IDirectInputDevice8_CreateEffect(d, kind, &p, e, NULL);
}

static void without_motors(IDirectInputDevice8A *d, const XINPUT_CAPABILITIES *c, const DIDEVCAPS *caps)
{
    DICONSTANTFORCE force = {DI_FFNOMINALMAX};
    IDirectInputEffect *e;
    CHECK(c->Vibration.wLeftMotorSpeed == 0 && c->Vibration.wRightMotorSpeed == 0, "XInput has motors");
    CHECK(!(caps->dwFlags & DIDC_FORCEFEEDBACK), "DirectInput has forces");
    xinput(30000, 60000);
    HRESULT hr = effect(d, &GUID_ConstantForce, INFINITE, &force, sizeof force, &e);
    CHECK(hr == DIERR_UNSUPPORTED, "CreateEffect: %08lx", (unsigned long)hr);
    const char *is = answer("pad0:rumble");
    CHECK(!strcmp(is, "none"), "its motors do %s", is);
}

static void forces(IDirectInputDevice8A *d)
{
    DICONSTANTFORCE force = {DI_FFNOMINALMAX};
    DIPERIODIC wave = {8000, 0, 0, 20000}; /* 50 times a second */
    IDirectInputEffect *constant, *sine, *brief;
    DIEFFECT p = {sizeof p};
    ULONGLONG start;
    OK(effect(d, &GUID_ConstantForce, INFINITE, &force, sizeof force, &constant));
    OK(effect(d, &GUID_Sine, INFINITE, &wave, sizeof wave, &sine));
    OK(effect(d, &GUID_ConstantForce, 2000, &force, sizeof force, &brief));
    if (!constant || !sine || !brief)
        return;

    OK(IDirectInputEffect_Start(constant, 1, 0));
    SLOW(10000);
    /* Weaker while it plays: its force, then its gain. The sign is the
       direction's, which a motor has not. */
    p.dwFlags = DIEFF_CARTESIAN | DIEFF_OBJECTOFFSETS;
    force.lMagnitude = -5000;
    p.cbTypeSpecificParams = sizeof force;
    p.lpvTypeSpecificParams = &force;
    OK(IDirectInputEffect_SetParameters(constant, &p, DIEP_TYPESPECIFICPARAMS));
    SLOW(5000);
    p.dwGain = 5000;
    OK(IDirectInputEffect_SetParameters(constant, &p, DIEP_GAIN));
    SLOW(2500);
    OK(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_PAUSE));
    MOTORS(0, 0);
    OK(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_CONTINUE));
    SLOW(2500);
    OK(IDirectInputEffect_Stop(constant));
    MOTORS(0, 0);

    OK(IDirectInputEffect_Start(sine, 1, 0));
    FAST(8000);
    OK(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_STOPALL));
    MOTORS(0, 0);

    /* Ends by itself. (An answer later than that says nothing.) */
    start = GetTickCount64();
    OK(IDirectInputEffect_Start(brief, 1, 0));
    if (!motors_do(model, SPEED(10000), SPEED(2500)))
        CHECK(GetTickCount64() - start >= 2000, "the force that ends never began");
    MOTORS(0, 0);
    CHECK(GetTickCount64() - start >= 1900, "a force of two seconds ended after %lu ms", (unsigned long)(GetTickCount64() - start));

    /* Given up while it plays. */
    OK(IDirectInputEffect_Start(sine, 1, 0));
    FAST(8000);
    OK(IDirectInputDevice8_Unacquire(d));
    MOTORS(0, 0);
    OK(IDirectInputDevice8_Acquire(d));
    IDirectInputEffect_Release(brief);
    IDirectInputEffect_Release(constant);

    /* Pulled out while it plays: back, its motors stand still until they
       are asked again, by the effect that was there before too. */
    DIJOYSTATE2 j;
    HRESULT hr;
    OK(IDirectInputEffect_Start(sine, 1, 0));
    FAST(8000);
    ask("pad0:unplug");
    start = GetTickCount64();
    while (SUCCEEDED(hr = IDirectInputDevice8_GetDeviceState(d, sizeof j, &j)) && GetTickCount64() - start < PATIENCE)
        Sleep(5);
    CHECK(hr == DIERR_INPUTLOST, "unplugged: %08lx", (unsigned long)hr);
    if (plug_in(model, connected)) {
        OK(IDirectInputDevice8_Acquire(d));
        MOTORS(0, 0);
        OK(IDirectInputEffect_Start(sine, 1, 0));
        FAST(8000);
        OK(IDirectInputEffect_Stop(sine));
        MOTORS(0, 0);
        xinput(0x8000, 0x4000);
        MOTORS(0x8000, 0x4000);
        xinput(0, 0);
        MOTORS(0, 0);
    } else {
        CHECK(0, "it did not come back");
    }
    IDirectInputEffect_Release(sine);
}

static void try_model(void)
{
    XINPUT_CAPABILITIES c = {0};
    DIDEVCAPS caps = {sizeof caps};
    IDirectInputDevice8A *d = plug_in(model, connected) ? direct_open() : NULL;
    CHECK(d != NULL, "it did not come");
    if (!d)
        return;
    xinput_caps(user, XINPUT_FLAG_GAMEPAD, &c);
    OK(IDirectInputDevice8_GetCapabilities(d, &caps));
    if (!strcmp(model, "hid")) {
        without_motors(d, &c, &caps);
    } else {
        CHECK(c.Vibration.wLeftMotorSpeed && c.Vibration.wRightMotorSpeed, "XInput has no motors");
        CHECK(caps.dwFlags & DIDC_FORCEFEEDBACK, "DirectInput has no forces");
        xinput(0xFFFF, 0);
        MOTORS(0xFFFF, 0);
        xinput(0, 0xFFFF);
        MOTORS(0, 0xFFFF);
        xinput(30000, 60000);
        MOTORS(30000, 60000);
        xinput(0, 0);
        MOTORS(0, 0);
        forces(d);
    }
    IDirectInputDevice8_Release(d);
    ask("pad0:unplug");
    for (ULONGLONG end = GetTickCount64() + PATIENCE; connected() && GetTickCount64() < end;)
        Sleep(5);
    CHECK(!connected(), "it is still there");
}

int main(int argc, char **argv)
{
    HMODULE dll = LoadLibraryA("xinput1_4.dll");
    if (dll) {
        xinput_get = (GET)(void *)GetProcAddress(dll, "XInputGetState");
        xinput_set = (SET)(void *)GetProcAddress(dll, "XInputSetState");
        xinput_caps = (CAPS)(void *)GetProcAddress(dll, "XInputGetCapabilities");
    }
    if (!xinput_get || !xinput_set || !xinput_caps) {
        printf("no xinput1_4.dll\n");
        return 1;
    }
    for (int i = 1; i < argc; i++) {
        model = argv[i];
        try_model();
        printf("padrumble: %s, %d failures so far\n", model, failures);
    }
    printf("padrumble: done, %d models, %d failures\n", argc - 1, failures);
    return failures != 0 || argc < 2;
}
