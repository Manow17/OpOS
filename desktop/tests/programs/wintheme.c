/* The desktop test's theme program: two overlapped windows, "Back" and
   "Front" (active), over the compositor's busy wallpaper, whose frames,
   captions, caption buttons, shadows and glass the compositor draws. The
   harness hovers Front's close button, presses its maximize button and
   lets go (Front maximizes), restores it with the restore button,
   minimizes it with the minimize button, and closes it with the close
   button; the compositor times the animations.

   It sets the named event "OpGuiThemePainted" once both windows are
   drawn, restores Front (ShowWindow SW_RESTORE: there is no taskbar to
   click) when "OpGuiThemeRestore" is set, and ends when Front is closed.
   It prints the system commands and sizes it gets as "wintheme: ..."
   lines, each in one write. */
// libs: user32 gdi32
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>

static HWND front, back;

static void say(const char *fmt, ...)
{
    char b[256];
    va_list a;
    va_start(a, fmt);
    int n = vsnprintf(b, sizeof b - 2, fmt, a);
    va_end(a);
    if (n < 0)
        return;
    if (n > (int)sizeof b - 3)
        n = sizeof b - 3;
    if (n > 0 && b[n - 1] == '\n') {
        b[n - 1] = '\r';
        b[n++] = '\n';
    }
    DWORD w;
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), b, n, &w, NULL);
}

static void fill(HDC dc, int l, int t, int r, int b, COLORREF c)
{
    RECT rc = {l, t, r, b};
    HBRUSH br = CreateSolidBrush(c);
    FillRect(dc, &rc, br);
    DeleteObject(br);
}

/* A light page with a heading bar, a few cards and lines of "text" (bars),
   in the window's own accent colour. */
static void paint(HWND h, HDC dc)
{
    RECT c;
    GetClientRect(h, &c);
    int isfront = h == front;
    COLORREF accent = isfront ? RGB(0x2F, 0x6F, 0xD8) : RGB(0xC2, 0x5B, 0x2A);
    fill(dc, 0, 0, c.right, c.bottom, RGB(0xF3, 0xF4, 0xF7));
    fill(dc, 0, 0, c.right, 44, accent);
    fill(dc, 16, 14, 150, 30, RGB(0xFF, 0xFF, 0xFF));
    for (int i = 0; i < 3; i++) {
        int x = 16 + i * ((c.right - 32) / 3);
        int w = (c.right - 32) / 3 - 12;
        fill(dc, x, 60, x + w, 150, RGB(0xFF, 0xFF, 0xFF));
        fill(dc, x, 60, x + w, 64, i == 1 ? accent : RGB(0x9A, 0xA3, 0xB5));
        fill(dc, x + 10, 78, x + w - 30, 86, RGB(0x4A, 0x52, 0x60));
        fill(dc, x + 10, 96, x + w - 10, 102, RGB(0xB4, 0xBA, 0xC6));
        fill(dc, x + 10, 110, x + w - 50, 116, RGB(0xB4, 0xBA, 0xC6));
    }
    for (int y = 170; y + 8 < c.bottom - 10; y += 18)
        fill(dc, 16, y, c.right - 16 - ((y / 18) % 4) * 40, y + 8, RGB(0xC9, 0xCE, 0xD8));
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    switch (m) {
    case WM_PAINT: {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(h, &ps);
        paint(h, dc);
        EndPaint(h, &ps);
        return 0;
    }
    case WM_ERASEBKGND:
        return 1;
    case WM_SYSCOMMAND:
        if (h == front)
            say("wintheme: WM_SYSCOMMAND %04x\n", (unsigned)(wp & 0xFFF0));
        break;
    case WM_SIZE:
        if (h == front && front)
            say("wintheme: WM_SIZE %u\n", (unsigned)wp);
        break;
    case WM_DESTROY:
        if (h == front)
            PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

int main(void)
{
    HANDLE painted = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, L"OpGuiThemePainted");
    HANDLE restore = OpenEventW(SYNCHRONIZE, FALSE, L"OpGuiThemeRestore");
    WNDCLASSW c = {0};
    c.style = CS_HREDRAW | CS_VREDRAW;
    c.lpfnWndProc = proc;
    c.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
    c.lpszClassName = L"WinTheme";
    RegisterClassW(&c);
    back = CreateWindowExW(0, L"WinTheme", L"Back", WS_OVERLAPPEDWINDOW, 500, 110, 560, 380, NULL, NULL, NULL, NULL);
    ShowWindow(back, SW_SHOWNORMAL);
    UpdateWindow(back);
    front = CreateWindowExW(0, L"WinTheme", L"Front - the dark glass theme", WS_OVERLAPPEDWINDOW, 200, 240, 600, 380, NULL, NULL, NULL, NULL);
    ShowWindow(front, SW_SHOWNORMAL);
    UpdateWindow(front);
    GdiFlush();
    if (painted)
        SetEvent(painted);
    MSG m;
    HANDLE wait[1] = {restore};
    for (;;) {
        DWORD r = MsgWaitForMultipleObjects(restore ? 1 : 0, wait, FALSE, INFINITE, QS_ALLINPUT);
        if (restore && r == WAIT_OBJECT_0) {
            say("wintheme: restore\n");
            ShowWindow(front, SW_RESTORE);
            GdiFlush();
            CloseHandle(restore);
            restore = NULL;
            continue;
        }
        int quit = 0;
        while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) {
            if (m.message == WM_QUIT) {
                quit = 1;
                break;
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        GdiFlush();
        if (quit)
            break;
    }
    say("wintheme: closed\n");
    DestroyWindow(back);
    return 0;
}
