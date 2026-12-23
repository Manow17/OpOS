/* Shared by the tests that make input with SendInput (insend.c,
   indrag.c): two topmost windows of their own, a (with a child c) and b,
   the guards that keep the input off other programs' windows, and a
   message loop that prints what each message's taking and dispatching
   sends.

   On Windows the input goes to the host's desktop, where it must not
   reach anybody else's windows. A test makes input only when nobody has
   used the mouse or keyboard for 3 s; its windows are topmost and must
   hold the foreground, and before each step it checks that the cursor is
   where it left it and over one of its windows. Otherwise it stops making
   input and tells the harness not to compare the run. Keys are only
   letters, digits and arrows, each pressed and released in one SendInput
   call; a mouse button still held when a test stops is released at once;
   the cursor goes back where it was.

   Windows sends a mouse move without motion when a window changes under
   the cursor (OpOS does not yet): such moves, and the hit test and
   WM_SETCURSOR before them, are not printed. */
#include "wndlog.h"
#include <string.h>

static HWND a, c, b;
static int W, H;
static POINT saved, expect;
static int stopped;

/* The MOUSEEVENTF_*UP of the buttons the test holds down. */
static volatile LONG held;

/* Lets go of them, whatever has the foreground now: the host must not be
   left with a button down. */
static void release(void)
{
    INPUT in = {0};
    in.type = INPUT_MOUSE;
    in.mi.dwFlags = InterlockedExchange(&held, 0);
    if (in.mi.dwFlags)
        SendInput(1, &in, sizeof in);
}

static void stop(const char *why)
{
    if (!stopped)
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: %s\n", why);
    stopped = 1;
    release();
}

/* Whether input may be made: the test holds the foreground and the cursor
   is where the test put it, over one of its windows. */
static int may_input(void)
{
    if (stopped)
        return 0;
    HWND fg = GetForegroundWindow();
    if (fg != a && fg != b) {
        stop("the test lost the foreground (someone is using the desktop)");
        return 0;
    }
    POINT p;
    GetCursorPos(&p);
    if (p.x != expect.x || p.y != expect.y) {
        stop("the cursor moved (someone is using the mouse)");
        return 0;
    }
    /* (WindowFromPoint sends WM_NCHITTEST to the thread's windows.) */
    int on = wl_on;
    wl_on = 0;
    HWND top = GetAncestor(WindowFromPoint(p), GA_ROOT);
    wl_on = on;
    if (top != a && top != b) {
        stop("the cursor is not over the test's windows");
        return 0;
    }
    return 1;
}

static void mouse(DWORD flags, int x, int y, int data)
{
    if (!may_input())
        return;
    INPUT in = {0};
    in.type = INPUT_MOUSE;
    if (flags & MOUSEEVENTF_ABSOLUTE) {
        /* The point Windows maps 0-65535 back to is (v * W) >> 16. */
        in.mi.dx = (x * 65536 + W - 1) / W;
        in.mi.dy = (y * 65536 + H - 1) / H;
    } else {
        in.mi.dx = x;
        in.mi.dy = y;
    }
    in.mi.mouseData = data;
    in.mi.dwFlags = flags;
    if (SendInput(1, &in, sizeof in) != 1)
        printf("SendInput failed: %lu\n", GetLastError());
    /* (Each button's UP is the bit after its DOWN.) */
    LONG down = flags & (MOUSEEVENTF_LEFTDOWN | MOUSEEVENTF_RIGHTDOWN | MOUSEEVENTF_MIDDLEDOWN);
    held = (held | down << 1) & ~(LONG)(flags & (MOUSEEVENTF_LEFTUP | MOUSEEVENTF_RIGHTUP | MOUSEEVENTF_MIDDLEUP));
    if (flags & MOUSEEVENTF_ABSOLUTE) {
        expect.x = x;
        expect.y = y;
    }
}

