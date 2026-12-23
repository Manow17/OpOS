/* USB controllers read by programs, from the report on the wire to
   DirectInput and to raw input with HidP_*. The test harness plays them
   (xtask's usbpeer), six models whose report descriptors differ: axes of 8,
   10 and 16 bits, signed or not, hats that count from 0 or 1, buttons in
   five orders, reports with and without an ID. Each axis, hat direction and
   button is moved alone, and both ways must show it and nothing else. Of
   those with motors, a constant force must reach the motors.
   Runs in the controllers' step (`cargo xtask pads`), in OpOS only. */
// libs: dinput8 hid user32
#include "../../win/tests/c/helpers/dinp.h"
#include <hidsdi.h>
#include <stdlib.h>

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))
#define PATIENCE 10000 /* ms */

static const struct model {
    const char *name;
    USAGE usage;                /* 4 joystick, 5 gamepad */
    int step;                   /* of its left stick, in 65535ths */
    const char *buttons[16];    /* what presses button 1, 2...; "": nothing */
} models[] = {
    {"hid", 5, 1, {"x", "a", "b", "y", "lb", "rb", "lt", "rt", "back", "start", "ls", "rs", "guide"}},
    {"modern", 5, 1, {"a", "b", "", "x", "y", "", "lb", "rb", "lt", "rt", "back", "start", "guide", "ls", "rs"}},
    {"stick", 4, 65, {"a", "b", "x", "y", "lb", "rb", "back", "start", "ls", "rs"}},
    {"old", 5, 257, {"y", "b", "a", "x", "lb", "rb", "lt", "rt", "back", "start", "ls", "rs"}},
    {"ds4", 5, 257, {"x", "a", "b", "y", "lb", "rb", "lt", "rt", "back", "start", "ls", "rs", "guide"}},
    {"dualsense", 5, 257, {"x", "a", "b", "y", "lb", "rb", "lt", "rt", "back", "start", "ls", "rs", "guide"}},
};
static const struct model *model;

/* What a controller shows: the left stick from 0 to 65535, down and right
   growing, the hat in hundredths of a degree and the buttons. */
typedef struct {
    LONG x, y, pov;
    UINT buttons;
} SEEN;

static int failures;

static void fail(const char *what, unsigned long code)
{
    if (++failures <= 20)
        printf("%s: %s (%08lx)\n", model->name, what, code);
}

/* Asks the harness to move the controller. */
static void ask(const char *spec)
{
    char line[300];
    snprintf(line, sizeof line, "OPOS-INJECT %s", spec);
    OutputDebugStringA(line);
}

static int near_to(LONG a, LONG b)
{
    return labs(a - b) <= model->step;
}

static int same(const SEEN *a, const SEEN *b)
{
    return near_to(a->x, b->x) && near_to(a->y, b->y) && a->pov == b->pov && a->buttons == b->buttons;
}

/* ------------------------------------------------------ DirectInput -- */

static BOOL CALLBACK first(LPCDIDEVICEINSTANCEA i, void *found)
{
    *(GUID *)found = i->guidInstance;
    return DIENUM_STOP;
}

/* The only controller there is, acquired; NULL if none comes in time. */
static IDirectInputDevice8A *direct_open(void)
{
    static const GUID none;
    ULONGLONG end = GetTickCount64() + PATIENCE;
    IDirectInput8A *di = dp_a();
    IDirectInputDevice8A *d;
    GUID id = none;
    while (IDirectInput8_EnumDevices(di, DI8DEVCLASS_GAMECTRL, first, &id, DIEDFL_ATTACHEDONLY) == DI_OK && IsEqualGUID(&id, &none) && GetTickCount64() < end)
        Sleep(10);
    if (IsEqualGUID(&id, &none))
        return NULL;
    d = dp_dev(di, &id);
    IDirectInput8_Release(di);
    if (!d)
        return NULL;
    HRESULT hr = IDirectInputDevice8_SetDataFormat(d, &c_dfDIJoystick2);
    if (SUCCEEDED(hr))
        hr = IDirectInputDevice8_Acquire(d);
    if (FAILED(hr))
        fail("DirectInput's Acquire", (unsigned long)hr);
    return d;
}

