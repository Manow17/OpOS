/* Raw input without any input: which registrations
   RegisterRawInputDevices takes (sizes, flags, usages, windows, several
   at once) and how GetRegisteredRawInputDevices reads them back, the
   arrivals RIDEV_DEVNOTIFY posts for the devices there are, the device
   list with names and information (nothing that names this machine's
   devices is printed), and what GetRawInputData, GetRawInputBuffer,
   DefRawInputProc and DefWindowProc answer when there is no input. The
   input itself is rawinput.c's. */
// libs: user32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define DEV sizeof(RAWINPUTDEVICE)
#define HEAD sizeof(RAWINPUTHEADER)
#define MAXD 64

static HWND w, w2, dead;

/* The last error of a call, or 0 when the call left it alone. */
static DWORD error(void)
{
    DWORD e = GetLastError();
    return e == 777 ? 0 : e;
}

/* Prints a call's result, its last error and the count it left in n. */
#define CALL(what, expr)                                          \
    do {                                                          \
        SetLastError(777);                                        \
        int r_ = (int)(expr);                                     \
        DWORD e_ = error();                                       \
        printf("%-26s %d, error %lu, n %u\n", what, r_, e_, n);   \
    } while (0)

static const char *window(HWND h)
{
    return h == NULL ? "none" : h == w ? "w" : h == w2 ? "w2" : h == dead ? "destroyed" : "?";
}

static void registered(void)
{
    RAWINPUTDEVICE d[MAXD];
    UINT n = MAXD;
    int r = (int)GetRegisteredRawInputDevices(d, &n, DEV);
    printf("   registered:");
    for (int i = 0; i < r; i++)
        printf(" %x/%x flags %lx %s;", d[i].usUsagePage, d[i].usUsage, d[i].dwFlags, window(d[i].hwndTarget));
    printf(" %d\n", r);
}

static void clear(void)
{
    RAWINPUTDEVICE d[MAXD];
    UINT n = MAXD;
    int r = (int)GetRegisteredRawInputDevices(d, &n, DEV);
    for (int i = 0; i < r; i++) {
        d[i].dwFlags = d[i].usUsage ? RIDEV_REMOVE : RIDEV_REMOVE | RIDEV_PAGEONLY;
        d[i].hwndTarget = NULL;
    }
    if (r > 0 && !RegisterRawInputDevices(d, r, DEV))
        printf("   clear failed: %lu\n", GetLastError());
}

static void reg(const char *what, const RAWINPUTDEVICE *d, UINT count, UINT size)
{
    SetLastError(777);
    BOOL r = RegisterRawInputDevices(d, count, size);
    DWORD e = error();
    printf("%-26s %d, error %lu\n", what, r, e);
}

static void one(const char *what, USHORT page, USHORT usage, DWORD flags, HWND h)
{
    RAWINPUTDEVICE d = {page, usage, flags, h};
    reg(what, &d, 1, DEV);
}

/* One registration without and with a window: the error, or the flags it
   reads back with ("-": nothing is registered). */
static void flags(USHORT page, USHORT usage, DWORD f)
{
    printf("%x/%x flags %lx:", page, usage, f);
    for (int i = 0; i < 2; i++) {
        RAWINPUTDEVICE d = {page, usage, f, i ? w : NULL}, back;
        SetLastError(777);
        BOOL r = RegisterRawInputDevices(&d, 1, DEV);
        DWORD e = error();
        printf(i ? "; window " : " no window ");
        UINT n = 1;
        if (!r)
            printf("error %lu", e);
        else if ((int)GetRegisteredRawInputDevices(&back, &n, DEV) == 1)
            printf("reads %lx", back.dwFlags);
        else
            printf("-");
        clear();
    }
    printf("\n");
}

