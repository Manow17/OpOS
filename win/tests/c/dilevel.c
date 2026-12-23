/* DirectInput's cooperative levels and Acquire: every combination of
   flags, the windows Windows takes; Acquire, Unacquire, Poll and
   GetDeviceState in every order, before a format, without a level, with
   wrong sizes; the window destroyed; the foreground levels with the window
   behind; and, with the test's window in front, exclusive devices side by
   side, the cursor an exclusive mouse takes to the window's middle, and
   what the calls answer from the moment another window comes to the front.

   The last part takes the foreground on Windows's desktop, for a moment
   and only when nobody has used the mouse or keyboard for 3 s; otherwise
   the run is not compared. */
// libs: dinput8 user32
#include "helpers/dinp.h"

#define COUNT(a) (int)(sizeof(a) / sizeof(a[0]))

static IDirectInput8A *di;
static HWND a, b;

static const struct {
    const GUID *guid;
    const DIDATAFORMAT *format;
    DWORD size;
} kinds[] = {{&GUID_SysMouse, &c_dfDIMouse2, sizeof(DIMOUSESTATE2)}, {&GUID_SysKeyboard, &c_dfDIKeyboard, 256}};

static BYTE state[512];

/* What each of the reading calls gives. */
static void read_all(const char *what, IDirectInputDevice8A *d, DWORD size)
{
    DIDEVICEOBJECTDATA data[4];
    DWORD n = 4;
    HRESULT s = IDirectInputDevice8_GetDeviceState(d, size, state);
    HRESULT p = IDirectInputDevice8_Poll(d);
    HRESULT g = IDirectInputDevice8_GetDeviceData(d, sizeof data[0], data, &n, 0);
    HRESULT again = IDirectInputDevice8_GetDeviceState(d, size, state);
    printf("  %s: state %08lx poll %08lx data %08lx state %08lx\n", what, (unsigned long)s, (unsigned long)p, (unsigned long)g, (unsigned long)again);
}

static void levels(IDirectInputDevice8A *d)
{
    HWND child = CreateWindowA("DiTest", "c", WS_CHILD, 0, 0, 10, 10, a, NULL, NULL, NULL);
    HWND gone = dp_window("gone");
    HWND message = CreateWindowA("DiTest", "m", 0, 0, 0, 10, 10, HWND_MESSAGE, NULL, NULL, NULL);
    static const DWORD some[] = {DISCL_EXCLUSIVE | DISCL_FOREGROUND, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND, DISCL_EXCLUSIVE | DISCL_BACKGROUND, 0};
    DestroyWindow(gone);
    for (DWORD f = 0; f < 0x40; f++) {
        HRESULT with = IDirectInputDevice8_SetCooperativeLevel(d, a, f);
        HRESULT without = IDirectInputDevice8_SetCooperativeLevel(d, NULL, f);
        if (with != E_INVALIDARG || without != E_INVALIDARG)
            printf("level %02lx: %08lx, without a window %08lx\n", (unsigned long)f, (unsigned long)with, (unsigned long)without);
    }
    for (int i = 0; i < COUNT(some); i++) {
        HRESULT c = IDirectInputDevice8_SetCooperativeLevel(d, child, some[i]);
        HRESULT g = IDirectInputDevice8_SetCooperativeLevel(d, gone, some[i]);
        HRESULT m = IDirectInputDevice8_SetCooperativeLevel(d, message, some[i]);
        HRESULT o = IDirectInputDevice8_SetCooperativeLevel(d, GetDesktopWindow(), some[i]);
        printf("level %02lx: a child %08lx, a destroyed window %08lx, a message window %08lx, the desktop %08lx\n", (unsigned long)some[i], (unsigned long)c,
               (unsigned long)g, (unsigned long)m, (unsigned long)o);
    }
    DestroyWindow(child);
    DestroyWindow(message);
}

