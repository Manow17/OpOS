/* A controller in raw input, and what the HidP_ functions make of it: it is
   attached, announced, listed and described; every button, direction and
   axis arrives as WM_INPUT and reads back through HidP; reports are written
   and read again; who gets input (sinks, the window in front, a whole page,
   an excluded usage); unplugged.

   The controller is this program's own (helpers/padplay.h). Every check that
   fails is printed, and the exit code is 0 only if none does. */
// opos only: Windows has no controller to inject
// libs: hid user32
#include "helpers/padplay.h"
#include "helpers/rawlate.h"
#include <hidsdi.h>
#include <stdio.h>
#include <wchar.h>

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))

static int failed;

#define CHECK(what)                                                           \
    do {                                                                      \
        if (!(what)) {                                                        \
            fprintf(stderr, "FAILED, line %d: %s (error %lu)\n", __LINE__, #what, GetLastError()); \
            failed++;                                                         \
        }                                                                     \
    } while (0)

/* -------------------------------------------------------- messages ---- */

/* A report as programs see it: a zero, then the pad's 12 bytes. */
#define REPORT 13

/* What the window got: how many, and the last one. */
static struct { int count; WPARAM code; HANDLE device; DWORD kind, size, reports; char report[REPORT]; } input;
static struct { int arrived, removed; HANDLE device; } change;

static void take_input(HRAWINPUT handle, WPARAM code)
{
    union { RAWINPUT raw; BYTE bytes[256]; } u;
    RAWINPUTHEADER header;
    UINT size = 0, room = sizeof u, head = sizeof header;
    CHECK(GetRawInputData(handle, RID_INPUT, NULL, &size, sizeof(RAWINPUTHEADER)) == 0);
    CHECK(GetRawInputData(handle, RID_INPUT, &u, &room, sizeof(RAWINPUTHEADER)) == size);
    CHECK(GetRawInputData(handle, RID_HEADER, &header, &head, sizeof(RAWINPUTHEADER)) == sizeof header);
    CHECK(memcmp(&header, &u.raw.header, sizeof header) == 0);
    CHECK(u.raw.header.dwSize == size);
    CHECK(u.raw.header.wParam == code);
    input.count++;
    input.code = code;
    input.device = u.raw.header.hDevice;
    input.kind = u.raw.header.dwType;
    input.size = u.raw.data.hid.dwSizeHid;
    input.reports = u.raw.data.hid.dwCount;
    memcpy(input.report, u.raw.data.hid.bRawData, REPORT);
}

static LRESULT CALLBACK procedure(HWND w, UINT message, WPARAM wp, LPARAM lp)
{
    if (message == WM_INPUT)
        take_input((HRAWINPUT)lp, wp);
    if (message == WM_INPUT_DEVICE_CHANGE) {
        change.arrived += wp == GIDC_ARRIVAL;
        change.removed += wp == GIDC_REMOVAL;
        change.device = (HANDLE)lp;
    }
    return DefWindowProcA(w, message, wp, lp);
}

/* Takes messages until `*count` is `wanted` or the time (ms) is up; whether
   it is. */
static int pump(const int *count, int wanted, DWORD time)
{
    ULONGLONG end = GetTickCount64() + time;
    MSG m;
    for (;;) {
        ULONGLONG now = GetTickCount64();
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
            DispatchMessageA(&m);
        if (*count == wanted || now >= end)
            return *count == wanted;
        MsgWaitForMultipleObjects(0, NULL, FALSE, (DWORD)(end - now), QS_ALLINPUT);
    }
}

#define SOON 10000
/* Long enough for a message that must not come. */
#define NEVER 300

static int enlist(USHORT usage, DWORD flags, HWND w)
{
    RAWINPUTDEVICE d;
    d.usUsagePage = 1;
    d.usUsage = usage;
    d.dwFlags = flags;
    d.hwndTarget = w;
    return RegisterRawInputDevices(&d, 1, sizeof d);
}

/* Moves the pad and waits for the WM_INPUT. */
static int play(UINT slot, const PADSTATE *state)
{
    int before = input.count;
    return pad_move(slot, state) && pump(&input.count, before + 1, SOON);
}

/* Moves the pad; whether nobody was told. `turn` makes each move another. */
static int silent(UINT slot)
{
    static BYTE turn;
    PADSTATE s;
    int before = input.count;
    memset(&s, 0, sizeof s);
    s.right_trigger = ++turn;
    return pad_move(slot, &s) && !pump(&input.count, before + 1, NEVER) && input.count == before;
}

/* The same for a move that arrives, with this wParam. */
static int heard(UINT slot, WPARAM code)
{
    static BYTE turn;
    PADSTATE s;
    memset(&s, 0, sizeof s);
    s.left_trigger = ++turn;
    return play(slot, &s) && input.code == code;
}

/* ------------------------------------------------------ the device ---- */

static int listed(HANDLE device)
{
    RAWINPUTDEVICELIST list[64];
    UINT n = COUNT(list);
    int found = 0, r = (int)GetRawInputDeviceList(list, &n, sizeof list[0]);
    for (int i = 0; i < r; i++)
        found += list[i].hDevice == device && list[i].dwType == RIM_TYPEHID;
    return found == 1;
}

static void describe(HANDLE device, UINT slot)
{
    static const WCHAR end[] = L"#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    WCHAR name[256], user[16];
    RID_DEVICE_INFO info;
    UINT size = 0, units;

    CHECK(listed(device));
    CHECK(GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, NULL, &size) == 0 && size > 0 && size < COUNT(name));
    units = size;
    CHECK(GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, name, &size) == units);
    CHECK(wcslen(name) + 1 == units);
    CHECK(wcsncmp(name, L"\\\\?\\HID#VID_", 12) == 0);
    CHECK(wcsstr(name, L"&PID_") != NULL);
    CHECK(units > (UINT)COUNT(end) && wcscmp(name + units - COUNT(end), end) == 0);
    /* The mark by which programs leave XInput's pads to XInput. */
    swprintf(user, COUNT(user), L"&IG_%02X", slot);
    CHECK((wcsstr(name, user) != NULL) == (slot < 4));

    memset(&info, 0, sizeof info);
    info.cbSize = size = sizeof info;
    CHECK(GetRawInputDeviceInfoW(device, RIDI_DEVICEINFO, &info, &size) == sizeof info);
    CHECK(info.cbSize == sizeof info && info.dwType == RIM_TYPEHID);
    CHECK(info.hid.usUsagePage == 1 && info.hid.usUsage == 5);
}

