/* Shared by the DirectInput tests (di*.c): names for the GUIDs and object
   types that they print, small windows, and a step that prints what a call
   gives.

   Results are printed as the eight digits of the HRESULT. Nothing is
   printed that belongs to one PC: no handles, pointers or times, and no
   names or counts of its own devices. */
#define INITGUID
#define DIRECTINPUT_VERSION 0x0800
#include <windows.h>
#include <dinput.h>
#include <stdio.h>
#include <string.h>

/* Calls, then prints "what: HRESULT". */
#define HR(what, call)                                                        \
    do {                                                                      \
        HRESULT hr_ = (call);                                                 \
        printf("%s: %08lx\n", what, (unsigned long)hr_);                      \
    } while (0)

static const struct {
    const GUID *g;
    const char *name;
} dp_guids[] = {
    {&GUID_XAxis, "XAxis"},
    {&GUID_YAxis, "YAxis"},
    {&GUID_ZAxis, "ZAxis"},
    {&GUID_RxAxis, "RxAxis"},
    {&GUID_RyAxis, "RyAxis"},
    {&GUID_RzAxis, "RzAxis"},
    {&GUID_Slider, "Slider"},
    {&GUID_Button, "Button"},
    {&GUID_Key, "Key"},
    {&GUID_POV, "POV"},
    {&GUID_Unknown, "Unknown"},
    {&GUID_SysMouse, "SysMouse"},
    {&GUID_SysKeyboard, "SysKeyboard"},
    {&GUID_Joystick, "Joystick"},
    {&GUID_SysMouseEm, "SysMouseEm"},
    {&GUID_SysMouseEm2, "SysMouseEm2"},
    {&GUID_SysKeyboardEm, "SysKeyboardEm"},
    {&GUID_SysKeyboardEm2, "SysKeyboardEm2"},
};

/* The name of a GUID of dinput.h, "null" for zeros, else its text. */
static const char *dp_guid(const GUID *g)
{
    static char text[4][40];
    static int next;
    static const GUID zero;
    if (g == NULL)
        return "(no guid)";
    for (unsigned i = 0; i < sizeof dp_guids / sizeof dp_guids[0]; i++)
        if (IsEqualGUID(g, dp_guids[i].g))
            return dp_guids[i].name;
    if (IsEqualGUID(g, &zero))
        return "null";
    char *t = text[next++ & 3];
    sprintf(t, "%08lx-%04x-%04x-%02x%02x-%02x%02x%02x%02x%02x%02x", (unsigned long)g->Data1, g->Data2, g->Data3, g->Data4[0], g->Data4[1],
            g->Data4[2], g->Data4[3], g->Data4[4], g->Data4[5], g->Data4[6], g->Data4[7]);
    return t;
}

/* DirectInput's ANSI and UTF-16 interfaces for this program. */
static IDirectInput8A *dp_a(void)
{
    IDirectInput8A *di = NULL;
    HRESULT hr = DirectInput8Create(GetModuleHandleA(NULL), DIRECTINPUT_VERSION, &IID_IDirectInput8A, (void **)&di, NULL);
    if (FAILED(hr))
        printf("DirectInput8Create A: %08lx\n", (unsigned long)hr);
    return di;
}

static IDirectInput8W *dp_w(void)
{
    IDirectInput8W *di = NULL;
    HRESULT hr = DirectInput8Create(GetModuleHandleA(NULL), DIRECTINPUT_VERSION, &IID_IDirectInput8W, (void **)&di, NULL);
    if (FAILED(hr))
        printf("DirectInput8Create W: %08lx\n", (unsigned long)hr);
    return di;
}

static IDirectInputDevice8A *dp_dev(IDirectInput8A *di, const GUID *g)
{
    IDirectInputDevice8A *d = NULL;
    HRESULT hr = IDirectInput8_CreateDevice(di, g, &d, NULL);
    if (FAILED(hr))
        printf("CreateDevice %s: %08lx\n", dp_guid(g), (unsigned long)hr);
    return d;
}