static void order(IDirectInputDevice8A *d, int k)
{
    static const DWORD sizes[] = {0, 1, 16, 19, 20, 21, 255, 256, 257};
    DWORD size = kinds[k].size;
    puts("-- without a format");
    HR("Acquire", IDirectInputDevice8_Acquire(d));
    HR("Unacquire", IDirectInputDevice8_Unacquire(d));
    read_all("reading", d, size);
    HR("SetDataFormat", IDirectInputDevice8_SetDataFormat(d, kinds[k].format));
    read_all("not acquired", d, size);
    puts("-- without a level");
    DWORD before = dp_input();
    HR("Acquire", IDirectInputDevice8_Acquire(d));
    HR("Acquire again", IDirectInputDevice8_Acquire(d));
    read_all("acquired", d, size);
    HR("a level", IDirectInputDevice8_SetCooperativeLevel(d, a, DISCL_BACKGROUND | DISCL_NONEXCLUSIVE));
    int rest = 1;
    for (int i = 0; i < COUNT(sizes); i++) {
        memset(state, 0xCC, sizeof state);
        HRESULT hr = IDirectInputDevice8_GetDeviceState(d, sizes[i], state);
        printf("size %lu: %08lx, first byte %02x\n", (unsigned long)sizes[i], (unsigned long)hr, state[0]);
        for (DWORD n = 0; SUCCEEDED(hr) && n < sizes[i]; n++)
            rest &= state[n] == 0;
    }
    dp_check_rest(before);
    printf("nothing pressed or moved: %d\n", rest);
    HR("Unacquire", IDirectInputDevice8_Unacquire(d));
    HR("Unacquire again", IDirectInputDevice8_Unacquire(d));
    memset(state, 0xCC, sizeof state);
    HR("not acquired", IDirectInputDevice8_GetDeviceState(d, size, state));
    printf("untouched: %d\n", state[0] == 0xCC && state[size - 1] == 0xCC);
    HR("not acquired, wrong size", IDirectInputDevice8_GetDeviceState(d, 7, state));
}

static void windows(IDirectInputDevice8A *d, int k)
{
    DWORD size = kinds[k].size;
    puts("-- the window destroyed");
    HWND t = dp_window("t");
    HR("background", IDirectInputDevice8_SetCooperativeLevel(d, t, DISCL_BACKGROUND | DISCL_NONEXCLUSIVE));
    HR("Acquire", IDirectInputDevice8_Acquire(d));
    DestroyWindow(t);
    dp_pump();
    dp_buffer(d, 0);
    read_all("destroyed", d, size);
    HR("Acquire again", IDirectInputDevice8_Acquire(d));
    HR("Unacquire", IDirectInputDevice8_Unacquire(d));
    HR("Acquire", IDirectInputDevice8_Acquire(d));
    HR("Unacquire", IDirectInputDevice8_Unacquire(d));
    puts("-- foreground levels, the window not in front");
    for (DWORD l = 5; l <= 6; l++) {
        HR("level", IDirectInputDevice8_SetCooperativeLevel(d, a, l));
        HR("Acquire", IDirectInputDevice8_Acquire(d));
        read_all("behind", d, size);
        HR("Unacquire", IDirectInputDevice8_Unacquire(d));
    }
    t = dp_window("t");
    HR("foreground", IDirectInputDevice8_SetCooperativeLevel(d, t, DISCL_FOREGROUND | DISCL_NONEXCLUSIVE));
    DestroyWindow(t);
    HR("Acquire, the window destroyed", IDirectInputDevice8_Acquire(d));
}

static IDirectInputDevice8A *ready(int k, DWORD level)
{
    IDirectInputDevice8A *d = dp_dev(di, kinds[k].guid);
    IDirectInputDevice8_SetDataFormat(d, kinds[k].format);
    IDirectInputDevice8_SetCooperativeLevel(d, a, level);
    dp_buffer(d, 16);
    return d;
}

/* Brings a window to the front; the messages that brings are taken. */
static int front(HWND w)
{
    SetForegroundWindow(w);
    for (int i = 0; i < 10; i++) {
        dp_pump();
        Sleep(10);
    }
    if (GetForegroundWindow() == w)
        return 1;
    dp_not_compared("the test could not take the foreground");
    return 0;
}

/* Whether the cursor is at `p`, or gets there within 300 ms. */
static int cursor_gets(POINT p)
{
    POINT now;
    for (int i = 0; i < 30; i++) {
        GetCursorPos(&now);
        if (now.x == p.x && now.y == p.y)
            return 1;
        Sleep(10);
    }
    return 0;
}