static PHIDP_PREPARSED_DATA preparsed(HANDLE device)
{
    static ULONGLONG block[1024];
    UINT size = 0, room = sizeof block;
    CHECK(GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA, NULL, &size) == 0 && size > 0 && size <= sizeof block);
    CHECK(GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA, block, &room) == size);
    return (PHIDP_PREPARSED_DATA)block;
}

static void capabilities(PHIDP_PREPARSED_DATA pp)
{
    HIDP_CAPS caps;
    HIDP_BUTTON_CAPS buttons[4];
    HIDP_VALUE_CAPS values[8];
    HIDP_LINK_COLLECTION_NODE nodes[4];
    USHORT n = COUNT(buttons);
    ULONG count = COUNT(nodes);
    unsigned axes = 0;

    CHECK(HidP_GetCaps(pp, &caps) == HIDP_STATUS_SUCCESS);
    CHECK(caps.UsagePage == 1 && caps.Usage == 5);
    CHECK(caps.InputReportByteLength == REPORT && caps.OutputReportByteLength == 0 && caps.FeatureReportByteLength == 0);
    CHECK(caps.NumberLinkCollectionNodes == 1);
    CHECK(caps.NumberInputButtonCaps == 1 && caps.NumberInputValueCaps == 6 && caps.NumberInputDataIndices == 16);
    CHECK(HidP_GetLinkCollectionNodes(nodes, &count, pp) == HIDP_STATUS_SUCCESS && count == 1);
    CHECK(nodes[0].LinkUsagePage == 1 && nodes[0].LinkUsage == 5 && nodes[0].CollectionType == 1);

    CHECK(HidP_GetButtonCaps(HidP_Input, buttons, &n, pp) == HIDP_STATUS_SUCCESS && n == 1);
    CHECK(buttons[0].UsagePage == 9 && buttons[0].IsRange && buttons[0].Range.UsageMin == 1 && buttons[0].Range.UsageMax == 10);
    CHECK(HidP_MaxUsageListLength(HidP_Input, 9, pp) == 10);
    CHECK(HidP_MaxDataListLength(HidP_Input, pp) == 16);

    n = COUNT(values);
    CHECK(HidP_GetValueCaps(HidP_Input, values, &n, pp) == HIDP_STATUS_SUCCESS && n == 6);
    for (int i = 0; i < n && i < COUNT(values); i++) {
        const HIDP_VALUE_CAPS *v = &values[i];
        CHECK(v->UsagePage == 1 && !v->IsRange && v->IsAbsolute && v->ReportCount == 1);
        if (v->NotRange.Usage == 0x39)
            CHECK(v->HasNull && v->LogicalMin == 1 && v->LogicalMax == 8 && v->PhysicalMin == 0 && v->PhysicalMax == 315);
        else
            CHECK(!v->HasNull && v->LogicalMin == 0 && v->LogicalMax == 65535 && v->BitSize == 16);
        axes |= 1u << (v->NotRange.Usage & 15);
    }
    /* X Y Z Rx Ry and the hat switch. */
    CHECK(axes == 0x21F);
}

