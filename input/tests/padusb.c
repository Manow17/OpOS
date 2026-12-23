/* One USB controller read in three ways at once, from the report on the
   wire to XInput, to DirectInput and to raw input with HidP_*. The test
   harness plays it (harness.h), the models given as arguments: HID pads
   whose report descriptors differ (axes of 8, 10 and 16 bits, signed or
   not, hats that count from 0 or 1, buttons in five orders, reports with
   and without an ID) and Xbox pads, which are no HID devices and which
   DirectInput and raw input show as one all the same. Each axis, trigger,
   hat direction and button is moved alone, and every way must show it and
   nothing else; then the controller is unplugged with a button held, and
   plugged back.
   Runs in the controllers' step (`cargo xtask pads`), in OpOS only. */
// libs: dinput8 hid user32
#include "../../win/tests/c/helpers/dinp.h"
#include "harness.h"
#include <hidsdi.h>
#include <xinput.h>

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))

/* XInput's buttons, and a trigger that is pressed as a button too. */
enum {
    START = 0x10, BACK = 0x20, LS = 0x40, RS = 0x80, LB = 0x100, RB = 0x200, GUIDE = 0x400, A = 0x1000, B = 0x2000, X = 0x4000, Y = 0x8000,
    LT = 0x10000, RT = 0x20000
};
/* HID's axes from usage 0x30 (X) on, which DIJOYSTATE2 has in that order. */
enum { NO = -1, Z = 2, RX, RY, RZ, SLIDER, AXES };

static const struct model {
    const char *name;
    USAGE usage;             /* 4 joystick, 5 gamepad */
    int step, others;        /* of its left stick and its other axes, in 65535ths */
    int rx, ry, lt, rt;      /* which axes the right stick and the triggers are */
    int triggers;            /* in XInput: 0 none, 1 pressed or not, 2 every value */
    int order[16];           /* what presses button 1, 2...; NO: nothing */
} models[] = {
    {"hid", 5, 1, 1, Z, RZ, RX, RY, 2, {X, A, B, Y, LB, RB, LT, RT, BACK, START, LS, RS, GUIDE}},
    /* (Its triggers are the simulation page's Brake and Accelerator, for
       which DIJOYSTATE2 has no place beside Y and Rz.) */
    {"modern", 5, 1, 1, Z, RZ, NO, NO, 2, {A, B, NO, X, Y, NO, LB, RB, LT, RT, BACK, START, GUIDE, LS, RS}},
    {"stick", 4, 65, 257, RZ, NO, NO, SLIDER, 0, {A, B, X, Y, LB, RB, BACK, START, LS, RS}},
    {"old", 5, 257, 257, Z, RZ, NO, NO, 1, {Y, B, A, X, LB, RB, LT, RT, BACK, START, LS, RS}},
    {"ds4", 5, 257, 257, Z, RZ, RX, RY, 2, {X, A, B, Y, LB, RB, LT, RT, BACK, START, LS, RS, GUIDE}},
    {"dualsense", 5, 257, 257, Z, RZ, RX, RY, 2, {X, A, B, Y, LB, RB, LT, RT, BACK, START, LS, RS, GUIDE}},
    /* (Both triggers on one axis, as Windows shows these.) */
#define XBOX 5, 1, 1, RX, RY, Z, Z, 2, {A, B, X, Y, LB, RB, BACK, START, LS, RS}
    {"xbox360", XBOX},
    {"xbox360w", XBOX},
    {"xboxone", XBOX},
    {"xboxseries", XBOX},
};
static const struct model *model;

/* What a HID controller shows: axes from 0 to 65535, down and right
   growing, those it has not 0; the hat in hundredths of a degree. */
typedef struct {
    LONG axis[AXES], pov;
    UINT buttons;
} SEEN;

static int failures;

static void fail(const char *what, unsigned long code)
{
    if (++failures <= 20)
        printf("%s: %s (%08lx)\n", model->name, what, code);
}

/* ------------------------------------------------- what is expected -- */

static LONG hat_of(WORD buttons)
{
    static const LONG angles[16] = {-1, 0, 18000, -1, 27000, 31500, 22500, -1, 9000, 4500, 13500, -1, -1, -1, -1, -1};
    return angles[buttons & 15];
}

