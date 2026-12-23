/* Menus being used: the messages a window gets, in order, while
   TrackPopupMenu(Ex) runs and while its menu bar and system menu are
   used from the keyboard (SC_KEYMENU from DefWindowProc for Alt and F10,
   or sent), with their return values and the commands they post.

   Keys are posted to the window before the menu starts, so that the menu
   loop takes them in order: WM_KEYDOWN/WM_KEYUP pairs for the navigation
   keys and WM_CHAR for letters (a WM_CHAR made by TranslateMessage from a
   posted key would go after the keys posted behind it). The test makes no
   input of its own, but Windows's menu loop takes keys only for the
   foreground thread: on Windows the test runs only when nobody has used
   the host's mouse or keyboard for 3 s, and holds the foreground for its
   window; if not, or if someone uses them before its last case is over (a
   mouse over a menu selects items), it tells the harness not to compare
   the run. A timer ends a menu that does not end by itself (EndMenu) and
   says so.

   WM_ENTERIDLE is printed only in the one case made to wait for it (how
   often it comes depends on timing). */
// libs: user32 gdi32
#include "helpers/menulog.h"

static HWND w;
static int stopped, print_idle, dump_on_popup, keep_close;

static void stop(const char *why)
{
    if (!stopped)
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: %s\n", why);
    stopped = 1;
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_ENTERIDLE && !print_idle)
        return 0;
    if (m == WM_CLOSE && keep_close) {
        wl_printf("  %s WM_CLOSE\n", wl(h));
        return 0;
    }
    LRESULT r = ml_common(h, m, wp, lp, 0);
    if (m == WM_INITMENUPOPUP && dump_on_popup && wl_on) {
        int on = wl_on;
        wl_on = 0;
        ml_dump((HMENU)wp, 0);
        wl_on = on;
    }
    return r;
}

static void post(UINT m, WPARAM wp, LPARAM lp)
{
    PostMessageA(w, m, wp, lp);
}

static void key(UINT vk)
{
    post(WM_KEYDOWN, vk, 1);
    post(WM_KEYUP, vk, 0xC0000001);
}

static void chr(char c)
{
    post(WM_CHAR, (WPARAM)(unsigned char)c, 1);
}

/* Dispatches what is queued (no translation), printing what comes. */
static void drain(void)
{
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
        if (m.message == WM_TIMER && m.hwnd == NULL) {
            DispatchMessageA(&m);
            continue;
        }
        DispatchMessageA(&m);
    }
}

static VOID CALLBACK too_long(HWND h, UINT m, UINT_PTR id, DWORD t)
{
    (void)h, (void)m, (void)t;
    KillTimer(NULL, id);
    stop("a menu did not end (the test may not have the foreground)");
    EndMenu();
}

static UINT_PTR guard;

/* Starts a case: the window must hold the foreground. */
static int begin(const char *what)
{
    drain();
    if (stopped)
        return 0;
    if (GetForegroundWindow() != w) {
        stop("the test lost the foreground (someone is using the desktop)");
        return 0;
    }
    printf("-- %s\n", what);
    guard = SetTimer(NULL, 0, 3000, too_long);
    return 1;
}

static void end(void)
{
    KillTimer(NULL, guard);
    drain();
    if (GetForegroundWindow() != w)
        stop("the test lost the foreground (someone is using the desktop)");
    if (ml_disturbed())
        stop("someone used the host's mouse or keyboard during the test");
}

static void track(HMENU m, UINT flags, const char *what)
{
    SetLastError(0);
    BOOL r = TrackPopupMenu(m, flags, 200, 150, 0, w, NULL);
    DWORD e = GetLastError();
    printf("  %s: %d (error %lu)\n", what, r, e);
}

static void keymenu(WPARAM c)
{
    LRESULT r = SendMessageA(w, WM_SYSCOMMAND, SC_KEYMENU, c);
    printf("  SC_KEYMENU '%c' returned %lld\n", c ? (int)c : '0', (long long)r);
}

