/* Showing, hiding, moving, sizing and activating visible windows: the
   messages each step sends (activation, WM_NCPAINT and WM_ERASEBKGND sent
   from within SetWindowPos, WM_PAINT from the queue), and the active,
   focus and foreground windows after it.

   The foreground window is printed only as one of ours or not ("-"):
   when our last window goes, Windows gives the foreground to another
   program's window. Every step that activates a window comes before the
   active window is first hidden with no window of ours below it, and the
   test checks that it holds the foreground while it should (see
   state()). */
// libs: user32
#include "helpers/wndlog.h"

/* Set while the test must hold the foreground. Windows lets a program
   take the foreground only while the person at the desktop has not used
   another window lately (its foreground lock), and takes it away when
   they switch windows; either changes every activation message after it.
   When a state line finds the foreground elsewhere, the harness is told
   not to compare the run (on Windows; OpOS has no lock and no other
   programs' windows). */
static int held, told;

static void state(const char *what)
{
    HWND fg = GetForegroundWindow(), act = GetActiveWindow(), foc = GetFocus();
    const char *f = wl(fg);
    if (f[0] == '?' || fg == NULL)
        f = "-";
    printf("[%s] fg=%s active=%s focus=%s\n", what, f, wl(act), wl(foc));
    if (held && f[0] == '-' && !told) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the test lost the foreground at \"%s\" (someone is using the desktop)\n", what);
        told = 1;
    }
}

/* Takes what is in the queue, printing posted messages (other than
   WM_PAINT, which the procedure prints) and dispatching them. */
static void pump(const char *what)
{
    MSG m;
    printf("-- pump %s\n", what);
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
        /* (Windows posts timers of its own, to windows of its own.) */
        const char *n = wl(m.hwnd);
        if (!wl_skip(m.message) && m.message != WM_PAINT && n[0] != '?' && m.hwnd != NULL)
            printf("  (posted %s %04x)\n", n, m.message);
        DispatchMessageA(&m);
    }
}