/* What DirectInput and raw input are to show of the controls `g`. */
static SEEN hid_view(const XINPUT_GAMEPAD *g)
{
    SEEN s = {{g->sThumbLX + 32768, 32767 - g->sThumbLY}, hat_of(g->wButtons), 0};
    int held = g->wButtons | (g->bLeftTrigger ? LT : 0) | (g->bRightTrigger ? RT : 0);
    if (model->rx != NO)
        s.axis[model->rx] = g->sThumbRX + 32768;
    if (model->ry != NO)
        s.axis[model->ry] = 32767 - g->sThumbRY;
    if (model->lt != NO)
        s.axis[model->lt] = g->bLeftTrigger * 257;
    if (model->rt != NO)
        s.axis[model->rt] = g->bRightTrigger * 257;
    if (model->lt == Z)
        s.axis[Z] = 32768 + 128 * (g->bLeftTrigger - g->bRightTrigger);
    for (int i = 0; i < COUNT(model->order) && model->order[i]; i++)
        if (model->order[i] != NO && held & model->order[i])
            s.buttons |= 1u << i;
    return s;
}

/* The same for XInput, which never tells of the guide button here. */
static XINPUT_GAMEPAD xinput_view(XINPUT_GAMEPAD g)
{
    g.wButtons &= ~GUIDE;
    if (model->ry == NO)
        g.sThumbRY = 0;
    if (model->triggers < 2) {
        g.bLeftTrigger = model->triggers && g.bLeftTrigger ? 255 : 0;
        g.bRightTrigger = model->triggers && g.bRightTrigger ? 255 : 0;
    }
    return g;
}

static int same(const SEEN *a, const SEEN *b)
{
    for (int i = 0; i < AXES; i++)
        if (labs(a->axis[i] - b->axis[i]) > (i < 2 ? model->step : model->others))
            return 0;
    return a->pov == b->pov && a->buttons == b->buttons;
}

static int same_pad(const XINPUT_GAMEPAD *a, const XINPUT_GAMEPAD *b)
{
    return a->wButtons == b->wButtons && a->bLeftTrigger == b->bLeftTrigger && a->bRightTrigger == b->bRightTrigger && abs(a->sThumbLX - b->sThumbLX) <= model->step &&
           abs(a->sThumbLY - b->sThumbLY) <= model->step && abs(a->sThumbRX - b->sThumbRX) <= model->others && abs(a->sThumbRY - b->sThumbRY) <= model->others;
}

/* ----------------------------------------------------------- XInput -- */

typedef DWORD (WINAPI *GET)(DWORD, XINPUT_STATE *);
static GET xinput_get;
static DWORD user;

static DWORD xinput_read(XINPUT_GAMEPAD *g)
{
    XINPUT_STATE s = {0};
    DWORD r = xinput_get(user, &s);
    *g = s.Gamepad;
    return r;
}

/* ------------------------------------------------------ DirectInput -- */

static BOOL CALLBACK first(LPCDIDEVICEINSTANCEA i, void *found)
{
    *(GUID *)found = i->guidInstance;
    return DIENUM_STOP;
}

/* The only controller there is, acquired; NULL if there is none. */
static IDirectInputDevice8A *direct_open(void)
{
    static const GUID none;
    IDirectInput8A *di = dp_a();
    IDirectInputDevice8A *d;
    GUID id = none;
    if (!di)
        return NULL;
    IDirectInput8_EnumDevices(di, DI8DEVCLASS_GAMECTRL, first, &id, DIEDFL_ATTACHEDONLY);
    d = IsEqualGUID(&id, &none) ? NULL : dp_dev(di, &id);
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
    const LONG axis[AXES] = {j.lX, j.lY, j.lZ, j.lRx, j.lRy, j.lRz, j.rglSlider[0]};
    memcpy(s->axis, axis, sizeof axis);
    s->pov = (LONG)j.rgdwPOV[0], s->buttons = 0;
    for (int i = 0; i < 32; i++)
        s->buttons |= (UINT)(j.rgbButtons[i] >> 7) << i;
    return hr;
}

/* -------------------------------------------- raw input and HidP_* -- */

