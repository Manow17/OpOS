/* What windows do when the screen has another size, on a machine whose
   screen can (xtask/src/gpu/modes.rs starts it; Windows never runs it).

   winsizes check     without the desktop: windows of each kind, sizes set
                      with ChangeDisplaySettings, where the windows are
                      then, what they were told, a size lent to a program
                      that ends, the size the registry keeps. It leaves
                      1024x768 there.
   winsizes lend W H  sets a size for as long as it runs, and ends.
   winsizes show      opens a maximized window, a snapped one, one at the
                      bottom right and one wider than every screen, and
                      paints them until they close.
   winsizes repaint   has every window on the screen painted anew.
   winsizes settings  works Settings' Display page as a person would:
                      tries a size, goes back, tries it again, keeps it.

   It prints "winsizes: ..." lines: a line for each thing that is wrong,
   then "winsizes: MODE done, N wrong"; the exit code is N. */
// libs: user32 gdi32
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <windows.h>

/* OpOS's own: snaps a window, by the arrow key in lParam. */
#define SC_SNAP 0xF1E0

static int wrong;

static void say(const char *fmt, ...)
{
    char b[256] = "winsizes: ";
    DWORD w;
    va_list a;
    va_start(a, fmt);
    vsnprintf(b + 10, sizeof b - 13, fmt, a);
    va_end(a);
    strcat(b, "\r\n");
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), b, (DWORD)strlen(b), &w, NULL);
}

static void check(int ok, const char *what, HWND h)
{
    RECT r = {0};
    if (ok) return;
    if (h) GetWindowRect(h, &r);
    say("wrong: %s (screen %dx%d, window %ld,%ld-%ld,%ld)", what, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), r.left, r.top, r.right, r.bottom);
    wrong++;
}

static int is(HWND h, int l, int t, int r, int b)
{
    RECT w;
    GetWindowRect(h, &w);
    return w.left == l && w.top == t && w.right == r && w.bottom == b;
}

/* -------------------------------------------------------------- windows */

static int told, told_wrong, area_told;
static HWND big;

/* The client area of a maximized window is the work area less a caption. */
static int fills(HWND h)
{
    RECT a, c;
    POINT p = {0, 0};
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &a, 0);
    GetClientRect(h, &c);
    ClientToScreen(h, &p);
    return IsZoomed(h) && p.x == a.left && c.right == a.right - a.left && p.y + c.bottom == a.bottom;
}

