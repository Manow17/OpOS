/* The desktop test's shell program: one resizable window, "Snap Test",
   that the desktop shell's launcher starts (the harness registers it as
   the program "SnapTest", pinned to the dock) and that the harness then
   snaps by dragging its caption to the screen's left edge and to its
   top-right corner, moves with Win and the arrow keys, minimizes with its
   minimize button and restores from the dock, and closes with Alt+F4.
   All of that is done by user32's DefWindowProc in this program's own
   thread (the drag loop, WM_SYSCOMMAND SC_SNAP that the shell posts for
   Win+arrow, SC_RESTORE that the dock posts).

   Its page is laid out from its client size, so each size it is snapped
   to looks right. Once it has painted a size, it flushes GDI and puts that
   size in its caption ("Snap Test - 544x341"): the compositor waits for
   that before a screenshot, since gdi32 reports what was drawn only when
   the painting ends. It prints the system commands it gets, its size
   changes and where a drag left it, as "winsnap: ..." lines, each in one
   write. */
// libs: user32 gdi32
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>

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

/* A light page: a teal heading bar, a column of list rows on the left and
   tiles filling the rest. */
static void paint(HWND h, HDC dc)
{
    RECT c;
    GetClientRect(h, &c);
    COLORREF accent = RGB(0x1E, 0x8C, 0x8A);
    fill(dc, 0, 0, c.right, c.bottom, RGB(0xF4, 0xF5, 0xF8));
    fill(dc, 0, 0, c.right, 40, accent);
    fill(dc, 14, 13, 120, 27, RGB(0xFF, 0xFF, 0xFF));
    int side = c.right / 4;
    fill(dc, 0, 40, side, c.bottom, RGB(0xE6, 0xE9, 0xEF));
    for (int y = 56; y + 14 < c.bottom - 8; y += 26) {
        fill(dc, 12, y, side - 12 - ((y / 26) % 3) * 14, y + 10, RGB(0xA9, 0xB0, 0xBE));
    }
    int x0 = side + 14, cols = (c.right - x0 - 4) / 120;
    if (cols < 1)
        cols = 1;
    int tw = (c.right - x0 - 14 * cols) / cols;
    for (int row = 0; 56 + row * 90 + 76 < c.bottom; row++) {
        for (int i = 0; i < cols; i++) {
            int x = x0 + i * (tw + 14), y = 56 + row * 90;
            fill(dc, x, y, x + tw, y + 76, RGB(0xFF, 0xFF, 0xFF));
            fill(dc, x, y, x + tw, y + 4, (row + i) % 3 == 0 ? accent : RGB(0xC6, 0xCC, 0xD6));
            fill(dc, x + 10, y + 18, x + tw - 20, y + 26, RGB(0x4A, 0x52, 0x60));
            fill(dc, x + 10, y + 36, x + tw - 10, y + 42, RGB(0xB4, 0xBA, 0xC6));
        }
    }
}

static int painted_w = -1, painted_h = -1;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    switch (m) {
    case WM_PAINT: {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(h, &ps);
        paint(h, dc);
        EndPaint(h, &ps);
        GdiFlush();
        RECT c;
        GetClientRect(h, &c);
        if (c.right != painted_w || c.bottom != painted_h) {
            char t[64];
            painted_w = c.right;
            painted_h = c.bottom;
            snprintf(t, sizeof t, "Snap Test - %dx%d", painted_w, painted_h);
            SetWindowTextA(h, t);
        }
        return 0;
    }
    case WM_ERASEBKGND:
        return 1;
    case WM_SYSCOMMAND:
        say("winsnap: WM_SYSCOMMAND %04x\n", (unsigned)(wp & 0xFFF0));
        break;
    case WM_SIZE:
        say("winsnap: WM_SIZE %u %u %u\n", (unsigned)wp, (unsigned)LOWORD(lp), (unsigned)HIWORD(lp));
        break;
    case WM_EXITSIZEMOVE: {
        RECT r;
        GetWindowRect(h, &r);
        say("winsnap: WM_EXITSIZEMOVE %ld %ld %ld %ld\n", r.left, r.top, r.right, r.bottom);
        break;
    }
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

int main(void)
{
    WNDCLASSW c = {0};
    c.style = CS_HREDRAW | CS_VREDRAW;
    c.lpfnWndProc = proc;
    c.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
    c.lpszClassName = L"WinSnap";
    RegisterClassW(&c);
    HWND w = CreateWindowExW(0, L"WinSnap", L"Snap Test", WS_OVERLAPPEDWINDOW, 300, 150, 560, 380, NULL, NULL, NULL, NULL);
    ShowWindow(w, SW_SHOWNORMAL);
    UpdateWindow(w);
    MSG m;
    while (GetMessageW(&m, NULL, 0, 0) > 0) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    say("winsnap: closed\n");
    return 0;
}