static HRESULT direct_read(IDirectInputDevice8A *d, SEEN *s)
{
    DIJOYSTATE2 j;
    IDirectInputDevice8_Poll(d);
    HRESULT hr = IDirectInputDevice8_GetDeviceState(d, sizeof j, &j);
    if (FAILED(hr))
        return hr;
    s->x = j.lX, s->y = j.lY, s->pov = (LONG)j.rgdwPOV[0], s->buttons = 0;
    for (int i = 0; i < 32; i++)
        s->buttons |= (UINT)(j.rgbButtons[i] >> 7) << i;
    return hr;
}

/* -------------------------------------------- raw input and HidP_* -- */

static HWND window;
static PHIDP_PREPARSED_DATA preparsed;
static SEEN raw_seen;
static BYTE raw_first; /* the last report's first byte: its ID, or 0 */

/* A value from 0 to 65535 of all it can be, or -1. */
static LONG scaled(USAGE usage, char *report, ULONG len)
{
    HIDP_VALUE_CAPS c;
    USHORT n = 1;
    ULONG v;
    if (HidP_GetSpecificValueCaps(HidP_Input, 1, 0, usage, &c, &n, preparsed) != HIDP_STATUS_SUCCESS || n != 1 || HidP_GetUsageValue(HidP_Input, 1, 0, usage, &v, preparsed, report, len) != HIDP_STATUS_SUCCESS)
        return -1;
    LONG at = c.LogicalMin < 0 ? (LONG)(SHORT)v : (LONG)v;
    return (LONG)((LONGLONG)(at - c.LogicalMin) * 65535 / (c.LogicalMax - c.LogicalMin));
}

static LONG hat(char *report, ULONG len)
{
    HIDP_VALUE_CAPS c;
    USHORT n = 1;
    ULONG v;
    if (HidP_GetSpecificValueCaps(HidP_Input, 1, 0, 0x39, &c, &n, preparsed) != HIDP_STATUS_SUCCESS || HidP_GetUsageValue(HidP_Input, 1, 0, 0x39, &v, preparsed, report, len) != HIDP_STATUS_SUCCESS)
        return -2;
    return (LONG)v < c.LogicalMin || (LONG)v > c.LogicalMax ? -1 : ((LONG)v - c.LogicalMin) * 4500;
}

static void raw_take(HRAWINPUT h)
{
    static union { RAWINPUT raw; BYTE bytes[1024]; } r;
    UINT size = sizeof r;
    USAGE pressed[32];
    ULONG n = COUNT(pressed);
    if (GetRawInputData(h, RID_INPUT, &r, &size, sizeof(RAWINPUTHEADER)) == (UINT)-1 || r.raw.header.dwType != RIM_TYPEHID)
        return;
    char *report = (char *)r.raw.data.hid.bRawData;
    ULONG len = r.raw.data.hid.dwSizeHid;
    raw_first = (BYTE)report[0];
    NTSTATUS s = HidP_GetUsages(HidP_Input, 9, 0, pressed, &n, preparsed, report, len);
    if (s == HIDP_STATUS_INCOMPATIBLE_REPORT_ID)
        return; /* a report of another kind */
    if (s != HIDP_STATUS_SUCCESS)
        fail("HidP_GetUsages", (unsigned long)s);
    raw_seen.x = scaled(0x30, report, len);
    raw_seen.y = scaled(0x31, report, len);
    raw_seen.pov = hat(report, len);
    raw_seen.buttons = 0;
    while (s == HIDP_STATUS_SUCCESS && n--)
        raw_seen.buttons |= 1u << (pressed[n] - 1);
}

static LRESULT CALLBACK procedure(HWND w, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_INPUT)
        raw_take((HRAWINPUT)lp);
    return DefWindowProcA(w, m, wp, lp);
}

