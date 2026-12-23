/* The clipped and the hidden cursor: ClipCursor's rectangles (cut to the
   screen, empty, inverted), where the cursor goes in them and where
   SetCursorPos and mouse moves leave it, when the clip ends by itself (the
   foreground goes to another thread or process, a window is dragged) and
   when it does not, who may clip; each thread's own cursor and ShowCursor
   count, and what GetCursorInfo says is on the screen as the pointer goes
   between windows of two threads and two processes.

   The other thread and the other process (this program again, with an
   argument) each have a window that does what it is told by WM_APP
   messages. The guards that keep the input off other programs' windows
   are in helpers/insend.h. The clip and the hidden cursor last moments,
   and are undone however the test ends. Moves are relative by thousands
   of counts, since the host's pointer speed scales them. */
// libs: user32
#include "helpers/insend.h"
#include <stdlib.h>

/* ------------------------------------------------------- the others ---- */

enum { DO_CLIP = 1, DO_FREE, DO_FRONT, DO_CURSOR, DO_GET, DO_SHOW, DO_HIDE, DO_MOVES };

static RECT clip_to;
static HWND t2, kid;
static HANDLE t2_thread, kid_process;

static LRESULT CALLBACK other_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_MOUSEMOVE)
        SetWindowLongPtrA(h, GWLP_USERDATA, GetWindowLongPtrA(h, GWLP_USERDATA) + 1);
    if (m == WM_DESTROY)
        PostQuitMessage(0);
    if (m != WM_APP)
        return DefWindowProcA(h, m, wp, lp);
    switch (wp) {
    case DO_CLIP: {
        POINT at = {(short)LOWORD(lp), (short)HIWORD(lp)};
        RECT r = {at.x, at.y, at.x + 100, at.y + 60};
        return ClipCursor(&r);
    }
    case DO_FREE: return ClipCursor(NULL);
    case DO_FRONT: return SetForegroundWindow((HWND)lp);
    case DO_CURSOR: return (LRESULT)SetCursor(LoadCursorA(NULL, (LPCSTR)lp));
    case DO_GET: return (LRESULT)GetCursor();
    case DO_SHOW: return ShowCursor(TRUE);
    case DO_HIDE: return ShowCursor(FALSE);
    case DO_MOVES: return GetWindowLongPtrA(h, GWLP_USERDATA);
    }
    return 0;
}

/* Makes a window at (550, 300), tells window `boss` of it, and does what
   it is told until it is closed. */
static void other(HWND boss)
{
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = other_proc;
    wc.lpszClassName = "ClipOther";
    RegisterClassA(&wc);
    HWND h = CreateWindowExA(WS_EX_TOPMOST | WS_EX_NOACTIVATE, "ClipOther", "other", WS_POPUP | WS_BORDER, 550, 300, 200, 150, NULL, NULL, NULL, NULL);
    ShowWindow(h, SW_SHOWNOACTIVATE);
    PostMessageA(boss, WM_APP, 0, (LPARAM)h);
    MSG m;
    while (GetMessageA(&m, NULL, 0, 0) > 0)
        DispatchMessageA(&m);
}

static DWORD WINAPI other_thread(void *boss)
{
    other(boss);
    return 0;
}

static LRESULT tell(HWND h, int what, LPARAM lp)
{
    DWORD_PTR r = 0;
    SendMessageTimeoutA(h, WM_APP, what, lp, SMTO_NORMAL, 5000, &r);
    return (LRESULT)r;
}

/* The window of a thread or process that has just been started. */
static HWND wait_other(void)
{
    MSG m;
    for (int i = 0; i < 500; i++) {
        if (PeekMessageA(&m, a, WM_APP, WM_APP, PM_REMOVE)) {
            drain(100);
            return (HWND)m.lParam;
        }
        Sleep(10);
    }
    stop("the other window did not come");
    return NULL;
}

static void start_thread(void)
{
    t2_thread = CreateThread(NULL, 0, other_thread, a, 0, NULL);
    t2 = wait_other();
}