/* --------------------------------------------------------- reports ---- */

static ULONG value(PHIDP_PREPARSED_DATA pp, USAGE usage)
{
    ULONG v = 0xDEAD;
    CHECK(HidP_GetUsageValue(HidP_Input, 1, 0, usage, &v, pp, input.report, REPORT) == HIDP_STATUS_SUCCESS);
    return v;
}

/* Whether the last report says what `s` does. */
static void compare(PHIDP_PREPARSED_DATA pp, const PADSTATE *s)
{
    /* A B X Y LB RB Back Start LS RS; the hat by up, down, left, right. */
    static const WORD bits[10] = {0x1000, 0x2000, 0x4000, 0x8000, 0x0100, 0x0200, 0x0020, 0x0010, 0x0040, 0x0080};
    static const BYTE hat[16] = {0, 1, 5, 0, 7, 8, 6, 7, 3, 2, 4, 3, 0, 1, 5, 0};
    USAGE usages[10];
    ULONG n = COUNT(usages);
    WORD pressed = 0;

    CHECK(input.kind == RIM_TYPEHID && input.size == REPORT && input.reports == 1 && input.report[0] == 0);
    CHECK(value(pp, 0x30) == (ULONG)(s->left_x + 32768));
    CHECK(value(pp, 0x31) == (ULONG)(32767 - s->left_y));
    CHECK(value(pp, 0x33) == (ULONG)(s->right_x + 32768));
    CHECK(value(pp, 0x34) == (ULONG)(32767 - s->right_y));
    CHECK(value(pp, 0x32) == (ULONG)(32768 + 128 * (s->left_trigger - s->right_trigger)));
    CHECK(value(pp, 0x39) == hat[s->buttons & 15]);
    CHECK(HidP_GetUsages(HidP_Input, 9, 0, usages, &n, pp, input.report, REPORT) == HIDP_STATUS_SUCCESS && n <= 10);
    for (ULONG i = 0; i < n && i < 10; i++)
        if (usages[i] >= 1 && usages[i] <= 10)
            pressed |= bits[usages[i] - 1];
    CHECK(pressed == (s->buttons & 0xF3F0));
}

static void reports(UINT slot, HANDLE device, PHIDP_PREPARSED_DATA pp)
{
    static const SHORT ends[] = {-32768, -1, 1, 256, 32767};
    PADSTATE s;
    LONG scaled = -1;

    memset(&s, 0, sizeof s);
    for (int bit = 0; bit < 16; bit++) {
        s.buttons = (WORD)(1 << bit);
        if (s.buttons & 0x0C00)
            continue; /* the guide button, and none */
        CHECK(play(slot, &s) && input.device == device);
        compare(pp, &s);
    }
    for (int hat = 15; hat > 0; hat--) {
        /* (With A or B, so that each differs from the one before.) */
        s.buttons = (WORD)(hat | (hat & 1 ? 0x1000 : 0x2000));
        CHECK(play(slot, &s));
        compare(pp, &s);
    }
    s.buttons = 0xF3F0;
    for (int i = 0; i < COUNT(ends); i++) {
        s.left_x = ends[i];
        s.left_y = ends[COUNT(ends) - 1 - i];
        s.right_x = (SHORT)(ends[i] / 2);
        s.right_y = (SHORT)(ends[i] / 3 + 5);
        s.left_trigger = (BYTE)(i * 63);
        s.right_trigger = (BYTE)(255 - i * 17);
        CHECK(play(slot, &s));
        compare(pp, &s);
    }

    memset(&s, 0, sizeof s);
    s.left_x = 100 - 32768;
    s.buttons = 8;
    CHECK(play(slot, &s));
    CHECK(HidP_GetScaledUsageValue(HidP_Input, 1, 0, 0x30, &scaled, pp, input.report, REPORT) == HIDP_STATUS_SUCCESS && scaled == 100);
    CHECK(HidP_GetScaledUsageValue(HidP_Input, 1, 0, 0x39, &scaled, pp, input.report, REPORT) == HIDP_STATUS_SUCCESS && scaled == 90);
    s.buttons = 0;
    CHECK(play(slot, &s));
    CHECK(HidP_GetScaledUsageValue(HidP_Input, 1, 0, 0x39, &scaled, pp, input.report, REPORT) == HIDP_STATUS_NULL);
}

