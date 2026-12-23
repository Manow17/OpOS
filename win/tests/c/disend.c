/* DirectInput and real input, made with SendInput under insend.h's guards
   (keys A, S, D, Left and the right Ctrl, and moves of a few counts over the
   test's own window): the items of buffered data, their times and sequence numbers
   on two devices at once, keys held before Acquire, peeking and dropping,
   buffers that overflow, application data, the event; the mouse's relative
   axes in the state and in the buffer, and absolute ones; and that an
   exclusive keyboard keeps the keys from the window.

   Times are printed as whether they are GetTickCount's; sequence numbers
   as the step from the item before. Absolute axes start at a value that
   differs in each run: only what they gain is printed.

   DirectInput reads raw input. While OpOS has none, no item comes, and the
   program says so in one line. */
// libs: dinput8 user32
#include "helpers/dinp.h"
#include "helpers/insend.h"

static IDirectInput8A *di;
static DWORD sequence;

static IDirectInputDevice8A *ready(const GUID *g, const DIDATAFORMAT *f, DWORD level, DWORD buffer)
{
    IDirectInputDevice8A *d = dp_dev(di, g);
    IDirectInputDevice8_SetDataFormat(d, f);
    IDirectInputDevice8_SetCooperativeLevel(d, a, level);
    dp_buffer(d, buffer);
    IDirectInputDevice8_Acquire(d);
    return d;
}

/* Prints and takes what a device's buffer holds. */
static void items(const char *what, IDirectInputDevice8A *d)
{
    DIDEVICEOBJECTDATA o[32];
    DWORD n = 32, now = GetTickCount();
    HRESULT hr = IDirectInputDevice8_GetDeviceData(d, sizeof o[0], o, &n, 0);
    printf("%s: %08lx, %lu items\n", what, (unsigned long)hr, (unsigned long)n);
    for (DWORD i = 0; SUCCEEDED(hr) && i < n; i++) {
        printf("  offset %02lx data %ld, time %s, sequence", (unsigned long)o[i].dwOfs, (long)o[i].dwData, now - o[i].dwTimeStamp < 2000 ? "good" : "wrong");
        if (i == 0)
            printf(" -");
        else
            printf(" +%lu", (unsigned long)(o[i].dwSequence - o[i - 1].dwSequence));
        if (o[i].uAppData != (UINT_PTR)-1)
            printf(", application %llx", (unsigned long long)o[i].uAppData);
        puts("");
        sequence = o[i].dwSequence;
    }
}

/* One key by scan code, pressed and released. */
static void key(WORD scan, DWORD flags)
{
    DWORD f = KEYEVENTF_SCANCODE | flags;
    keys(1, &scan, &f);
    drain(40);
}

/* A relative move. Windows's cursor may go further than the counts, so
   the guards take the place it stops at, if that is near. */
static void move(int dx, int dy)
{
    mouse(MOUSEEVENTF_MOVE, dx, dy, 0);
    drain(40);
    POINT p;
    GetCursorPos(&p);
    if (abs(p.x - expect.x) <= 40 && abs(p.y - expect.y) <= 40)
        expect = p;
}

static void axes(const char *what, IDirectInputDevice8A *d, const DIMOUSESTATE2 *from)
{
    DIMOUSESTATE2 s;
    HRESULT hr = IDirectInputDevice8_GetDeviceState(d, sizeof s, &s);
    printf("%s: %08lx, %ld %ld %ld\n", what, (unsigned long)hr, (long)(s.lX - from->lX), (long)(s.lY - from->lY), (long)(s.lZ - from->lZ));
}