static void registration(void)
{
    printf("== arguments\n");
    RAWINPUTDEVICE d = {1, 2, 0, NULL};
    reg("size 0", &d, 1, 0);
    reg("size 8", &d, 1, 8);
    reg("size 24", &d, 1, 24);
    reg("no devices", &d, 0, DEV);
    reg("NULL, no devices", NULL, 0, DEV);
    reg("NULL, 1 device", NULL, 1, DEV);
    registered();

    printf("== flags\n");
    static const USHORT usages[][2] = {{1, 2}, {1, 6}, {1, 5}, {0xC, 1}};
    static const DWORD more[] = {0x11,  0x21,  0x31,  0x101, 0x110, 0x130, 0x201,  0x210,  0x220,  0x230,  0x330,   0x410,     0x430,
                                 0x630, 0x700, 0x830, 0x1030, 0x1100, 0x2001, 0x2010, 0x2030, 0x2100, 0x3130, 0x3F30, 0x10000, 0x80000000};
    for (int u = 0; u < 4; u++) {
        flags(usages[u][0], usages[u][1], 0);
        for (int bit = 0; bit < 16; bit++)
            flags(usages[u][0], usages[u][1], 1u << bit);
        for (int i = 0; i < (int)(sizeof more / sizeof more[0]); i++)
            flags(usages[u][0], usages[u][1], more[i]);
    }

    printf("== whole pages\n");
    static const DWORD page[] = {0, 0x1, 0x10, 0x20, 0x21, 0x30, 0x120, 0x220, 0x420, 0x1020, 0x2020};
    for (int i = 0; i < (int)(sizeof page / sizeof page[0]); i++) {
        flags(1, 0, page[i]);
        flags(0xFF00, 0, page[i]);
        flags(0, 0, page[i]);
        flags(0, 2, page[i]);
    }

    printf("== windows\n");
    HWND child = CreateWindowA("RawReg", "c", WS_CHILD, 0, 0, 10, 10, w, NULL, NULL, NULL);
    HWND message = CreateWindowA("RawReg", "m", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
    dead = CreateWindowA("RawReg", "d", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    DestroyWindow(dead);
    one("a child window", 1, 2, 0, child);
    one("a message-only window", 1, 2, RIDEV_INPUTSINK, message);
    clear();
    one("not a window", 1, 2, 0, (HWND)(UINT_PTR)0x12345678);
    one("a destroyed window", 1, 2, 0, dead);
    one("the desktop window", 1, 2, 0, GetDesktopWindow());
    one("HWND_MESSAGE", 1, 2, 0, HWND_MESSAGE);
    one("remove, not a window", 1, 2, RIDEV_REMOVE, (HWND)(UINT_PTR)0x12345678);
    registered();
    DestroyWindow(child);
    DestroyWindow(message);

    printf("== several at once: all or none\n");
    RAWINPUTDEVICE s[3] = {{1, 2, 0, NULL}, {1, 6, RIDEV_INPUTSINK, NULL}, {1, 5, 0, NULL}};
    reg("a sink without a window", s, 3, DEV);
    registered();
    s[1].dwFlags = 0x40;
    reg("an unknown flag", s, 3, DEV);
    registered();
    s[1].dwFlags = 0;
    s[1].hwndTarget = (HWND)(UINT_PTR)0x12345678;
    reg("a bad window", s, 3, DEV);
    registered();
    s[1].hwndTarget = w;
    reg("all good", s, 3, DEV);
    registered();
    s[0].dwFlags = s[1].dwFlags = RIDEV_REMOVE;
    reg("remove, one with a window", s, 2, DEV);
    registered();
    s[1].hwndTarget = NULL;
    reg("remove two", s, 2, DEV);
    registered();
    reg("remove them again", s, 2, DEV);
    clear();

    printf("== the same usage again\n");
    RAWINPUTDEVICE t[2] = {{1, 2, 0, NULL}, {1, 2, RIDEV_INPUTSINK, w}};
    reg("twice in one call", t, 2, DEV);
    registered();
    one("again, plain", 1, 2, 0, NULL);
    registered();
    one("again, another window", 1, 2, RIDEV_INPUTSINK, w2);
    registered();
    t[0].dwFlags = 0;
    t[1].dwFlags = RIDEV_REMOVE;
    t[1].hwndTarget = NULL;
    reg("added and removed", t, 2, DEV);
    registered();
    one("a whole page", 1, 0, RIDEV_PAGEONLY, NULL);
    one("remove one usage of it", 1, 2, RIDEV_REMOVE, NULL);
    registered();
    clear();

    printf("== the target goes\n");
    HWND target = CreateWindowA("RawReg", "t", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    RAWINPUTDEVICE g[2] = {{1, 2, RIDEV_INPUTSINK, target}, {1, 6, 0, target}};
    reg("two for a window", g, 2, DEV);
    DestroyWindow(target);
    dead = target;
    registered();
    clear();
}

static void reading_back(void)
{
    printf("== GetRegisteredRawInputDevices\n");
    RAWINPUTDEVICE d[8] = {{1, 6, 0, NULL}, {0xC, 1, 0, NULL}, {1, 2, 0, NULL}, {0xFF00, 0, RIDEV_PAGEONLY, NULL},
                           {1, 5, 0, NULL}, {1, 0, RIDEV_PAGEONLY, NULL}, {1, 4, RIDEV_EXCLUDE, NULL}};
    RAWINPUTDEVICE b[16];
    UINT n = 0;
    reg("seven", d, 7, DEV);
    registered();
    CALL("count, n 0", GetRegisteredRawInputDevices(NULL, &n, DEV));
    n = 100;
    CALL("count, n 100", GetRegisteredRawInputDevices(NULL, &n, DEV));
    n = 0;
    CALL("buffer, n 0", GetRegisteredRawInputDevices(b, &n, DEV));
    n = 3;
    memset(b, 0xCC, sizeof b);
    CALL("buffer, n 3", GetRegisteredRawInputDevices(b, &n, DEV));
    printf("   the buffer is %s\n", b[0].usUsagePage == 0xCCCC ? "untouched" : "written");
    n = 7;
    CALL("buffer, n 7", GetRegisteredRawInputDevices(b, &n, DEV));
    n = 16;
    CALL("buffer, n 16", GetRegisteredRawInputDevices(b, &n, DEV));
    CALL("size 8", GetRegisteredRawInputDevices(b, &n, 8));
    CALL("count, size 0", GetRegisteredRawInputDevices(NULL, &n, 0));
    CALL("no n", GetRegisteredRawInputDevices(b, NULL, DEV));
    clear();
    n = 5;
    CALL("none: count", GetRegisteredRawInputDevices(NULL, &n, DEV));
    n = 5;
    CALL("none: buffer, n 5", GetRegisteredRawInputDevices(b, &n, DEV));
    n = 0;
    CALL("none: buffer, n 0", GetRegisteredRawInputDevices(b, &n, DEV));
}

static RAWINPUTDEVICELIST list[MAXD];
static int devices;

static void device_list(void)
{
    printf("== GetRawInputDeviceList\n");
    UINT n = 0;
    SetLastError(777);
    int r = (int)GetRawInputDeviceList(NULL, &n, sizeof list[0]);
    DWORD e = error();
    UINT all = n;
    printf("count: %d, error %lu, at least two %d\n", r, e, all >= 2);
    n = 1;
    SetLastError(777);
    r = (int)GetRawInputDeviceList(list, &n, sizeof list[0]);
    e = error();
    printf("room for one: %d, error %lu, n is the count %d, untouched %d\n", r, e, n == all, list[0].hDevice == NULL);
    n = 0;
    SetLastError(777);
    r = (int)GetRawInputDeviceList(list, &n, sizeof list[0]);
    e = error();
    printf("room for none: %d, error %lu, n is the count %d\n", r, e, n == all);
    n = MAXD;
    SetLastError(777);
    r = (int)GetRawInputDeviceList(list, &n, sizeof list[0]);
    e = error();
    printf("all: the count %d, error %lu, n %u\n", r == (int)all, e, n);
    devices = r;
    int mice = 0, keyboards = 0, handles = 1;
    for (int i = 0; i < devices; i++) {
        mice += list[i].dwType == RIM_TYPEMOUSE;
        keyboards += list[i].dwType == RIM_TYPEKEYBOARD;
        handles &= list[i].hDevice != NULL;
    }
    printf("a mouse %d, a keyboard %d, all with handles %d\n", mice > 0, keyboards > 0, handles);
    n = 5;
    CALL("size 8", GetRawInputDeviceList(list, &n, 8));
    CALL("count, size 0", GetRawInputDeviceList(NULL, &n, 0));
    CALL("no n", GetRawInputDeviceList(list, NULL, sizeof list[0]));
    CALL("no n, size 0", GetRawInputDeviceList(NULL, NULL, 0));
}

/* Whether a device is one that is plugged in. Windows lists a keyboard
   without keys, "Microsoft Keyboard RID", beside them at times. */
static BOOL plugged(HANDLE h)
{
    char name[512] = "";
    UINT n = sizeof name;
    GetRawInputDeviceInfoA(h, RIDI_DEVICENAME, name, &n);
    return strchr(name, '#') != NULL;
}

/* RIDI_DEVICENAME's rules, with sizes told by the name's length L with
   its NUL. */
static void device_name(HANDLE h)
{
    char a[512];
    WCHAR u[512];
    UINT n = 0, len;
    int r = (int)GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, NULL, &n);
    len = n;
    printf("name W: %d, more than 20 units %d\n", r, len > 20);
    r = (int)GetRawInputDeviceInfoA(h, RIDI_DEVICENAME, NULL, &n);
    printf("name A: %d, n is 2L %d\n", r, n == 2 * len);
    n = 512;
    r = (int)GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, u, &n);
    printf("name W read: L %d, n %u, ends at L %d\n", r == (int)len, n, wcslen(u) + 1 == len);
    n = 512;
    r = (int)GetRawInputDeviceInfoA(h, RIDI_DEVICENAME, a, &n);
    printf("name A read: L %d, n %u, ends at L %d\n", r == (int)len, n, strlen(a) + 1 == len);
    int same = 1, hashes = 0;
    for (UINT i = 0; i < len; i++) {
        same &= u[i] == (WCHAR)a[i];
        hashes += a[i] == '#';
    }
    char *guid = strrchr(a, '#');
    printf("the same %d, begins %.4s, %d parts, ends %s\n", same, a, hashes + 1, guid ? guid : "?");
    for (int d = -1; d <= 1; d++) {
        SetLastError(777);
        n = len + d;
        a[0] = 'x';
        r = (int)GetRawInputDeviceInfoA(h, RIDI_DEVICENAME, a, &n);
        DWORD e = error();
        printf("A, n L%+d: %s, error %lu, n %s, %s", d, r == (int)len ? "L" : r == -1 ? "-1" : "?", e, n == len + d ? "kept" : n == 2 * len ? "2L" : "?",
               a[0] == 'x' ? "untouched" : "written");
        SetLastError(777);
        n = len + d;
        u[0] = 'x';
        r = (int)GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, u, &n);
        e = error();
        printf("; W: %s, error %lu, n %s, %s\n", r == (int)len ? "L" : r == -1 ? "-1" : "?", e, n == len + d ? "kept" : n == len ? "L" : "?",
               u[0] == 'x' ? "untouched" : "written");
    }
}