static void update(HWND h)
{
    RECT r;
    BOOL any = GetUpdateRect(h, &r, FALSE);
    printf("  %s update %d %ld %ld %ld %ld\n", wl(h), any, r.left, r.top, r.right, r.bottom);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    wl_register();
    state("start");

    printf("-- create a (overlapped, hidden)\n");
    HWND a = wl_make("a", 0, WS_OVERLAPPEDWINDOW, 100, 100, 300, 200, NULL, 0);
    printf("-- create b (popup, visible)\n");
    HWND b = wl_make("b", 0, WS_POPUP | WS_VISIBLE, 150, 150, 200, 100, NULL, 0);
    held = 1;
    state("b made");
    update(b);
    pump("1");
    update(b);

    printf("-- ShowWindow(a, SW_SHOWNOACTIVATE)\n");
    CHECK("ShowWindow", ShowWindow(a, SW_SHOWNOACTIVATE) != 0);
    state("a shown");
    update(a);
    pump("2");
    printf("-- ShowWindow(a, SW_SHOW) again\n");
    CHECK("ShowWindow", ShowWindow(a, SW_SHOW) != 0);

    printf("-- SetActiveWindow(a)\n");
    CHECK("SetActiveWindow gives b", SetActiveWindow(a) == b);
    state("a active");
    pump("3");
    printf("-- SetActiveWindow(a) again\n");
    CHECK("SetActiveWindow gives a", SetActiveWindow(a) == a);
    printf("-- SetActiveWindow(b)\n");
    CHECK("SetActiveWindow gives a", SetActiveWindow(b) == a);
    state("b active");
    printf("-- SetForegroundWindow(a)\n");
    CHECK("SetForegroundWindow", SetForegroundWindow(a));
    state("a foreground");
    pump("4");

    printf("-- SetWindowPos(a, HWND_TOP, move, SWP_NOSIZE | SWP_NOACTIVATE)\n");
    CHECK("SetWindowPos", SetWindowPos(a, HWND_TOP, 120, 110, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE));
    update(a);
    pump("5");
    printf("-- SetWindowPos(b, HWND_TOP)\n");
    /* (HWND_BOTTOM would depend on other programs' windows below ours.) */
    CHECK("SetWindowPos", SetWindowPos(b, HWND_TOP, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE));
    /* (Windows may keep windows of its own between them.) */
    HWND up = GetWindow(a, GW_HWNDPREV);
    while (up && up != b)
        up = GetWindow(up, GW_HWNDPREV);
    printf("  b above a: %d\n", up == b);
    pump("6");

    printf("-- MoveWindow(a) to a new size\n");
    CHECK("MoveWindow", MoveWindow(a, 120, 110, 320, 230, TRUE));
    update(a);
    pump("7");
    printf("-- MoveWindow(a) smaller\n");
    CHECK("MoveWindow", MoveWindow(a, 120, 110, 310, 210, TRUE));
    update(a);
    pump("8");

    printf("-- a visible child of a\n");
    HWND c = wl_make("c", 0, WS_CHILD | WS_VISIBLE, 10, 10, 50, 40, a, 1);
    update(a);
    update(c);
    pump("9");
    printf("-- ShowWindow(c, SW_HIDE)\n");
    CHECK("ShowWindow", ShowWindow(c, SW_HIDE) != 0);
    update(a);
    pump("10");
    printf("-- ShowWindow(c, SW_SHOW)\n");
    CHECK("ShowWindow", ShowWindow(c, SW_SHOW) != 0);
    update(c);
    pump("11");
    printf("-- moving c\n");
    CHECK("SetWindowPos", SetWindowPos(c, NULL, 20, 15, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE));
    update(a);
    update(c);
    pump("12");

    printf("-- SetFocus(c)\n");
    CHECK("SetFocus gives a", SetFocus(c) == a);
    state("c focus");
    printf("-- SetFocus(NULL)\n");
    CHECK("SetFocus gives c", SetFocus(NULL) == c);
    state("no focus");
    printf("-- SetFocus(a)\n");
    CHECK("SetFocus gives null", SetFocus(a) == NULL);
    state("a focus");

    printf("-- ShowWindow(b, SW_HIDE)\n");
    CHECK("ShowWindow", ShowWindow(b, SW_HIDE) != 0);
    state("b hidden");
    pump("13");

    printf("-- SetWindowPos(b, SWP_SHOWWINDOW | SWP_NOACTIVATE)\n");
    CHECK("SetWindowPos", SetWindowPos(b, NULL, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW));
    state("b shown");
    pump("14");
    printf("-- SetWindowPos(b, SWP_HIDEWINDOW)\n");
    CHECK("SetWindowPos", SetWindowPos(b, NULL, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_HIDEWINDOW));
    pump("15");

    printf("-- ShowWindow(b, SW_SHOW): b active\n");
    CHECK("ShowWindow", ShowWindow(b, SW_SHOW) != 0);
    state("b active");
    pump("16");

    printf("-- hiding and showing a (not active) with its child\n");
    CHECK("ShowWindow", ShowWindow(a, SW_HIDE) != 0);
    state("a hidden");
    CHECK("ShowWindow", ShowWindow(a, SW_SHOWNA) != 0);
    state("a shown");
    update(a);
    update(c);
    pump("17");

    printf("-- SetActiveWindow(a)\n");
    CHECK("SetActiveWindow gives b", SetActiveWindow(a) == b);
    state("a active");
    pump("18");

    /* Hiding the active window is the last activation step: once it hides,
       Windows gives the foreground to another program's window at its own
       pace, and what showing or activating a window of ours sends after
       that depends on whether it has (the activation's own z-order change
       paints the window when that program's window came above it). */
    printf("-- hiding the active window with b visible\n");
    CHECK("ShowWindow", ShowWindow(a, SW_HIDE) != 0);
    state("a hidden");
    pump("19");

    printf("-- DestroyWindow(a), hidden\n");
    CHECK("DestroyWindow", DestroyWindow(a));
    state("a gone");
    pump("20");
    held = 0;
    printf("-- DestroyWindow(b), visible\n");
    CHECK("DestroyWindow", DestroyWindow(b));
    state("end");
    return 0;
}