static void start_kid(void)
{
    char self[MAX_PATH], line[MAX_PATH + 32];
    GetModuleFileNameA(NULL, self, sizeof self);
    sprintf(line, "\"%s\" %llu", self, (unsigned long long)(ULONG_PTR)a);
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (!CreateProcessA(NULL, line, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
        stop("no child process");
        return;
    }
    CloseHandle(pi.hThread);
    kid_process = pi.hProcess;
    kid = wait_other();
}

/* Closes the other window; its thread or process ends. */
static void end_other(HWND *h, HANDLE *who)
{
    if (!*who)
        return;
    PostMessageA(*h, WM_CLOSE, 0, 0);
    for (int i = 0; i < 300 && WaitForSingleObject(*who, 0) == WAIT_TIMEOUT; i++)
        drain(10);
    CloseHandle(*who);
    *who = NULL;
    *h = NULL;
    drain(100);
}

/* ---------------------------------------------------- what is printed ---- */

static const char *cursor_name(HCURSOR c)
{
    if (!c)
        return "none";
    if (c == LoadCursorA(NULL, (LPCSTR)IDC_ARROW))
        return "arrow";
    if (c == LoadCursorA(NULL, (LPCSTR)IDC_WAIT))
        return "wait";
    if (c == LoadCursorA(NULL, (LPCSTR)IDC_HAND))
        return "hand";
    if (c == LoadCursorA(NULL, (LPCSTR)IDC_CROSS))
        return "cross";
    if (c == LoadCursorA(NULL, (LPCSTR)IDC_IBEAM))
        return "ibeam";
    return "?";
}

static HCURSOR cursor(const void *id)
{
    return LoadCursorA(NULL, (LPCSTR)id);
}

static void shown(const char *what)
{
    CURSORINFO i = {sizeof i};
    GetCursorInfo(&i);
    printf("%s: flags %lu, shown %s, GetCursor %s\n", what, i.flags, cursor_name(i.hCursor), cursor_name(GetCursor()));
}

/* The clip and the cursor, relative to a's client area. */
static void where(const char *what)
{
    RECT r;
    POINT p;
    GetClipCursor(&r);
    GetCursorPos(&p);
    printf("%s: cursor %ld,%ld ", what, p.x - co.x, p.y - co.y);
    if (r.left == 0 && r.top == 0 && r.right == W && r.bottom == H) {
        printf("free\n");
        return;
    }
    printf("clip");
    if (r.left == 0 && r.top == 0)
        printf(" from the screen's corner");
    else
        printf(" %ld,%ld", r.left - co.x, r.top - co.y);
    if (r.right == W && r.bottom == H)
        printf(" to the screen's corner\n");
    else
        printf(" %ld,%ld\n", r.right - co.x, r.bottom - co.y);
}

/* ------------------------------------------------------------- steps ---- */

/* Whether the test may go on: one of its windows is in front, the cursor
   is where it was left, over one of its windows. If not, the cursor is
   freed at once. */
static int ready(void)
{
    if (stopped) {
        ClipCursor(NULL);
        return 0;
    }
    HWND f = GetForegroundWindow();
    POINT p;
    GetCursorPos(&p);
    HWND top = GetAncestor(WindowFromPoint(p), GA_ROOT);
    if (!f || (f != a && f != b && f != t2 && f != kid))
        stop("the test lost the foreground (someone is using the desktop)");
    else if (p.x != expect.x || p.y != expect.y)
        stop("the cursor moved (someone is using the mouse)");
    else if (top != a && top != b && top != t2 && top != kid)
        stop("the cursor is not over the test's windows");
    if (stopped)
        ClipCursor(NULL);
    return !stopped;
}

/* Takes messages until the cursor has made a's thread a move with motion
   (`ms` at most); returns whether it did. Its point is the cursor's. */
static int moved(int ms)
{
    DWORD end = GetTickCount() + ms;
    MSG m;
    int seen = 0;
    while (!seen && (int)(end - GetTickCount()) > 0) {
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
            DispatchMessageA(&m);
            if (m.message != WM_MOUSEMOVE || (m.pt.x == last_move.x && m.pt.y == last_move.y))
                continue;
            POINT p = {(short)LOWORD(m.lParam), (short)HIWORD(m.lParam)};
            ClientToScreen(m.hwnd, &p);
            if (p.x != m.pt.x || p.y != m.pt.y)
                printf("  the message's points differ\n");
            last_move = m.pt;
            seen = 1;
        }
        if (!seen)
            MsgWaitForMultipleObjects(0, NULL, FALSE, 10, QS_ALLINPUT);
    }
    return seen;
}