/* Reports the program writes itself, and what the functions refuse. */
static void written(PHIDP_PREPARSED_DATA pp)
{
    static USAGE press[] = {10, 1, 7}, wrong[] = {2, 11};
    char report[REPORT];
    USAGE usages[10];
    HIDP_DATA data[16];
    ULONG n = COUNT(press), v, on = 0;

    memset(report, 0x55, sizeof report);
    CHECK(HidP_InitializeReportForID(HidP_Input, 0, pp, report, REPORT) == HIDP_STATUS_SUCCESS);
    CHECK(HidP_SetUsages(HidP_Input, 9, 0, press, &n, pp, report, REPORT) == HIDP_STATUS_SUCCESS);
    CHECK(HidP_SetUsageValue(HidP_Input, 1, 0, 0x34, 0xABCD, pp, report, REPORT) == HIDP_STATUS_SUCCESS);
    CHECK(HidP_GetUsageValue(HidP_Input, 1, 0, 0x34, &v, pp, report, REPORT) == HIDP_STATUS_SUCCESS && v == 0xABCD);
    CHECK(HidP_GetUsageValue(HidP_Input, 1, 0, 0x33, &v, pp, report, REPORT) == HIDP_STATUS_SUCCESS && v == 0);

    /* Three buttons and all six values. */
    n = COUNT(data);
    CHECK(HidP_GetData(HidP_Input, data, &n, pp, report, REPORT) == HIDP_STATUS_SUCCESS && n == 9);
    for (ULONG i = 0; i < n && i < 16; i++)
        on += data[i].RawValue == 0xABCD;
    CHECK(on == 1);
    n = 2;
    CHECK(HidP_GetData(HidP_Input, data, &n, pp, report, REPORT) == HIDP_STATUS_BUFFER_TOO_SMALL && n == 9);

    n = 1;
    CHECK(HidP_UnsetUsages(HidP_Input, 9, 0, press, &n, pp, report, REPORT) == HIDP_STATUS_SUCCESS);
    CHECK(HidP_UnsetUsages(HidP_Input, 9, 0, press, &n, pp, report, REPORT) == HIDP_STATUS_BUTTON_NOT_PRESSED);
    n = COUNT(usages);
    CHECK(HidP_GetUsages(HidP_Input, 9, 0, usages, &n, pp, report, REPORT) == HIDP_STATUS_SUCCESS && n == 2);
    CHECK(usages[0] == 1 && usages[1] == 7);
    n = 1;
    CHECK(HidP_GetUsages(HidP_Input, 9, 0, usages, &n, pp, report, REPORT) == HIDP_STATUS_BUFFER_TOO_SMALL && n == 2);

    n = COUNT(wrong);
    CHECK(HidP_SetUsages(HidP_Input, 9, 0, wrong, &n, pp, report, REPORT) == HIDP_STATUS_USAGE_NOT_FOUND && n == 1);
    CHECK(HidP_GetUsageValue(HidP_Input, 1, 0, 0x35, &v, pp, report, REPORT) == HIDP_STATUS_USAGE_NOT_FOUND);
    CHECK(HidP_GetUsageValue(HidP_Input, 1, 0, 0x30, &v, pp, report, REPORT - 1) == HIDP_STATUS_INVALID_REPORT_LENGTH);
    CHECK(HidP_GetUsageValue((HIDP_REPORT_TYPE)3, 1, 0, 0x30, &v, pp, report, REPORT) == HIDP_STATUS_INVALID_REPORT_TYPE);
    CHECK(HidP_GetUsageValue(HidP_Output, 1, 0, 0x30, &v, pp, report, 0) == HIDP_STATUS_REPORT_DOES_NOT_EXIST);
}

