/* Raw input of what a program sends itself with SendInput: every field of
   WM_INPUT's data for moves, buttons, wheels and keys, the window it goes
   to, its order against the ordinary messages of the same event and
   posted ones, which of those still merge, the queue status and message
   filters, how long a handle lives, GetRawInputBuffer, a clipped cursor,
   RIDEV_NOLEGACY (and TrackMouseEvent under it), RIDEV_NOHOTKEYS,
   RIDEV_CAPTUREMOUSE, and RIDEV_INPUTSINK while a window of another
   process (this program again, with an argument) is in front. What needs
   no input is rawreg.c's.

   The guards that keep the input off other programs' windows are in
   helpers/insend.h. One more here: input of a real device has a device
   handle, SendInput's has none, so the test sees it and stops. */
// libs: user32
#include "helpers/insend.h"

#define HEAD sizeof(RAWINPUTHEADER)
#define SETTLE 100 /* ms for what was sent to reach the queue */

/* Points are printed only where nothing depends on how the host turns a
   mouse's counts into pixels. */
static int points = 1;
/* What the last absolute move sent. */
static LONG sent_x, sent_y;

static const char *name(UINT m)
{
    switch (m) {
    case WM_INPUT: return "WM_INPUT";
    case WM_XBUTTONDOWN: return "WM_XBUTTONDOWN";
    case WM_XBUTTONUP: return "WM_XBUTTONUP";
    case WM_HOTKEY: return "WM_HOTKEY";
    case WM_USER: return "WM_USER";
    case WM_USER + 1: return "WM_USER+1";
    }
    const char *s = wl_msg(m);
    return s ? s : "?";
}

static void fields(const RAWINPUT *r)
{
    if (r->header.hDevice)
        stop("someone is using the host's mouse or keyboard");
    printf("size %lu wp %d ", r->header.dwSize, (int)r->header.wParam);
    if (r->header.dwType == RIM_TYPEMOUSE) {
        const RAWMOUSE *m = &r->data.mouse;
        printf("mouse flags %x buttons %x data %d raw %lx ", m->usFlags, m->usButtonFlags, (short)m->usButtonData, m->ulRawButtons);
        if (m->usFlags & MOUSE_MOVE_ABSOLUTE)
            printf("%s", m->lLastX == sent_x && m->lLastY == sent_y ? "as sent" : "not as sent");
        else
            printf("by %ld,%ld", m->lLastX, m->lLastY);
        printf(" extra %lx\n", m->ulExtraInformation);
    } else {
        const RAWKEYBOARD *k = &r->data.keyboard;
        printf("key %x scan %x flags %x reserved %x message %x extra %lx\n", k->VKey, k->MakeCode, k->Flags, k->Reserved, k->Message,
               k->ExtraInformation);
    }
}

/* Reads a WM_INPUT's data and prints it, or the error. */
static void contents(LPARAM handle)
{
    BYTE b[64];
    UINT n = sizeof b;
    SetLastError(0);
    int r = (int)GetRawInputData((HRAWINPUT)handle, RID_INPUT, b, &n, HEAD);
    DWORD e = GetLastError();
    if (r < 0)
        printf("error %lu\n", e);
    else
        fields((RAWINPUT *)b);
}

static void data(const char *what, LPARAM handle)
{
    printf("  %s: ", what);
    contents(handle);
}

static int is_mouse(UINT m)
{
    return m >= WM_MOUSEFIRST && m <= WM_MOUSELAST;
}

/* Prints an input or test message; a mouse move without motion (Windows
   makes them when a window changes under the cursor) is left out. */
static void show(const MSG *m)
{
    UINT k = m->message;
    if (k == WM_MOUSEMOVE) {
        int still = m->pt.x == last_move.x && m->pt.y == last_move.y;
        last_move = m->pt;
        if (still)
            return;
    }
    if (!is_mouse(k) && k != WM_MOUSELEAVE && k != WM_INPUT && k != WM_HOTKEY && !(k >= WM_KEYFIRST && k <= WM_KEYLAST) && k != WM_USER && k != WM_USER + 1)
        return;
    printf("  %s %s", name(k), wl(m->hwnd));
    if (points && (is_mouse(k) || k == WM_INPUT))
        printf(" at %ld,%ld", m->pt.x - co.x, m->pt.y - co.y);
    if (k == WM_INPUT) {
        printf(" wParam %d: ", (int)m->wParam);
        contents(m->lParam);
    } else if (is_mouse(k)) {
        printf(" wParam %x\n", (unsigned)m->wParam);
    } else {
        printf(" wParam %x lParam %x\n", (unsigned)m->wParam, (unsigned)m->lParam);
    }
}