static void keyboard(void)
{
    puts("== the keyboard");
    HANDLE e = CreateEventA(NULL, FALSE, FALSE, NULL);
    IDirectInputDevice8A *d = ready(&GUID_SysKeyboard, &c_dfDIKeyboard, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND, 16);
    IDirectInputDevice8A *two = ready(&GUID_SysKeyboard, &c_dfDIKeyboard, DISCL_NONEXCLUSIVE | DISCL_FOREGROUND, 16);
    IDirectInputDevice8_Unacquire(d);
    IDirectInputDevice8_SetEventNotification(d, e);
    IDirectInputDevice8_Acquire(d);
    items("at first", d);
    key(0x1E, 0);
    printf("the event: %d\n", WaitForSingleObject(e, 0) == WAIT_OBJECT_0);
    items("A", d);
    DWORD first = sequence;
    items("A on the other device", two);
    printf("the same numbers: %d\n", first == sequence);
    key(0x4B, KEYEVENTF_EXTENDEDKEY);
    items("Left", d);
    WORD pair[2] = {0x1E, 0x1F};
    DWORD scan[2] = {KEYEVENTF_SCANCODE, KEYEVENTF_SCANCODE};
    keys(2, pair, scan);
    drain(40);
    items("A and S", d);

    puts("-- peeking and dropping");
    key(0x20, 0);
    DIDEVICEOBJECTDATA o[4] = {{0}};
    DWORD n = 1;
    HR("peek at one", IDirectInputDevice8_GetDeviceData(d, sizeof o[0], o, &n, DIGDD_PEEK));
    printf(" %lu, offset %02lx\n", (unsigned long)n, (unsigned long)o[0].dwOfs);
    n = INFINITE;
    HR("how many", IDirectInputDevice8_GetDeviceData(d, sizeof o[0], NULL, &n, DIGDD_PEEK));
    printf(" %lu\n", (unsigned long)n);
    n = 1;
    HR("drop one", IDirectInputDevice8_GetDeviceData(d, sizeof o[0], NULL, &n, 0));
    printf(" %lu\n", (unsigned long)n);
    items("left", d);

    puts("-- a key held");
    INPUT in = {0};
    in.type = INPUT_KEYBOARD;
    in.ki.wScan = 0x1E;
    in.ki.dwFlags = KEYEVENTF_SCANCODE;
    if (!stopped && GetForegroundWindow() == a) {
        BYTE s[256] = {0}, l[256] = {0};
        SendInput(1, &in, sizeof in);
        Sleep(30);
        IDirectInputDevice8A *late = ready(&GUID_SysKeyboard, &c_dfDIKeyboard, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND, 16);
        IDirectInputDevice8_GetDeviceState(d, sizeof s, s);
        IDirectInputDevice8_GetDeviceState(late, sizeof l, l);
        in.ki.dwFlags |= KEYEVENTF_KEYUP;
        SendInput(1, &in, sizeof in);
        drain(40);
        printf("held: %02x, on a device acquired since %02x\n", s[0x1E], l[0x1E]);
        IDirectInputDevice8_GetDeviceState(d, sizeof s, s);
        printf("released: %02x\n", s[0x1E]);
        items("the late device", late);
        IDirectInputDevice8_Release(late);
    }
    in.ki.wScan = 0x1D;
    in.ki.dwFlags = KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY;
    if (!stopped && GetForegroundWindow() == a) {
        BYTE l[256] = {0};
        SendInput(1, &in, sizeof in);
        Sleep(30);
        IDirectInputDevice8A *late = ready(&GUID_SysKeyboard, &c_dfDIKeyboard, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND, 16);
        IDirectInputDevice8_GetDeviceState(late, sizeof l, l);
        in.ki.dwFlags |= KEYEVENTF_KEYUP;
        SendInput(1, &in, sizeof in);
        drain(40);
        printf("the right Ctrl held: right %02x, left %02x\n", l[0x9D], l[0x1D]);
        IDirectInputDevice8_GetDeviceState(late, sizeof l, l);
        printf("released: right %02x, left %02x\n", l[0x9D], l[0x1D]);
        IDirectInputDevice8_Release(late);
    }
    items("the other", d);

    puts("-- buffers that overflow");
    for (DWORD size = 1; size <= 5; size++) {
        IDirectInputDevice8_Unacquire(d);
        dp_buffer(d, size);
        IDirectInputDevice8_Acquire(d);
        key(0x1E, 0);
        key(0x1F, 0);
        printf("size %lu, four changes\n", (unsigned long)size);
        items(" the first time", d);
        items(" the second", d);
    }
    IDirectInputDevice8_Unacquire(d);
    DIPROPPOINTER app = {{sizeof app, sizeof(DIPROPHEADER), 0x1E, DIPH_BYOFFSET}, 0x1234};
    IDirectInputDevice8_SetProperty(d, DIPROP_APPDATA, &app.diph);
    dp_buffer(d, 16);
    IDirectInputDevice8_Acquire(d);
    key(0x1E, 0);
    IDirectInputDevice8_Unacquire(d);
    IDirectInputDevice8_Acquire(d);
    items("application data, acquired again since", d);
    IDirectInputDevice8_Release(d);
    IDirectInputDevice8_Release(two);
    CloseHandle(e);
}

static int downs;

static LRESULT CALLBACK counting(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_KEYDOWN)
        downs++;
    return DefWindowProcA(h, m, w, l);
}

static void exclusive(void)
{
    puts("== who else gets the keys");
    LONG_PTR old = SetWindowLongPtrA(a, GWLP_WNDPROC, (LONG_PTR)counting);
    static const DWORD level[] = {DISCL_NONEXCLUSIVE | DISCL_FOREGROUND, DISCL_EXCLUSIVE | DISCL_FOREGROUND};
    for (int i = 0; i < 2; i++) {
        IDirectInputDevice8A *d = ready(&GUID_SysKeyboard, &c_dfDIKeyboard, level[i], 16);
        downs = 0;
        key(0x1E, 0);
        printf("level %lx: WM_KEYDOWN %d\n", (unsigned long)level[i], downs);
        items(" the device", d);
        IDirectInputDevice8_Release(d);
    }
    SetWindowLongPtrA(a, GWLP_WNDPROC, old);
}

