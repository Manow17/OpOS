/* The joystick functions with a controller, which this program plays
   itself through \Device\Pads (win/abi/src/pads.rs, INJECT): capabilities,
   every axis, the hat, the buttons, the threshold, and the messages of
   joySetCapture. It prints what is wrong, or "ok". */
// opos only: Windows cannot be given a controller
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

typedef struct { USHORT length, maximum; const WCHAR *buffer; } NAME;
typedef struct { ULONG length; HANDLE root; const NAME *name; ULONG attributes; void *security, *qos; } ATTRIBUTES;
typedef LONG (WINAPI *CREATE)(HANDLE *, ULONG, const ATTRIBUTES *, ULONG_PTR *, void *, ULONG, ULONG, ULONG, ULONG, void *, ULONG);
typedef LONG (WINAPI *CONTROL)(HANDLE, HANDLE, void *, void *, ULONG_PTR *, ULONG, const void *, ULONG, void *, ULONG);

#define CODE(f) ((0x8002u << 16) | ((f) << 2) | 3)
#define LIST CODE(1)
#define INJECT CODE(6)
#define ANY 0xFFFFFFFFu
enum { MOVE, ATTACH, DETACH };

typedef struct {
    ULONGLONG time;
    UINT reports, instance, packet;
    WORD buttons;
    BYTE left_trigger, right_trigger;
    SHORT left_x, left_y, right_x, right_y;
} PADSTATE;
typedef struct { UINT slot, what; PADSTATE state; } INJECTION;
typedef struct { UINT kind, instance; WORD ids[4]; UINT rest[4]; WCHAR name[64]; } PAD;
typedef struct { UINT serial, present; PAD pads[8]; } PADS;

static HANDLE device;
static CONTROL control;
static UINT slot;
static int wrong;

static void check(const char *what, long long got, long long want)
{
    if (got != want) {
        printf("%s: %lld, not %lld\n", what, got, want);
        wrong++;
    }
}

static LONG inject(UINT where, UINT what, const PADSTATE *state)
{
    INJECTION in;
    ULONG_PTR block[2];
    memset(&in, 0, sizeof in);
    in.slot = where;
    in.what = what;
    if (state)
        in.state = *state;
    return control(device, NULL, NULL, NULL, block, INJECT, &in, sizeof in, NULL, 0);
}

static UINT present(void)
{
    static PADS pads;
    ULONG_PTR block[2];
    LONG status = control(device, NULL, NULL, NULL, block, LIST, NULL, 0, &pads, sizeof pads);
    return status < 0 ? 0 : pads.present;
}

static JOYINFOEX look(DWORD more)
{
    JOYINFOEX info;
    memset(&info, 0xAA, sizeof info);
    info.dwSize = sizeof info;
    info.dwFlags = JOY_RETURNALL | more;
    check("joyGetPosEx", joyGetPosEx(slot, &info), JOYERR_NOERROR);
    return info;
}

/* The messages of a capture, taken for `ms` milliseconds. */
static MSG found[4];
static int counts[4];

static void gather(HWND window, DWORD ms)
{
    static const UINT kinds[4] = { MM_JOY1MOVE, MM_JOY1ZMOVE, MM_JOY1BUTTONDOWN, MM_JOY1BUTTONUP };
    DWORD start = GetTickCount();
    MSG m;
    int i;
    memset(counts, 0, sizeof counts);
    while (GetTickCount() - start < ms) {
        while (PeekMessageA(&m, window, 0, 0, PM_REMOVE))
            for (i = 0; i < 4; i++)
                if (m.message == kinds[i] + slot) {
                    found[i] = m;
                    counts[i]++;
                }
        Sleep(5);
    }
}