/* After a step: prints whether a move came (one is waited for if `want`)
   and where things are, which is where the next step must find them. */
static void after(const char *what, int want)
{
    if (stopped)
        return;
    int m = moved(want ? 3000 : 150);
    where(what);
    if (m != want)
        printf("  %s\n", m ? "a move came" : "no move came");
    GetCursorPos(&expect);
}

static void clip(const char *what, int l, int t, int r, int bt, int want)
{
    if (!ready())
        return;
    RECT q = {l, t, r, bt};
    if (!ClipCursor(&q))
        printf("ClipCursor failed: %lu\n", GetLastError());
    after(what, want);
}

static void unclip(void)
{
    ClipCursor(NULL);
    drain(50);
}

/* The clip most steps use: (150, 80) to (250, 140) of a. */
static void set_clip(void)
{
    if (!ready())
        return;
    ClipCursor(&clip_to);
    drain(50);
    GetCursorPos(&expect);
    last_move = expect;
}

static void put(int x, int y)
{
    if (!ready())
        return;
    SetCursorPos(co.x + x, co.y + y);
    drain(50);
    GetCursorPos(&expect);
    last_move = expect;
}

/* A move (buttons go through insend.h's mouse(), which sees to it that
   none stays down). */
static void send_move(DWORD flags, int x, int y)
{
    INPUT in = {0};
    in.type = INPUT_MOUSE;
    in.mi.dx = flags & MOUSEEVENTF_ABSOLUTE ? (x * 65536 + W - 1) / W : x;
    in.mi.dy = flags & MOUSEEVENTF_ABSOLUTE ? (y * 65536 + H - 1) / H : y;
    in.mi.dwFlags = flags;
    if (SendInput(1, &in, sizeof in) != 1)
        printf("SendInput failed: %lu\n", GetLastError());
}

static void absolute(const char *what, int x, int y, int want)
{
    if (!ready())
        return;
    send_move(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, co.x + x, co.y + y);
    after(what, want);
}

static void relative(const char *what, int dx, int dy, int want)
{
    if (!ready())
        return;
    send_move(MOUSEEVENTF_MOVE, dx, dy);
    after(what, want);
}

/* Moves the pointer onto the other window `h` and waits until that has
   the move. */
static void onto(HWND h, int x)
{
    if (!ready())
        return;
    LRESULT n = tell(h, DO_MOVES, 0);
    send_move(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, 550 + x, 380);
    for (int i = 0; i < 300 && tell(h, DO_MOVES, 0) == n; i++)
        drain(10);
    drain(50);
    GetCursorPos(&expect);
}

/* Moves the pointer onto a. */
static void back(int x)
{
    if (!ready())
        return;
    send_move(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, co.x + x, co.y + 100);
    if (!moved(3000))
        printf("no move onto a\n");
    drain(50);
    GetCursorPos(&expect);
}

/* ------------------------------------------------------------- parts ---- */

/* Prints a call's result and the last error it leaves. */
#define TRY(what, expr)                                                       \
    do {                                                                      \
        SetLastError(777);                                                    \
        int v_ = (int)(expr);                                                 \
        DWORD e_ = GetLastError();                                            \
        printf("%s: %d (error %lu)\n", what, v_, e_);                         \
    } while (0)

static DWORD WINAPI counts(void *p)
{
    (void)p;
    printf("a new thread's cursor: %s\n", cursor_name(GetCursor()));
    TRY("ShowCursor(1)", ShowCursor(1));
    TRY("ShowCursor(0)", ShowCursor(0));
    TRY("ShowCursor(0)", ShowCursor(0));
    TRY("ShowCursor(5)", ShowCursor(5));
    TRY("ShowCursor(0)", ShowCursor(0));
    printf("SetCursor(hand): was %s\n", cursor_name(SetCursor(cursor(IDC_HAND))));
    printf("GetCursor: %s\n", cursor_name(GetCursor()));
    return 0;
}