static UINT popcount;
static HMENU popmenu;

/* The widest item text of menu `m` in the menu font (without '&' and
   what follows a tab): a text menu's width is printed less this, since
   OpOS's font is not Windows's. */
static long widest_text(HMENU m)
{
    NONCLIENTMETRICSA nc = {sizeof nc};
    SystemParametersInfoA(SPI_GETNONCLIENTMETRICS, sizeof nc, &nc, 0);
    HFONT f = CreateFontIndirectA(&nc.lfMenuFont);
    HDC dc = GetDC(NULL);
    HGDIOBJ old = SelectObject(dc, f);
    long widest = 0;
    for (int i = 0; i < GetMenuItemCount(m); i++) {
        char s[64], t[64];
        int n = GetMenuStringA(m, (UINT)i, s, sizeof s, MF_BYPOSITION), k = 0;
        for (int j = 0; j < n && s[j] != '\t'; j++)
            if (s[j] != '&')
                t[k++] = s[j];
        SIZE z = {0, 0};
        if (k)
            GetTextExtentPoint32A(dc, t, k, &z);
        if (z.cx > widest)
            widest = z.cx;
    }
    SelectObject(dc, old);
    ReleaseDC(NULL, dc);
    DeleteObject(f);
    return widest;
}

static VOID CALLBACK rects(HWND h, UINT m, UINT_PTR id, DWORD t)
{
    (void)h, (void)m, (void)t;
    KillTimer(NULL, id);
    HWND p = FindWindowA("#32768", NULL);
    RECT pr;
    GetWindowRect(p, &pr);
    if (popcount)
        printf("  popup window %ld x %ld at %ld %ld, style %08lx ex %08lx\n", pr.right - pr.left, pr.bottom - pr.top, pr.left, pr.top,
               (unsigned long)GetWindowLongA(p, GWL_STYLE), (unsigned long)GetWindowLongA(p, GWL_EXSTYLE));
    else
        printf("  popup window (widest text + %ld) x %ld at %ld %ld, style %08lx ex %08lx\n", pr.right - pr.left - widest_text(popmenu),
               pr.bottom - pr.top, pr.left, pr.top, (unsigned long)GetWindowLongA(p, GWL_STYLE), (unsigned long)GetWindowLongA(p, GWL_EXSTYLE));
    for (UINT i = 0; i < popcount; i++) {
        RECT r;
        BOOL ok = GetMenuItemRect(w, popmenu, i, &r);
        printf("    item %u: %d %ld %ld %ld %ld\n", i, ok, r.left - pr.left, r.top - pr.top, r.right - pr.left, r.bottom - pr.top);
    }
    char cls[32];
    GetClassNameA(p, cls, sizeof cls);
    printf("  class %s, owner %s, %s\n", cls, wl(GetWindow(p, GW_OWNER)), IsWindowVisible(p) ? "visible" : "hidden");
    EndMenu();
}