/* Takes everything in the queue. */
static void take(int print)
{
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
        if (print)
            show(&m);
        else if (m.message == WM_MOUSEMOVE)
            last_move = m.pt;
        if (m.message == WM_INPUT)
            DefWindowProcA(m.hwnd, m.message, m.wParam, m.lParam);
        else if (!wl_is_input(m.message) && m.message < WM_USER)
            DispatchMessageA(&m);
    }
}

/* Lets what was sent arrive, then takes and prints it. */
static void step(const char *what)
{
    printf("-- %s\n", what);
    Sleep(SETTLE);
    take(1);
}

static void quiet(void)
{
    Sleep(SETTLE);
    take(0);
}

static void use(DWORD mouse_flags, HWND mouse_window, DWORD key_flags, HWND key_window)
{
    RAWINPUTDEVICE d[2] = {{1, 2, mouse_flags, mouse_window}, {1, 6, key_flags, key_window}};
    if (!RegisterRawInputDevices(d, 2, sizeof d[0]))
        printf("RegisterRawInputDevices failed: %lu\n", GetLastError());
}

static void absolute(int x, int y)
{
    sent_x = ((co.x + x) * 65536 + W - 1) / W;
    sent_y = ((co.y + y) * 65536 + H - 1) / H;
    move_to(co.x + x, co.y + y);
}

/* A move by counts: the host's settings say how far the cursor goes. */
static void relative(int dx, int dy, DWORD more, ULONG_PTR extra)
{
    if (!may_input())
        return;
    INPUT in = {0};
    in.type = INPUT_MOUSE;
    in.mi.dx = dx;
    in.mi.dy = dy;
    in.mi.dwFlags = MOUSEEVENTF_MOVE | more;
    in.mi.dwExtraInfo = extra;
    SendInput(1, &in, sizeof in);
    Sleep(SETTLE);
    POINT p;
    GetCursorPos(&p);
    if (abs(p.x - expect.x) > 100 || abs(p.y - expect.y) > 100)
        stop("the cursor moved (someone is using the mouse)");
    expect = p;
}

/* A button goes down and up in one call: a test that stops in between
   would leave it down on the host. */
static void click(DWORD down, DWORD up, int which)
{
    if (!may_input())
        return;
    INPUT in[2] = {0};
    in[0].type = in[1].type = INPUT_MOUSE;
    in[0].mi.dwFlags = down;
    in[1].mi.dwFlags = up;
    in[0].mi.mouseData = in[1].mi.mouseData = which;
    SendInput(2, in, sizeof in[0]);
}

static void press(WORD vk, WORD scan, DWORD flags, ULONG_PTR extra, int downs)
{
    if (stopped || (GetForegroundWindow() != a && GetForegroundWindow() != b)) {
        stop("the test lost the foreground (someone is using the desktop)");
        return;
    }
    INPUT in[5] = {0};
    for (int i = 0; i <= downs; i++) {
        in[i].type = INPUT_KEYBOARD;
        in[i].ki.wVk = vk;
        in[i].ki.wScan = scan;
        in[i].ki.dwFlags = flags | (i == downs ? KEYEVENTF_KEYUP : 0);
        in[i].ki.dwExtraInfo = extra;
    }
    SendInput(downs + 1, in, sizeof in[0]);
}

static void key(WORD vk)
{
    press(vk, 0, 0, 0, 1);
}

static void moves_and_buttons(void)
{
    printf("== the mouse\n");
    use(0, NULL, 0, NULL);
    absolute(210, 160);
    step("an absolute move");
    points = 0;
    relative(20, -10, 0, 0);
    step("a relative move");
    relative(-20, 10, MOUSEEVENTF_MOVE_NOCOALESCE, 0x12345678);
    step("not to merge, with extra information");
    relative(0, 0, 0, 0);
    step("by nothing");
    points = 1;
    absolute(200, 150);
    quiet();
    click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0);
    step("left");
    click(MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0);
    step("right");
    click(MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0);
    step("middle");
    click(MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON1);
    step("X1");
    click(MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON2);
    step("X2");
    click(MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_LEFTUP | MOUSEEVENTF_RIGHTUP, 0);
    step("left and right in one event");
    mouse(MOUSEEVENTF_WHEEL, 0, 0, 120);
    step("the wheel");
    mouse(MOUSEEVENTF_HWHEEL, 0, 0, -240);
    step("the other wheel");
}

