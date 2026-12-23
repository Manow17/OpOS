/* A game controller through DirectInput, one that the program plays itself:
   how it is listed, its objects, every button, both ends of every axis and
   every position of the hat, ranges, dead zone and saturation, buffered
   data with its event, unplugging, a window that goes to the back, and force
   feedback's effects: their parameters, states and errors. (What the motors do cannot be seen here;
   opos-dinput's host tests compute it.)

   It says what is wrong and ends with 0 only if nothing is. */
// opos only: Windows has no controller to inject
// libs: dinput8 user32
#include "helpers/dinp.h"
#include "helpers/padplay.h"

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))
#define NO_ANGLE 0xFFFFFFFFu
#define BUTTONS 10

static int failures;
static UINT slot;
static IDirectInput8A *di;
static IDirectInput8W *diw;

static void same(int line, const char *what, long long got, long long want)
{
    if (got == want)
        return;
    fprintf(stderr, "line %d: %s is %lld (%08lx), not %lld (%08lx)\n", line, what, got, (unsigned long)got, want, (unsigned long)want);
    failures++;
}

#define IS(got, want) same(__LINE__, #got, (long long)(got), (long long)(want))
/* An HRESULT, of which all 32 bits count. */
#define HRIS(call, want) same(__LINE__, #call, (long long)(HRESULT)(call), (long long)(HRESULT)(want))
#define OK(call) HRIS(call, DI_OK)
#define TRUE_(what) same(__LINE__, #what, !!(what), 1)

/* ------------------------------------------------- the controller ---- */

static PADSTATE at_rest;

static void play(const PADSTATE *s)
{
    TRUE_(pad_move(slot, s));
}

static void press(WORD buttons)
{
    PADSTATE s = at_rest;
    s.buttons = buttons;
    play(&s);
}

static void left(SHORT x, SHORT y)
{
    PADSTATE s = at_rest;
    s.left_x = x;
    s.left_y = y;
    play(&s);
}

/* XINPUT_GAMEPAD_* in the order of DirectInput's buttons. */
static const WORD buttons[BUTTONS] = {0x1000, 0x2000, 0x4000, 0x8000, 0x0100, 0x0200, 0x0020, 0x0010, 0x0040, 0x0080};
enum { UP = 1, DOWN = 2, LEFT = 4, RIGHT = 8, GUIDE = 0x400 };

/* ------------------------------------------------------ enumeration ---- */

/* The instance of the controller in our slot, if it is listed. */
static int listed;
static DIDEVICEINSTANCEA found;
static DIDEVICEINSTANCEW found_w;

static int is_ours(const GUID *instance, DWORD type)
{
    return (type & DIDEVTYPE_HID) && instance->Data1 == 0 && instance->Data2 == slot + 1;
}

static BOOL CALLBACK on_device(LPCDIDEVICEINSTANCEA i, void *context)
{
    (void)context;
    if (is_ours(&i->guidInstance, i->dwDevType)) {
        found = *i;
        listed++;
    }
    return DIENUM_CONTINUE;
}

static BOOL CALLBACK on_device_w(LPCDIDEVICEINSTANCEW i, void *context)
{
    (void)context;
    if (is_ours(&i->guidInstance, i->dwDevType)) {
        found_w = *i;
        listed++;
    }
    return DIENUM_CONTINUE;
}

static int times_listed(DWORD class, DWORD flags)
{
    listed = 0;
    OK(IDirectInput8_EnumDevices(di, class, on_device, NULL, flags));
    return listed;
}

static void enumeration(void)
{
    IS(times_listed(DI8DEVCLASS_GAMECTRL, DIEDFL_ATTACHEDONLY), 1);
    IS(times_listed(DI8DEVCLASS_ALL, DIEDFL_ALLDEVICES), 1);
    IS(times_listed(DI8DEVTYPE_GAMEPAD, DIEDFL_ATTACHEDONLY), 1);
    IS(times_listed(DI8DEVCLASS_GAMECTRL, DIEDFL_ATTACHEDONLY | DIEDFL_FORCEFEEDBACK), 1);
    IS(times_listed(DI8DEVTYPE_JOYSTICK, DIEDFL_ATTACHEDONLY), 0);
    IS(times_listed(DI8DEVCLASS_KEYBOARD, DIEDFL_ATTACHEDONLY), 0);
    IS(times_listed(DI8DEVCLASS_POINTER, DIEDFL_ATTACHEDONLY), 0);

    IS(found.dwDevType, DIDEVTYPE_HID | DI8DEVTYPEGAMEPAD_STANDARD << 8 | DI8DEVTYPE_GAMEPAD);
    IS(found.wUsagePage, 1);
    IS(found.wUsage, 5);
    IS(strcmp(found.tszInstanceName, "Injected controller"), 0);
    IS(strcmp(found.tszProductName, "Injected controller"), 0);
    IS(memcmp(found.guidProduct.Data4, "\0\0PIDVID", 8), 0);
    OK(IDirectInput8_GetDeviceStatus(di, &found.guidInstance));

    listed = 0;
    OK(IDirectInput8_EnumDevices(diw, DI8DEVCLASS_GAMECTRL, on_device_w, NULL, DIEDFL_ATTACHEDONLY));
    IS(listed, 1);
    TRUE_(IsEqualGUID(&found.guidInstance, &found_w.guidInstance));
    IS(lstrcmpW(found_w.tszProductName, L"Injected controller"), 0);
}

/* ---------------------------------------------------------- objects ---- */

static DIDEVICEOBJECTINSTANCEA objects[32];
static int object_count;