static HWND window;
static HANDLE raw_device; /* NULL while it told of none */
static PHIDP_PREPARSED_DATA preparsed;
static SEEN raw_seen;
static BYTE raw_first; /* the last report's first byte: its ID, or 0 */

/* A value from 0 to 65535 of all it can be; 0 if there is none. */
static LONG scaled(USAGE usage, char *report, ULONG len)
{
    HIDP_VALUE_CAPS c;
    USHORT n = 1;
    ULONG v;
    if (HidP_GetSpecificValueCaps(HidP_Input, 1, 0, usage, &c, &n, preparsed) != HIDP_STATUS_SUCCESS || n != 1 || HidP_GetUsageValue(HidP_Input, 1, 0, usage, &v, preparsed, report, len) != HIDP_STATUS_SUCCESS)
        return 0;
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
    if (GetRawInputData(h, RID_INPUT, &r, &size, sizeof(RAWINPUTHEADER)) == (UINT)-1 || r.raw.header.dwType != RIM_TYPEHID || r.raw.header.hDevice != raw_device)
        return;
    char *report = (char *)r.raw.data.hid.bRawData;
    ULONG len = r.raw.data.hid.dwSizeHid;
    raw_first = (BYTE)report[0];
    NTSTATUS s = HidP_GetUsages(HidP_Input, 9, 0, pressed, &n, preparsed, report, len);
    if (s == HIDP_STATUS_INCOMPATIBLE_REPORT_ID)
        return; /* a report of another kind */
    if (s != HIDP_STATUS_SUCCESS)
        fail("HidP_GetUsages", (unsigned long)s);
    for (int i = 0; i < AXES; i++)
        raw_seen.axis[i] = scaled((USAGE)(0x30 + i), report, len);
    raw_seen.pov = hat(report, len);
    raw_seen.buttons = 0;
    while (s == HIDP_STATUS_SUCCESS && n--)
        raw_seen.buttons |= 1u << (pressed[n] - 1);
}

/* The controller raw input told of, now at rest. */
static void raw_open(void)
{
    RID_DEVICE_INFO info;
    UINT size = info.cbSize = sizeof info;
    if (GetRawInputDeviceInfoA(raw_device, RIDI_DEVICEINFO, &info, &size) != sizeof info || info.dwType != RIM_TYPEHID)
        fail("RIDI_DEVICEINFO", GetLastError());
    else if (info.hid.usUsagePage != 1 || info.hid.usUsage != model->usage)
        fail("RIDI_DEVICEINFO's usage", info.hid.usUsage);
    size = 0;
    GetRawInputDeviceInfoA(raw_device, RIDI_PREPARSEDDATA, NULL, &size);
    free(preparsed);
    preparsed = (PHIDP_PREPARSED_DATA)calloc(1, size + 1);
    if (!size || GetRawInputDeviceInfoA(raw_device, RIDI_PREPARSEDDATA, preparsed, &size) != size)
        fail("RIDI_PREPARSEDDATA", GetLastError());
    static const XINPUT_GAMEPAD rest;
    raw_seen = hid_view(&rest);
}

static LRESULT CALLBACK procedure(HWND w, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_INPUT)
        raw_take((HRAWINPUT)lp);
    if (m == WM_INPUT_DEVICE_CHANGE) {
        if (wp == GIDC_ARRIVAL)
            raw_device = (HANDLE)lp;
        else if ((HANDLE)lp == raw_device)
            raw_device = NULL;
    }
    return DefWindowProcA(w, m, wp, lp);
}

/* For plug_in: raw input has told of a controller. */
static int raw_has_it(void)
{
    dp_pump();
    return raw_device != NULL;
}

/* ------------------------------------------------------------- moves -- */

static void wrong(const char *way, const char *spec, const SEEN *is, const SEEN *want)
{
    char what[700];
    int n = snprintf(what, sizeof what, "%s after %s:", way, spec);
    for (int k = 0; k < 2; k++) {
        const SEEN *s = k ? want : is;
        for (int i = 0; i < AXES; i++)
            n += snprintf(what + n, sizeof what - n, " %ld", s->axis[i]);
        n += snprintf(what + n, sizeof what - n, " pov %ld buttons %x%s", s->pov, s->buttons, k ? "" : ", not");
    }
    fail(what, 0);
}