/* Threads with no window under the pointer: nothing of this is seen. */
static void unseen(void)
{
    printf("-- counts, cursors and errors\n");
    printf("the first cursor: %s\n", cursor_name(GetCursor()));
    TRY("ShowCursor(0)", ShowCursor(0));
    TRY("ShowCursor(0)", ShowCursor(0));
    printf("SetCursor(ibeam): was %s\n", cursor_name(SetCursor(cursor(IDC_IBEAM))));
    for (int i = 0; i < 2; i++) {
        HANDLE t = CreateThread(NULL, 0, counts, NULL, 0, NULL);
        WaitForSingleObject(t, INFINITE);
        CloseHandle(t);
    }
    printf("GetCursor: %s\n", cursor_name(GetCursor()));
    TRY("ShowCursor(1)", ShowCursor(1));
    TRY("ShowCursor(1)", ShowCursor(1));
    printf("SetCursor(NULL): was %s\n", cursor_name(SetCursor(NULL)));
    printf("SetCursor(NULL): was %s\n", cursor_name(SetCursor(NULL)));
    SetCursor(cursor(IDC_CROSS));
    TRY("SetCursor(no cursor)", SetCursor((HCURSOR)(ULONG_PTR)0x12345678) != NULL);
    printf("GetCursor: %s\n", cursor_name(GetCursor()));
    /* (Volatile, or gcc warns of the null pointers.) */
    void *volatile null = NULL;
    TRY("GetClipCursor(NULL)", GetClipCursor((RECT *)null));
    TRY("GetCursorPos(NULL)", GetCursorPos((POINT *)null));
    TRY("GetCursorInfo(NULL)", GetCursorInfo((CURSORINFO *)null));
    for (int d = -4; d <= 4; d += 4) {
        CURSORINFO i[2] = {{0}};
        i[0].cbSize = sizeof i[0] + d;
        printf("size %+d, ", d);
        TRY("GetCursorInfo", GetCursorInfo(i));
    }
}

static void rectangles(void)
{
    int x = co.x, y = co.y;
    printf("-- rectangles\n");
    put(20, 200);
    clip("inside", x + 150, y + 80, x + 250, y + 140, 1);
    unclip();
    put(300, 200);
    clip("inside, from the right and below", x + 150, y + 80, x + 250, y + 140, 1);
    clip("another", x + 200, y + 100, x + 210, y + 110, 1);
    clip("one pixel", x + 220, y + 120, x + 221, y + 121, 1);
    clip("around the cursor", x + 210, y + 110, x + 230, y + 130, 0);
    clip("the screen", 0, 0, W, H, 0);
    clip("more than the screen", -5000, -5000, W + 5000, H + 5000, 0);
    clip("partly left of and above the screen", -50, -20, x + 160, y + 90, 1);
    clip("partly right of and below it", x + 200, y + 100, W + 100, H + 100, 1);
    clip("wholly right of it", W + 10, 10, W + 50, 50, 0);
    clip("inside", x + 150, y + 80, x + 250, y + 140, 0);
    clip("wholly left of and above it", -100, -100, -50, -50, 0);
    clip("no width", x + 180, y + 80, x + 180, y + 140, 1);
    clip("no width or height", x + 190, y + 90, x + 190, y + 90, 1);
    clip("inverted", x + 250, y + 140, x + 150, y + 80, 0);
    clip("inverted across", x + 250, y + 80, x + 150, y + 140, 0);
    if (ready())
        TRY("ClipCursor(NULL)", ClipCursor(NULL));
    after("none", 0);
}

static void movement(void)
{
    printf("-- moves\n");
    set_clip();
    if (ready())
        TRY("SetCursorPos", SetCursorPos(co.x + 2000, co.y + 100));
    after("right of the clip", 1);
    if (ready())
        SetCursorPos(co.x + 200, co.y - 50);
    after("above it", 1);
    if (ready())
        SetCursorPos(co.x + 200, co.y + 100);
    after("in it", 1);
    absolute("absolute, right of it", 300, 100, 1);
    absolute("absolute, further right", 310, 100, 0);
    absolute("absolute, left of and above it", 5, 5, 1);
    absolute("absolute, in it", 200, 100, 1);
    relative("relative, right", 8000, 0, 1);
    relative("relative, right again", 8000, 0, 0);
    relative("relative, right and down", 8000, 8000, 1);
    relative("relative, right and down again", 8000, 8000, 0);
    relative("relative, left", -8000, 0, 1);
    relative("relative, left and up", -8000, -8000, 1);
    relative("relative, left and up again", -8000, -8000, 0);
    unclip();
}

/* Does something that leaves the cursor where it is, and prints what the
   clip is 0.1 s later. */