static BOOL CALLBACK on_object(LPCDIDEVICEOBJECTINSTANCEA o, void *context)
{
    (void)context;
    if (object_count < COUNT(objects))
        objects[object_count] = *o;
    object_count++;
    return DIENUM_CONTINUE;
}

static int objects_of(IDirectInputDevice8A *d, DWORD type)
{
    object_count = 0;
    OK(IDirectInputDevice8_EnumObjects(d, on_object, NULL, type));
    return object_count;
}

static void the_objects(IDirectInputDevice8A *d)
{
    static const struct {
        const GUID *guid;
        const char *name;
        DWORD type, usage;
    } first[] = {
        {&GUID_XAxis, "X Axis", DIDFT_ABSAXIS | DIDFT_FFACTUATOR, 0x30},
        {&GUID_YAxis, "Y Axis", DIDFT_ABSAXIS | DIDFT_MAKEINSTANCE(1) | DIDFT_FFACTUATOR, 0x31},
        {&GUID_ZAxis, "Z Axis", DIDFT_ABSAXIS | DIDFT_MAKEINSTANCE(2), 0x32},
        {&GUID_RxAxis, "X Rotation", DIDFT_ABSAXIS | DIDFT_MAKEINSTANCE(3), 0x33},
        {&GUID_RyAxis, "Y Rotation", DIDFT_ABSAXIS | DIDFT_MAKEINSTANCE(4), 0x34},
        {&GUID_POV, "Hat Switch", DIDFT_POV, 0x39},
    };
    DIDEVCAPS caps = {sizeof caps};
    DIDEVICEOBJECTINSTANCEA one = {sizeof one};
    int i;

    OK(IDirectInputDevice8_GetCapabilities(d, &caps));
    IS(caps.dwAxes, 5);
    IS(caps.dwButtons, BUTTONS);
    IS(caps.dwPOVs, 1);
    IS(caps.dwDevType, found.dwDevType);
    IS(caps.dwFlags & (DIDC_ATTACHED | DIDC_FORCEFEEDBACK), DIDC_ATTACHED | DIDC_FORCEFEEDBACK);

    IS(objects_of(d, DIDFT_AXIS), 5);
    IS(objects_of(d, DIDFT_AXIS | DIDFT_FFACTUATOR), 2);
    IS(objects_of(d, DIDFT_POV), 1);
    IS(objects_of(d, DIDFT_BUTTON), BUTTONS);
    IS(objects_of(d, DIDFT_COLLECTION), 1);
    IS(objects_of(d, DIDFT_ALL), COUNT(first) + BUTTONS + 1);
    for (i = 0; i < COUNT(first); i++) {
        TRUE_(IsEqualGUID(&objects[i].guidType, first[i].guid));
        IS(strcmp(objects[i].tszName, first[i].name), 0);
        IS(objects[i].dwType, first[i].type);
        IS(objects[i].wUsagePage, 1);
        IS(objects[i].wUsage, first[i].usage);
    }
    for (i = 0; i < BUTTONS; i++) {
        const DIDEVICEOBJECTINSTANCEA *o = &objects[COUNT(first) + i];
        char name[16];
        sprintf(name, "Button %d", i);
        TRUE_(IsEqualGUID(&o->guidType, &GUID_Button));
        IS(strcmp(o->tszName, name), 0);
        IS(o->dwType, DIDFT_PSHBUTTON | DIDFT_MAKEINSTANCE(i));
        IS(o->wUsagePage, 9);
        IS(o->wUsage, i + 1);
    }
    OK(IDirectInputDevice8_GetObjectInfo(d, &one, 1u << 16 | 0x34, DIPH_BYUSAGE));
    IS(strcmp(one.tszName, "Y Rotation"), 0);
    HRIS(IDirectInputDevice8_GetObjectInfo(d, &one, DIDFT_BUTTON | DIDFT_MAKEINSTANCE(BUTTONS), DIPH_BYID), DIERR_OBJECTNOTFOUND);
}

/* ------------------------------------------------------------ state ---- */

/* The controller's state now; everything the program does not name in
   `want` is at rest. */
static void state_is(int line, IDirectInputDevice8A *d, const DIJOYSTATE2 *want)
{
    DIJOYSTATE2 got;
    int i;
    memset(&got, 0xAA, sizeof got);
    same(line, "GetDeviceState", IDirectInputDevice8_GetDeviceState(d, sizeof got, &got), DI_OK);
    same(line, "lX", got.lX, want->lX);
    same(line, "lY", got.lY, want->lY);
    same(line, "lZ", got.lZ, want->lZ);
    same(line, "lRx", got.lRx, want->lRx);
    same(line, "lRy", got.lRy, want->lRy);
    same(line, "the hat", got.rgdwPOV[0], want->rgdwPOV[0]);
    for (i = 0; i < COUNT(got.rgbButtons); i++)
        if (got.rgbButtons[i] != want->rgbButtons[i])
            printf("button %d: ", i), same(line, "it", got.rgbButtons[i], want->rgbButtons[i]);
    /* What a controller does not have reads as 0, a hat as centred. */
    same(line, "lRz", got.lRz, 0);
    same(line, "a slider", got.rglSlider[0], 0);
    same(line, "a second hat", got.rgdwPOV[1], NO_ANGLE);
    same(line, "a velocity", got.lVX, 0);
}

/* 0 to 65535 has no middle: a stick at rest is just right of it and just
   above. */
static DIJOYSTATE2 resting(void)
{
    DIJOYSTATE2 s;
    memset(&s, 0, sizeof s);
    s.lX = s.lRx = s.lZ = 32768;
    s.lY = s.lRy = 32767;
    s.rgdwPOV[0] = NO_ANGLE;
    return s;
}