/* A small window that is not shown. */
static HWND dp_window(const char *name)
{
    static int made;
    if (!made) {
        WNDCLASSA c = {0};
        c.lpfnWndProc = DefWindowProcA;
        c.hInstance = GetModuleHandleA(NULL);
        c.lpszClassName = "DiTest";
        RegisterClassA(&c);
        made = 1;
    }
    return CreateWindowExA(WS_EX_TOPMOST, "DiTest", name, WS_OVERLAPPEDWINDOW, 100, 100, 200, 120, NULL, NULL, NULL, NULL);
}

/* Takes and dispatches the messages waiting. */
static void dp_pump(void)
{
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
        DispatchMessageA(&m);
}

/* DIPROP_BUFFERSIZE. */
static HRESULT dp_buffer(IDirectInputDevice8A *d, DWORD n)
{
    DIPROPDWORD p = {{sizeof p, sizeof(DIPROPHEADER), 0, DIPH_DEVICE}, n};
    return IDirectInputDevice8_SetProperty(d, DIPROP_BUFFERSIZE, &p.diph);
}

/* Tells the harness that this run on Windows cannot be compared. */
static void dp_not_compared(const char *why)
{
    static int said;
    if (!said)
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: %s\n", why);
    said = 1;
}

/* When the mouse or keyboard was last used. What a test reads of a device
   at rest is only at rest if nobody used one meanwhile. */
static DWORD dp_input(void)
{
    LASTINPUTINFO li = {sizeof li};
    GetLastInputInfo(&li);
    return li.dwTime;
}

static void dp_check_rest(DWORD before)
{
    int held = 0;
    for (int vk = 1; vk < 255; vk++)
        held |= GetAsyncKeyState(vk) < 0;
    if (held || dp_input() != before)
        dp_not_compared("someone is using the mouse or keyboard");
}

/* What the tests expect of the PC, asked of DirectInput itself: a mouse
   with eight buttons, a 101-key keyboard with the US layout's names and
   no game controller. */
static BOOL CALLBACK dp_pad(LPCDIDEVICEINSTANCEA i, void *n)
{
    (void)i;
    ++*(int *)n;
    return DIENUM_CONTINUE;
}

static void dp_check_pc(IDirectInput8A *di)
{
    static const struct {
        int key;
        const char *name;
    } us[] = {{0x10, "Q"}, {0x2C, "Z"}, {0x27, ";"}, {0x0E, "Backspace"}, {0x56, "\\"}, {0xD3, "Delete"}};
    int pads = 0;
    IDirectInput8_EnumDevices(di, DI8DEVCLASS_GAMECTRL, dp_pad, &pads, DIEDFL_ATTACHEDONLY);
    if (pads)
        dp_not_compared("a game controller is attached");
    DIDEVCAPS c = {sizeof c};
    IDirectInputDevice8A *m = dp_dev(di, &GUID_SysMouse), *k = dp_dev(di, &GUID_SysKeyboard);
    if (m) {
        if (FAILED(IDirectInputDevice8_GetCapabilities(m, &c)) || c.dwButtons != 8 || c.dwAxes != 3)
            dp_not_compared("the mouse has fewer than eight buttons or no wheel");
        IDirectInputDevice8_Release(m);
    }
    if (k) {
        if (FAILED(IDirectInputDevice8_GetCapabilities(k, &c)) || c.dwDevType != 0x413 || c.dwButtons != 128)
            dp_not_compared("the keyboard is not a 101-key one");
        for (unsigned i = 0; i < sizeof us / sizeof us[0]; i++) {
            DIDEVICEOBJECTINSTANCEA o = {sizeof o};
            if (FAILED(IDirectInputDevice8_GetObjectInfo(k, &o, us[i].key << 8 | DIDFT_PSHBUTTON, DIPH_BYID)) || strcmp(o.tszName, us[i].name))
                dp_not_compared("the keyboard layout is not the US one");
        }
        IDirectInputDevice8_Release(k);
    }
}