static void popups(void)
{
    HMENU pop = CreatePopupMenu(), sub = CreatePopupMenu();
    ml_add(pop, "pop");
    ml_add(sub, "sub");
    AppendMenuA(pop, MF_STRING, 101, "&One");
    AppendMenuA(pop, MF_STRING, 102, "&Two");
    AppendMenuA(sub, MF_STRING, 201, "&Alpha");
    AppendMenuA(sub, MF_STRING, 202, "&Beta");
    AppendMenuA(pop, MF_POPUP, (UINT_PTR)sub, "&Sub");
    AppendMenuA(pop, MF_SEPARATOR, 0, NULL);
    AppendMenuA(pop, MF_STRING | MF_GRAYED, 103, "&Gray");
    AppendMenuA(pop, MF_STRING, 104, "T&wo again");

    if (begin("down, down, enter (TPM_RETURNCMD)")) {
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_RETURN);
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    if (begin("down, down, enter")) {
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_RETURN);
        track(pop, 0, "TrackPopupMenu");
        end();
    }
    if (begin("escape (TPM_RETURNCMD)")) {
        key(VK_ESCAPE);
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    if (begin("escape")) {
        key(VK_ESCAPE);
        track(pop, 0, "TrackPopupMenu");
        end();
    }
    if (begin("down x4 (over the separator to the grayed item), enter, escape")) {
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_RETURN);
        key(VK_ESCAPE);
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    if (begin("up (wraps to the last), up, enter")) {
        key(VK_UP);
        key(VK_UP);
        key(VK_RETURN);
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    if (begin("down x3, right (opens the submenu), down, enter")) {
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_RIGHT);
        key(VK_DOWN);
        key(VK_RETURN);
        track(pop, 0, "TrackPopupMenu");
        end();
    }
    if (begin("down x3, enter (opens the submenu), left, escape")) {
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_RETURN);
        key(VK_LEFT);
        key(VK_ESCAPE);
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    if (begin("char t (mouse mode)")) {
        chr('t');
        track(pop, 0, "TrackPopupMenu");
        end();
    }
    if (begin("down, char T")) {
        key(VK_DOWN);
        chr('T');
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    if (begin("char w (two items share it? no: T&wo again), char s, char b")) {
        chr('w');
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    if (begin("char s (submenu), char b")) {
        chr('s');
        chr('b');
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    if (begin("char g (grayed item's mnemonic), escape")) {
        chr('g');
        key(VK_ESCAPE);
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    if (begin("char x: WM_MENUCHAR, DefWindowProc's answer, escape")) {
        chr('x');
        key(VK_ESCAPE);
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    ml_menuchar = MAKELRESULT(1, MNC_EXECUTE);
    if (begin("char x answered MNC_EXECUTE 1")) {
        chr('x');
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    ml_menuchar = MAKELRESULT(5, MNC_SELECT);
    if (begin("char x answered MNC_SELECT 5, enter")) {
        chr('x');
        key(VK_RETURN);
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    ml_menuchar = MAKELRESULT(0, MNC_CLOSE);
    if (begin("char x answered MNC_CLOSE")) {
        chr('x');
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    ml_menuchar = -1;
    if (begin("TPM_NONOTIFY: down, enter")) {
        key(VK_DOWN);
        key(VK_RETURN);
        track(pop, TPM_NONOTIFY, "TrackPopupMenu");
        end();
    }
    if (begin("TPM_NONOTIFY | TPM_RETURNCMD: down, enter")) {
        key(VK_DOWN);
        key(VK_RETURN);
        track(pop, TPM_NONOTIFY | TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    if (begin("TrackPopupMenuEx with an exclusion rectangle: home, end, enter")) {
        key(VK_HOME);
        key(VK_END);
        key(VK_RETURN);
        TPMPARAMS tp = {sizeof tp, {150, 140, 250, 160}};
        SetLastError(0);
        BOOL r = TrackPopupMenuEx(pop, TPM_RETURNCMD | TPM_VERTICAL, 200, 150, w, &tp);
        DWORD e = GetLastError();
        printf("  TrackPopupMenuEx: %d (error %lu)\n", r, e);
        end();
    }
    {
        MENUINFO mi = {sizeof mi};
        mi.fMask = MIM_STYLE;
        mi.dwStyle = MNS_NOTIFYBYPOS;
        SetMenuInfo(pop, &mi);
        if (begin("MNS_NOTIFYBYPOS: down, down, enter")) {
            key(VK_DOWN);
            key(VK_DOWN);
            key(VK_RETURN);
            track(pop, 0, "TrackPopupMenu");
            end();
        }
        mi.dwStyle = 0;
        SetMenuInfo(pop, &mi);
    }
    print_idle = 1;
    if (begin("nothing pressed: the menu waits (WM_ENTERIDLE) until EndMenu")) {
        SetTimer(NULL, 0, 300, rects);
        popmenu = pop;
        popcount = 0;
        track(pop, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    print_idle = 0;

    printf("-- errors\n");
    SetLastError(0);
    BOOL r = TrackPopupMenu((HMENU)12345, 0, 200, 150, 0, w, NULL);
    DWORD e = GetLastError();
    printf("  not a menu: %d (error %lu)\n", r, e);
    SetLastError(0);
    r = TrackPopupMenu(pop, 0, 200, 150, 0, (HWND)12345, NULL);
    e = GetLastError();
    printf("  not a window: %d (error %lu)\n", r, e);
    SetLastError(0);
    r = TrackPopupMenu(pop, 0, 200, 150, 0, NULL, NULL);
    e = GetLastError();
    printf("  no window: %d (error %lu)\n", r, e);
    SetLastError(0);
    r = EndMenu();
    e = GetLastError();
    printf("  EndMenu with no menu: %d (error %lu)\n", r, e);

    /* Owner-drawn items: what they are measured and drawn with, and where
       they go. */
    HMENU od = CreatePopupMenu();
    ml_add(od, "od");
    AppendMenuA(od, MF_OWNERDRAW, 301, (LPCSTR)ML_OD(80, 10));
    AppendMenuA(od, MF_OWNERDRAW, 302, (LPCSTR)ML_OD(33, 12));
    AppendMenuA(od, MF_OWNERDRAW | MF_MENUBREAK, 303, (LPCSTR)ML_OD(40, 20));
    AppendMenuA(od, MF_OWNERDRAW, 304, (LPCSTR)ML_OD(50, 5));
    AppendMenuA(od, MF_OWNERDRAW | MF_MENUBARBREAK, 305, (LPCSTR)ML_OD(30, 8));
    if (begin("owner-drawn items")) {
        popmenu = od;
        popcount = 5;
        SetTimer(NULL, 0, 300, rects);
        track(od, TPM_RETURNCMD, "TrackPopupMenu");
        end();
    }
    /* Where menus are animated, Windows may draw every item (WM_DRAWITEM,
       ODA_DRAWENTIRE) before it takes the first key, or not: the same
       program did both on one host, always 0.3 s or more after another
       menu, seldom right after one. TPM_NOANIMATION: never. */
    if (begin("owner-drawn items, TPM_NOANIMATION: down, down, enter")) {
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_RETURN);
        track(od, TPM_RETURNCMD | TPM_NOANIMATION, "TrackPopupMenu");
        end();
    }
    DestroyMenu(od);
    HMENU one = CreatePopupMenu();
    ml_add(one, "one");
    AppendMenuA(one, MF_OWNERDRAW, 1, (LPCSTR)ML_OD(10, 10));
    if (begin("one owner-drawn item, aligned right and bottom")) {
        popmenu = one;
        popcount = 1;
        SetTimer(NULL, 0, 300, rects);
        SetLastError(0);
        BOOL r2 = TrackPopupMenu(one, TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_BOTTOMALIGN, 200, 150, 0, w, NULL);
        DWORD e2 = GetLastError();
        printf("  TrackPopupMenu: %d (error %lu)\n", r2, e2);
        end();
    }
    if (begin("one owner-drawn item, centred")) {
        popmenu = one;
        popcount = 1;
        SetTimer(NULL, 0, 300, rects);
        SetLastError(0);
        BOOL r2 = TrackPopupMenu(one, TPM_RETURNCMD | TPM_CENTERALIGN | TPM_VCENTERALIGN, 200, 150, 0, w, NULL);
        DWORD e2 = GetLastError();
        printf("  TrackPopupMenu: %d (error %lu)\n", r2, e2);
        end();
    }
    DestroyMenu(one);
    DestroyMenu(pop);
}

static void bar(void)
{
    HMENU b = CreateMenu(), file = CreatePopupMenu(), edit = CreatePopupMenu(), recent = CreatePopupMenu();
    ml_add(b, "bar");
    ml_add(file, "file");
    ml_add(edit, "edit");
    ml_add(recent, "recent");
    AppendMenuA(file, MF_STRING, 101, "&New\tCtrl+N");
    AppendMenuA(file, MF_STRING, 102, "&Open...");
    AppendMenuA(recent, MF_STRING, 111, "&1 a.txt");
    AppendMenuA(recent, MF_STRING, 112, "&2 b.txt");
    AppendMenuA(file, MF_POPUP, (UINT_PTR)recent, "&Recent");
    AppendMenuA(file, MF_SEPARATOR, 0, NULL);
    AppendMenuA(file, MF_STRING, 103, "E&xit");
    AppendMenuA(edit, MF_STRING, 201, "&Undo");
    AppendMenuA(edit, MF_STRING, 202, "Cu&t");
    AppendMenuA(b, MF_POPUP, (UINT_PTR)file, "&File");
    AppendMenuA(b, MF_POPUP, (UINT_PTR)edit, "&Edit");
    AppendMenuA(b, MF_STRING, 301, "&Go");
    AppendMenuA(b, MF_STRING | MF_GRAYED, 302, "&Never");
    wl_on = 0;
    SetMenu(w, b);
    drain();
    wl_on = 1;
    HMENU sys = GetSystemMenu(w, FALSE);
    ml_add(sys, "sys");

    if (begin("SC_KEYMENU 0, down, down, enter")) {
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_RETURN);
        keymenu(0);
        end();
    }
    if (begin("SC_KEYMENU e, down, enter")) {
        key(VK_DOWN);
        key(VK_RETURN);
        keymenu('e');
        end();
    }
    if (begin("SC_KEYMENU 0, right, right, enter (an item of the bar)")) {
        key(VK_RIGHT);
        key(VK_RIGHT);
        key(VK_RETURN);
        keymenu(0);
        end();
    }
    if (begin("SC_KEYMENU f, right, left, escape, escape")) {
        key(VK_RIGHT);
        key(VK_LEFT);
        key(VK_ESCAPE);
        key(VK_ESCAPE);
        keymenu('f');
        end();
    }
    if (begin("SC_KEYMENU f, char r (submenu), char 2")) {
        chr('r');
        chr('2');
        keymenu('f');
        end();
    }
    if (begin("SC_KEYMENU f, down x3, right, right (next bar item), escape, escape")) {
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_DOWN);
        key(VK_RIGHT);
        key(VK_RIGHT);
        key(VK_ESCAPE);
        key(VK_ESCAPE);
        keymenu('f');
        end();
    }
    if (begin("SC_KEYMENU f, up (wraps), enter")) {
        key(VK_UP);
        key(VK_RETURN);
        keymenu('f');
        end();
    }
    if (begin("SC_KEYMENU q (no such mnemonic)")) {
        keymenu('q');
        end();
    }
    if (begin("SC_KEYMENU n (a grayed item of the bar)")) {
        key(VK_ESCAPE);
        keymenu('n');
        end();
    }
    if (begin("SC_KEYMENU 0, char g")) {
        chr('g');
        keymenu(0);
        end();
    }
    if (begin("SC_KEYMENU 0, char x (no such mnemonic), escape")) {
        chr('x');
        key(VK_ESCAPE);
        keymenu(0);
        end();
    }
    if (begin("SC_KEYMENU 0, left, left (wraps to Never), enter, escape")) {
        key(VK_LEFT);
        key(VK_LEFT);
        key(VK_RETURN);
        key(VK_ESCAPE);
        keymenu(0);
        end();
    }
    if (begin("Alt pressed and released (DefWindowProc), down, escape, escape")) {
        post(WM_SYSKEYDOWN, VK_MENU, 0x20380001);
        post(WM_SYSKEYUP, VK_MENU, 0xC0380001);
        key(VK_DOWN);
        key(VK_ESCAPE);
        key(VK_ESCAPE);
        end();
    }
    if (begin("F10 pressed and released (DefWindowProc), escape")) {
        post(WM_SYSKEYDOWN, VK_F10, 0x00440001);
        post(WM_SYSKEYUP, VK_F10, 0xC0440001);
        key(VK_ESCAPE);
        end();
    }
    if (begin("Alt+F (WM_SYSCHAR to DefWindowProc), escape, escape")) {
        post(WM_SYSCHAR, 'f', 0x20210001);
        key(VK_ESCAPE);
        key(VK_ESCAPE);
        end();
    }
    dump_on_popup = 1;
    if (begin("SC_KEYMENU space (the system menu), escape, escape")) {
        key(VK_ESCAPE);
        key(VK_ESCAPE);
        keymenu(' ');
        end();
    }
    if (begin("SC_KEYMENU 0, left (the system menu), down, escape, escape, escape")) {
        key(VK_LEFT);
        key(VK_DOWN);
        key(VK_ESCAPE);
        key(VK_ESCAPE);
        key(VK_ESCAPE);
        keymenu(0);
        end();
    }
    if (begin("system menu: char x (maximize)")) {
        chr('x');
        keymenu(' ');
        end();
    }
    if (begin("system menu of the maximized window: escape, escape")) {
        key(VK_ESCAPE);
        key(VK_ESCAPE);
        keymenu(' ');
        end();
    }
    if (begin("system menu: char r (restore)")) {
        chr('r');
        keymenu(' ');
        end();
    }
    keep_close = 1;
    if (begin("system menu: char c (close)")) {
        chr('c');
        keymenu(' ');
        end();
    }
    if (begin("system menu: up (from Restore, wraps to Close), enter")) {
        key(VK_UP);
        key(VK_RETURN);
        keymenu(' ');
        end();
    }
    dump_on_popup = 0;
    if (begin("a menu ended by EndMenu from a timer")) {
        SetTimer(NULL, 0, 300, (TIMERPROC)EndMenu);
        print_idle = 1;
        keymenu('f');
        print_idle = 0;
        end();
    }
    wl_on = 0;
    SetMenu(w, NULL);
    drain();
    wl_on = 1;
    if (begin("no menu bar: SC_KEYMENU 0, down, escape, escape")) {
        key(VK_DOWN);
        key(VK_ESCAPE);
        key(VK_ESCAPE);
        keymenu(0);
        end();
    }
    if (begin("no menu bar: SC_KEYMENU a")) {
        keymenu('a');
        end();
    }
    DestroyMenu(b);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    /* Nobody has used the mouse or keyboard for 3 s. */
    DWORD began = GetTickCount();
    for (;;) {
        ml_watch();
        if (GetTickCount() - ml_input_time >= 3000)
            break;
        if (GetTickCount() - began > 4000) {
            stop("someone is using the host's mouse or keyboard");
            return 0;
        }
        Sleep(100);
    }
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = proc;
    wc.hCursor = LoadCursorA(NULL, (LPCSTR)IDC_ARROW);
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    wc.lpszClassName = "MenuTrack";
    RegisterClassA(&wc);
    wl_on = 0;
    w = CreateWindowExA(WS_EX_TOPMOST, "MenuTrack", "w", WS_OVERLAPPEDWINDOW, 100, 100, 400, 300, NULL, NULL, NULL, "w");
    ShowWindow(w, SW_SHOW);
    SetForegroundWindow(w);
    UpdateWindow(w);
    drain();
    wl_on = 1;
    if (GetForegroundWindow() != w)
        stop("the test could not take the foreground");
    ml_only_menus = 1;
    ml_mask_noaccel = 1;
    popups();
    bar();
    wl_on = 0;
    DestroyWindow(w);
    printf("done\n");
    return 0;
}