static void every_button(IDirectInputDevice8A *d)
{
    DIJOYSTATE2 want = resting();
    WORD all = 0;
    int i;
    for (i = 0; i < BUTTONS; i++) {
        press(buttons[i]);
        want.rgbButtons[i] = 0x80;
        state_is(__LINE__, d, &want);
        want.rgbButtons[i] = 0;
        all |= buttons[i];
    }
    press(all);
    memset(want.rgbButtons, 0x80, BUTTONS);
    state_is(__LINE__, d, &want);
    /* The guide button is nobody's. */
    press(GUIDE);
    want = resting();
    state_is(__LINE__, d, &want);
}

static void every_axis(IDirectInputDevice8A *d)
{
    DIJOYSTATE2 want = resting();
    PADSTATE s = at_rest;

    /* XInput's sticks grow upwards, DirectInput's downwards. */
    s.left_x = s.left_y = -32768;
    s.right_x = s.right_y = 32767;
    s.left_trigger = 255;
    play(&s);
    want.lX = 0;
    want.lY = 65535;
    want.lRx = 65535;
    want.lRy = 0;
    want.lZ = 32768 + 128 * 255;
    state_is(__LINE__, d, &want);

    s.left_x = s.left_y = 32767;
    s.right_x = s.right_y = -32768;
    s.left_trigger = 0;
    s.right_trigger = 255;
    play(&s);
    want.lX = 65535;
    want.lY = 0;
    want.lRx = 0;
    want.lRy = 65535;
    want.lZ = 128;
    state_is(__LINE__, d, &want);

    /* The triggers share an axis: both together are as none. */
    s = at_rest;
    s.left_trigger = s.right_trigger = 255;
    play(&s);
    want = resting();
    state_is(__LINE__, d, &want);
}

static void every_hat_position(IDirectInputDevice8A *d)
{
    static const WORD round[8] = {UP, UP | RIGHT, RIGHT, DOWN | RIGHT, DOWN, DOWN | LEFT, LEFT, UP | LEFT};
    DIJOYSTATE2 want = resting();
    int i;
    for (i = 0; i < 8; i++) {
        press(round[i]);
        want.rgdwPOV[0] = i * 4500;
        state_is(__LINE__, d, &want);
    }
    press(UP | DOWN);
    want.rgdwPOV[0] = NO_ANGLE;
    state_is(__LINE__, d, &want);
}

/* ------------------------------------------------------- properties ---- */

static DIPROPDWORD number_of(DWORD how, DWORD object, DWORD value)
{
    DIPROPDWORD p = {{sizeof p, sizeof(DIPROPHEADER)}};
    p.diph.dwHow = how;
    p.diph.dwObj = object;
    p.dwData = value;
    return p;
}

static HRESULT set_number(IDirectInputDevice8A *d, const GUID *property, DWORD value)
{
    DIPROPDWORD p = number_of(DIPH_DEVICE, 0, value);
    return IDirectInputDevice8_SetProperty(d, property, &p.diph);
}

static DIPROPRANGE range_of(DWORD how, DWORD object, LONG low, LONG high)
{
    DIPROPRANGE p = {{sizeof p, sizeof(DIPROPHEADER)}};
    p.diph.dwHow = how;
    p.diph.dwObj = object;
    p.lMin = low;
    p.lMax = high;
    return p;
}

static HRESULT set_range(IDirectInputDevice8A *d, DWORD how, DWORD object, LONG low, LONG high)
{
    DIPROPRANGE p = range_of(how, object, low, high);
    return IDirectInputDevice8_SetProperty(d, DIPROP_RANGE, &p.diph);
}

/* X as the program sees it with the stick at `x`. */
static LONG x_at(IDirectInputDevice8A *d, SHORT x)
{
    DIJOYSTATE2 s = {0};
    left(x, 0);
    OK(IDirectInputDevice8_GetDeviceState(d, sizeof s, &s));
    return s.lX;
}

static void ranges(IDirectInputDevice8A *d)
{
    DIPROPRANGE r = range_of(DIPH_BYOFFSET, DIJOFS_Y, 1, 1);
    DIPROPDWORD n = number_of(DIPH_BYOFFSET, DIJOFS_X, 1);
    DIJOYSTATE2 s;

    HRIS(set_range(d, DIPH_DEVICE, 0, -1000, 1000), DIERR_ACQUIRED);
    OK(IDirectInputDevice8_GetProperty(d, DIPROP_RANGE, &r.diph));
    IS(r.lMin, 0);
    IS(r.lMax, 65535);

    OK(IDirectInputDevice8_Unacquire(d));
    HRIS(set_range(d, DIPH_DEVICE, 0, 1, 0), DIERR_INVALIDPARAM);
    OK(set_range(d, DIPH_DEVICE, 0, -1000, 1000));
    OK(set_range(d, DIPH_BYID, objects[1].dwType, -10, 10));
    OK(IDirectInputDevice8_GetProperty(d, DIPROP_RANGE, &r.diph));
    IS(r.lMin, -10);
    IS(r.lMax, 10);
    OK(IDirectInputDevice8_GetProperty(d, DIPROP_LOGICALRANGE, &r.diph));
    IS(r.lMin, 0);
    IS(r.lMax, 65535);

    OK(IDirectInputDevice8_Acquire(d));
    IS(x_at(d, -32768), -1000);
    IS(x_at(d, 0), 0);
    IS(x_at(d, 16384), 500);
    IS(x_at(d, 32767), 1000);
    left(0, 32767);
    OK(IDirectInputDevice8_GetDeviceState(d, sizeof s, &s));
    IS(s.lY, -10);
    IS(s.lRx, 0);

    /* A fifth of the way counts as the centre, nine tenths as the end. */
    OK(IDirectInputDevice8_Unacquire(d));
    HRIS(set_number(d, DIPROP_DEADZONE, 10001), DIERR_INVALIDPARAM);
    HRIS(set_number(d, DIPROP_SATURATION, 10001), DIERR_INVALIDPARAM);
    OK(set_number(d, DIPROP_DEADZONE, 2000));
    OK(set_number(d, DIPROP_SATURATION, 9000));
    OK(IDirectInputDevice8_GetProperty(d, DIPROP_DEADZONE, &n.diph));
    IS(n.dwData, 2000);
    OK(IDirectInputDevice8_GetProperty(d, DIPROP_SATURATION, &n.diph));
    IS(n.dwData, 9000);
    OK(IDirectInputDevice8_Acquire(d));
    IS(x_at(d, 6000), 0);
    IS(x_at(d, -6000), 0);
    IS(x_at(d, 6600), 2);
    IS(x_at(d, 29000), 978);
    IS(x_at(d, 29500), 1000);
    IS(x_at(d, -29500), -1000);

    /* As it was, for what follows. */
    OK(IDirectInputDevice8_Unacquire(d));
    OK(set_number(d, DIPROP_DEADZONE, 0));
    OK(set_number(d, DIPROP_SATURATION, 10000));
    OK(set_range(d, DIPH_DEVICE, 0, 0, 65535));
    play(&at_rest);
}