static void the_keyboard(void)
{
    printf("== the keyboard\n");
    press('A', 0, 0, 0x99, 1);
    step("A, with extra information");
    press('A', 0x55, 0, 0, 1);
    step("A with a scan code of its own");
    press(0, 0x1E, KEYEVENTF_SCANCODE, 0, 1);
    step("scan code 1e");
    press(VK_RIGHT, 0, KEYEVENTF_EXTENDEDKEY, 0, 1);
    step("right, extended");
    press(0, 0x4D, KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY, 0, 1);
    step("scan code 4d, extended");
    key(VK_RSHIFT);
    step("right shift");
    press(VK_RCONTROL, 0, KEYEVENTF_EXTENDEDKEY, 0, 1);
    step("right control");
    press(0, 0xE9, KEYEVENTF_UNICODE, 0, 1);
    step("a character: no raw input");
}

static void windows(void)
{
    printf("== the window\n");
    use(0, b, 0, c);
    absolute(210, 160);
    Sleep(SETTLE);
    key('A');
    step("the mouse to b, the keyboard to c");
    use(0, NULL, 0, NULL);
    SetFocus(c);
    key('A');
    step("the focus: c");
    SetFocus(NULL);
    key('A');
    step("no focus");
    SetFocus(a);
    HWND t = CreateWindowA("InTop", "t", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, "t");
    use(RIDEV_REMOVE, NULL, 0, t);
    DestroyWindow(t);
    quiet();
    key('A');
    Sleep(SETTLE);
    MSG m;
    int r = PeekMessageA(&m, NULL, WM_INPUT, WM_INPUT, PM_REMOVE);
    printf("a destroyed window: WM_INPUT %d, for it %d\n", r, r && m.hwnd == t);
    quiet();
}

static void order(void)
{
    printf("== order and merging\n");
    use(0, NULL, 0, NULL);
    absolute(200, 150);
    quiet();
    PostMessageA(a, WM_USER, 0, 0);
    absolute(210, 160);
    key('A');
    PostMessageA(a, WM_USER + 1, 0, 0);
    step("posted, a move, a key, posted");
    for (int raw = 1; raw >= 0; raw--) {
        use(raw ? 0 : RIDEV_REMOVE, NULL, raw ? 0 : RIDEV_REMOVE, NULL);
        for (int i = 1; i <= 3; i++) {
            absolute(210 + i, 160 + i);
            Sleep(20);
        }
        step(raw ? "three moves" : "three moves without raw input");
        mouse(MOUSEEVENTF_WHEEL, 0, 0, 120);
        mouse(MOUSEEVENTF_WHEEL, 0, 0, 120);
        step(raw ? "two turns of the wheel" : "two turns without raw input");
        press('A', 0, 0, 0, 3);
        step(raw ? "a key held" : "a key held without raw input");
    }
    use(0, NULL, 0, NULL);
    key('A');
    Sleep(SETTLE);
    MSG m, k;
    int r = PeekMessageA(&m, NULL, WM_INPUT, WM_INPUT, PM_REMOVE), s = PeekMessageA(&k, NULL, WM_KEYDOWN, WM_KEYDOWN, PM_REMOVE);
    printf("both messages %d, the same time %d\n", r && s, m.time == k.time);
    quiet();
}

#define QS_WHAT (QS_RAWINPUT | QS_KEY | QS_MOUSEMOVE | QS_MOUSEBUTTON)

static void status(const char *what)
{
    printf("  status %s: %lx\n", what, GetQueueStatus(QS_WHAT));
}

static void peek(const char *what, UINT first, UINT last, UINT flags)
{
    MSG m;
    int r = PeekMessageA(&m, NULL, first, last, PM_NOREMOVE | flags);
    printf("  %s: %s\n", what, r ? name(m.message) : "none");
}