static void device_info(HANDLE h)
{
    RID_DEVICE_INFO d;
    BYTE big[80] = {0};
    UINT n = 0;
    CALL("info, NULL", GetRawInputDeviceInfoA(h, RIDI_DEVICEINFO, NULL, &n));
    n = 100;
    CALL("info, NULL, n 100", GetRawInputDeviceInfoW(h, RIDI_DEVICEINFO, NULL, &n));
    static const UINT cb[] = {0, 24, 32, 40}, sizes[] = {0, 24, 31, 32, 33, 64};
    for (int i = 0; i < 4; i++) {
        memset(&d, 0, sizeof d);
        d.cbSize = cb[i];
        n = sizeof d;
        char what[32];
        sprintf(what, "info, cbSize %u", cb[i]);
        CALL(what, GetRawInputDeviceInfoA(h, RIDI_DEVICEINFO, &d, &n));
    }
    for (int i = 0; i < 6; i++) {
        n = sizes[i];
        char what[32];
        sprintf(what, "info, n %u", n);
        CALL(what, GetRawInputDeviceInfoW(h, RIDI_DEVICEINFO, big, &n));
    }
    if (d.dwType == RIM_TYPEMOUSE)
        printf("cbSize %lu, a mouse: an id %d, buttons at least 2 %d, the wheel's flag 0 or 1 %d\n", d.cbSize, d.mouse.dwId != 0,
               d.mouse.dwNumberOfButtons >= 2, d.mouse.fHasHorizontalWheel == 0 || d.mouse.fHasHorizontalWheel == 1);
    else if (d.dwType == RIM_TYPEKEYBOARD)
        printf("cbSize %lu, a keyboard: a type %d, mode %lu, function keys %lu, indicators %lu, keys at least 80 %d\n", d.cbSize,
               d.keyboard.dwType != 0, d.keyboard.dwKeyboardMode, d.keyboard.dwNumberOfFunctionKeys, d.keyboard.dwNumberOfIndicators,
               d.keyboard.dwNumberOfKeysTotal >= 80);
    n = 0;
    CALL("preparsed data, NULL", GetRawInputDeviceInfoA(h, RIDI_PREPARSEDDATA, NULL, &n));
    n = 80;
    CALL("preparsed data", GetRawInputDeviceInfoW(h, RIDI_PREPARSEDDATA, big, &n));
    n = 80;
    CALL("unknown command", GetRawInputDeviceInfoA(h, 0, big, &n));
    n = 0;
    CALL("unknown command, NULL", GetRawInputDeviceInfoW(h, 0x2000000A, NULL, &n));
    CALL("no n", GetRawInputDeviceInfoW(h, RIDI_DEVICENAME, NULL, NULL));
}