/* --------------------------------------------------- buffered data ---- */

static DIDEVICEOBJECTDATA events[32];

/* Takes (or with DIGDD_PEEK looks at) up to `most` events: how many. */
static DWORD take(int line, IDirectInputDevice8A *d, DWORD most, DWORD flags, HRESULT want)
{
    DWORD n = most;
    memset(events, 0, sizeof events);
    same(line, "GetDeviceData", IDirectInputDevice8_GetDeviceData(d, sizeof *events, events, &n, flags), want);
    return n;
}

static void event_is(int line, const DIDEVICEOBJECTDATA *e, DWORD offset, DWORD data, UINT_PTR app_data)
{
    same(line, "the event's offset", e->dwOfs, offset);
    same(line, "its data", e->dwData, data);
    same(line, "its uAppData", (long long)e->uAppData, (long long)app_data);
}

static void buffered(IDirectInputDevice8A *d)
{
    HANDLE event = CreateEventA(NULL, FALSE, FALSE, NULL);
    DIPROPPOINTER mine = {{sizeof mine, sizeof(DIPROPHEADER), DIJOFS_BUTTON0, DIPH_BYOFFSET}, 0x1234};
    PADSTATE s = at_rest;
    DWORD n = 1, before, sequence;
    int i;

    HRIS(IDirectInputDevice8_GetDeviceData(d, sizeof *events, events, &n, 0), DIERR_NOTBUFFERED);
    OK(set_number(d, DIPROP_BUFFERSIZE, COUNT(events)));
    OK(IDirectInputDevice8_SetProperty(d, DIPROP_APPDATA, &mine.diph));
    OK(IDirectInputDevice8_SetEventNotification(d, event));

    /* What is held as the device is acquired is no change. */
    press(buttons[3]);
    OK(IDirectInputDevice8_Acquire(d));
    IS(WaitForSingleObject(event, 200), WAIT_TIMEOUT);
    IS(take(__LINE__, d, COUNT(events), 0, DI_OK), 0);

    /* One report: its changes have one time and one number. */
    before = GetTickCount();
    s.buttons = buttons[0];
    s.left_x = 32767;
    play(&s);
    IS(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);
    IS(take(__LINE__, d, COUNT(events), DIGDD_PEEK, DI_OK), 3);
    IS(take(__LINE__, d, COUNT(events), 0, DI_OK), 3);
    event_is(__LINE__, &events[0], DIJOFS_X, 65535, (UINT_PTR)-1);
    event_is(__LINE__, &events[1], DIJOFS_BUTTON0, 0x80, 0x1234);
    event_is(__LINE__, &events[2], DIJOFS_BUTTON3, 0, (UINT_PTR)-1);
    IS(events[1].dwSequence, events[0].dwSequence);
    IS(events[2].dwSequence, events[0].dwSequence);
    IS(events[1].dwTimeStamp, events[0].dwTimeStamp);
    /* (GetTickCount moves in steps.) */
    TRUE_(events[0].dwTimeStamp - before + 50 <= GetTickCount() - before + 100);
    sequence = events[0].dwSequence;
    IS(take(__LINE__, d, COUNT(events), 0, DI_OK), 0);

    /* The next ones come later, in their order. */
    press(UP);
    IS(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);
    play(&at_rest);
    IS(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);
    IS(take(__LINE__, d, 1, 0, DI_OK), 1);
    event_is(__LINE__, &events[0], DIJOFS_X, 32768, (UINT_PTR)-1);
    TRUE_(DISEQUENCE_COMPARE(events[0].dwSequence, >, sequence));
    sequence = events[0].dwSequence;
    IS(take(__LINE__, d, COUNT(events), 0, DI_OK), 3);
    event_is(__LINE__, &events[0], DIJOFS_POV(0), 0, (UINT_PTR)-1);
    event_is(__LINE__, &events[1], DIJOFS_BUTTON0, 0, 0x1234);
    event_is(__LINE__, &events[2], DIJOFS_POV(0), NO_ANGLE, (UINT_PTR)-1);
    IS(events[0].dwSequence, sequence);
    IS(events[1].dwSequence, sequence);
    TRUE_(DISEQUENCE_COMPARE(events[2].dwSequence, >, sequence));

    /* Without a place for them all are thrown away. */
    press(buttons[1]);
    IS(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);
    n = INFINITE;
    OK(IDirectInputDevice8_GetDeviceData(d, sizeof *events, NULL, &n, 0));
    IS(n, 1);
    IS(take(__LINE__, d, COUNT(events), 0, DI_OK), 0);
    play(&at_rest);
    IS(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);

    /* A buffer of four holds the last three. */
    OK(IDirectInputDevice8_Unacquire(d));
    OK(set_number(d, DIPROP_BUFFERSIZE, 4));
    OK(IDirectInputDevice8_Acquire(d));
    for (i = 0; i < 5; i++) {
        press(i % 2 == 0 ? buttons[i] : 0);
        IS(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);
    }
    IS(take(__LINE__, d, COUNT(events), 0, DI_BUFFEROVERFLOW), 3);
    event_is(__LINE__, &events[0], DIJOFS_BUTTON2, 0x80, (UINT_PTR)-1);
    event_is(__LINE__, &events[2], DIJOFS_BUTTON4, 0x80, (UINT_PTR)-1);
    IS(take(__LINE__, d, COUNT(events), 0, DI_OK), 0);
    play(&at_rest);
    IS(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);

    OK(IDirectInputDevice8_Unacquire(d));
    OK(IDirectInputDevice8_SetEventNotification(d, NULL));
    OK(set_number(d, DIPROP_BUFFERSIZE, 0));
    CloseHandle(event);
}

