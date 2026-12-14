/* Message boxes: a timer of this thread (which the box's modal loop
   dispatches) finds the box, prints what it is made of (classes, ids,
   texts, styles, the focus, the default id, the order of the buttons,
   the owner and whether it is disabled) and closes it: with Escape (as a
   key message for the box's IsDialogMessage), then WM_CLOSE, then a
   button's WM_COMMAND, whichever works first; the return value is
   printed. The layout is printed as relations (text above the buttons,
   the icon left of the text, a longer text giving a wider box...).
   Every button set, each of its buttons' return values, MB_DEFBUTTON1-4,
   MB_HELP (WM_HELP to the owner; MessageBoxIndirect's callback), the
   icons (MB_USERICON from this program's resources), MB_TOPMOST,
   MB_SYSTEMMODAL, MB_SETFOREGROUND, MB_RIGHT, MB_TASKMODAL without an
   owner, a missing caption and text, text and caption given as resource
   numbers, the ANSI calls, and the errors (a bad set, a bad owner).
   Sizes and positions are not printed (they depend on the font). */
// libs: user32 gdi32
#include "helpers/dlglog.h"

static HWND owner, other;
static int ticks;
static LONG last_w, last_h; /* the last box's client size (compared, not printed) */
static int click; /* -1: close the box by Escape, WM_CLOSE, then button 0; else click button `click` */
static int quiet; /* only close, print nothing */

static BOOL CALLBACK find(HWND h, LPARAM lp)
{
    char c[16];
    GetClassNameA(h, c, sizeof c);
    if (!strcmp(c, "#32770") && IsWindowVisible(h)) {
        *(HWND *)lp = h;
        return FALSE;
    }
    return TRUE;
}

static HWND button(HWND b, int n);

static HWND box(void)
{
    HWND b = NULL;
    EnumThreadWindows(GetCurrentThreadId(), find, (LPARAM)&b);
    return b;
}

static void describe(HWND b)
{
    DWORD saved = GetLastError(); /* (left as the box left it) */
    static int warned;
    /* On Windows another program can take the activation from the box
       (the host in use): the box then has no focus and no default look. */
    if ((!GetFocus() || GetActiveWindow() != b) && !warned) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: a message box lost the activation to another program on the host\n");
        warned = 1;
    }
    char t[128];
    GetWindowTextA(b, t, sizeof t);
    printf("  box: %s style %08lx ex %08lx caption '%s' owner %s", dl_nm(b), (unsigned long)GetWindowLongW(b, GWL_STYLE),
           (unsigned long)GetWindowLongW(b, GWL_EXSTYLE), t, dl_nm(GetWindow(b, GW_OWNER)));
    if (owner)
        printf(" (enabled %d)", IsWindowEnabled(owner));
    if (other)
        printf(" other window enabled %d", IsWindowEnabled(other));
    printf("\n");
    for (HWND c = GetWindow(b, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT)) {
        GetWindowTextA(c, t, sizeof t);
        printf("    %s style %08lx ex %08lx text '%s'", dl_nm(c), (unsigned long)GetWindowLongW(c, GWL_STYLE), (unsigned long)GetWindowLongW(c, GWL_EXSTYLE), t);
        if ((GetWindowLongW(c, GWL_STYLE) & 0x1F) == SS_ICON) {
            HICON i = (HICON)SendMessageW(c, STM_GETICON, 0, 0);
            const char *k = "other";
            if (!i)
                k = "none";
            else if (i == LoadIconW(NULL, (LPCWSTR)IDI_HAND))
                k = "IDI_HAND";
            else if (i == LoadIconW(NULL, (LPCWSTR)IDI_QUESTION))
                k = "IDI_QUESTION";
            else if (i == LoadIconW(NULL, (LPCWSTR)IDI_EXCLAMATION))
                k = "IDI_EXCLAMATION";
            else if (i == LoadIconW(NULL, (LPCWSTR)IDI_ASTERISK))
                k = "IDI_ASTERISK";
            else if (i == LoadIconW(GetModuleHandleW(NULL), MAKEINTRESOURCEW(300)))
                k = "the program's 300";
            printf(" icon %s", k);
        }
        printf("\n");
    }
    /* The buttons from left to right (positions compared, not printed). */
    printf("    left to right:");
    HWND done[8] = {0};
    for (int n = 0; n < 8; n++) {
        HWND best = NULL;
        LONG bx = 0;
        for (HWND c = GetWindow(b, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT)) {
            char cl[16];
            GetClassNameA(c, cl, sizeof cl);
            int used = 0;
            for (int k = 0; k < n; k++)
                used |= done[k] == c;
            RECT r;
            GetWindowRect(c, &r);
            if (!strcmp(cl, "Button") && !used && (!best || r.left < bx)) {
                best = c;
                bx = r.left;
            }
        }
        if (!best)
            break;
        done[n] = best;
        printf(" %d", GetDlgCtrlID(best));
    }
    printf("; focus %s defid %llx\n", dl_nm(GetFocus()), (unsigned long long)SendMessageW(b, DM_GETDEFID, 0, 0));

    /* The layout, as relations that do not depend on the font. */
    RECT cr, tr = {0}, ir = {0}, br;
    GetClientRect(b, &cr);
    last_w = cr.right;
    last_h = cr.bottom;
    HWND txt = GetDlgItem(b, 0xFFFF), ic = GetDlgItem(b, 20);
    GetWindowRect(txt, &tr);
    MapWindowPoints(NULL, b, (POINT *)&tr, 2);
    if (ic) {
        GetWindowRect(ic, &ir);
        MapWindowPoints(NULL, b, (POINT *)&ir, 2);
    }
    LONG top = -1, lo = 1 << 30, hi = 0;
    int row = 1;
    for (int k = 0; button(b, k); k++) {
        GetWindowRect(button(b, k), &br);
        MapWindowPoints(NULL, b, (POINT *)&br, 2);
        row &= top < 0 || br.top == top;
        top = br.top;
        lo = br.left < lo ? br.left : lo;
        hi = br.right > hi ? br.right : hi;
    }
    printf("    layout: text above the buttons %d, buttons in a row %d, nearer the right edge %d, inside %d", tr.bottom <= top, row,
           cr.right - hi <= lo, tr.left >= 0 && tr.right <= cr.right && hi <= cr.right && top + 1 < cr.bottom);
    if (ic)
        printf(", icon left of the text %d, icon above the buttons %d", ir.right <= tr.left, ir.bottom <= top);
    printf("\n");
    SetLastError(saved);
}