static void moves(void)
{
    static const DIMOUSESTATE2 zero;
    puts("== the mouse");
    HANDLE e = CreateEventA(NULL, FALSE, FALSE, NULL);
    IDirectInputDevice8A *d = ready(&GUID_SysMouse, &c_dfDIMouse2, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND, 16);
    IDirectInputDevice8A *two = ready(&GUID_SysMouse, &c_dfDIMouse2, DISCL_NONEXCLUSIVE | DISCL_FOREGROUND, 16);
    IDirectInputDevice8_Unacquire(d);
    IDirectInputDevice8_SetEventNotification(d, e);
    IDirectInputDevice8_Acquire(d);
    axes("at first", d, &zero);
    items("at first", d);
    move(3, 5);
    printf("the event: %d\n", WaitForSingleObject(e, 0) == WAIT_OBJECT_0);
    axes("3 5", d, &zero);
    axes("read again", d, &zero);
    items("3 5", d);
    move(0, -4);
    move(7, 0);
    items("0 -4, 7 0", d);
    axes("0 -4, 7 0", d, &zero);
    axes("all on the other device", two, &zero);
    items("all on the other device", two);
    move(-2, -1);
    IDirectInputDevice8_Unacquire(d);
    move(-3, -2);
    IDirectInputDevice8_Acquire(d);
    axes("after Acquire", d, &zero);
    items("after Acquire", d);

    puts("-- absolute axes");
    IDirectInputDevice8_Unacquire(d);
    DIPROPDWORD mode = {{sizeof mode, sizeof(DIPROPHEADER), 0, DIPH_DEVICE}, DIPROPAXISMODE_ABS};
    HR("AXISMODE", IDirectInputDevice8_SetProperty(d, DIPROP_AXISMODE, &mode.diph));
    IDirectInputDevice8_Acquire(d);
    DIMOUSESTATE2 from = {0};
    IDirectInputDevice8_GetDeviceState(d, sizeof from, &from);
    move(4, 3);
    axes("4 3", d, &from);
    axes("read again", d, &from);
    move(-6, -2);
    axes("-6 -2", d, &from);
    DIDEVICEOBJECTDATA o[8];
    DWORD n = 8;
    HR("items", IDirectInputDevice8_GetDeviceData(d, sizeof o[0], o, &n, 0));
    for (DWORD i = 0; i < n && i < 8; i++)
        printf("  offset %02lx data %ld\n", (unsigned long)o[i].dwOfs, (long)(o[i].dwData - (o[i].dwOfs ? from.lY : from.lX)));
    IDirectInputDevice8_Unacquire(d);
    IDirectInputDevice8_Acquire(d);
    axes("after Acquire", d, &from);
    IDirectInputDevice8_Release(d);
    IDirectInputDevice8_Release(two);
    CloseHandle(e);
}

/* Whether DirectInput sees SendInput at all. OpOS is known by a function
   of its own in ntdll. */
static int arrives(void)
{
    IDirectInputDevice8A *d = ready(&GUID_SysKeyboard, &c_dfDIKeyboard, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND, 16);
    key(0x1E, 0);
    DWORD n = INFINITE;
    IDirectInputDevice8_GetDeviceData(d, sizeof(DIDEVICEOBJECTDATA), NULL, &n, 0);
    IDirectInputDevice8_Release(d);
    return n != 0 || GetProcAddress(GetModuleHandleA("ntdll.dll"), "OpLdrFindDllFile") == NULL;
}

int main(void)
{
    if (!setup())
        return 0;
    wl_on = 0;
    if (stopped) {
        finish();
        return 0;
    }
    di = dp_a();
    /* Two devices stay acquired throughout: when the last one is released,
       Windows ends its raw input a moment later, and a device acquired in
       between then gets nothing. */
    IDirectInputDevice8A *kept[2] = {ready(&GUID_SysKeyboard, &c_dfDIKeyboard, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND, 0),
                                     ready(&GUID_SysMouse, &c_dfDIMouse2, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND, 0)};
    if (arrives()) {
        keyboard();
        exclusive();
        moves();
    } else {
        puts("no input arrives");
    }
    IDirectInputDevice8_Release(kept[0]);
    IDirectInputDevice8_Release(kept[1]);
    IDirectInput8_Release(di);
    finish();
    return 0;
}
