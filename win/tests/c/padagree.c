/* One controller read in three ways at once: DirectInput, raw input with
   HidP_* and XInput. The program plays the controller itself, and each way
   must show exactly what it did: sticks, triggers, the hat's eight
   directions and every button, one after the other. */
// opos only: Windows has no controller to inject
// libs: dinput8 hid user32
#include "helpers/dinp.h"
#include "helpers/padplay.h"
#include "helpers/rawlate.h"
#include <hidsdi.h>
#include <stdlib.h>

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))

static int bad;
#define CHECK(ok, ...)                    \
    do {                                  \
        if (!(ok)) {                      \
            fprintf(stderr, __VA_ARGS__); \
            fputs("; ", stderr);          \
            bad++;                        \
        }                                 \
    } while (0)

/* What the controller shows as a HID gamepad. */
typedef struct {
    LONG x, y, z, rx, ry, pov;
    UINT buttons;
} SEEN;

/* XINPUT_GAMEPAD_* of the gamepad's buttons 1 to 10. */
static const WORD order[10] = {0x1000, 0x2000, 0x4000, 0x8000, 0x100, 0x200, 0x20, 0x10, 0x40, 0x80};

static SEEN expected(const PADSTATE *p)
{
    SEEN s = {p->left_x + 32768, 32767 - p->left_y, 32768 + 128 * (p->left_trigger - p->right_trigger), p->right_x + 32768, 32767 - p->right_y, -1, 0};
    int up = p->buttons & 1, down = p->buttons >> 1 & 1, left = p->buttons >> 2 & 1, right = p->buttons >> 3 & 1;
    int dx = right - left, dy = down - up;
    static const int pov[3][3] = {{31500, 0, 4500}, {27000, -1, 9000}, {22500, 18000, 13500}};
    s.pov = pov[dy + 1][dx + 1];
    for (int i = 0; i < 10; i++)
        s.buttons |= (UINT)((p->buttons & order[i]) != 0) << i;
    return s;
}

static void compare(const char *way, int step, const SEEN *is, const SEEN *want)
{
    CHECK(memcmp(is, want, sizeof *is) == 0, "%s, step %d: %ld %ld %ld %ld %ld pov %ld buttons %x instead of %ld %ld %ld %ld %ld pov %ld buttons %x", way, step,
          is->x, is->y, is->z, is->rx, is->ry, is->pov, is->buttons, want->x, want->y, want->z, want->rx, want->ry, want->pov, want->buttons);
}

/* ------------------------------------------------------ DirectInput -- */

static IDirectInputDevice8A *stick;

static BOOL CALLBACK first(LPCDIDEVICEINSTANCEA i, void *di)
{
    IDirectInput8_CreateDevice((IDirectInput8A *)di, &i->guidInstance, &stick, NULL);
    return DIENUM_STOP;
}

static int direct_open(void)
{
    IDirectInput8A *di = dp_a();
    if (di == NULL)
        return 0;
    IDirectInput8_EnumDevices(di, DI8DEVCLASS_GAMECTRL, first, di, DIEDFL_ATTACHEDONLY);
    IDirectInput8_Release(di);
    return stick && IDirectInputDevice8_SetDataFormat(stick, &c_dfDIJoystick) == DI_OK && IDirectInputDevice8_Acquire(stick) == DI_OK;
}

static void direct_read(int step, const SEEN *want)
{
    DIJOYSTATE j;
    SEEN s = {0};
    IDirectInputDevice8_Poll(stick);
    HRESULT hr = IDirectInputDevice8_GetDeviceState(stick, sizeof j, &j);
    if (FAILED(hr)) {
        CHECK(0, "GetDeviceState: %08lx", (unsigned long)hr);
        return;
    }
    s.x = j.lX, s.y = j.lY, s.z = j.lZ, s.rx = j.lRx, s.ry = j.lRy, s.pov = (LONG)j.rgdwPOV[0];
    for (int i = 0; i < 32; i++)
        s.buttons |= (UINT)(j.rgbButtons[i] >> 7) << i;
    compare("DirectInput", step, &s, want);
}