#define STEP(what, expr)                                                      \
    do {                                                                      \
        if (ready()) {                                                        \
            expr;                                                             \
            kept(what);                                                       \
        }                                                                     \
    } while (0)

static void kept(const char *what)
{
    RECT r;
    drain(100);
    GetClipCursor(&r);
    printf("%s: %s\n", what, EqualRect(&r, &clip_to) ? "clipped" : r.left == 0 && r.top == 0 && r.right == W && r.bottom == H ? "free" : "another clip");
}

static void ends(void)
{
    LPARAM at = MAKELPARAM(co.x + 150, co.y + 80);
    HWND n = NULL;
    printf("-- when the clip ends\n");
    set_clip();
    STEP("another window of the thread in front", SetForegroundWindow(b));
    STEP("back", SetForegroundWindow(a));
    STEP("SetCapture", SetCapture(a));
    STEP("ReleaseCapture", ReleaseCapture());
    STEP("the window moved and sized", SetWindowPos(a, NULL, 110, 105, 380, 290, SWP_NOZORDER));
    STEP("and back", SetWindowPos(a, NULL, 100, 100, 400, 300, SWP_NOZORDER));
    STEP("another window hidden", ShowWindow(b, SW_HIDE));
    STEP("and shown", ShowWindow(b, SW_SHOWNA));
    STEP("the window in front hidden", ShowWindow(a, SW_HIDE); ShowWindow(a, SW_SHOW); SetForegroundWindow(a));
    STEP("a new window", n = CreateWindowExA(WS_EX_TOPMOST, "InTop", "n", WS_POPUP | WS_VISIBLE, 300, 420, 100, 60, NULL, NULL, NULL, "n"); SetForegroundWindow(a));
    if (n)
        DestroyWindow(n);

    STEP("another thread's window shown", start_thread());
    STEP("another thread's window in front", SetForegroundWindow(t2));
    STEP("clipped by the thread behind it", ClipCursor(&clip_to));
    STEP("back", SetForegroundWindow(a));
    STEP("clipped by the other thread", tell(t2, DO_CLIP, at));
    STEP("that thread ends", end_other(&t2, &t2_thread));

    STEP("another process's window shown", start_kid());
    STEP("clipped by that process, never in front", ClipCursor(NULL); tell(kid, DO_CLIP, at));
    STEP("its window in front", SetForegroundWindow(kid));
    STEP("clipped by the process behind it", ClipCursor(&clip_to));
    STEP("freed by the process in front", tell(kid, DO_FREE, 0));
    STEP("clipped by the process in front", tell(kid, DO_CLIP, at));
    STEP("back", tell(kid, DO_FRONT, (LPARAM)a));
    STEP("clipped by the process behind", tell(kid, DO_CLIP, at));
    STEP("that process ends", end_other(&kid, &kid_process));
    STEP("another process, nothing clipped", start_kid(); ClipCursor(NULL));
    STEP("its window in front", SetForegroundWindow(kid));
    STEP("clipped by it", tell(kid, DO_CLIP, at));
    STEP("it ends", end_other(&kid, &kid_process));
    if (!stopped)
        SetForegroundWindow(a);
    unclip();
}

