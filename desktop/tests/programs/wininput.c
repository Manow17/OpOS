/* The desktop test's input program: one window that the harness moves by
   its caption, sizes by its bottom-right corner, clicks and types into
   through QEMU's mouse and keyboard, and closes with Alt+F4.

   It prints what happened as "wininput: ..." lines on standard output,
   which the harness checks: its rectangle at the start and at the end of
   each move or size (WM_EXITSIZEMOVE), button presses with their client
   positions, the keys and characters typed, the system commands and the
   close. It paints its client area: a pad whose colour changes with each
   click on it, one square per character typed (capitals, small letters
   and digits each in a colour of their own: text comes with fonts) and a
   band along the right and bottom edges, which shows the size.

   It sets the named event "OpGuiInputPainted" once its window is drawn.

   Each line goes out in one write: the compositor writes its own lines
   to the same console (the harness reads both), and a line written in
   pieces could be cut by one of them. */
// libs: user32 gdi32
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>

static HWND w;
static char typed[32];
static int ntyped, clicks;
static const RECT pad = {20, 20, 140, 100};

static void fill(HDC dc, int l, int t, int r, int b, COLORREF c)
{
    RECT rc = {l, t, r, b};
    HBRUSH br = CreateSolidBrush(c);
    FillRect(dc, &rc, br);
    DeleteObject(br);
}

static void paint(HWND h, HDC dc)
{
    RECT c;
    GetClientRect(h, &c);
    fill(dc, 0, 0, c.right, c.bottom, RGB(0xF4, 0xF1, 0xE8));
    static const COLORREF pads[3] = {RGB(0x3B, 0x6E, 0xA8), RGB(0xD9, 0x8C, 0x1F), RGB(0x4C, 0xA6, 0x5A)};
    fill(dc, pad.left, pad.top, pad.right, pad.bottom, pads[clicks % 3]);
    for (int i = 0; i < ntyped; i++) {
        char ch = typed[i];
        COLORREF col = ch >= 'A' && ch <= 'Z'   ? RGB(0xC0, 0x30, 0x30)
                       : ch >= 'a' && ch <= 'z' ? RGB(0x30, 0x30, 0x90)
                       : ch >= '0' && ch <= '9' ? RGB(0x20, 0x80, 0x40)
                                                : RGB(0x60, 0x60, 0x60);
        fill(dc, 20 + i * 18, 120, 34 + i * 18, 134, col);
    }
    fill(dc, c.right - 6, 0, c.right, c.bottom, RGB(0x8E, 0x5C, 0xC8));
    fill(dc, 0, c.bottom - 6, c.right, c.bottom, RGB(0x8E, 0x5C, 0xC8));
}

/* printf to standard output as one WriteFile ("\n" as "\r\n"). */
static void say(const char *fmt, ...)
{
    char b[256];
    va_list a;
    va_start(a, fmt);
    int n = vsnprintf(b, sizeof b - 1, fmt, a);
    va_end(a);
    if (n < 0)
        return;
    if (n > (int)sizeof b - 2)
        n = (int)sizeof b - 2;
    if (n > 0 && b[n - 1] == '\n') {
        b[n - 1] = '\r';
        b[n++] = '\n';
    }
    DWORD done;
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), b, (DWORD)n, &done, NULL);
}

static void rect(const char *what)
{
    RECT r;
    GetWindowRect(w, &r);
    say("wininput: %s %ld %ld %ld %ld\n", what, r.left, r.top, r.right, r.bottom);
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
    case WM_LBUTTONDOWN: {
        POINT p = {(short)LOWORD(lp), (short)HIWORD(lp)};
        say("wininput: WM_LBUTTONDOWN %ld %ld\n", p.x, p.y);
        if (PtInRect(&pad, p)) {
            clicks++;
            InvalidateRect(h, &pad, FALSE);
        }
        return 0;
    }
    case WM_ENTERSIZEMOVE:
        say("wininput: WM_ENTERSIZEMOVE\n");
        break;
    case WM_EXITSIZEMOVE:
        rect("WM_EXITSIZEMOVE");
        break;
    case WM_KEYDOWN:
    case WM_SYSKEYDOWN:
        say("wininput: %s %02x\n", m == WM_KEYDOWN ? "WM_KEYDOWN" : "WM_SYSKEYDOWN", (unsigned)wp);
        break;
    case WM_CHAR:
        say("wininput: WM_CHAR %c\n", (char)wp);
        if (ntyped < (int)sizeof typed) {
            RECT r = {20 + ntyped * 18, 120, 34 + ntyped * 18, 134};
            typed[ntyped++] = (char)wp;
            InvalidateRect(h, &r, FALSE);
        }
        return 0;
    case WM_SYSCOMMAND:
        say("wininput: WM_SYSCOMMAND %04x\n", (unsigned)(wp & 0xFFF0));
        break;
    case WM_CLOSE:
        say("wininput: WM_CLOSE\n");
        break;
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

int main(void)
{
    HANDLE painted = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, L"OpGuiInputPainted");
    WNDCLASSW c = {0};
    c.style = CS_HREDRAW | CS_VREDRAW;
    c.lpfnWndProc = proc;
    c.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
    c.lpszClassName = L"WinInput";
    RegisterClassW(&c);
    w = CreateWindowExW(0, L"WinInput", L"Input", WS_OVERLAPPEDWINDOW, 240, 160, 420, 300, NULL, NULL, NULL, NULL);
    ShowWindow(w, SW_SHOWNORMAL);
    UpdateWindow(w);
    GdiFlush();
    rect("start");
    if (painted)
        SetEvent(painted);
    MSG m;
    while (GetMessageW(&m, NULL, 0, 0) > 0) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
        GdiFlush();
    }
    say("wininput: typed %.*s\n", ntyped, typed);
    return 0;
}