static void in_front(int k)
{
    DWORD size = kinds[k].size;
    printf("== in front: %s\n", dp_guid(kinds[k].guid));
    if (!front(a))
        return;
    IDirectInputDevice8A *one = ready(k, DISCL_EXCLUSIVE | DISCL_FOREGROUND), *two = ready(k, DISCL_EXCLUSIVE | DISCL_FOREGROUND);
    IDirectInputDevice8A *plain = ready(k, DISCL_NONEXCLUSIVE | DISCL_FOREGROUND);
    POINT was, middle;
    RECT r;
    GetWindowRect(a, &r);
    GetCursorPos(&was);
    middle.x = (r.left + r.right) / 2;
    middle.y = (r.top + r.bottom) / 2;
    /* Messages are not taken before Unacquire: Windows can hang then. */
    HRESULT h1 = IDirectInputDevice8_Acquire(one);
    int there = k == 0 && cursor_gets(middle);
    HRESULT u1 = IDirectInputDevice8_Unacquire(one);
    int returned = cursor_gets(was);
    printf("exclusive: %08lx %08lx\n", (unsigned long)h1, (unsigned long)u1);
    if (k == 0)
        printf("the cursor in the window's middle: %d, back: %d\n", there, returned);
    h1 = IDirectInputDevice8_Acquire(one);
    HRESULT h2 = IDirectInputDevice8_Acquire(two);
    HRESULT h3 = IDirectInputDevice8_Acquire(plain);
    HRESULT u3 = IDirectInputDevice8_Unacquire(plain);
    HRESULT u2 = IDirectInputDevice8_Unacquire(two);
    u1 = IDirectInputDevice8_Unacquire(one);
    printf("Acquire: exclusive %08lx, another %08lx, beside them %08lx\n", (unsigned long)h1, (unsigned long)h2, (unsigned long)h3);
    printf("Unacquire: %08lx %08lx %08lx\n", (unsigned long)u1, (unsigned long)u2, (unsigned long)u3);
    /* Which of two exclusive devices puts the cursor back last is not
       certain. */
    if (!cursor_gets(was))
        SetCursorPos(was.x, was.y);
    IDirectInputDevice8_Release(one);
    IDirectInputDevice8_Release(two);

    IDirectInputDevice8A *other = ready(k, DISCL_NONEXCLUSIVE | DISCL_FOREGROUND);
    IDirectInputDevice8A *late = ready(k, DISCL_NONEXCLUSIVE | DISCL_FOREGROUND);
    IDirectInputDevice8A *back = ready(k, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND);
    HR("Acquire", IDirectInputDevice8_Acquire(plain));
    IDirectInputDevice8_Acquire(other);
    IDirectInputDevice8_Acquire(late);
    IDirectInputDevice8_Acquire(back);
    read_all("in front", plain, size);
    if (front(b)) {
        puts("-- another window in front");
        read_all("lost", plain, size);
        read_all("still", plain, size);
        read_all("a background level", back, size);
        HR("Acquire", IDirectInputDevice8_Acquire(plain));
        read_all("after that", plain, size);
        HR("Unacquire", IDirectInputDevice8_Unacquire(plain));
        HR("Unacquire of a lost one", IDirectInputDevice8_Unacquire(other));
        read_all("after that", other, size);
        if (front(a)) {
            puts("-- back in front");
            read_all("not acquired", plain, size);
            read_all("not asked while behind", late, size);
            HR("Acquire", IDirectInputDevice8_Acquire(late));
            read_all("acquired", late, size);
            HR("Unacquire", IDirectInputDevice8_Unacquire(late));
        }
    }
    IDirectInputDevice8_Release(plain);
    IDirectInputDevice8_Release(other);
    IDirectInputDevice8_Release(late);
    IDirectInputDevice8_Release(back);
}

/* Waits (4 s at most) until nobody has used the mouse or keyboard for 3 s. */
static int idle(void)
{
    for (int i = 0; i < 40; i++) {
        if (GetTickCount() - dp_input() >= 3000)
            return 1;
        Sleep(100);
    }
    dp_not_compared("someone is using the host's mouse or keyboard");
    return 0;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    di = dp_a();
    a = dp_window("a");
    b = dp_window("b");
    for (int k = 0; k < 2; k++) {
        printf("== %s\n", dp_guid(kinds[k].guid));
        IDirectInputDevice8A *d = dp_dev(di, kinds[k].guid);
        levels(d);
        IDirectInputDevice8_Release(d);
        d = dp_dev(di, kinds[k].guid);
        order(d, k);
        windows(d, k);
        printf("release: %lu\n", (unsigned long)IDirectInputDevice8_Release(d));
    }
    if (idle()) {
        DWORD before = dp_input();
        SetWindowPos(a, HWND_TOPMOST, 100, 100, 200, 120, SWP_SHOWWINDOW);
        SetWindowPos(b, HWND_TOPMOST, 320, 100, 200, 120, SWP_SHOWWINDOW);
        in_front(0);
        in_front(1);
        dp_check_rest(before);
    }
    DestroyWindow(a);
    DestroyWindow(b);
    IDirectInput8_Release(di);
    return 0;
}