static void move_to(int x, int y)
{
    mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, x, y, 0);
}

/* Keys pressed and released in one call: each is a virtual key, or a
   character with KEYEVENTF_UNICODE, or a scan code with
   KEYEVENTF_SCANCODE, and goes down in order and up in reverse. */
static void keys(int n, const WORD *code, const DWORD *flags)
{
    if (stopped || (GetForegroundWindow() != a && GetForegroundWindow() != b)) {
        stop("the test lost the foreground (someone is using the desktop)");
        return;
    }
    INPUT in[16] = {0};
    for (int i = 0; i < n; i++) {
        INPUT *d = &in[i], *u = &in[2 * n - 1 - i];
        d->type = u->type = INPUT_KEYBOARD;
        if (flags[i] & (KEYEVENTF_UNICODE | KEYEVENTF_SCANCODE))
            d->ki.wScan = u->ki.wScan = code[i];
        else
            d->ki.wVk = u->ki.wVk = code[i];
        d->ki.dwFlags = flags[i];
        u->ki.dwFlags = flags[i] | KEYEVENTF_KEYUP;
    }
    if (SendInput(2 * n, in, sizeof in[0]) != (UINT)(2 * n))
        printf("SendInput failed: %lu\n", GetLastError());
}

static POINT last_move = {-1, -1};

/* Takes messages until message `until` has been dispatched (3 s at most),
   translating key messages. What each message's taking and dispatching
   prints is held back, and dropped for a mouse move without motion. */
static void pump_until(UINT until)
{
    UINT_PTR t = SetTimer(NULL, 0, 3000, NULL);
    MSG m;
    for (;;) {
        wl_hold();
        BOOL r = GetMessageA(&m, NULL, 0, 0);
        if (r <= 0) {
            wl_release(1);
            break;
        }
        if (m.message == WM_TIMER && m.hwnd == NULL) {
            wl_release(1);
            if (m.wParam == t) {
                printf("  (no %s)\n", wl_msg(until) ? wl_msg(until) : "message");
                break;
            }
            continue;
        }
        TranslateMessage(&m);
        DispatchMessageA(&m);
        int still = (m.message == WM_MOUSEMOVE || m.message == WM_NCMOUSEMOVE) && m.pt.x == last_move.x && m.pt.y == last_move.y;
        if (m.message == WM_MOUSEMOVE || m.message == WM_NCMOUSEMOVE)
            last_move = m.pt;
        wl_release(!still);
        if (m.message == until)
            break;
    }
    KillTimer(NULL, t);
}

/* Takes and dispatches whatever comes for `ms` milliseconds. */
static void drain(int ms)
{
    DWORD end = GetTickCount() + ms;
    MSG m;
    while ((int)(end - GetTickCount()) > 0) {
        wl_hold();
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
            TranslateMessage(&m);
            DispatchMessageA(&m);
            int still = (m.message == WM_MOUSEMOVE || m.message == WM_NCMOUSEMOVE) && m.pt.x == last_move.x && m.pt.y == last_move.y;
            if (m.message == WM_MOUSEMOVE || m.message == WM_NCMOUSEMOVE)
                last_move = m.pt;
            wl_release(!still);
            wl_hold();
        }
        wl_release(1);
        MsgWaitForMultipleObjects(0, NULL, FALSE, 10, QS_ALLINPUT);
    }
}

static void state(const char *what)
{
    printf("[%s] foreground %s active %s focus %s capture %s\n", what, wl(GetForegroundWindow()), wl(GetActiveWindow()), wl(GetFocus()),
           wl(GetCapture()));
}

/* The drag of the caption or a border: a helper thread makes the input
   while the window's move loop runs in the test's thread. */
static int drag_dx, drag_dy;