static void hiding(void)
{
    printf("-- the cursor shown\n");
    back(200);
    shown("over a");
    if (!ready())
        return;
    printf("ShowCursor(0): %d\n", ShowCursor(FALSE));
    shown("hidden");
    printf("SetCursor(ibeam): was %s\n", cursor_name(SetCursor(cursor(IDC_IBEAM))));
    shown("ibeam, hidden");
    printf("ShowCursor(1): %d\n", ShowCursor(TRUE));
    shown("ibeam");
    SetCursor(NULL);
    shown("SetCursor(NULL)");
    back(202);
    shown("after a move");
    if (!ready())
        return;
    ShowCursor(FALSE);
    back(204);
    shown("hidden, after a move");

    start_thread();
    if (!ready())
        return;
    printf("the other thread's cursor: %s\n", cursor_name((HCURSOR)tell(t2, DO_GET, 0)));
    tell(t2, DO_CURSOR, (LPARAM)IDC_HAND);
    shown("the other thread's is a hand");
    onto(t2, 100);
    shown("over the other thread's window");
    back(206);
    shown("back over a");
    ShowCursor(TRUE);
    printf("the other thread's ShowCursor(0): %d\n", (int)tell(t2, DO_HIDE, 0));
    shown("the other thread's is hidden");
    onto(t2, 102);
    shown("over its window");
    printf("SetCursor(cross): was %s\n", cursor_name(SetCursor(cursor(IDC_CROSS))));
    shown("a's thread has a cross");
    printf("the other thread's ShowCursor(1): %d\n", (int)tell(t2, DO_SHOW, 0));
    printf("its cursor: %s\n", cursor_name((HCURSOR)tell(t2, DO_GET, 0)));
    shown("the other thread's is not hidden");
    back(208);

    if (ready()) {
        SetCapture(a);
        mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
        drain(100);
        if (!ready())
            return;
        SetCursor(cursor(IDC_CROSS));
        send_move(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, 654, 380);
        if (!moved(3000))
            printf("no move for the capture\n");
        shown("captured, a button held, over the other thread's window");
        ShowCursor(FALSE);
        shown("and hidden");
        ShowCursor(TRUE);
        release();
        drain(100);
        ReleaseCapture();
        GetCursorPos(&expect);
        onto(t2, 106);
        shown("released, after a move");
    }
    tell(t2, DO_HIDE, 0);
    back(210);
    end_other(&t2, &t2_thread);
    back(212);
    shown("the other thread ended hidden");

    if (!ready())
        return;
    ShowCursor(FALSE);
    start_kid();
    tell(kid, DO_CURSOR, (LPARAM)IDC_HAND);
    onto(kid, 108);
    shown("a's hidden, over another process's window");
    tell(kid, DO_HIDE, 0);
    shown("that is hidden too");
    back(214);
    ShowCursor(TRUE);
    shown("back over a, not hidden");
    end_other(&kid, &kid_process);
}

/* A drag by the caption ends the clip, for good. */
static void dragging(void)
{
    printf("-- a drag\n");
    if (!ready())
        return;
    SetRect(&clip_to, 200, 102, 300, 162);
    expect.x = 250, expect.y = 110;
    SetCursorPos(expect.x, expect.y);
    drain(50);
    STEP("clipped, on the caption", ClipCursor(&clip_to));
    if (!ready())
        return;
    drag("drag a by its caption", 252, 112, 40, 20);
    STEP("dragged", (void)0);
}

/* The thread's last window goes: another program comes to the front (at
   its own pace on Windows; in OpOS nobody does), and the clip ends. The
   last part, as the test does not hold the foreground after it. */
static void last_window(void)
{
    printf("-- the last window goes\n");
    ShowWindow(b, SW_HIDE);
    set_clip();
    if (!ready())
        return;
    ShowWindow(a, SW_HIDE);
    RECT r = clip_to;
    for (int i = 0; i < 20 && EqualRect(&r, &clip_to); i++) {
        drain(50);
        GetClipCursor(&r);
    }
    kept("hidden");
}

/* SetCursorPos is no input: the time of the last one stays. (Someone at
   the host may move it in one try, not in all.) */
static void last_input(void)
{
    int stayed = 0;
    for (int i = 0; i < 10 && !stayed; i++) {
        LASTINPUTINFO a = {sizeof a}, b = {sizeof b};
        GetLastInputInfo(&a);
        Sleep(40);
        SetCursorPos(co.x + 160 + i, co.y + 90);
        Sleep(40);
        GetLastInputInfo(&b);
        stayed = a.dwTime == b.dwTime;
    }
    printf("SetCursorPos leaves the last input's time: %d\n", stayed);
}

int main(int argc, char **argv)
{
    if (argc > 1) {
        other((HWND)(ULONG_PTR)strtoull(argv[1], NULL, 10));
        return 0;
    }
    setvbuf(stdout, NULL, _IONBF, 0);
    unseen();
    if (!setup())
        return 0;
    wl_on = 0;
    SetRect(&clip_to, co.x + 150, co.y + 80, co.x + 250, co.y + 140);
    rectangles();
    movement();
    last_input();
    ends();
    hiding();
    dragging();
    ready();
    last_window();
    ClipCursor(NULL);
    while (ShowCursor(TRUE) < 1)
        ;
    ShowCursor(FALSE);
    end_other(&t2, &t2_thread);
    end_other(&kid, &kid_process);
    finish();
    return 0;
}