/* -------------------------------------------------------- unplugged ---- */

static void unplugged(IDirectInputDevice8A *d)
{
    DIDEVCAPS caps = {sizeof caps};
    DIJOYSTATE2 s, want = resting();
    UINT was = slot;
    HANDLE event = CreateEventA(NULL, FALSE, FALSE, NULL);
    int watched;

    /* Asked for its state only, and with a thread that waits for changes,
       which tells of the loss through the event. */
    for (watched = 0; watched < 2; watched++) {
        OK(set_number(d, DIPROP_BUFFERSIZE, watched ? 16 : 0));
        OK(IDirectInputDevice8_SetEventNotification(d, watched ? event : NULL));
        ResetEvent(event);
        OK(IDirectInputDevice8_Acquire(d));
        press(buttons[0]);
        OK(IDirectInputDevice8_GetDeviceState(d, sizeof s, &s));
        IS(s.rgbButtons[0], 0x80);

        if (watched)
            IS(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);
        TRUE_(pad_detach(slot));
        if (watched)
            IS(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);
        HRIS(IDirectInputDevice8_GetDeviceState(d, sizeof s, &s), DIERR_INPUTLOST);
        HRIS(IDirectInputDevice8_GetDeviceState(d, sizeof s, &s), DIERR_INPUTLOST);
        HRIS(IDirectInputDevice8_Acquire(d), DIERR_UNPLUGGED);
        HRIS(IDirectInputDevice8_GetDeviceState(d, sizeof s, &s), DIERR_NOTACQUIRED);
        OK(IDirectInputDevice8_GetCapabilities(d, &caps));
        IS(caps.dwFlags & DIDC_ATTACHED, 0);
        HRIS(IDirectInput8_GetDeviceStatus(di, &found.guidInstance), DIERR_DEVICENOTREG);
        IS(times_listed(DI8DEVCLASS_GAMECTRL, DIEDFL_ATTACHEDONLY), 0);

        /* Back in its slot it is the same device, with nothing pressed. */
        slot = pad_attach();
        IS(slot, was);
        OK(IDirectInputDevice8_Acquire(d));
        state_is(__LINE__, d, &want);
        OK(IDirectInputDevice8_Unacquire(d));
    }
    OK(IDirectInputDevice8_SetEventNotification(d, NULL));
    OK(set_number(d, DIPROP_BUFFERSIZE, 0));
    CloseHandle(event);
}

/* -------------------------------------------------- force feedback ---- */

static int effects_seen;

static BOOL CALLBACK on_effect(LPCDIEFFECTINFOA info, void *context)
{
    (void)context;
    IS(info->dwSize, sizeof *info);
    effects_seen++;
    return DIENUM_CONTINUE;
}

static BOOL CALLBACK on_created(LPDIRECTINPUTEFFECT effect, void *context)
{
    (void)context;
    (void)effect;
    effects_seen++;
    return DIENUM_CONTINUE;
}

static int effects_of(IDirectInputDevice8A *d, DWORD type)
{
    effects_seen = 0;
    OK(IDirectInputDevice8_EnumEffects(d, on_effect, NULL, type));
    return effects_seen;
}

static int created(IDirectInputDevice8A *d)
{
    effects_seen = 0;
    OK(IDirectInputDevice8_EnumCreatedEffectObjects(d, on_created, NULL, 0));
    return effects_seen;
}

static DWORD force_state(IDirectInputDevice8A *d)
{
    DWORD state = 0;
    OK(IDirectInputDevice8_GetForceFeedbackState(d, &state));
    IS(state & DIGFFS_POWERON, DIGFFS_POWERON);
    return state & ~DIGFFS_POWERON;
}

static DWORD status_of(IDirectInputEffect *e)
{
    DWORD status = 0xAAAAAAAA;
    OK(IDirectInputEffect_GetEffectStatus(e, &status));
    return status;
}

static DWORD axes[2] = {DIJOFS_X, DIJOFS_Y};
static LONG direction[2] = {1, 0};
static DICONSTANTFORCE constant = {5000};