/* -------------------------------------------------- who gets input ---- */

static void registrations(UINT slot, HANDLE device, HWND w)
{
    int arrived = change.arrived;

    /* Not in front: only a sink is told. */
    CHECK(GetForegroundWindow() != w);
    CHECK(heard(slot, RIM_INPUTSINK));
    CHECK(enlist(5, 0, w) && silent(slot));
    CHECK(enlist(5, RIDEV_REMOVE, NULL) && silent(slot));
    CHECK(enlist(4, RIDEV_INPUTSINK, w) && silent(slot)); /* a joystick's usage */
    CHECK(enlist(4, RIDEV_REMOVE, NULL));

    /* A window that asks is told at once of what is there. */
    CHECK(change.arrived == arrived);
    change.device = NULL;
    CHECK(enlist(5, RIDEV_INPUTSINK | RIDEV_DEVNOTIFY, w) && pump(&change.arrived, arrived + 1, SOON) && change.device == device);

    ShowWindow(w, SW_SHOW);
    SetForegroundWindow(w);
    CHECK(GetForegroundWindow() == w);
    CHECK(heard(slot, RIM_INPUT));
    CHECK(enlist(5, 0, w) && heard(slot, RIM_INPUT));
    CHECK(enlist(5, 0, NULL) && heard(slot, RIM_INPUT));
    CHECK(enlist(5, RIDEV_REMOVE, NULL) && silent(slot));

    /* All of page 1, then without gamepads. */
    CHECK(enlist(0, RIDEV_PAGEONLY, w) && heard(slot, RIM_INPUT));
    CHECK(enlist(5, RIDEV_EXCLUDE, NULL) && silent(slot));
    CHECK(enlist(5, RIDEV_REMOVE, NULL) && heard(slot, RIM_INPUT));
    CHECK(enlist(0, RIDEV_REMOVE | RIDEV_PAGEONLY, NULL) && silent(slot));
}

int main(void)
{
    WNDCLASSA c;
    HWND w;
    HANDLE device;
    PHIDP_PREPARSED_DATA pp;
    UINT slot, size = 0;

    if (!raw_ready())
        return 0;
    memset(&c, 0, sizeof c);
    c.lpfnWndProc = procedure;
    c.hInstance = GetModuleHandleA(NULL);
    c.lpszClassName = "HidPad";
    RegisterClassA(&c);
    w = CreateWindowExA(0, "HidPad", "hidpad", WS_OVERLAPPEDWINDOW, 100, 100, 240, 160, NULL, NULL, c.hInstance, NULL);
    CHECK(w != NULL);
    CHECK(enlist(5, RIDEV_INPUTSINK | RIDEV_DEVNOTIFY, w));

    /* (Controllers that are there already have been announced by now.) */
    pump(&change.arrived, -1, NEVER);
    change.arrived = 0;
    slot = pad_open() ? pad_attach() : PAD_NONE;
    CHECK(slot != PAD_NONE);
    CHECK(slot == PAD_NONE || pump(&change.arrived, 1, SOON));
    if (failed)
        return 1;

    device = change.device;
    describe(device, slot);
    pp = preparsed(device);
    capabilities(pp);
    reports(slot, device, pp);
    written(pp);
    registrations(slot, device, w);

    CHECK(enlist(5, RIDEV_INPUTSINK | RIDEV_DEVNOTIFY, w));
    change.removed = 0;
    change.device = NULL;
    CHECK(pad_detach(slot) && pump(&change.removed, 1, SOON) && change.device == device);
    CHECK(!listed(device));
    SetLastError(0);
    CHECK(GetRawInputDeviceInfoW(device, RIDI_DEVICENAME, NULL, &size) == (UINT)-1 && GetLastError() == ERROR_INVALID_HANDLE);
    DestroyWindow(w);
    printf("%s\n", failed ? "failed" : "all is right");
    return failed != 0;
}