static int raw_open(void)
{
    static RAWINPUTDEVICELIST list[64];
    UINT n = COUNT(list), size = 0;
    RID_DEVICE_INFO info;
    n = GetRawInputDeviceList(list, &n, sizeof list[0]);
    for (UINT i = 0; n != (UINT)-1 && i < n; i++) {
        if (list[i].dwType != RIM_TYPEHID)
            continue;
        info.cbSize = size = sizeof info;
        GetRawInputDeviceInfoA(list[i].hDevice, RIDI_DEVICEINFO, &info, &size);
        if (info.hid.usUsagePage != 1 || info.hid.usUsage != model->usage)
            fail("RIDI_DEVICEINFO's usage", info.hid.usUsage);
        GetRawInputDeviceInfoA(list[i].hDevice, RIDI_PREPARSEDDATA, NULL, &size);
        free(preparsed);
        preparsed = (PHIDP_PREPARSED_DATA)malloc(size);
        return GetRawInputDeviceInfoA(list[i].hDevice, RIDI_PREPARSEDDATA, preparsed, &size) == size;
    }
    return 0;
}

/* ------------------------------------------------------------- moves -- */

/* Asks for `spec` and waits until both ways show `want`. */
static void expect(IDirectInputDevice8A *d, const char *spec, const SEEN *want)
{
    SEEN s = {0};
    HRESULT hr;
    char what[160];
    ULONGLONG end = GetTickCount64() + (failures ? 1000 : PATIENCE);
    ask(spec);
    while ((SUCCEEDED(hr = direct_read(d, &s)) && !same(&s, want) || !same(&raw_seen, want)) && GetTickCount64() < end) {
        MsgWaitForMultipleObjects(0, NULL, FALSE, 1, QS_ALLINPUT);
        dp_pump();
    }
    if (FAILED(hr) || !same(&s, want)) {
        snprintf(what, sizeof what, "DirectInput after %s: %ld %ld pov %ld buttons %x, not %ld %ld %ld %x", spec, s.x, s.y, s.pov, s.buttons, want->x, want->y, want->pov, want->buttons);
        fail(what, (unsigned long)hr);
    }
    if (!same(&raw_seen, want)) {
        snprintf(what, sizeof what, "raw input after %s: %ld %ld pov %ld buttons %x, not %ld %ld %ld %x", spec, raw_seen.x, raw_seen.y, raw_seen.pov, raw_seen.buttons, want->x, want->y, want->pov, want->buttons);
        fail(what, 0);
    }
}

static const SEEN rest = {32768, 32767, -1, 0};

static void play(IDirectInputDevice8A *d)
{
    static const int sticks[][2] = {{32767, 32767}, {-32768, -32768}, {12345, -23456}, {-1000, 1000}};
    static const char *const hats[] = {"up", "up right", "right", "down right", "down", "down left", "left", "up left"};
    char spec[100];
    for (int i = 0; i < COUNT(sticks); i++) {
        SEEN want = {sticks[i][0] + 32768, 32767 - sticks[i][1], -1, 0};
        snprintf(spec, sizeof spec, "pad0:lx:%d pad0:ly:%d", sticks[i][0], sticks[i][1]);
        expect(d, spec, &want);
    }
    expect(d, "pad0:neutral", &rest);
    for (int i = 0; i < COUNT(hats); i++) {
        SEEN want = rest;
        char one[8], two[8];
        want.pov = i * 4500;
        if (sscanf(hats[i], "%7s %7s", one, two) == 2)
            snprintf(spec, sizeof spec, "pad0:neutral pad0:%s:down pad0:%s:down", one, two);
        else
            snprintf(spec, sizeof spec, "pad0:neutral pad0:%s:down", one);
        expect(d, spec, &want);
    }
    for (int i = 0; i < COUNT(model->buttons) && model->buttons[i]; i++) {
        SEEN want = rest;
        const char *b = model->buttons[i];
        if (!*b)
            continue;
        want.buttons = 1u << i;
        /* The triggers are pressed all the way. */
        snprintf(spec, sizeof spec, !strcmp(b, "lt") || !strcmp(b, "rt") ? "pad0:neutral pad0:%s:255" : "pad0:neutral pad0:%s:down", b);
        expect(d, spec, &want);
    }
    expect(d, "pad0:neutral", &rest);
}