/* A constant force to the right for `duration` microseconds. */
static DIEFFECT constant_force(DWORD duration)
{
    DIEFFECT e;
    memset(&e, 0, sizeof e);
    e.dwSize = sizeof e;
    e.dwFlags = DIEFF_CARTESIAN | DIEFF_OBJECTOFFSETS;
    e.dwDuration = duration;
    e.dwGain = DI_FFNOMINALMAX;
    e.dwTriggerButton = DIEB_NOTRIGGER;
    e.cAxes = 2;
    e.rgdwAxes = axes;
    e.rglDirection = direction;
    e.cbTypeSpecificParams = sizeof constant;
    e.lpvTypeSpecificParams = &constant;
    return e;
}

/* Which effects there are, and what CreateEffect refuses. */
static void effect_kinds(IDirectInputDevice8A *d)
{
    DIEFFECTINFOA info = {sizeof info};
    DIEFFECT e = constant_force(DI_SECONDS);
    DWORD button[2] = {DIJOFS_X, DIJOFS_BUTTON0};
    LONG two[2] = {5000, 5000};
    IDirectInputEffect *effect = (void *)1;

    IS(effects_of(d, DIEFT_ALL), 7);
    IS(effects_of(d, DIEFT_CONSTANTFORCE), 1);
    IS(effects_of(d, DIEFT_RAMPFORCE), 1);
    IS(effects_of(d, DIEFT_PERIODIC), 5);
    IS(effects_of(d, DIEFT_CONDITION), 0);
    OK(IDirectInputDevice8_GetEffectInfo(d, &info, &GUID_Sine));
    TRUE_(IsEqualGUID(&info.guid, &GUID_Sine));
    IS(DIEFT_GETTYPE(info.dwEffType), DIEFT_PERIODIC);
    IS(info.dwEffType & (DIEFT_FFATTACK | DIEFT_FFFADE), DIEFT_FFATTACK | DIEFT_FFFADE);
    HRIS(IDirectInputDevice8_GetEffectInfo(d, &info, &GUID_Spring), DIERR_DEVICENOTREG);

    HRIS(IDirectInputDevice8_CreateEffect(d, &GUID_Spring, NULL, &effect, NULL), DIERR_DEVICENOTREG);
    IS((UINT_PTR)effect, 0);
    e.rgdwAxes = button;
    HRIS(IDirectInputDevice8_CreateEffect(d, &GUID_ConstantForce, &e, &effect, NULL), DIERR_INVALIDPARAM);
    e = constant_force(DI_SECONDS);
    e.cbTypeSpecificParams = sizeof two;
    e.lpvTypeSpecificParams = two;
    HRIS(IDirectInputDevice8_CreateEffect(d, &GUID_ConstantForce, &e, &effect, NULL), DIERR_INVALIDPARAM);
    IS(created(d), 0);
}

/* An effect's parameters go in and come out again. */
static void effect_parameters(IDirectInputDevice8A *d)
{
    DIPERIODIC wave = {8000, -1000, 9000, 250000}, wave_out;
    DIENVELOPE envelope = {sizeof envelope, 1000, 100000, 0, 200000}, envelope_out = {sizeof envelope_out};
    DWORD axes_out[2];
    LONG direction_out[2];
    DIEFFECT in = constant_force(2 * DI_SECONDS), out;
    IDirectInputEffect *e = NULL;
    GUID guid;

    in.dwGain = 6000;
    in.dwStartDelay = 1000;
    in.lpEnvelope = &envelope;
    in.cbTypeSpecificParams = sizeof wave;
    in.lpvTypeSpecificParams = &wave;
    OK(IDirectInputDevice8_CreateEffect(d, &GUID_Sine, &in, &e, NULL));
    if (e == NULL)
        return;
    OK(IDirectInputEffect_GetEffectGuid(e, &guid));
    TRUE_(IsEqualGUID(&guid, &GUID_Sine));

    memset(&out, 0, sizeof out);
    out.dwSize = sizeof out;
    out.dwFlags = DIEFF_CARTESIAN | DIEFF_OBJECTOFFSETS;
    out.cAxes = 2;
    out.rgdwAxes = axes_out;
    out.rglDirection = direction_out;
    out.lpEnvelope = &envelope_out;
    out.cbTypeSpecificParams = sizeof wave_out;
    out.lpvTypeSpecificParams = &wave_out;
    OK(IDirectInputEffect_GetParameters(e, &out, DIEP_ALLPARAMS));
    IS(out.dwDuration, 2 * DI_SECONDS);
    IS(out.dwGain, 6000);
    IS(out.dwTriggerButton, DIEB_NOTRIGGER);
    IS(out.dwStartDelay, 1000);
    IS(out.cAxes, 2);
    IS(memcmp(axes_out, axes, sizeof axes), 0);
    IS(memcmp(direction_out, direction, sizeof direction), 0);
    IS(memcmp(&envelope_out, &envelope, sizeof envelope), 0);
    IS(memcmp(&wave_out, &wave, sizeof wave), 0);

    /* The same direction as an angle from the north: east. */
    out.dwFlags = DIEFF_POLAR | DIEFF_OBJECTOFFSETS;
    OK(IDirectInputEffect_GetParameters(e, &out, DIEP_DIRECTION));
    IS(direction_out[0], 9000);
    /* Too little room: how much it takes. */
    out.cAxes = 1;
    HRIS(IDirectInputEffect_GetParameters(e, &out, DIEP_AXES), DIERR_MOREDATA);
    IS(out.cAxes, 2);
    out.cbTypeSpecificParams = 4;
    HRIS(IDirectInputEffect_GetParameters(e, &out, DIEP_TYPESPECIFICPARAMS), DIERR_MOREDATA);
    IS(out.cbTypeSpecificParams, sizeof wave);

    in.dwGain = 20000;
    HRIS(IDirectInputEffect_SetParameters(e, &in, DIEP_GAIN), DI_TRUNCATED);
    OK(IDirectInputEffect_GetParameters(e, &out, DIEP_GAIN));
    IS(out.dwGain, DI_FFNOMINALMAX);
    HRIS(IDirectInputEffect_SetParameters(e, &in, DIEP_DURATION | DIEP_NODOWNLOAD), DI_DOWNLOADSKIPPED);
    HRIS(IDirectInputEffect_SetParameters(e, &in, 0x400), DIERR_INVALIDPARAM);
    in.dwSize = 4;
    HRIS(IDirectInputEffect_SetParameters(e, &in, DIEP_GAIN), DIERR_INVALIDPARAM);
    HRIS(IDirectInputEffect_SetParameters(e, NULL, DIEP_GAIN), E_POINTER);
    IS(IDirectInputEffect_Release(e), 0);
}