static void filters(void)
{
    printf("== the queue\n");
    MSG m;
    absolute(200, 150);
    quiet();
    GetQueueStatus(QS_WHAT);
    key('A');
    Sleep(SETTLE);
    status("with a key");
    status("again");
    peek("key messages", WM_KEYFIRST, WM_KEYLAST, 0);
    peek("WM_INPUT", WM_INPUT, WM_INPUT, 0);
    peek("PM_QS for keys", 0, 0, QS_KEY << 16);
    peek("PM_QS for raw input", 0, 0, QS_RAWINPUT << 16);
    peek("PM_QS for posted ones", 0, 0, QS_POSTMESSAGE << 16);
    PeekMessageA(&m, NULL, WM_INPUT, WM_INPUT, PM_REMOVE);
    PeekMessageA(&m, NULL, WM_INPUT, WM_INPUT, PM_REMOVE);
    /* (Not the status: Windows says raw input is there a while longer.) */
    quiet();
    use(RIDEV_NOLEGACY, NULL, RIDEV_NOLEGACY, NULL);
    key('A');
    Sleep(SETTLE);
    printf("  raw input alone: GetInputState %d\n", GetInputState());
    status("with it alone");
    quiet();
}

static LPARAM elsewhere;

static DWORD WINAPI reader(void *p)
{
    (void)p;
    data("on another thread", elsewhere);
    return 0;
}

static void sizes(LPARAM handle)
{
    static const struct {
        const char *what;
        UINT command, n, header;
        int buffer;
    } t[] = {
        {"NULL", RID_INPUT, 0, HEAD, 0},        {"n 0", RID_INPUT, 0, HEAD, 1},          {"n 39", RID_INPUT, 39, HEAD, 1},
        {"n 40", RID_INPUT, 40, HEAD, 1},       {"n 64", RID_INPUT, 64, HEAD, 1},        {"header, NULL", RID_HEADER, 0, HEAD, 0},
        {"header, n 23", RID_HEADER, 23, HEAD, 1}, {"header, n 64", RID_HEADER, 64, HEAD, 1}, {"unknown command", 0, 64, HEAD, 1},
        {"header size 16", RID_INPUT, 64, 16, 1},
    };
    BYTE b[64];
    for (int i = 0; i < (int)(sizeof t / sizeof t[0]); i++) {
        UINT n = t[i].n;
        SetLastError(0);
        int r = (int)GetRawInputData((HRAWINPUT)handle, t[i].command, t[i].buffer ? b : NULL, &n, t[i].header);
        DWORD e = GetLastError();
        printf("  %s: %d, error %lu, n %u\n", t[i].what, r, e, n);
    }
    SetLastError(0);
    int r = (int)GetRawInputData((HRAWINPUT)handle, RID_INPUT, b, NULL, HEAD);
    DWORD e = GetLastError();
    printf("  no n: %d, error %lu\n", r, e);
}

static void handles(void)
{
    printf("== the handle\n");
    use(0, NULL, 0, NULL);
    MSG m = {0}, n = {0};
    key('A');
    Sleep(SETTLE);
    PeekMessageA(&m, NULL, WM_INPUT, WM_INPUT, PM_NOREMOVE);
    data("still in the queue", m.lParam);
    PeekMessageA(&n, NULL, WM_INPUT, WM_INPUT, PM_REMOVE);
    printf("  the same handle taken: %d\n", m.lParam == n.lParam);
    data("taken", n.lParam);
    data("again", n.lParam);
    if (!stopped)
        sizes(n.lParam);
    elsewhere = n.lParam;
    HANDLE t = CreateThread(NULL, 0, reader, NULL, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    DefWindowProcA(n.hwnd, n.message, n.wParam, n.lParam);
    data("after DefWindowProc", n.lParam);
    PeekMessageA(&m, NULL, WM_USER, WM_USER, PM_REMOVE);
    data("after a peek that finds nothing", n.lParam);
    PeekMessageA(&m, NULL, WM_INPUT, WM_INPUT, PM_NOREMOVE);
    data("after a look at the next", n.lParam);
    PostMessageA(a, WM_USER, 0, 0);
    PeekMessageA(&m, NULL, WM_USER, WM_USER, PM_REMOVE);
    data("after a posted message is taken", n.lParam);
    PeekMessageA(&n, NULL, WM_INPUT, WM_INPUT, PM_REMOVE);
    data("the key up's", n.lParam);
    PeekMessageA(&m, NULL, WM_KEYDOWN, WM_KEYDOWN, PM_REMOVE);
    data("after a key is taken", n.lParam);
    quiet();
}

static void buffer(const char *what, BYTE *b, UINT n)
{
    SetLastError(0);
    int r = (int)GetRawInputBuffer((RAWINPUT *)b, &n, HEAD);
    DWORD e = GetLastError();
    printf("  %s: %d, error %lu, n %u\n", what, r, e, n);
    if (!b)
        return;
    BYTE *p = b;
    for (int i = 0; i < r; i++) {
        printf("    at %d: ", (int)(p - b));
        fields((RAWINPUT *)p);
        p += (((RAWINPUT *)p)->header.dwSize + 7) & ~7u;
    }
}

static void buffers(void)
{
    printf("== GetRawInputBuffer\n");
    static UINT64 space[128];
    BYTE *b = (BYTE *)space;
    absolute(200, 150);
    quiet();
    key('A');
    absolute(210, 160);
    key('B');
    Sleep(SETTLE);
    buffer("NULL", NULL, 0);
    buffer("n 30", b, 30);
    buffer("n 100", b, 100);
    buffer("NULL", NULL, 0);
    buffer("n 1024", b, 1024);
    buffer("n 1024", b, 1024);
    step("what is left");
    use(0, c, RIDEV_NOLEGACY, a);
    absolute(200, 150);
    key('A');
    Sleep(SETTLE);
    buffer("for two windows", b, 1024);
    step("what is left");
}

static void clipped(void)
{
    printf("== a cursor that cannot move\n");
    use(0, NULL, 0, NULL);
    absolute(200, 150);
    quiet();
    RECT r = {expect.x, expect.y, expect.x + 1, expect.y + 1};
    if (may_input())
        ClipCursor(&r);
    quiet();
    int moves = 0;
    for (int i = 0; i < 4; i++) {
        relative(-20, i, 0, 0);
        MSG m;
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
            moves += m.message == WM_MOUSEMOVE;
            if (m.message == WM_INPUT)
                show(&m);
        }
    }
    ClipCursor(NULL);
    printf("  WM_MOUSEMOVE: %d\n", moves);
    quiet();
}