/* -------------------------------------------- raw input and HidP_* -- */

static HWND window;
static PHIDP_PREPARSED_DATA preparsed;
static SEEN raw_seen;
static int raw_count;

static LONG value(USAGE usage, char *report, ULONG len)
{
    ULONG v = 0;
    NTSTATUS s = HidP_GetUsageValue(HidP_Input, 1, 0, usage, &v, preparsed, report, len);
    CHECK(s == HIDP_STATUS_SUCCESS, "HidP_GetUsageValue(%x): %08lx", usage, (unsigned long)s);
    return (LONG)v;
}

static void raw_take(HRAWINPUT h)
{
    static union { RAWINPUT raw; BYTE bytes[1024]; } r;
    UINT size = sizeof r;
    USAGE pressed[32];
    ULONG n = 32;
    if (GetRawInputData(h, RID_INPUT, &r, &size, sizeof(RAWINPUTHEADER)) == (UINT)-1 || r.raw.header.dwType != RIM_TYPEHID)
        return;
    for (DWORD i = 0; i < r.raw.data.hid.dwCount; i++) {
        ULONG len = r.raw.data.hid.dwSizeHid, hat;
        char *report = (char *)r.raw.data.hid.bRawData + i * len;
        SEEN s = {value(0x30, report, len), value(0x31, report, len), value(0x32, report, len), value(0x33, report, len), value(0x34, report, len), -1, 0};
        hat = (ULONG)value(0x39, report, len);
        if (hat >= 1 && hat <= 8)
            s.pov = (LONG)(hat - 1) * 4500;
        n = 32;
        CHECK(HidP_GetUsages(HidP_Input, 9, 0, pressed, &n, preparsed, report, len) == HIDP_STATUS_SUCCESS, "HidP_GetUsages failed");
        while (n--)
            s.buttons |= 1u << (pressed[n] - 1);
        raw_seen = s;
        raw_count++;
    }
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
    WNDCLASSA c = {0};
    RAWINPUTDEVICE want = {1, 5, RIDEV_INPUTSINK, NULL};
    n = GetRawInputDeviceList(list, &n, sizeof list[0]);
    for (UINT i = 0; n != (UINT)-1 && i < n && !preparsed; i++) {
        if (list[i].dwType != RIM_TYPEHID)
            continue;
        GetRawInputDeviceInfoA(list[i].hDevice, RIDI_PREPARSEDDATA, NULL, &size);
        preparsed = (PHIDP_PREPARSED_DATA)malloc(size);
        CHECK(GetRawInputDeviceInfoA(list[i].hDevice, RIDI_PREPARSEDDATA, preparsed, &size) == size, "RIDI_PREPARSEDDATA failed");
    }
    if (!preparsed)
        return 0;
    c.lpfnWndProc = procedure;
    c.lpszClassName = "PadAgree";
    RegisterClassA(&c);
    want.hwndTarget = window = CreateWindowA("PadAgree", "", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
    CHECK(RegisterRawInputDevices(&want, 1, sizeof want), "RegisterRawInputDevices: %lu", GetLastError());
    return 1;
}

/* Takes WM_INPUT until it shows `want`, for 2 s at most. */
static void raw_read(int step, const SEEN *want)
{
    ULONGLONG end = GetTickCount64() + 2000;
    while (GetTickCount64() < end && memcmp(&raw_seen, want, sizeof *want) != 0) {
        MsgWaitForMultipleObjects(0, NULL, FALSE, 50, QS_ALLINPUT);
        dp_pump();
    }
    compare("raw input", step, &raw_seen, want);
}

/* ------------------------------------------------------------ XInput -- */

typedef struct {
    DWORD packet;
    WORD buttons;
    BYTE left_trigger, right_trigger;
    SHORT left_x, left_y, right_x, right_y;
} XSTATE;
typedef DWORD (WINAPI *GETSTATE)(DWORD, XSTATE *);
static GETSTATE x_state;
static DWORD x_user;

static int xinput_open(void)
{
    XSTATE s;
    HMODULE dll = LoadLibraryA("xinput1_4.dll");
    x_state = dll ? (GETSTATE)(void *)GetProcAddress(dll, "XInputGetState") : NULL;
    for (x_user = 0; x_state && x_user < 4; x_user++)
        if (x_state(x_user, &s) == ERROR_SUCCESS)
            return 1;
    return 0;
}

static void xinput_read(int step, const PADSTATE *p)
{
    XSTATE s;
    DWORD e = x_state(x_user, &s);
    CHECK(e == ERROR_SUCCESS, "XInputGetState: %lu", e);
    CHECK(s.buttons == p->buttons && s.left_trigger == p->left_trigger && s.right_trigger == p->right_trigger && s.left_x == p->left_x && s.left_y == p->left_y &&
              s.right_x == p->right_x && s.right_y == p->right_y,
          "XInput, step %d: buttons %x", step, s.buttons);
}

/* ------------------------------------------------------------- moves -- */

static int moves(PADSTATE *p)
{
    static const SHORT sticks[][4] = {{0, 0, 0, 0}, {-32768, 32767, 1, -1}, {32767, -32768, -12345, 23456}, {1, -1, -32768, -32768}, {0, 0, 32767, 32767}};
    static const BYTE triggers[][2] = {{0, 0}, {255, 0}, {0, 255}, {255, 255}, {30, 1}};
    static const WORD hats[] = {1, 9, 8, 10, 2, 6, 4, 5, 3, 12};
    int n = 0;
    for (int i = 0; i < COUNT(sticks); i++, n++) {
        p[n].left_x = sticks[i][0], p[n].left_y = sticks[i][1], p[n].right_x = sticks[i][2], p[n].right_y = sticks[i][3];
        p[n].left_trigger = triggers[i][0], p[n].right_trigger = triggers[i][1];
        p[n].buttons = (WORD)(i & 1 ? 0x1000 : 0);
    }
    for (int i = 0; i < COUNT(hats); i++)
        p[n++].buttons = hats[i];
    for (int i = 0; i < COUNT(order); i++)
        p[n++].buttons = order[i];
    p[n++].buttons = 0xF3F0;
    return n;
}

int main(void)
{
    static PADSTATE list[40];
    int n = moves(list), raw, x;
    UINT slot = pad_open() ? pad_attach() : PAD_NONE;
    if (slot == PAD_NONE) {
        fputs("no controller could be attached", stderr);
        return 1;
    }
    CHECK(direct_open(), "DirectInput has no controller");
    raw_seen = expected(&list[0]); /* at rest: no report comes for it */
    raw = raw_ready();
    if (raw)
        CHECK(raw_open(), "raw input has no controller");
    x = xinput_open();
    /* (Until piece 11 is in; then this is a failure.) */
    if (!x)
        puts("OPOS-WAITS: XInput (Phase 7 piece 11)");
    for (int i = 0; i < n && bad < 5; i++) {
        SEEN want = expected(&list[i]);
        CHECK(pad_move(slot, &list[i]), "step %d: the controller does not move", i);
        if (stick)
            direct_read(i, &want);
        if (raw)
            raw_read(i, &want);
        if (x)
            xinput_read(i, &list[i]);
    }
    printf("%d moves, %d reports, %d wrong\n", n, raw_count, bad);
    if (stick) {
        DIJOYSTATE j;
        CHECK(pad_detach(slot), "the controller cannot be detached");
        HRESULT hr = IDirectInputDevice8_GetDeviceState(stick, sizeof j, &j);
        CHECK(hr == DIERR_INPUTLOST, "unplugged: %08lx", (unsigned long)hr);
        IDirectInputDevice8_Release(stick);
    }
    return bad != 0;
}