/* The n-th button in z-order. */
static HWND button(HWND b, int n)
{
    for (HWND c = GetWindow(b, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT)) {
        char cl[16];
        GetClassNameA(c, cl, sizeof cl);
        if (!strcmp(cl, "Button") && n-- == 0)
            return c;
    }
    return NULL;
}

/* A button pressed: the WM_COMMAND its click sends (BM_CLICK can fail on
   Windows when the box is not the active window, which another program
   on the host decides). */
static void press(HWND c)
{
    SendMessageW(GetParent(c), WM_COMMAND, MAKEWPARAM(GetDlgCtrlID(c), BN_CLICKED), (LPARAM)c);
}

static void tick_now(void);

/* The timer runs inside MessageBox's own message loop: what its calls
   leave in the thread's last error is not the box's (Windows's side once
   ended a box with 1400 from a window the timer looked at). */
static void CALLBACK tick(HWND h, UINT m, UINT_PTR id, DWORD t)
{
    DWORD e = GetLastError();
    tick_now();
    SetLastError(e);
}

static void tick_now(void)
{
    HWND b = box();
    if (!b)
        return;
    int n = ticks++;
    if (n == 0 && !quiet)
        describe(b);
    if (click >= 0) {
        if (n == 0) {
            HWND c = button(b, click);
            if (!quiet)
                printf("  pressing %s\n", dl_nm(c));
            press(c);
        }
        return;
    }
    if (n == 0) {
        HWND f = GetFocus();
        if (!quiet)
            printf("  Escape\n");
        PostMessageW(f ? f : b, WM_KEYDOWN, VK_ESCAPE, 1 | (MapVirtualKeyW(VK_ESCAPE, 0) << 16));
    } else if (n == 1) {
        if (!quiet)
            printf("  still open: WM_CLOSE\n");
        SendMessageW(b, WM_CLOSE, 0, 0);
    } else if (n == 2) {
        HWND c = button(b, 0);
        if (!quiet)
            printf("  still open: pressing %s\n", dl_nm(c));
        press(c);
    }
}

static UINT_PTR timer;

static void start(int how)
{
    ticks = 0;
    click = how;
    timer = SetTimer(NULL, 0, 40, tick);
}

static void stop(void)
{
    KillTimer(NULL, timer);
    MSG m;
    while (PeekMessageW(&m, NULL, WM_TIMER, WM_TIMER, PM_REMOVE))
        ;
}

