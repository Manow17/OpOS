/* A borderless window over the whole screen, as games make it, and OpOS's
   shell: Alt+Tab leads away and back, and it covers the whole screen again. It
   checks itself: a line for each thing that is not so, or else "ok". */
// opos only: it is OpOS's shell, and the windows are shown
// libs: user32
// toolchains: md
#include <windows.h>
#include <stdio.h>

static HWND dock, list;
static int failed;

static void check(const char *what, BOOL ok)
{
    if (!ok) {
        printf("%s: no\n", what);
        failed++;
    }
}

static void pump(int ms)
{
    DWORD end = GetTickCount() + ms;
    MSG m;
    do {
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
            TranslateMessage(&m);
            DispatchMessageA(&m);
        }
        MsgWaitForMultipleObjects(0, NULL, FALSE, 5, QS_ALLINPUT);
    } while ((LONG)(GetTickCount() - end) < 0);
}

/* The shell follows a moment later: it is given 5 seconds. */
static void expect(const char *what, HWND front)
{
    int i;
    for (i = 0; i < 500 && GetForegroundWindow() != front; i++)
        pump(10);
    check(what, GetForegroundWindow() == front);
}

static void shows(const char *what, BOOL yes)
{
    int i;
    for (i = 0; i < 500 && IsWindowVisible(list) != yes; i++)
        pump(10);
    check(what, IsWindowVisible(list) == yes);
}

static void key(WORD vk, BOOL up)
{
    INPUT i = {INPUT_KEYBOARD};
    i.ki.wVk = vk;
    i.ki.dwFlags = up ? KEYEVENTF_KEYUP : 0;
    SendInput(1, &i, sizeof i);
    pump(30);
}

static void tab(void)
{
    key(VK_TAB, FALSE);
    key(VK_TAB, TRUE);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return DefWindowProcA(h, m, wp, lp);
}

int main(void)
{
    WNDCLASSA c = {0};
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    char cmd[] = "opshell.exe";
    int i, w = GetSystemMetrics(SM_CXSCREEN), h = GetSystemMetrics(SM_CYSCREEN);
    HWND game, other, owned;
    RECT r;

    if (!CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
        printf("opshell.exe: error %lu\n", GetLastError());
        return 1;
    }
    for (i = 0; i < 1000 && !(dock && IsWindowVisible(dock) && list); i++) {
        dock = FindWindowA("OpShellPanel", "Dock");
        list = FindWindowA("OpShellPanel", "Windows");
        Sleep(10);
    }
    check("the shell runs", dock && list);
    c.lpfnWndProc = proc;
    c.lpszClassName = "DfWindow";
    RegisterClassA(&c);
    other = CreateWindowA("DfWindow", "other", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 50, 50, 300, 200, NULL, NULL, NULL, NULL);
    expect("an ordinary window", other);
    game = CreateWindowA("DfWindow", "game", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 300, 200, NULL, NULL, NULL, NULL);
    expect("a second", game);
    ShowWindow(game, SW_MAXIMIZE);
    expect("maximized", game);
    ShowWindow(game, SW_RESTORE);

    SetWindowLongPtrA(game, GWL_STYLE, WS_POPUP | WS_VISIBLE);
    SetWindowPos(game, HWND_TOP, 0, 0, w, h, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
    GetClientRect(game, &r);
    check("the whole screen", r.right == w && r.bottom == h);
    expect("full screen", game);
    owned = CreateWindowA("DfWindow", "question", WS_POPUPWINDOW | WS_VISIBLE, 200, 200, 100, 100, game, NULL, NULL, NULL);
    expect("a window it owns in front", owned);
    DestroyWindow(owned);
    expect("and gone", game);

    key(VK_MENU, FALSE);
    tab();
    shows("Alt+Tab", TRUE);
    key(VK_MENU, TRUE);
    shows("Alt let go", FALSE);
    expect("the other one", other);
    key(VK_MENU, FALSE);
    tab();
    key(VK_MENU, TRUE);
    expect("back in the game", game);
    key(VK_MENU, FALSE);
    tab();
    tab();
    key(VK_MENU, TRUE);
    expect("twice round", game);
    key(VK_MENU, FALSE);
    tab();
    key(VK_ESCAPE, FALSE);
    key(VK_ESCAPE, TRUE);
    key(VK_MENU, TRUE);
    shows("Escape", FALSE);
    expect("still in the game", game);

    ShowWindow(game, SW_MINIMIZE);
    expect("minimized", other);
    key(VK_MENU, FALSE);
    tab();
    key(VK_MENU, TRUE);
    expect("restored", game);
    GetWindowRect(game, &r);
    check("the whole screen again", r.right == w && r.bottom == h && !IsIconic(game));

    SetWindowLongPtrA(game, GWL_STYLE, WS_OVERLAPPEDWINDOW | WS_VISIBLE);
    SetWindowPos(game, HWND_NOTOPMOST, 100, 100, 300, 200, SWP_FRAMECHANGED);
    expect("in a window again", game);
    SetWindowLongPtrA(game, GWL_STYLE, WS_POPUP | WS_VISIBLE);
    SetWindowPos(game, HWND_TOPMOST, 0, 0, w, h, SWP_FRAMECHANGED);
    expect("topmost and full", game);
    DestroyWindow(game);
    expect("closed", other);

    SendMessageA(FindWindowA("OpShell", NULL), WM_CLOSE, 0, 0);
    check("the shell ended", WaitForSingleObject(pi.hProcess, 10000) == WAIT_OBJECT_0);
    if (!failed)
        printf("ok\n");
    return failed;
}