static void paint(HWND h)
{
    PAINTSTRUCT ps;
    RECT c;
    HDC dc = BeginPaint(h, &ps);
    HBRUSH page = CreateSolidBrush(RGB(0xF4, 0xF5, 0xF8)), bar = CreateSolidBrush(RGB(0x1E, 0x8C, 0x8A));
    GetClientRect(h, &c);
    FillRect(dc, &c, page);
    /* Bars along the bottom and the right edge: a picture of an old size
       would not have them there. */
    RECT low = {0, c.bottom - 12, c.right, c.bottom}, right = {c.right - 12, 0, c.right, c.bottom};
    FillRect(dc, &low, bar);
    FillRect(dc, &right, bar);
    for (int x = 20; x + 60 < c.right - 12; x += 80) {
        RECT tile = {x, 20, x + 60, 60};
        FillRect(dc, &tile, bar);
    }
    DeleteObject(page);
    DeleteObject(bar);
    EndPaint(h, &ps);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    static int open;
    switch (m) {
    case WM_CREATE:
        open++;
        break;
    case WM_ERASEBKGND:
        return 1;
    case WM_PAINT:
        paint(h);
        return 0;
    case WM_DISPLAYCHANGE:
        told++;
        if (wp != 32 || LOWORD(lp) != GetSystemMetrics(SM_CXSCREEN) || HIWORD(lp) != GetSystemMetrics(SM_CYSCREEN)) told_wrong++;
        /* The window is where it belongs before its procedure hears of it. */
        if (h == big && !fills(h)) told_wrong++;
        break;
    case WM_SETTINGCHANGE:
        area_told += wp == SPI_SETWORKAREA;
        break;
    case WM_DESTROY:
        if (--open == 0) PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static HWND window(const WCHAR *name, int x, int y, int w, int h, DWORD style)
{
    return CreateWindowExW(0, L"winsizes", name, style, x, y, w, h, NULL, NULL, GetModuleHandleW(NULL), NULL);
}

static void pump(DWORD ms)
{
    DWORD end = GetTickCount() + ms;
    MSG m;
    for (;;) {
        while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) DispatchMessageW(&m);
        if ((LONG)(end - GetTickCount()) <= 0) return;
        MsgWaitForMultipleObjects(0, NULL, FALSE, end - GetTickCount(), QS_ALLINPUT);
    }
}

/* ---------------------------------------------------------------- modes */

static LONG set(int w, int h, DWORD flags)
{
    DEVMODEW d;
    memset(&d, 0, sizeof d);
    d.dmSize = sizeof d;
    d.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT;
    d.dmPelsWidth = w;
    d.dmPelsHeight = h;
    return ChangeDisplaySettingsW(&d, flags);
}

static int size_is(int w, int h)
{
    return GetSystemMetrics(SM_CXSCREEN) == w && GetSystemMetrics(SM_CYSCREEN) == h;
}

static DWORD run(const char *arguments)
{
    char line[MAX_PATH + 64];
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    DWORD code = 99;
    line[0] = '"';
    GetModuleFileNameA(NULL, line + 1, MAX_PATH);
    strcat(line, "\" ");
    strcat(line, arguments);
    if (!CreateProcessA(NULL, line, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) return code;
    WaitForSingleObject(pi.hProcess, 20000);
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return code;
}

static void check_mode(void)
{
    enum { W = 1280, H = 800 };
    const DWORD over = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
    HWND corner, near_by, left, right, half, low, child;
    HDC dc = GetDC(NULL);
    RECT area, r;
    DEVMODEW d;
    BYTE tv[512] = {0}; /* a VIDEOPARAMETERS, and more */

    check(set(W, H, 0) == DISP_CHANGE_SUCCESSFUL && size_is(W, H), "1280x800 is set", NULL);
    big = window(L"big", 100, 100, 400, 300, over);
    ShowWindow(big, SW_MAXIMIZE);
    corner = window(L"corner", W - 300, H - 200, 280, 180, over);
    near_by = window(L"near", 20, 30, 200, 150, over);
    left = window(L"left", -5000, 10, 200, 150, over);
    right = window(L"right", W + 200, 10, 200, 150, over);
    half = window(L"half", 200, 200, 300, 200, over);
    low = window(L"low", W - 300, H - 200, 280, 180, over);
    child = CreateWindowExW(0, L"winsizes", L"child", WS_CHILD | WS_VISIBLE, 5000, 5, 20, 20, near_by, NULL, NULL, NULL);
    SendMessageW(half, WM_SYSCOMMAND, SC_SNAP, VK_LEFT);
    ShowWindow(low, SW_MINIMIZE);
    pump(100);
    check(fills(big), "the maximized window fills the screen", big);
    told = 0;

    /* smaller */
    check(set(800, 600, 0) == DISP_CHANGE_SUCCESSFUL && size_is(800, 600), "800x600 is set", NULL);
    check(told == 7 && told_wrong == 0, "each top-level window is told once, before the call returns", NULL);
    check(fills(big), "the maximized window fills the smaller screen", big);
    check(is(corner, 800 - 280, 600 - 180, 800, 600), "the window that was in the corner comes in", corner);
    check(is(near_by, 20, 30, 220, 180), "a window that is on the screen stays", near_by);
    check(is(left, -5000, 10, -4800, 160) && is(right, W + 200, 10, W + 400, 160), "windows put outside the screen stay there", right);
    /* (Its frame reaches as far over one end as over the other.) */
    GetWindowRect(half, &r);
    check(r.left + r.right == 400 && r.bottom >= 600, "the snapped window has half of the smaller screen", half);
    GetWindowRect(child, &r);
    check(r.left > 5000, "a child stays where its parent has it", child);
    ShowWindow(low, SW_RESTORE);
    check(is(low, 800 - 280, 600 - 180, 800, 600), "a minimized window is restored on the screen", low);
    check(GetDeviceCaps(dc, HORZRES) == 800 && GetDeviceCaps(dc, VERTRES) == 600, "a device context from before knows the size", NULL);
    SetCursorPos(5000, 5000);
    GetCursorPos((POINT *)&r);
    check(r.left == 799 && r.top == 599, "the cursor stays on the screen", NULL);

    /* larger */
    told = 0;
    check(set(1920, 1080, 0) == DISP_CHANGE_SUCCESSFUL && size_is(1920, 1080), "1920x1080 is set", NULL);
    check(told == 7 && told_wrong == 0, "each is told of the larger one", NULL);
    check(fills(big), "the maximized window fills the larger screen", big);
    check(is(corner, 800 - 280, 600 - 180, 800, 600), "the window that came in stays", corner);
    GetWindowRect(half, &r);
    check(r.left + r.right == 960 && r.bottom >= 1080, "the snapped window has half of the larger screen", half);
    told = 0;
    check(set(1920, 1080, 0) == DISP_CHANGE_SUCCESSFUL && told == 0, "the same size again tells nobody", NULL);

    /* the work area */
    SetRect(&area, 0, 0, 1920, 1000);
    check(SystemParametersInfoW(SPI_SETWORKAREA, 0, &area, SPIF_SENDCHANGE), "the work area is set", NULL);
    check(area_told == 7 && fills(big), "the maximized window leaves its room", big);
    set(1024, 768, 0);
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &area, 0);
    check(area.right == 1024 && area.bottom == 768, "the work area is on the smaller screen", NULL);
    check(fills(big), "the maximized window is, too", big);

    /* a size on loan: nothing is kept yet, so the registry's is the one that
       comes back */
    memset(&d, 0, sizeof d);
    check(set(800, 600, CDS_FULLSCREEN) == DISP_CHANGE_SUCCESSFUL && size_is(800, 600), "a size is borrowed", NULL);
    check(EnumDisplaySettingsW(NULL, ENUM_REGISTRY_SETTINGS, &d) && d.dmPelsWidth == 1024 && d.dmPelsHeight == 768, "the registry has not the borrowed size", NULL);
    set(1024, 768, 0);
    check(run("lend 800 600") == 0, "the program that borrows a size", NULL);
    for (int i = 0; i < 50 && !size_is(1024, 768); i++) pump(100);
    check(size_is(1024, 768), "the size comes back when its program ends", NULL);
    pump(100);
    check(fills(big), "the maximized window has it back", big);

    /* the registry */
    check(set(1024, 768, CDS_UPDATEREGISTRY) == DISP_CHANGE_SUCCESSFUL, "1024x768 is kept", NULL);
    check(set(W, H, 0) == DISP_CHANGE_SUCCESSFUL, "1280x800 is set again", NULL);
    ChangeDisplaySettingsExW(NULL, NULL, NULL, CDS_VIDEOPARAMETERS, tv);
    check(size_is(W, H), "a question about television changes no mode", NULL);
    EnumDisplaySettingsW(NULL, ENUM_CURRENT_SETTINGS, &d);
    d.dmFields |= DM_DISPLAYORIENTATION;
    check(ChangeDisplaySettingsW(&d, CDS_TEST) == DISP_CHANGE_SUCCESSFUL, "the mode there is can be set", NULL);
    d.dmDisplayOrientation = DMDO_180;
    check(ChangeDisplaySettingsW(&d, CDS_TEST) == DISP_CHANGE_BADMODE, "the screen cannot be turned", NULL);
    memset(&d, 0, sizeof d);
    check(EnumDisplaySettingsW(NULL, ENUM_REGISTRY_SETTINGS, &d) && d.dmPelsWidth == 1024 && d.dmPelsHeight == 768, "the registry keeps 1024x768", NULL);
    check(ChangeDisplaySettingsW(NULL, 0) == DISP_CHANGE_SUCCESSFUL && size_is(1024, 768), "no mode is the registry's", NULL);
    check(set(W, H, 0) == DISP_CHANGE_SUCCESSFUL, "1280x800 is set at the end", NULL);
    ReleaseDC(NULL, dc);
}

/* ------------------------------------------------------------- Settings */

enum { ID_SIZE = 460, ID_APPLY, ID_KEEP, ID_UNDO };

/* Chooses a size in the page's list, which has the modes in their order. */
static int choose(HWND s, DWORD w, DWORD h)
{
    HWND list = GetDlgItem(s, ID_SIZE);
    DEVMODEW d;
    for (DWORD i = 0; EnumDisplaySettingsW(NULL, i, &d); i++) {
        if (d.dmPelsWidth == w && d.dmPelsHeight == h && SendMessageW(list, CB_SETCURSEL, i, 0) == (LRESULT)i) {
            SendMessageW(s, WM_COMMAND, MAKEWPARAM(ID_SIZE, CBN_SELCHANGE), (LPARAM)list);
            return 1;
        }
    }
    return 0;
}

static void press(HWND s, int id)
{
    check(IsWindowVisible(GetDlgItem(s, id)) && IsWindowEnabled(GetDlgItem(s, id)), "the button can be pressed", GetDlgItem(s, id));
    SendMessageW(GetDlgItem(s, id), BM_CLICK, 0, 0);
}

/* However often the shell hears of a new screen, it tells the windows of the
   work area with one thread: not each time, but once more after the last. */
static void many_changes(int w, int h)
{
    HWND own = window(L"Listens", 0, 0, 200, 100, WS_OVERLAPPEDWINDOW), shell = FindWindowW(L"OpShell", NULL);
    check(own && shell, "the shell is there", NULL);
    area_told = 0;
    for (int i = 0; i < 200; i++) PostMessageW(shell, WM_DISPLAYCHANGE, 32, MAKELPARAM(w, h));
    Sleep(700);
    pump(1500);
    if (area_told < 1 || area_told > 5) say("the work area was told %d times", area_told);
    check(area_told >= 1 && area_told <= 5, "200 changes are told of once or twice", NULL);
    DestroyWindow(own);
}

static void settings_mode(void)
{
    HWND s = NULL;
    DEVMODEW d;
    int w = GetSystemMetrics(SM_CXSCREEN), h = GetSystemMetrics(SM_CYSCREEN);
    for (int i = 0; i < 100 && !(s = FindWindowW(L"OpOS Settings", NULL)); i++) Sleep(100);
    for (int i = 0; i < 100 && s && !IsWindowVisible(GetDlgItem(s, ID_SIZE)); i++) Sleep(100);
    check(s != NULL, "Settings is open", NULL);
    if (!s) return;
    many_changes(w, h);
    check(!IsWindowEnabled(GetDlgItem(s, ID_APPLY)), "nothing to apply yet", NULL);
    check(choose(s, 1600, 900), "Settings offers 1600 x 900", NULL);
    press(s, ID_APPLY);
    check(size_is(1600, 900), "Apply sets the size", NULL);
    press(s, ID_UNDO);
    check(size_is(w, h), "Go back sets the one before", NULL);
    choose(s, 1600, 900);
    press(s, ID_APPLY);
    /* Nobody presses Keep: it goes back by itself. */
    for (int i = 0; i < 200 && !size_is(w, h); i++) Sleep(100);
    check(size_is(w, h), "the size goes back after a while", NULL);
    choose(s, 1600, 900);
    press(s, ID_APPLY);
    press(s, ID_KEEP);
    memset(&d, 0, sizeof d);
    check(EnumDisplaySettingsW(NULL, ENUM_REGISTRY_SETTINGS, &d) && d.dmPelsWidth == 1600 && size_is(1600, 900), "Keep keeps it", NULL);
}

static BOOL CALLBACK repaint(HWND h, LPARAM lp)
{
    (void)lp;
    if (IsWindowVisible(h)) check(RedrawWindow(h, NULL, NULL, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN), "a window can be painted anew", h);
    return TRUE;
}

int main(int argc, char **argv)
{
    const char *mode = argc > 1 ? argv[1] : "";
    WNDCLASSW c = {0};
    MSG m;
    c.style = CS_HREDRAW | CS_VREDRAW;
    c.lpfnWndProc = proc;
    c.hInstance = GetModuleHandleW(NULL);
    c.lpszClassName = L"winsizes";
    c.hCursor = LoadCursor(NULL, IDC_ARROW);
    RegisterClassW(&c);
    if (!strcmp(mode, "lend") && argc == 4) return set(atoi(argv[2]), atoi(argv[3]), CDS_FULLSCREEN) != DISP_CHANGE_SUCCESSFUL;
    if (!strcmp(mode, "show")) {
        int w = GetSystemMetrics(SM_CXSCREEN), h = GetSystemMetrics(SM_CYSCREEN);
        ShowWindow(window(L"Maximized", 60, 60, 500, 300, WS_OVERLAPPEDWINDOW), SW_MAXIMIZE);
        SendMessageW(window(L"Snapped", 80, 80, 500, 300, WS_OVERLAPPEDWINDOW | WS_VISIBLE), WM_SYSCOMMAND, SC_SNAP, VK_RIGHT);
        /* What lies beyond the screen is not drawn, until the screen grows. */
        window(L"Wide", 40, h - 180, 6000, 120, WS_POPUP | WS_VISIBLE);
        window(L"Corner", w - 420, h - 340, 400, 240, WS_OVERLAPPEDWINDOW | WS_VISIBLE);
        say("showing");
        while (GetMessageW(&m, NULL, 0, 0) > 0) DispatchMessageW(&m);
        return 0;
    }
    if (!strcmp(mode, "check")) check_mode();
    else if (!strcmp(mode, "settings")) settings_mode();
    else if (!strcmp(mode, "repaint")) EnumWindows(repaint, 0);
    else check(0, "usage: winsizes check | lend W H | show | repaint | settings", NULL);
    say("%s done, %d wrong", mode, wrong);
    return wrong;
}