static void no_legacy(void)
{
    printf("== RIDEV_NOLEGACY\n");
    use(RIDEV_NOLEGACY, NULL, 0, NULL);
    absolute(210, 160);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    step("the mouse: a move and a button down");
    printf("  the button: async %d, state %d\n", GetAsyncKeyState(VK_LBUTTON) < 0, GetKeyState(VK_LBUTTON) < 0);
    release();
    mouse(MOUSEEVENTF_WHEEL, 0, 0, 120);
    key('A');
    step("up, the wheel and a key");
    POINT p;
    GetCursorPos(&p);
    printf("  the cursor at %ld,%ld\n", p.x - co.x, p.y - co.y);
    absolute(cb.x - co.x + 50, cb.y - co.y + 50);
    click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0);
    step("a click on b");
    state("not activated");
    absolute(200, 150);
    quiet();
    use(0, NULL, RIDEV_NOLEGACY, NULL);
    key('A');
    absolute(210, 160);
    step("the keyboard: a key and a move");

    /* a stays tracked, and is told with the next move that comes. */
    printf("-- TrackMouseEvent under RIDEV_NOLEGACY\n");
    use(RIDEV_REMOVE, NULL, RIDEV_REMOVE, NULL);
    absolute(200, 150);
    quiet();
    TRACKMOUSEEVENT t = {sizeof t, TME_LEAVE, a, 0};
    if (may_input())
        TrackMouseEvent(&t);
    use(RIDEV_NOLEGACY, NULL, RIDEV_REMOVE, NULL);
    absolute(cb.x - co.x + 50, cb.y - co.y + 50);
    step("from a to b");
    use(RIDEV_REMOVE, NULL, RIDEV_REMOVE, NULL);
    absolute(cb.x - co.x + 60, cb.y - co.y + 50);
    step("RIDEV_REMOVE, a move in b");
    absolute(210, 160);
    quiet();

    /* 0xE8 is no key's code. */
    printf("== RIDEV_NOHOTKEYS\n");
    if (!RegisterHotKey(a, 1, 0, 0xE8))
        printf("RegisterHotKey failed: %lu\n", GetLastError());
    use(0, NULL, 0, NULL);
    key(0xE8);
    step("a hot key");
    use(0, NULL, RIDEV_NOHOTKEYS, NULL);
    key(0xE8);
    step("no hot keys");
    UnregisterHotKey(a, 1);
}

/* The other process: a window that does nothing for 15 s at most. */
static LRESULT CALLBACK other_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_TIMER || m == WM_DESTROY) {
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcA(h, m, wp, lp);
}