static void information(void)
{
    for (DWORD type = RIM_TYPEMOUSE; type <= RIM_TYPEKEYBOARD; type++) {
        printf("== GetRawInputDeviceInfo: a %s\n", type == RIM_TYPEMOUSE ? "mouse" : "keyboard");
        for (int i = 0; i < devices; i++) {
            if (list[i].dwType != type || !plugged(list[i].hDevice))
                continue;
            device_name(list[i].hDevice);
            device_info(list[i].hDevice);
            break;
        }
    }
    printf("== GetRawInputDeviceInfo: not a device\n");
    static const UINT_PTR bad[] = {0, 0x12345, (UINT_PTR)-1};
    static const UINT command[] = {RIDI_DEVICENAME, RIDI_DEVICEINFO, RIDI_PREPARSEDDATA, 0};
    BYTE b[32] = {0};
    for (int i = 0; i < 3; i++)
        for (int j = 0; j < 4; j++) {
            UINT n = 0;
            char what[32];
            sprintf(what, "%d, %x, NULL", i, command[j]);
            CALL(what, GetRawInputDeviceInfoA((HANDLE)bad[i], command[j], NULL, &n));
            n = sizeof b;
            sprintf(what, "%d, %x, a buffer", i, command[j]);
            CALL(what, GetRawInputDeviceInfoW((HANDLE)bad[i], command[j], b, &n));
        }
}