int main(void)
{
    static const WCHAR path[] = L"\\Device\\Pads";
    static const WORD bits[10] = { 0x1000, 0x2000, 0x4000, 0x8000, 0x0100, 0x0200, 0x0020, 0x0010, 0x0040, 0x0080 };
    static const struct { WORD pad; DWORD angle; } hats[] = {
        { 1, 0 }, { 1 | 8, 4500 }, { 8, 9000 }, { 2 | 8, 13500 }, { 2, 18000 }, { 2 | 4, 22500 },
        { 4, 27000 }, { 1 | 4, 31500 }, { 1 | 2, JOY_POVCENTERED }, { 0, JOY_POVCENTERED },
    };
    HMODULE ntdll = GetModuleHandleA("ntdll.dll");
    CREATE create = (CREATE)(void *)GetProcAddress(ntdll, "NtCreateFile");
    NAME name = { sizeof path - 2, sizeof path, path };
    ATTRIBUTES object = { sizeof object, NULL, &name, 0x40, NULL, NULL };
    ULONG_PTR block[2];
    PADSTATE state;
    JOYINFOEX ex;
    JOYINFO info;
    JOYCAPSA caps;
    HWND window;
    UINT before, threshold, i;
    char what[64];

    control = (CONTROL)(void *)GetProcAddress(ntdll, "NtDeviceIoControlFile");
    check("the controllers' device", create(&device, 0xC0100000u, &object, block, NULL, 0, 3, 1, 0, NULL, 0), 0);
    before = present();
    check("attaching a controller", inject(ANY, ATTACH, NULL), 0);
    for (slot = 0; slot < 8 && !((present() & ~before) >> slot & 1); slot++)
        ;
    if (wrong || slot == 8)
        return 1;

    memset(&caps, 0xAA, sizeof caps);
    check("joyGetDevCaps", joyGetDevCapsA(slot, &caps, sizeof caps), JOYERR_NOERROR);
    check("wNumButtons", caps.wNumButtons, 10);
    check("wNumAxes", caps.wNumAxes, 5);
    check("wXmin", caps.wXmin, 0);
    check("wXmax", caps.wXmax, 65535);
    check("wCaps", caps.wCaps, JOYCAPS_HASZ | JOYCAPS_HASR | JOYCAPS_HASU | JOYCAPS_HASPOV | JOYCAPS_POV4DIR);

    /* At rest, then every axis at its ends. */
    memset(&state, 0, sizeof state);
    inject(slot, MOVE, &state);
    ex = look(0);
    check("X at rest", ex.dwXpos, 32768);
    check("Y at rest", ex.dwYpos, 32767);
    check("Z at rest", ex.dwZpos, 32768);
    check("buttons at rest", ex.dwButtons, 0);
    state.left_x = 32767, state.left_y = 32767, state.right_x = -32768, state.right_y = -32768, state.left_trigger = 255;
    inject(slot, MOVE, &state);
    ex = look(0);
    check("X to the right", ex.dwXpos, 65535);
    check("Y up", ex.dwYpos, 0);
    check("U to the left", ex.dwUpos, 0);
    check("R down", ex.dwRpos, 65535);
    check("Z with the left trigger", ex.dwZpos, 65408);
    state.left_x = -32768, state.left_y = -32768, state.left_trigger = 0, state.right_trigger = 255;
    inject(slot, MOVE, &state);
    check("joyGetPos", joyGetPos(slot, &info), JOYERR_NOERROR);
    check("X to the left", info.wXpos, 0);
    check("Y down", info.wYpos, 65535);
    check("Z with the right trigger", info.wZpos, 128);
    memset(&state, 0, sizeof state);
    state.left_x = 1000;
    inject(slot, MOVE, &state);
    check("X in the dead zone", look(JOY_USEDEADZONE).dwXpos, look(JOY_USEDEADZONE).dwYpos);

    for (i = 0; i < 10; i++) {
        memset(&state, 0, sizeof state);
        state.buttons = bits[i];
        inject(slot, MOVE, &state);
        ex = look(0);
        sprintf(what, "button %u", i + 1);
        check(what, ex.dwButtons, 1 << i);
        check(what, ex.dwButtonNumber, i + 1);
    }
    for (i = 0; i < sizeof hats / sizeof *hats; i++) {
        state.buttons = hats[i].pad;
        inject(slot, MOVE, &state);
        sprintf(what, "the hat for 0x%X", hats[i].pad);
        check(what, look(0).dwPOV, hats[i].angle);
    }

    check("joySetThreshold", joySetThreshold(slot, 5000), JOYERR_NOERROR);
    check("joyGetThreshold", joyGetThreshold(slot, &threshold), JOYERR_NOERROR);
    check("the threshold", threshold, 5000);

    /* Joysticks 1 and 2 have messages. */
    if (slot < 2) {
        window = CreateWindowA("STATIC", "", 0, 0, 0, 10, 10, HWND_MESSAGE, NULL, NULL, NULL);
        memset(&state, 0, sizeof state);
        inject(slot, MOVE, &state);
        check("joySetCapture", joySetCapture(window, slot, 10, TRUE), JOYERR_NOERROR);
        check("a second joySetCapture", joySetCapture(window, slot, 10, TRUE), JOYERR_NOCANDO);
        gather(window, 100);
        check("moves at rest", counts[0], 0);
        state.left_x = 2000;
        inject(slot, MOVE, &state);
        gather(window, 100);
        check("moves below the threshold", counts[0], 0);
        state.left_x = 20000;
        state.buttons = 0x2000;
        inject(slot, MOVE, &state);
        gather(window, 200);
        check("moves beyond the threshold", counts[0], 1);
        check("the move's X", LOWORD(found[0].lParam), 52768);
        check("moves of Z", counts[1], 0);
        check("buttons down", counts[2], 1);
        check("the button that went down", found[2].wParam, JOY_BUTTON2 | JOY_BUTTON2CHG);
        state.buttons = 0;
        inject(slot, MOVE, &state);
        gather(window, 200);
        check("buttons up", counts[3], 1);
        check("the button that went up", found[3].wParam, JOY_BUTTON2CHG);
        check("joyReleaseCapture", joyReleaseCapture(slot), JOYERR_NOERROR);
        state.left_x = 0;
        inject(slot, MOVE, &state);
        gather(window, 100);
        check("moves after the release", counts[0], 0);
        DestroyWindow(window);
    }

    check("detaching the controller", inject(slot, DETACH, NULL), 0);
    check("joyGetPos without it", joyGetPos(slot, &info), JOYERR_PARMS);
    if (wrong == 0)
        printf("ok\n");
    return wrong != 0;
}