/* Moves the controls to `g` and waits until every way shows them. */
static void expect(IDirectInputDevice8A *d, const XINPUT_GAMEPAD *g)
{
    static const char *const names[16] = {"up", "down", "left", "right", "start", "back", "ls", "rs", "lb", "rb", "guide", "", "a", "b", "x", "y"};
    const struct { const char *name; int value; } axes[] = {{"lx", g->sThumbLX}, {"ly", g->sThumbLY}, {"rx", g->sThumbRX}, {"ry", g->sThumbRY}, {"lt", g->bLeftTrigger}, {"rt", g->bRightTrigger}};
    char spec[450];
    int n = snprintf(spec, sizeof spec, "pad0:neutral");
    for (int i = 0; i < 16; i++)
        if (g->wButtons >> i & 1)
            n += snprintf(spec + n, sizeof spec - n, " pad0:%s:down", names[i]);
    for (int i = 0; i < COUNT(axes); i++)
        if (axes[i].value)
            n += snprintf(spec + n, sizeof spec - n, " pad0:%s:%d", axes[i].name, axes[i].value);
    ask(spec);

    const SEEN want = hid_view(g);
    const XINPUT_GAMEPAD xwant = xinput_view(*g);
    SEEN s = {{0}};
    XINPUT_GAMEPAD x;
    HRESULT hr;
    DWORD r;
    int direct, raw, xinput;
    ULONGLONG end = GetTickCount64() + (failures ? 1000 : PATIENCE);
    for (;;) {
        hr = direct_read(d, &s);
        r = xinput_read(&x);
        direct = SUCCEEDED(hr) && same(&s, &want);
        raw = same(&raw_seen, &want);
        xinput = r == ERROR_SUCCESS && same_pad(&x, &xwant);
        if ((direct && raw && xinput) || GetTickCount64() >= end)
            break;
        MsgWaitForMultipleObjects(0, NULL, FALSE, 1, QS_ALLINPUT);
        dp_pump();
    }
    if (FAILED(hr))
        fail("GetDeviceState", (unsigned long)hr);
    else if (!direct)
        wrong("DirectInput", spec, &s, &want);
    if (!raw)
        wrong("raw input", spec, &raw_seen, &want);
    if (!xinput) {
        char what[700];
        snprintf(what, sizeof what, "XInput after %s: %04x %u %u (%d,%d) (%d,%d)", spec, x.wButtons, x.bLeftTrigger, x.bRightTrigger, x.sThumbLX, x.sThumbLY, x.sThumbRX, x.sThumbRY);
        fail(what, r);
    }
}

static const XINPUT_GAMEPAD REST;

static void play(IDirectInputDevice8A *d)
{
    static const SHORT sticks[] = {32767, -32768, 12345, -1000};
    static const BYTE triggers[][2] = {{255, 0}, {0, 255}, {100, 0}, {0, 1}, {255, 30}};
    static const WORD hats[] = {1, 9, 8, 10, 2, 6, 4, 5};
    for (int i = 0; i < 4 * COUNT(sticks); i++) {
        XINPUT_GAMEPAD g = {0};
        SHORT *const axes[] = {&g.sThumbLX, &g.sThumbLY, &g.sThumbRX, &g.sThumbRY};
        *axes[i / COUNT(sticks)] = sticks[i % COUNT(sticks)];
        expect(d, &g);
    }
    for (int i = 0; i < COUNT(triggers); i++) {
        XINPUT_GAMEPAD g = {0, triggers[i][0], triggers[i][1]};
        expect(d, &g);
    }
    for (int i = 0; i < COUNT(hats); i++) {
        XINPUT_GAMEPAD g = {hats[i]};
        expect(d, &g);
    }
    XINPUT_GAMEPAD all = {9, 255, 7, -20000, 10000, 30000, -5000};
    for (int i = 0; i < COUNT(model->order) && model->order[i]; i++) {
        XINPUT_GAMEPAD g = {0};
        if (model->order[i] == NO || model->order[i] > 0xFFFF)
            continue;
        g.wButtons = (WORD)model->order[i];
        all.wButtons |= g.wButtons;
        expect(d, &g);
    }
    expect(d, &all);
    expect(d, &REST);
}

/* A report with another ID after a button's: who comes only then still
   finds the button pressed. */