static DWORD WINAPI dragger(void *p)
{
    (void)p;
    Sleep(100);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    Sleep(150);
    move_to(expect.x + drag_dx / 2, expect.y + drag_dy / 2);
    Sleep(150);
    move_to(expect.x + drag_dx - drag_dx / 2, expect.y + drag_dy - drag_dy / 2);
    Sleep(150);
    release();
    return 0;
}

static void drag(const char *what, int x, int y, int dx, int dy)
{
    printf("-- %s\n", what);
    move_to(x, y);
    pump_until(WM_NCMOUSEMOVE);
    drag_dx = dx;
    drag_dy = dy;
    HANDLE t = CreateThread(NULL, 0, dragger, NULL, 0, NULL);
    for (;;) {
        DWORD w = MsgWaitForMultipleObjects(1, &t, FALSE, 5000, QS_ALLINPUT);
        if (w != WAIT_OBJECT_0 + 1)
            break;
        MSG m;
        wl_hold();
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
            TranslateMessage(&m);
            DispatchMessageA(&m);
            int still = (m.message == WM_MOUSEMOVE || m.message == WM_NCMOUSEMOVE) && m.pt.x == last_move.x && m.pt.y == last_move.y;
            if (m.message == WM_MOUSEMOVE || m.message == WM_NCMOUSEMOVE)
                last_move = m.pt;
            wl_release(!still);
            wl_hold();
        }
        wl_release(1);
    }
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    drain(200);
    wl_rect(a);
}

/* Makes the windows and takes the foreground, with the cursor over b's
   client area; returns 0 (and tells the harness not to compare) when the
   host is in use. */
static POINT co, cb;

static int setup(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    W = GetSystemMetrics(SM_CXSCREEN);
    H = GetSystemMetrics(SM_CYSCREEN);
    GetCursorPos(&saved);
    /* Nobody has used the mouse or keyboard for 3 s (the input of a test
       that ran just before counts too: up to 4 s is waited for). */
    DWORD began = GetTickCount();
    for (;;) {
        LASTINPUTINFO li = {sizeof li};
        GetLastInputInfo(&li);
        if (GetTickCount() - li.dwTime >= 3000)
            break;
        if (GetTickCount() - began > 4000) {
            stop("someone is using the host's mouse or keyboard");
            return 0;
        }
        Sleep(100);
    }
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = wl_proc_a;
    wc.style = CS_DBLCLKS;
    wc.hCursor = LoadCursorA(NULL, (LPCSTR)IDC_ARROW);
    wc.lpszClassName = "InTop";
    RegisterClassA(&wc);
    wc.style = 0;
    wc.hCursor = NULL;
    wc.lpszClassName = "InChild";
    RegisterClassA(&wc);

    wl_on = 0;
    wl_input = 1;
    a = CreateWindowExA(WS_EX_TOPMOST, "InTop", "a", WS_OVERLAPPEDWINDOW, 100, 100, 400, 300, NULL, NULL, NULL, "a");
    c = CreateWindowExA(0, "InChild", "c", WS_CHILD | WS_VISIBLE, 20, 20, 100, 80, a, (HMENU)1, NULL, "c");
    b = CreateWindowExA(WS_EX_TOPMOST, "InTop", "b", WS_OVERLAPPEDWINDOW, 550, 100, 200, 150, NULL, NULL, NULL, "b");
    ShowWindow(b, SW_SHOW);
    ShowWindow(a, SW_SHOW);
    SetForegroundWindow(a);
    /* The cursor starts over b's client area. */
    ClientToScreen(b, &cb);
    ClientToScreen(a, &co);
    expect.x = cb.x + 100;
    expect.y = cb.y + 60;
    SetCursorPos(expect.x, expect.y);
    drain(300);
    last_move = expect;
    if (GetForegroundWindow() != a)
        stop("the test could not take the foreground");
    wl_on = 1;
    return 1;
}

static void finish(void)
{
    wl_on = 0;
    release();
    SetCursorPos(saved.x, saved.y);
    DestroyWindow(a);
    DestroyWindow(b);
}
