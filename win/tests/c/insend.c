/* Input a program sends itself with SendInput, and the messages its
   windows get for it, in order, with what DefWindowProc answers for hit
   tests, cursors and activation by a click: mouse moves into a window and
   a child, clicks (WM_PARENTNOTIFY, WM_MOUSEACTIVATE), a right click
   (WM_CONTEXTMENU), the wheels, a double click and a third click, a
   double click while the window has the capture, activation of another
   window by a click, capture, hover and leave tracking, and keys with
   the characters TranslateMessage makes of them (shift, repeat,
   VK_PACKET, scan codes, extended keys). Moving and
   sizing windows by their frames is indrag.c; the guards that keep the
   input off other programs' windows are in helpers/insend.h. */
// libs: user32
#include "helpers/insend.h"

int main(void)
{
    if (!setup())
        return 0;
    /* With the host's Caps Lock on, Windows types Shift+A as "a" (OpOS
       starts with it off). */
    if (GetKeyState(VK_CAPITAL) & 1)
        stop("Caps Lock is on at the host");
    state("start");

    printf("-- move into a's client (200, 150)\n");
    move_to(co.x + 200, co.y + 150);
    pump_until(WM_MOUSEMOVE);
    printf("-- move again 1 px\n");
    move_to(co.x + 201, co.y + 150);
    pump_until(WM_MOUSEMOVE);
    printf("-- left click\n");
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    pump_until(WM_LBUTTONDOWN);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    pump_until(WM_LBUTTONUP);
    printf("-- move into c (50, 40 of a's client)\n");
    move_to(co.x + 50, co.y + 40);
    pump_until(WM_MOUSEMOVE);
    printf("-- left click on c\n");
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    pump_until(WM_LBUTTONDOWN);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    pump_until(WM_LBUTTONUP);
    printf("-- right click on c\n");
    mouse(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0);
    pump_until(WM_RBUTTONDOWN);
    mouse(MOUSEEVENTF_RIGHTUP, 0, 0, 0);
    pump_until(WM_RBUTTONUP);
    printf("-- wheel over c\n");
    mouse(MOUSEEVENTF_WHEEL, 0, 0, 120);
    pump_until(WM_MOUSEWHEEL);
    mouse(MOUSEEVENTF_HWHEEL, 0, 0, -240);
    pump_until(WM_MOUSEHWHEEL);
    printf("-- double click on a (300, 200)\n");
    move_to(co.x + 300, co.y + 200);
    pump_until(WM_MOUSEMOVE);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    pump_until(WM_LBUTTONUP);
    pump_until(WM_LBUTTONUP);
    printf("-- a third click is a click\n");
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    pump_until(WM_LBUTTONUP);
    /* The four changes reach the queue before a handles the first: the
       second down comes while a has the capture (a list box takes it on
       a button down), and is still a double click. */
    printf("-- a double click while a has the capture (250, 180)\n");
    move_to(co.x + 250, co.y + 180);
    pump_until(WM_MOUSEMOVE);
    SetCapture(a);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    pump_until(WM_LBUTTONUP);
    pump_until(WM_LBUTTONUP);
    ReleaseCapture();
    drain(100);
    state("before b");

    printf("-- onto b's client and click (activation by a click)\n");
    move_to(cb.x + 50, cb.y + 50);
    pump_until(WM_MOUSEMOVE);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    pump_until(WM_LBUTTONDOWN);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    pump_until(WM_LBUTTONUP);
    /* Windows may follow the activation with a WM_MOUSEMOVE at the same
       point (printed by nothing: it does not move), sooner or later; it
       must not end the next step's wait for a move. */
    drain(100);
    state("b clicked");

    printf("-- capture: SetCapture(a), move over b, release\n");
    move_to(co.x + 100, co.y + 100);
    pump_until(WM_MOUSEMOVE);
    SetCapture(a);
    state("captured");
    move_to(cb.x + 20, cb.y + 30);
    pump_until(WM_MOUSEMOVE);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    pump_until(WM_LBUTTONDOWN);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    pump_until(WM_LBUTTONUP);
    ReleaseCapture();
    state("released");
    drain(100);

    printf("-- hover and leave\n");
    move_to(co.x + 150, co.y + 120);
    pump_until(WM_MOUSEMOVE);
    TRACKMOUSEEVENT t = {sizeof t};
    t.dwFlags = TME_HOVER | TME_LEAVE;
    t.hwndTrack = a;
    t.dwHoverTime = 100;
    CHECK("TrackMouseEvent", TrackMouseEvent(&t));
    TRACKMOUSEEVENT q = {sizeof q};
    q.dwFlags = TME_QUERY;
    TrackMouseEvent(&q);
    printf("  query: flags %lx hwnd %s hover %lu\n", q.dwFlags, wl(q.hwndTrack), q.dwHoverTime);
    pump_until(WM_MOUSEHOVER);
    move_to(cb.x + 30, cb.y + 30);
    pump_until(WM_MOUSELEAVE);
    drain(100);

    printf("-- keys\n");
    move_to(co.x + 150, co.y + 120);
    pump_until(WM_MOUSEMOVE);
    mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    pump_until(WM_LBUTTONUP);
    drain(100);
    state("a clicked");
    {
        WORD k1[] = {VK_SHIFT, 'A'};
        DWORD f1[] = {0, 0};
        printf(" shift+a\n");
        keys(2, k1, f1);
        pump_until(WM_KEYUP);
        pump_until(WM_KEYUP);
        WORD k2[] = {'1'};
        DWORD f2[] = {0};
        printf(" 1\n");
        keys(1, k2, f2);
        pump_until(WM_KEYUP);
        printf(" e acute (VK_PACKET)\n");
        WORD k3[] = {0xE9};
        DWORD f3[] = {KEYEVENTF_UNICODE};
        keys(1, k3, f3);
        pump_until(WM_KEYUP);
        printf(" scan code 1e\n");
        WORD k4[] = {0x1E};
        DWORD f4[] = {KEYEVENTF_SCANCODE};
        keys(1, k4, f4);
        pump_until(WM_KEYUP);
        printf(" right, extended and not\n");
        WORD k5[] = {VK_RIGHT};
        DWORD f5[] = {KEYEVENTF_EXTENDEDKEY};
        keys(1, k5, f5);
        pump_until(WM_KEYUP);
        DWORD f6[] = {0};
        keys(1, k5, f6);
        pump_until(WM_KEYUP);
        printf(" b held (repeat)\n");
        if (!stopped && GetForegroundWindow() == a) {
            INPUT in[3] = {0};
            for (int i = 0; i < 3; i++) {
                in[i].type = INPUT_KEYBOARD;
                in[i].ki.wVk = 'B';
            }
            in[2].ki.dwFlags = KEYEVENTF_KEYUP;
            SendInput(3, in, sizeof in[0]);
        }
        pump_until(WM_KEYUP);
        /* Down bits only: the toggle bits carry over from whoever pressed
           the keys on the host before. */
        int ka = GetKeyState('A') < 0, kb = GetKeyState('B') < 0, ks = GetKeyState(VK_SHIFT) < 0;
        printf("  down: A %d B %d shift %d; async A %d\n", ka, kb, ks, (GetAsyncKeyState('A') & 0x8000) != 0);
    }

    finish();
    return 0;
}