static IDirectInputDevice8A *other_report(IDirectInputDevice8A *d)
{
    const XINPUT_GAMEPAD a = {A};
    const SEEN want = hid_view(&a);
    SEEN s = {{0}};
    char spec[160] = "pad0:raw:02";
    ULONGLONG end = GetTickCount64() + PATIENCE;
    expect(d, &a);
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
    const SEEN rest = hid_view(&REST);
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

/* Pulled out with A held: every way says that it is gone. */
static void unplug(IDirectInputDevice8A *d)
{
    SEEN s;
    XINPUT_GAMEPAD x;
    HRESULT hr;
    DWORD r;
    ULONGLONG end = GetTickCount64() + PATIENCE;
    ask("pad0:a:down pad0:unplug");
    while ((SUCCEEDED(hr = direct_read(d, &s)) | ((r = xinput_read(&x)) == ERROR_SUCCESS) | raw_has_it()) && GetTickCount64() < end)
        Sleep(5);
    if (hr != DIERR_INPUTLOST)
        fail("unplugged, DirectInput", (unsigned long)hr);
    if ((hr = IDirectInputDevice8_Acquire(d)) != DIERR_UNPLUGGED)
        fail("unplugged, Acquire", (unsigned long)hr);
    if (r != ERROR_DEVICE_NOT_CONNECTED)
        fail("unplugged, XInput", r);
    if (raw_device)
        fail("raw input does not tell that it went", 0);
}

/* The model through all of it; 0 if it does not even come. */
static int try_model(void)
{
    const XINPUT_GAMEPAD after = {B, 0, 0, -32768, 0, 0, 0};
    XINPUT_GAMEPAD x;
    HRESULT hr;
    IDirectInputDevice8A *d = NULL;
    if (plug_in(model->name, raw_has_it)) {
        raw_open();
        for (user = 0; user < XUSER_MAX_COUNT && xinput_read(&x) != ERROR_SUCCESS; user++)
            ;
        d = direct_open();
    }
    if (!d || user == XUSER_MAX_COUNT) {
        fail("it did not come", d == NULL);
        return 0;
    }
    play(d);
    if (!strcmp(model->name, "ds4")) {
        if (!(d = other_report(d)))
            return 0;
        both_at_once();
    }
    unplug(d);
    /* Back as the same XInput user and for the same DirectInput device,
       and A is not held any more. */
    if (!plug_in(model->name, raw_has_it)) {
        fail("it did not come back", 0);
        return 0;
    }
    raw_open();
    if (FAILED(hr = IDirectInputDevice8_Acquire(d)))
        fail("Acquire after it came back", (unsigned long)hr);
    expect(d, &REST);
    expect(d, &after);
    unplug(d);
    IDirectInputDevice8_Release(d);
    return 1;
}

int main(int argc, char **argv)
{
    WNDCLASSA c = {0};
    RAWINPUTDEVICE wanted[2] = {{1, 4, RIDEV_INPUTSINK | RIDEV_DEVNOTIFY, NULL}, {1, 5, RIDEV_INPUTSINK | RIDEV_DEVNOTIFY, NULL}};
    HMODULE dll = LoadLibraryA("xinput1_4.dll");
    int done = 0;
    c.lpfnWndProc = procedure;
    c.lpszClassName = "PadUsb";
    RegisterClassA(&c);
    wanted[0].hwndTarget = wanted[1].hwndTarget = window = CreateWindowA("PadUsb", "", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
    model = models;
    xinput_get = dll ? (GET)(void *)GetProcAddress(dll, "XInputGetState") : NULL;
    if (!xinput_get || !RegisterRawInputDevices(wanted, 2, sizeof wanted[0])) {
        fail("xinput1_4.dll or RegisterRawInputDevices", GetLastError());
        return 1;
    }
    for (int i = 1; i < argc; i++) {
        for (model = models; model < models + COUNT(models) && strcmp(model->name, argv[i]); model++)
            ;
        if (model == models + COUNT(models)) {
            printf("no model %s\n", argv[i]);
            return 1;
        }
        if (!try_model())
            break;
        done++;
        printf("padusb: %s, %d failures so far\n", model->name, failures);
    }
    printf("padusb: done, %d models, %d failures\n", done, failures);
    return failures != 0 || done == 0;
}