/* A report with another ID after a button's: who comes only then still
   finds the button pressed. */
static IDirectInputDevice8A *other_report(IDirectInputDevice8A *d)
{
    SEEN want = rest, s = {0};
    char spec[160] = "pad0:raw:02";
    ULONGLONG end = GetTickCount64() + PATIENCE;
    want.buttons = 2;
    expect(d, "pad0:a:down", &want);
    IDirectInputDevice8_Release(d);
    memset(spec + strlen(spec), '0', 126);
    ask(spec);
    while (raw_first != 2 && GetTickCount64() < end) {
        MsgWaitForMultipleObjects(0, NULL, FALSE, 10, QS_ALLINPUT);
        dp_pump();
    }
    if (raw_first != 2)
        fail("raw input has no report 2", raw_first);
    d = direct_open();
    HRESULT hr = d ? direct_read(d, &s) : E_FAIL;
    if (FAILED(hr) || !same(&s, &want))
        fail("the button is lost behind another report", (unsigned long)hr);
    return d;
}

/* The harness looks whether the motors do this; this program goes on once
   it has, as a button shows. */
static void motors(IDirectInputDevice8A *d, int low, int high)
{
    char line[100];
    SEEN want = rest;
    want.buttons = 2;
    snprintf(line, sizeof line, "OPOS-USBPEER pad0:rumble:%d:%d = %d %d", low, high, low, high);
    OutputDebugStringA(line);
    expect(d, "pad0:a:down", &want);
    expect(d, "pad0:neutral", &rest);
}