static void arrivals(const char *what, USHORT usage, HWND h)
{
    RAWINPUTDEVICE d = {1, usage, RIDEV_DEVNOTIFY, h};
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
        ;
    reg(what, &d, 1, DEV);
    DWORD type = usage == 2 ? RIM_TYPEMOUSE : RIM_TYPEKEYBOARD;
    int there = 0, came = 0, right = 1;
    for (int i = 0; i < devices; i++)
        there += list[i].dwType == type;
    printf("   raw input waits: %d\n", GetQueueStatus(QS_RAWINPUT) != 0);
    /* (A filter for this message alone finds nothing on Windows.) */
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
        if (m.message != WM_INPUT_DEVICE_CHANGE)
            continue;
        int known = 0;
        for (int i = 0; i < devices; i++)
            known |= list[i].dwType == type && list[i].hDevice == (HANDLE)m.lParam;
        right &= known && m.wParam == GIDC_ARRIVAL && m.hwnd == h;
        came++;
    }
    printf("   arrivals: %s, right %d\n", came == 0 ? "none" : came == there ? "one for each" : "?", right);
}

static void no_input(void)
{
    static const UINT_PTR bad[] = {0, 0x12345};
    BYTE b[256];
    UINT n;
    for (int i = 0; i < 2; i++) {
        printf("== GetRawInputData: not a handle (%d)\n", i);
        HRAWINPUT h = (HRAWINPUT)bad[i];
        n = 0;
        CALL("input, NULL", GetRawInputData(h, RID_INPUT, NULL, &n, HEAD));
        n = sizeof b;
        CALL("input", GetRawInputData(h, RID_INPUT, b, &n, HEAD));
        n = 0;
        CALL("input, n 0", GetRawInputData(h, RID_INPUT, b, &n, HEAD));
        n = sizeof b;
        CALL("header", GetRawInputData(h, RID_HEADER, b, &n, HEAD));
        CALL("header size 16", GetRawInputData(h, RID_INPUT, b, &n, 16));
        CALL("unknown command", GetRawInputData(h, 0, b, &n, HEAD));
        CALL("unknown, header size 0", GetRawInputData(h, 0, b, &n, 0));
        CALL("no n", GetRawInputData(h, RID_INPUT, b, NULL, HEAD));
    }
    printf("== GetRawInputBuffer: nothing waits\n");
    RAWINPUT *raw = (RAWINPUT *)b;
    n = 100;
    CALL("NULL", GetRawInputBuffer(NULL, &n, HEAD));
    n = sizeof b;
    CALL("a buffer", GetRawInputBuffer(raw, &n, HEAD));
    n = 8;
    CALL("a small buffer", GetRawInputBuffer(raw, &n, HEAD));
    n = sizeof b;
    CALL("header size 16", GetRawInputBuffer(raw, &n, 16));
    CALL("NULL, header size 0", GetRawInputBuffer(NULL, &n, 0));
    CALL("no n", GetRawInputBuffer(raw, NULL, HEAD));

    printf("== the default procedures\n");
    memset(b, 0, sizeof b);
    n = 0;
    CALL("DefRawInputProc", DefRawInputProc(&raw, 1, HEAD));
    CALL("nothing", DefRawInputProc(NULL, 0, HEAD));
    CALL("NULL, 1", DefRawInputProc(NULL, 1, HEAD));
    CALL("a count of -1", DefRawInputProc(&raw, -1, HEAD));
    CALL("header size 16", DefRawInputProc(&raw, 1, 16));
    CALL("nothing, header size 0", DefRawInputProc(NULL, 0, 0));
    CALL("WM_INPUT", DefWindowProcA(w, WM_INPUT, RIM_INPUT, 0x12345));
    CALL("WM_INPUT, a sink's", DefWindowProcW(w, WM_INPUT, RIM_INPUTSINK, 0x12345));
    CALL("WM_INPUT_DEVICE_CHANGE", DefWindowProcA(w, WM_INPUT_DEVICE_CHANGE, GIDC_ARRIVAL, 0x12345));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = DefWindowProcA;
    wc.lpszClassName = "RawReg";
    RegisterClassA(&wc);
    w = CreateWindowA("RawReg", "w", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    w2 = CreateWindowA("RawReg", "w2", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    registration();
    reading_back();
    device_list();
    information();
    printf("== RIDEV_DEVNOTIFY\n");
    arrivals("the mouse", 2, w);
    arrivals("the mouse again", 2, w);
    arrivals("the mouse, no window", 2, NULL);
    arrivals("the keyboard", 6, w2);
    clear();
    no_input();
    DestroyWindow(w);
    DestroyWindow(w2);
    return 0;
}