/* What plays, and what the device says of it. */
static void effects_playing(IDirectInputDevice8A *d)
{
    enum { ON = DIGFFS_ACTUATORSON };
    DIEFFECT brief = constant_force(DI_SECONDS), endless = constant_force(INFINITE);
    IDirectInputEffect *a = NULL, *b = NULL, *bare = NULL;

    OK(IDirectInputDevice8_CreateEffect(d, &GUID_ConstantForce, &brief, &a, NULL));
    OK(IDirectInputDevice8_CreateEffect(d, &GUID_ConstantForce, &endless, &b, NULL));
    OK(IDirectInputDevice8_CreateEffect(d, &GUID_RampForce, NULL, &bare, NULL));
    if (a == NULL || b == NULL || bare == NULL)
        return;
    IS(created(d), 3);
    HRIS(IDirectInputEffect_Start(bare, 1, 0), DIERR_INCOMPLETEEFFECT);
    IS(IDirectInputEffect_Release(bare), 0);
    IS(created(d), 2);

    /* Made while the device was acquired, they are on it. */
    IS(force_state(d), DIGFFS_STOPPED | ON);
    HRIS(IDirectInputEffect_Download(a), DI_NOEFFECT);
    IS(status_of(a), 0);
    OK(IDirectInputEffect_Start(a, 1, 0));
    IS(status_of(a), DIEGES_PLAYING);
    IS(force_state(d), ON);
    Sleep(1500);
    IS(status_of(a), 0);
    IS(force_state(d), DIGFFS_STOPPED | ON);

    /* Paused, its time stands still. */
    OK(IDirectInputEffect_Start(a, 1, 0));
    OK(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_PAUSE));
    IS(force_state(d), DIGFFS_PAUSED | ON);
    Sleep(1500);
    IS(status_of(a), DIEGES_PLAYING);
    OK(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_CONTINUE));
    IS(status_of(a), DIEGES_PLAYING);
    HRIS(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_CONTINUE), DIERR_INVALIDPARAM);

    /* Another beside it, then alone. */
    OK(IDirectInputEffect_Start(a, INFINITE, 0));
    OK(IDirectInputEffect_Start(b, 1, 0));
    IS(status_of(a), DIEGES_PLAYING);
    OK(IDirectInputEffect_Start(b, 1, DIES_SOLO));
    IS(status_of(a), 0);
    IS(status_of(b), DIEGES_PLAYING);
    OK(IDirectInputEffect_Stop(b));
    IS(status_of(b), 0);

    OK(IDirectInputEffect_Start(b, 1, 0));
    OK(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_SETACTUATORSOFF));
    IS(force_state(d), DIGFFS_ACTUATORSOFF);
    OK(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_SETACTUATORSON));
    OK(set_number(d, DIPROP_FFGAIN, 5000));
    OK(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_STOPALL));
    IS(status_of(b), 0);
    HRIS(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_STOPALL | DISFFC_PAUSE), DIERR_INVALIDPARAM);

    OK(IDirectInputEffect_Unload(b));
    HRIS(IDirectInputEffect_Start(b, 1, DIES_NODOWNLOAD), DIERR_NOTDOWNLOADED);
    IS(force_state(d), DIGFFS_STOPPED | ON);
    OK(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_RESET));
    IS(force_state(d), DIGFFS_EMPTY | DIGFFS_STOPPED | ON);

    /* A device given up plays nothing, and neither does one unplugged. */
    OK(IDirectInputEffect_Start(b, 1, 0));
    OK(IDirectInputDevice8_Unacquire(d));
    IS(status_of(b), 0);
    HRIS(IDirectInputEffect_Start(b, 1, 0), DIERR_NOTEXCLUSIVEACQUIRED);
    OK(IDirectInputDevice8_Acquire(d));
    IS(force_state(d), DIGFFS_EMPTY | DIGFFS_STOPPED | ON);
    OK(IDirectInputEffect_Start(b, 1, 0));
    TRUE_(pad_detach(slot));
    HRIS(IDirectInputDevice8_Poll(d), DIERR_INPUTLOST);
    IS(status_of(b), 0);
    HRIS(IDirectInputEffect_Start(b, 1, 0), DIERR_NOTEXCLUSIVEACQUIRED);

    IS(IDirectInputEffect_Release(a), 0);
    IS(IDirectInputEffect_Release(b), 0);
}

/* ------------------------------------------------ not in front ---- */