#define FORCE(call)                             \
    do {                                        \
        HRESULT hr_ = (call);                   \
        if (hr_ != DI_OK)                       \
            fail(#call, (unsigned long)hr_);    \
    } while (0)

/* A constant force: the slow motor turns with it, the fast one a quarter as
   strong, in the controller's 256 steps. */
static void force(IDirectInputDevice8A *d)
{
    DWORD axes[2] = {DIJOFS_X, DIJOFS_Y};
    LONG direction[2] = {1, 0};
    DICONSTANTFORCE full = {DI_FFNOMINALMAX};
    DIEFFECT e = {sizeof e, DIEFF_CARTESIAN | DIEFF_OBJECTOFFSETS, INFINITE};
    IDirectInputEffect *effect = NULL;
    HWND owner = dp_window("padusb");
    e.dwGain = DI_FFNOMINALMAX;
    e.dwTriggerButton = DIEB_NOTRIGGER;
    e.cAxes = 2;
    e.rgdwAxes = axes;
    e.rglDirection = direction;
    e.cbTypeSpecificParams = sizeof full;
    e.lpvTypeSpecificParams = &full;
    IDirectInputDevice8_Unacquire(d);
    FORCE(IDirectInputDevice8_SetCooperativeLevel(d, owner, DISCL_EXCLUSIVE | DISCL_BACKGROUND));
    FORCE(IDirectInputDevice8_Acquire(d));
    FORCE(IDirectInputDevice8_CreateEffect(d, &GUID_ConstantForce, &e, &effect, NULL));
    if (effect) {
        FORCE(IDirectInputEffect_Start(effect, 1, 0));
        motors(d, 0xFFFF, 0x3F3F);
        FORCE(IDirectInputEffect_Stop(effect));
        motors(d, 0, 0);
        /* A device that is given up stands still. */
        FORCE(IDirectInputEffect_Start(effect, 1, 0));
        motors(d, 0xFFFF, 0x3F3F);
        FORCE(IDirectInputDevice8_Unacquire(d));
        FORCE(IDirectInputDevice8_Acquire(d));
        motors(d, 0, 0);
        IDirectInputEffect_Release(effect);
    }
    IDirectInputDevice8_Unacquire(d);
    FORCE(IDirectInputDevice8_SetCooperativeLevel(d, NULL, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND));
    FORCE(IDirectInputDevice8_Acquire(d));
    DestroyWindow(owner);
}

static volatile LONG over;

static DWORD WINAPI busy(void *p)
{
    (void)p;
    while (!over)
        ;
    return 0;
}

/* The button's release, and a report with another ID before anybody had a
   chance to run: threads of a higher priority keep every processor. */
static void both_at_once(void)
{
    SYSTEM_INFO si;
    HANDLE threads[64];
    char spec[160] = "pad0:a:up pad0:raw:02";
    ULONGLONG end;
    int n = 0;
    GetSystemInfo(&si);
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    for (; n < (int)si.dwNumberOfProcessors && n < COUNT(threads); n++) {
        threads[n] = CreateThread(NULL, 0, busy, NULL, CREATE_SUSPENDED, NULL);
        SetThreadPriority(threads[n], THREAD_PRIORITY_HIGHEST);
        ResumeThread(threads[n]);
    }
    raw_first = 0;
    /* (Not the same as the one before, which would be no news.) */
    memset(spec + strlen(spec), '1', 126);
    ask(spec);
    Sleep(300);
    over = 1;
    WaitForMultipleObjects(n, threads, TRUE, INFINITE);
    while (n--)
        CloseHandle(threads[n]);
    SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_NORMAL);
    for (end = GetTickCount64() + PATIENCE; (raw_first != 2 || !same(&raw_seen, &rest)) && GetTickCount64() < end; dp_pump())
        MsgWaitForMultipleObjects(0, NULL, FALSE, 10, QS_ALLINPUT);
    if (raw_first != 2 || !same(&raw_seen, &rest))
        fail("the button's release is lost before another report: buttons", raw_seen.buttons);
}

int main(void)
{
    WNDCLASSA c = {0};
    RAWINPUTDEVICE wanted[2] = {{1, 4, RIDEV_INPUTSINK, NULL}, {1, 5, RIDEV_INPUTSINK, NULL}};
    c.lpfnWndProc = procedure;
    c.lpszClassName = "PadUsb";
    RegisterClassA(&c);
    wanted[0].hwndTarget = wanted[1].hwndTarget = window = CreateWindowA("PadUsb", "", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
    model = models;
    if (!RegisterRawInputDevices(wanted, 2, sizeof wanted[0]))
        fail("RegisterRawInputDevices", GetLastError());
    for (; model < models + COUNT(models); model++) {
        char spec[40];
        SEEN s;
        HRESULT hr = DI_OK;
        snprintf(spec, sizeof spec, "pad0:plug:%s", model->name);
        ask(spec);
        IDirectInputDevice8A *d = direct_open();
        if (!d || !raw_open()) {
            fail("it did not come", d == NULL);
            break;
        }
        raw_seen = rest;
        play(d);
        if (!strcmp(model->name, "ds4") || !strcmp(model->name, "dualsense"))
            force(d);
        if (!strcmp(model->name, "ds4")) {
            if (!(d = other_report(d)))
                break;
            both_at_once();
        }
        ask("pad0:unplug");
        ULONGLONG end = GetTickCount64() + PATIENCE;
        while (SUCCEEDED(hr = direct_read(d, &s)) && GetTickCount64() < end)
            Sleep(5);
        if (hr != DIERR_INPUTLOST)
            fail("unplugged", (unsigned long)hr);
        IDirectInputDevice8_Release(d);
        printf("padusb: %s, %d failures so far\n", model->name, failures);
    }
    printf("padusb: done, %d models, %d failures\n", (int)(model - models), failures);
    return failures != 0;
}