static int other(void)
{
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = other_proc;
    wc.hCursor = LoadCursorA(NULL, (LPCSTR)IDC_ARROW);
    wc.lpszClassName = "RawOther";
    RegisterClassA(&wc);
    HWND h = CreateWindowExA(WS_EX_TOPMOST, "RawOther", "other", WS_OVERLAPPEDWINDOW, 550, 300, 200, 150, NULL, NULL, NULL, NULL);
    ShowWindow(h, SW_SHOWNOACTIVATE);
    SetTimer(h, 1, 15000, NULL);
    MSG m;
    while (GetMessageA(&m, NULL, 0, 0) > 0)
        DispatchMessageA(&m);
    return 0;
}

static void in_front(HWND h)
{
    /* (The activation takes a moment.) */
    for (int i = 0; i < 20 && GetForegroundWindow() != h; i++)
        quiet();
    printf("  in front: %s\n", wl(GetForegroundWindow()));
}

static void sinks(void)
{
    printf("== another process's window\n");
    char path[MAX_PATH], line[MAX_PATH + 16];
    GetModuleFileNameA(NULL, path, sizeof path);
    sprintf(line, "\"%s\" other", path);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (stopped)
        return;
    if (!CreateProcessA(path, line, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
        printf("CreateProcess failed: %lu\n", GetLastError());
        return;
    }
    HWND o = NULL;
    for (int i = 0; i < 100 && !(o && IsWindowVisible(o)); i++) {
        quiet();
        o = FindWindowA("RawOther", NULL);
    }
    quiet();
    if (o) {
        /* The guards take the other window for b meanwhile. */
        HWND mine = b;
        b = o;
        wl_add(o, "other");
        POINT p = {60, 60};
        ClientToScreen(o, &p);
        int x = p.x - co.x, y = p.y - co.y;
        points = 0;
        use(RIDEV_NOLEGACY | RIDEV_CAPTUREMOUSE, a, 0, NULL);
        absolute(x, y);
        click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0);
        step("RIDEV_CAPTUREMOUSE: a click on it");
        in_front(a);
        use(RIDEV_NOLEGACY, NULL, 0, NULL);
        click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0);
        /* (Which of the two is in front when the button goes up depends
           on how fast the other one activates.) */
        printf("-- RIDEV_NOLEGACY: a click on it\n");
        in_front(o);
        quiet();
        use(0, NULL, 0, NULL);
        absolute(x + 5, y + 5);
        key('A');
        step("no sink: nothing");
        use(RIDEV_INPUTSINK, a, RIDEV_INPUTSINK, c);
        absolute(x, y);
        mouse(MOUSEEVENTF_WHEEL, 0, 0, 120);
        key('A');
        step("sinks");
        absolute(200, 150);
        step("sinks: the cursor over a");
        use(RIDEV_EXINPUTSINK, a, RIDEV_EXINPUTSINK, a);
        absolute(210, 160);
        key('A');
        step("RIDEV_EXINPUTSINK");
        use(RIDEV_NOLEGACY, NULL, RIDEV_NOLEGACY, NULL);
        absolute(200, 150);
        step("RIDEV_NOLEGACY without a sink, over a: nothing");
        /* Back in front: Windows lets the next test take the foreground
           only if this one had the last input. */
        use(RIDEV_REMOVE, NULL, RIDEV_REMOVE, NULL);
        click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0);
        printf("-- a click on a\n");
        in_front(a);
        quiet();
        /* a asks for the foreground after a click on the other one. (Not
           printed: Windows gives it to who made the click with SendInput,
           OpOS to who got it.) In front or not, a is its thread's active
           window then, and a click on it must bring it to the front. */
        SetForegroundWindow(o);
        in_front(o);
        absolute(x, y);
        click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0);
        quiet();
        SetForegroundWindow(a);
        quiet();
        absolute(200, 150);
        click(MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0);
        printf("-- SetForegroundWindow(a), then a click on it\n");
        in_front(a);
        quiet();
        b = mine;
        points = 1;
        PostMessageA(o, WM_CLOSE, 0, 0);
    } else {
        printf("no other window\n");
    }
    if (WaitForSingleObject(pi.hProcess, 5000) != WAIT_OBJECT_0)
        TerminateProcess(pi.hProcess, 1);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
}

int main(int argc, char **argv)
{
    (void)argv;
    if (argc > 1)
        return other();
    if (!setup())
        return 0;
    wl_on = 0;
    absolute(200, 150);
    quiet();
    moves_and_buttons();
    the_keyboard();
    windows();
    order();
    filters();
    handles();
    buffers();
    clipped();
    no_legacy();
    sinks();
    use(RIDEV_REMOVE, NULL, RIDEV_REMOVE, NULL);
    quiet();
    finish();
    return 0;
}