static void to_front(int line, HWND w)
{
    int i;
    ShowWindow(w, SW_SHOW);
    SetForegroundWindow(w);
    for (i = 0; i < 100 && GetForegroundWindow() != w; i++) {
        dp_pump();
        Sleep(10);
    }
    same(line, "in front", GetForegroundWindow() == w, 1);
}

/* A foreground device is lost as its window goes to the back, whether or
   not the program asks it for anything. */
static void behind(IDirectInputDevice8A *d)
{
    HWND a = dp_window("a"), b = dp_window("b");
    HANDLE event = CreateEventA(NULL, FALSE, FALSE, NULL);
    DIEFFECT endless = constant_force(INFINITE);
    IDirectInputEffect *e = NULL;
    DIJOYSTATE2 s;
    int i;

    OK(IDirectInputDevice8_SetCooperativeLevel(d, a, DISCL_EXCLUSIVE | DISCL_FOREGROUND));
    to_front(__LINE__, b);
    HRIS(IDirectInputDevice8_Acquire(d), DIERR_OTHERAPPHASPRIO);

    /* Its events do not go on. */
    to_front(__LINE__, a);
    OK(set_number(d, DIPROP_BUFFERSIZE, 16));
    OK(IDirectInputDevice8_SetEventNotification(d, event));
    OK(IDirectInputDevice8_Acquire(d));
    to_front(__LINE__, b);
    IS(WaitForSingleObject(event, 5000), WAIT_OBJECT_0);
    press(buttons[0]);
    IS(WaitForSingleObject(event, 200), WAIT_TIMEOUT);
    to_front(__LINE__, a);
    take(__LINE__, d, COUNT(events), 0, DIERR_INPUTLOST);
    play(&at_rest);
    HRIS(IDirectInputDevice8_Unacquire(d), DI_NOEFFECT);
    OK(IDirectInputDevice8_SetEventNotification(d, NULL));
    OK(set_number(d, DIPROP_BUFFERSIZE, 0));

    /* An effect cannot be started, and one that plays ends. */
    OK(IDirectInputDevice8_Acquire(d));
    OK(IDirectInputDevice8_CreateEffect(d, &GUID_ConstantForce, &endless, &e, NULL));
    if (e == NULL)
        return;
    to_front(__LINE__, b);
    HRIS(IDirectInputEffect_Start(e, 1, 0), DIERR_NOTEXCLUSIVEACQUIRED);
    to_front(__LINE__, a);
    HRIS(IDirectInputDevice8_GetDeviceState(d, sizeof s, &s), DIERR_INPUTLOST);
    OK(IDirectInputDevice8_Acquire(d));
    OK(IDirectInputEffect_Start(e, 1, 0));
    IS(status_of(e), DIEGES_PLAYING);
    to_front(__LINE__, b);
    for (i = 0; i < 500 && status_of(e) != 0; i++)
        Sleep(10);
    IS(status_of(e), 0);

    IS(IDirectInputEffect_Release(e), 0);
    OK(IDirectInputDevice8_SetCooperativeLevel(d, NULL, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND));
    DestroyWindow(a);
    DestroyWindow(b);
    CloseHandle(event);
}

static void force_feedback(IDirectInputDevice8A *d)
{
    HWND window = dp_window("dipad");
    DWORD state = 1;

    /* The motors belong to who has the device alone. */
    OK(IDirectInputDevice8_Acquire(d));
    HRIS(IDirectInputDevice8_GetForceFeedbackState(d, &state), DIERR_NOTEXCLUSIVEACQUIRED);
    HRIS(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_RESET), DIERR_NOTEXCLUSIVEACQUIRED);
    OK(IDirectInputDevice8_Unacquire(d));
    OK(IDirectInputDevice8_SetCooperativeLevel(d, window, DISCL_EXCLUSIVE | DISCL_BACKGROUND));
    HRIS(IDirectInputDevice8_SendForceFeedbackCommand(d, DISFFC_RESET), DIERR_NOTEXCLUSIVEACQUIRED);
    OK(IDirectInputDevice8_Acquire(d));
    IS(force_state(d), DIGFFS_EMPTY | DIGFFS_STOPPED | DIGFFS_ACTUATORSON);
    effect_kinds(d);
    effect_parameters(d);
    effects_playing(d);
    DestroyWindow(window);
}

int main(void)
{
    IDirectInputDevice8A *d;
    DIJOYSTATE2 s, want = resting();

    di = dp_a();
    diw = dp_w();
    if (!pad_open() || (slot = pad_attach()) == PAD_NONE || di == NULL || diw == NULL) {
        printf("there is no controller or no DirectInput\n");
        return 1;
    }
    enumeration();
    d = dp_dev(di, &found.guidInstance);
    if (d == NULL)
        return 1;
    the_objects(d);
    HRIS(IDirectInputDevice8_Acquire(d), DIERR_INVALIDPARAM);
    OK(IDirectInputDevice8_SetDataFormat(d, &c_dfDIJoystick2));
    HRIS(IDirectInputDevice8_GetDeviceState(d, sizeof s, &s), DIERR_NOTACQUIRED);
    OK(IDirectInputDevice8_Acquire(d));
    HRIS(IDirectInputDevice8_Acquire(d), DI_NOEFFECT);
    state_is(__LINE__, d, &want);
    every_button(d);
    every_axis(d);
    every_hat_position(d);
    ranges(d);
    buffered(d);
    unplugged(d);
    behind(d);
    force_feedback(d);
    IS(IDirectInputDevice8_Release(d), 0);
    IDirectInput8_Release(di);
    IDirectInput8_Release(diw);
    printf(failures ? "%d wrong\n" : "all right\n", failures);
    return failures != 0;
}
