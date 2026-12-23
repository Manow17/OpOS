/* DirectInput's thread for the keyboard and mouse ends once nothing is
   acquired any more, also when it was the one that noticed: the keyboard of
   a window that is not in front any more is lost as a key is pressed. */
// opos only: takes the foreground and looks for OpOS's own hidden window
// libs: dinput8 user32
#include "helpers/dinp.h"

static int failures;

static void check(const char *what, int ok)
{
    if (!ok) {
        printf("wrong: %s\n", what);
        failures++;
    }
}

/* Whether DirectInput takes the keyboard's raw input for this program. */
static int listens(void)
{
    RAWINPUTDEVICE r[8];
    UINT n = 8;
    n = GetRegisteredRawInputDevices(r, &n, sizeof r[0]);
    for (UINT i = 0; n != (UINT)-1 && i < n; i++)
        if (r[i].usUsagePage == 1 && r[i].usUsage == 6)
            return 1;
    return 0;
}

/* Whether the thread is there: its window. */
static int runs(void)
{
    HWND h = NULL;
    while ((h = FindWindowExA(HWND_MESSAGE, h, "OpOSDirectInput", NULL)) != NULL) {
        DWORD pid = 0;
        GetWindowThreadProcessId(h, &pid);
        if (pid == GetCurrentProcessId())
            return 1;
    }
    return 0;
}

/* Waits up to 10 s until `what` gives 0. */
static int ends(int (*what)(void))
{
    for (int i = 0; i < 1000 && what(); i++) {
        dp_pump();
        Sleep(10);
    }
    return !what();
}

static void front(HWND w)
{
    ShowWindow(w, SW_SHOW);
    SetForegroundWindow(w);
    dp_pump();
    check("the foreground", GetForegroundWindow() == w);
}

int main(void)
{
    HWND a = dp_window("a"), b = dp_window("b");
    IDirectInput8A *di = NULL;
    IDirectInputDevice8A *d = NULL;
    check("DirectInput8Create", DirectInput8Create(GetModuleHandleA(NULL), DIRECTINPUT_VERSION, &IID_IDirectInput8A, (void **)&di, NULL) == DI_OK);
    check("CreateDevice", IDirectInput8_CreateDevice(di, &GUID_SysKeyboard, &d, NULL) == DI_OK);
    IDirectInputDevice8_SetDataFormat(d, &c_dfDIKeyboard);
    IDirectInputDevice8_SetCooperativeLevel(d, a, DISCL_FOREGROUND | DISCL_NONEXCLUSIVE);
    check("no thread yet", !runs());
    for (int lost = 0; lost < 2; lost++) {
        front(a);
        check("Acquire", IDirectInputDevice8_Acquire(d) == DI_OK);
        check("raw input", listens());
        check("a thread", runs());
        if (lost) {
            /* (With its scan code, by which DirectInput knows a key.) */
            INPUT in[2] = {{INPUT_KEYBOARD}, {INPUT_KEYBOARD}};
            front(b);
            in[0].ki.wVk = in[1].ki.wVk = 'A';
            in[0].ki.wScan = in[1].ki.wScan = 0x1E;
            in[1].ki.dwFlags = KEYEVENTF_KEYUP;
            check("SendInput", SendInput(2, in, sizeof in[0]) == 2);
        } else {
            IDirectInputDevice8_Unacquire(d);
        }
        check(lost ? "raw input is over after the loss" : "raw input is over", ends(listens));
        check(lost ? "the thread ends that noticed the loss" : "the thread ends", ends(runs));
    }
    IDirectInputDevice8_Release(d);
    IDirectInput8_Release(di);
    DestroyWindow(a);
    DestroyWindow(b);
    puts(failures ? "wrong" : "all right");
    return failures != 0;
}