static void show(const char *what, HWND o, const wchar_t *text, const wchar_t *caption, UINT type, int how)
{
    printf("== %s (type %x)\n", what, type);
    start(how);
    SetLastError(0);
    int r = MessageBoxW(o, text, caption, type);
    DWORD e = GetLastError();
    stop();
    /* (The last error is defined only when the call fails.) */
    if (r)
        printf("  returned %d\n", r);
    else
        printf("  returned %d (error %lu)\n", r, e);
}

static LRESULT CALLBACK ownerproc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_HELP) {
        HELPINFO *hi = (HELPINFO *)lp;
        printf("  owner WM_HELP %lld: size %u type %d ctrl %d item %s context %llu\n", (long long)wp, hi->cbSize, hi->iContextType, hi->iCtrlId,
               hi->hItemHandle == box() ? "the box" : "other", (unsigned long long)hi->dwContextId);
        return TRUE;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static void CALLBACK help(HELPINFO *hi)
{
    printf("  callback: size %u type %d ctrl %d item %s context %llu\n", hi->cbSize, hi->iContextType, hi->iCtrlId,
           hi->hItemHandle == box() ? "the box" : "other", (unsigned long long)hi->dwContextId);
}

/* MB_HELP: the Help button is clicked first (the box stays), then OK. */
static int help_ticks;
static void CALLBACK help_tick(HWND h, UINT m, UINT_PTR id, DWORD t)
{
    HWND b = box();
    if (!b)
        return;
    int n = help_ticks++;
    if (n == 0) {
        describe(b);
        printf("  pressing Help\n");
        press(GetDlgItem(b, IDHELP));
        printf("  box still there %d\n", IsWindow(b) && IsWindowVisible(b));
    } else if (n == 1) {
        press(button(b, 0));
    }
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    dl_watchdog(60000);
    HINSTANCE inst = GetModuleHandleW(NULL);
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = ownerproc;
    wc.hInstance = inst;
    wc.lpszClassName = L"Owner";
    RegisterClassW(&wc);
    owner = CreateWindowW(L"Owner", L"owner", WS_OVERLAPPEDWINDOW, 50, 50, 300, 200, NULL, NULL, inst, NULL);

    static const char *sets[] = {"MB_OK", "MB_OKCANCEL", "MB_ABORTRETRYIGNORE", "MB_YESNOCANCEL", "MB_YESNO", "MB_RETRYCANCEL", "MB_CANCELTRYCONTINUE"};
    static const int counts[] = {1, 2, 3, 3, 2, 2, 3};
    for (int s = 0; s < 7; s++) {
        show(sets[s], owner, L"Some text", L"Caption", s, -1);
        quiet = 1;
        printf("  each button:");
        for (int k = 0; k < counts[s]; k++) {
            start(k);
            int r = MessageBoxW(owner, L"x", L"y", s);
            stop();
            printf(" %d", r);
        }
        printf("\n");
        quiet = 0;
    }

    show("MB_DEFBUTTON2", owner, L"t", L"c", MB_YESNOCANCEL | MB_DEFBUTTON2, 1);
    show("MB_DEFBUTTON3", owner, L"t", L"c", MB_YESNOCANCEL | MB_DEFBUTTON3, 2);
    show("MB_DEFBUTTON4 with three buttons", owner, L"t", L"c", MB_YESNOCANCEL | MB_DEFBUTTON4, -1);
    show("MB_DEFBUTTON2 with one button", owner, L"t", L"c", MB_OK | MB_DEFBUTTON2, -1);

    printf("== MB_HELP\n");
    help_ticks = 0;
    timer = SetTimer(NULL, 0, 40, help_tick);
    int r = MessageBoxW(owner, L"t", L"c", MB_OKCANCEL | MB_HELP | MB_DEFBUTTON3);
    KillTimer(NULL, timer);
    printf("  returned %d\n", r);

    show("MB_ICONHAND", owner, L"t", L"c", MB_ICONHAND, 0);
    show("MB_ICONQUESTION", owner, L"t", L"c", MB_ICONQUESTION | MB_YESNO, 1);
    show("MB_ICONEXCLAMATION", owner, L"t", L"c", MB_ICONEXCLAMATION, 0);
    show("MB_ICONASTERISK", owner, L"t", L"c", MB_ICONASTERISK, 0);
    show("MB_TOPMOST", owner, L"t", L"c", MB_TOPMOST, 0);
    show("MB_SETFOREGROUND", owner, L"t", L"c", MB_SETFOREGROUND, 0);
    show("MB_RIGHT", owner, L"t", L"c", MB_RIGHT, 0);
    show("MB_SYSTEMMODAL", owner, L"t", L"c", MB_SYSTEMMODAL, 0);
    show("no caption, no text", owner, NULL, NULL, MB_OK, 0);
    show("tabs and lines", owner, L"one\ttwo\nthree && four &x", L"c", MB_OK, 0);
    show("short text", owner, L"t", L"c", MB_OK, 0);
    LONG w1 = last_w, h1 = last_h;
    show("long text", owner, L"A much longer line of text than the one before it, for a wider box", L"c", MB_OK, 0);
    printf("  wider than the short one %d, as tall %d\n", last_w > w1, last_h == h1);
    show("three lines", owner, L"t\nt\nt", L"c", MB_OK, 0);
    printf("  as wide as the short one %d, taller %d\n", last_w == w1, last_h > h1);

    printf("== no owner\n");
    other = CreateWindowW(L"Owner", L"other", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 60, 60, 200, 100, NULL, NULL, inst, NULL);
    HWND keep = owner;
    owner = NULL;
    show("MB_APPLMODAL, no owner", NULL, L"t", L"c", MB_OK, 0);
    show("MB_TASKMODAL, no owner", NULL, L"t", L"c", MB_OK | MB_TASKMODAL, 0);
    printf("  other window enabled after %d\n", IsWindowEnabled(other));
    DestroyWindow(other);
    other = NULL;
    owner = keep;

    printf("== MessageBoxA / MessageBoxExW\n");
    start(0);
    r = MessageBoxA(owner, "ANSI text", "ANSI caption", MB_OKCANCEL);
    stop();
    printf("  MessageBoxA returned %d\n", r);
    start(1);
    r = MessageBoxExW(owner, L"t", L"c", MB_YESNO, MAKELANGID(LANG_NEUTRAL, SUBLANG_DEFAULT));
    stop();
    printf("  MessageBoxExW returned %d\n", r);

    printf("== MessageBoxIndirect\n");
    MSGBOXPARAMSW p = {sizeof p};
    p.hwndOwner = owner;
    p.hInstance = inst;
    p.lpszText = MAKEINTRESOURCEW(401);
    p.lpszCaption = MAKEINTRESOURCEW(402);
    p.dwStyle = MB_OK | MB_USERICON;
    p.lpszIcon = MAKEINTRESOURCEW(300);
    start(0);
    r = MessageBoxIndirectW(&p);
    stop();
    printf("  returned %d\n", r);
    p.dwStyle = MB_OK | MB_HELP;
    p.dwContextHelpId = 1234;
    p.lpfnMsgBoxCallback = help;
    p.lpszText = L"with a callback";
    p.lpszCaption = L"c";
    help_ticks = 0;
    timer = SetTimer(NULL, 0, 40, help_tick);
    r = MessageBoxIndirectW(&p);
    KillTimer(NULL, timer);
    printf("  returned %d\n", r);
    p.lpfnMsgBoxCallback = NULL;
    help_ticks = 0;
    timer = SetTimer(NULL, 0, 40, help_tick);
    r = MessageBoxIndirectW(&p);
    KillTimer(NULL, timer);
    printf("  returned %d (no callback: WM_HELP to the owner)\n", r);
    MSGBOXPARAMSA pa = {sizeof pa};
    pa.hwndOwner = owner;
    pa.lpszText = "ANSI indirect";
    pa.lpszCaption = NULL;
    pa.dwStyle = MB_RETRYCANCEL;
    start(1);
    r = MessageBoxIndirectA(&pa);
    stop();
    printf("  MessageBoxIndirectA returned %d\n", r);

    printf("== errors\n");
    SetLastError(0);
    r = MessageBoxW(owner, L"t", L"c", 7);
    DWORD e = GetLastError();
    printf("type 7: %d (error %lu) box %d\n", r, e, box() != NULL);
    SetLastError(0);
    r = MessageBoxW(owner, L"t", L"c", 0xF);
    e = GetLastError();
    printf("type 0xF: %d (error %lu)\n", r, e);
    SetLastError(0);
    r = MessageBoxW((HWND)(ULONG_PTR)0x123456, L"t", L"c", MB_OK);
    e = GetLastError();
    printf("bad owner: %d (error %lu)\n", r, e);

    DestroyWindow(owner);
    printf("done\n");
    return 0;
}
