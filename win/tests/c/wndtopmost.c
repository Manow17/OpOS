/* Topmost windows and hot keys.

   The z-order's two bands among this program's own top-level windows
   (hidden pop-ups, never activated; other programs' windows, the taskbar
   among them, are left out of what is printed): windows created topmost
   or not, SetWindowPos with HWND_TOP, HWND_TOPMOST, HWND_NOTOPMOST,
   HWND_BOTTOM and after another window, and WS_EX_TOPMOST as
   GetWindowLong reports it ("*" after a name). Windows changes where
   HWND_TOP puts a window when the person at the desktop switches windows
   meanwhile (seen once: the window stayed where it was); the test then
   tells the harness not to compare it.

   Then RegisterHotKey and UnregisterHotKey: what they return and their
   errors (a key someone has, an id registered twice, an id not
   registered, another thread's window, a thread's own hot keys; an id
   registered again keeps its first key too, and unregistering the id
   frees both), with
   keys no one else uses (Ctrl+Alt+Shift+F21 to F24). No key is pressed. */
// libs: user32
#include <windows.h>
#include <stdio.h>

#define N 5
static HWND w[N];
static const char *names[N] = {"a", "b", "c", "t", "u"};

static HWND foreground;

static void order(const char *what)
{
    static int told;
    if (GetForegroundWindow() != foreground && !told) {
        told = 1;
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the foreground window changed before \"%s\" (someone is using the desktop)\n", what);
    }
    printf("%-34s", what);
    for (HWND h = GetTopWindow(NULL); h; h = GetWindow(h, GW_HWNDNEXT)) {
        for (int i = 0; i < N; i++)
            if (w[i] == h)
                printf(" %s%s", names[i], (GetWindowLongA(h, GWL_EXSTYLE) & WS_EX_TOPMOST) ? "*" : "");
    }
    printf("\n");
}

static int topmost(HWND h)
{
    return (GetWindowLongA(h, GWL_EXSTYLE) & WS_EX_TOPMOST) != 0;
}

static void pos(int i, HWND after, const char *what)
{
    HWND above = GetWindow(w[i], GW_HWNDPREV);
    BOOL ok = SetWindowPos(w[i], after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    /* HWND_TOP puts a window that is not topmost above every other one
       that is not. Windows once left it where it was, under a window of
       its own (a video playing in the host's foreground); such a run is
       not compared. */
    HWND now = GetWindow(w[i], GW_HWNDPREV);
    static int told;
    if (after == HWND_TOP && ok && !topmost(w[i]) && now && now == above && !topmost(now) && !told) {
        told = 1;
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: Windows left %s where it was for HWND_TOP (the host's foreground program?)\n", names[i]);
    }
    char b[64];
    snprintf(b, sizeof b, "%s %s (%d)", names[i], what, ok);
    order(b);
}

static HWND make(const char *n, DWORD ex)
{
    return CreateWindowExA(ex, "Top", n, WS_POPUP, 10, 10, 50, 50, NULL, NULL, NULL, NULL);
}

static void hot(const char *what, BOOL r)
{
    DWORD e = r ? 0 : GetLastError();
    printf("%-34s %d %lu\n", what, r, e);
}

static HWND other_window;
static HANDLE made, done;

static DWORD WINAPI other(LPVOID p)
{
    (void)p;
    other_window = make("o", 0);
    SetEvent(made);
    WaitForSingleObject(done, INFINITE);
    DestroyWindow(other_window);
    return 0;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSA c = {0};
    c.lpfnWndProc = DefWindowProcA;
    c.lpszClassName = "Top";
    RegisterClassA(&c);
    foreground = GetForegroundWindow();

    w[0] = make("a", 0);
    w[1] = make("b", 0);
    w[2] = make("c", 0);
    order("created a, b, c");
    w[3] = make("t", WS_EX_TOPMOST);
    order("created t topmost");
    w[4] = make("u", 0);
    order("created u");
    pos(0, HWND_TOP, "HWND_TOP");
    pos(1, HWND_TOPMOST, "HWND_TOPMOST");
    pos(3, HWND_TOP, "HWND_TOP");
    pos(2, HWND_TOP, "HWND_TOP");
    pos(3, HWND_NOTOPMOST, "HWND_NOTOPMOST");
    pos(3, HWND_NOTOPMOST, "HWND_NOTOPMOST again");
    pos(4, w[1], "after b");
    pos(1, w[0], "after a");
    pos(4, HWND_BOTTOM, "HWND_BOTTOM");
    pos(2, HWND_TOPMOST, "HWND_TOPMOST");
    pos(2, HWND_TOPMOST, "HWND_TOPMOST again");
    pos(0, HWND_NOTOPMOST, "HWND_NOTOPMOST");
    pos(0, w[2], "after c");
    pos(2, HWND_BOTTOM, "HWND_BOTTOM");
    pos(3, HWND_TOPMOST, "HWND_TOPMOST");
    pos(1, w[3], "after t");

    const UINT m = MOD_CONTROL | MOD_ALT | MOD_SHIFT;
    HWND h = w[0];
    hot("register 1 F21", RegisterHotKey(h, 1, m, VK_F21));
    hot("register 2 F21 (taken)", RegisterHotKey(h, 2, m, VK_F21));
    hot("register 1 F22 (id taken)", RegisterHotKey(h, 1, m, VK_F22));
    hot("register 9 F21 (after id 1 F22)", RegisterHotKey(h, 9, m, VK_F21));
    hot("unregister 9", UnregisterHotKey(h, 9));
    hot("register 1 F22 on b", RegisterHotKey(w[1], 1, m, VK_F22));
    hot("register 2 F23 no repeat", RegisterHotKey(h, 2, m | MOD_NOREPEAT, VK_F23));
    hot("register F24 (shift only)", RegisterHotKey(h, 3, MOD_SHIFT, VK_F24));
    hot("register F24 (ctrl+alt+shift)", RegisterHotKey(h, 4, m, VK_F24));
    hot("register thread 5 F24 (taken)", RegisterHotKey(NULL, 5, m, VK_F24));
    hot("unregister 7", UnregisterHotKey(h, 7));
    hot("unregister 1", UnregisterHotKey(h, 1));
    hot("unregister 1 again", UnregisterHotKey(h, 1));
    hot("register thread 5 F21", RegisterHotKey(NULL, 5, m, VK_F21));
    hot("unregister thread 5", UnregisterHotKey(NULL, 5));
    hot("unregister thread 5 again", UnregisterHotKey(NULL, 5));
    made = CreateEventA(NULL, FALSE, FALSE, NULL);
    done = CreateEventA(NULL, FALSE, FALSE, NULL);
    HANDLE t = CreateThread(NULL, 0, other, NULL, 0, NULL);
    WaitForSingleObject(made, INFINITE);
    hot("register on another thread's", RegisterHotKey(other_window, 6, m, VK_F21));
    hot("unregister on another thread's", UnregisterHotKey(other_window, 6));
    SetEvent(done);
    WaitForSingleObject(t, INFINITE);
    hot("unregister 2", UnregisterHotKey(h, 2));
    hot("unregister 1 on b", UnregisterHotKey(w[1], 1));
    DestroyWindow(w[0]);
    hot("after a went: unregister 4", UnregisterHotKey(h, 4));
    hot("after a went: register F24", RegisterHotKey(NULL, 8, m, VK_F24));
    hot("unregister thread 8", UnregisterHotKey(NULL, 8));
    for (int i = 1; i < N; i++)
        DestroyWindow(w[i]);
    printf("done\n");
    return 0;
}
