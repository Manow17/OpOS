/* The desktop test's Windows program: three top-level windows painted
   with GDI (an overlapped window with shapes, lines, a stretched DIB and a
   progress bar; a popup with a child window filled with a pattern brush; a
   captioned window with a hatched brush), shown for the screenshot, then
   animated: the captioned window moves and the progress bar fills, one
   step every 16 ms, 120 steps.

   It works with the compositor's test through named events: it sets
   "OpGuiPainted" once its windows are drawn, waits for "OpGuiAnimate"
   before animating, sets "OpGuiAnimated" after the last step (the moving
   window then covers part of the popup) and waits for "OpGuiClose"
   before closing its windows. Without them (run alone) it skips the
   waits.

   Text is not drawn here: the text scene has its own program (wintext.c). */
// libs: user32 gdi32
#include <windows.h>

static int progress;
static HBITMAP dib;

static void star(HDC dc, int cx, int cy, int r)
{
    POINT p[5];
    static const int ang[5][2] = {{0, -100}, {59, 81}, {-95, -31}, {95, -31}, {-59, 81}};
    for (int i = 0; i < 5; i++) {
        p[i].x = cx + ang[i][0] * r / 100;
        p[i].y = cy + ang[i][1] * r / 100;
    }
    SetPolyFillMode(dc, WINDING);
    Polygon(dc, p, 5);
}

static void paint_main(HWND h, HDC dc)
{
    RECT c;
    GetClientRect(h, &c);
    HBRUSH band = CreateSolidBrush(RGB(0x2B, 0x57, 0x9A));
    RECT top = {0, 0, c.right, 36};
    FillRect(dc, &top, band);
    DeleteObject(band);

    HPEN black = CreatePen(PS_SOLID, 1, RGB(0, 0, 0));
    HPEN thick = CreatePen(PS_SOLID, 3, RGB(0xC0, 0x30, 0x30));
    HPEN dash = CreatePen(PS_DASH, 1, RGB(0x30, 0x30, 0x90));
    HBRUSH yellow = CreateSolidBrush(RGB(0xF2, 0xC8, 0x3C));
    HBRUSH green = CreateSolidBrush(RGB(0x4C, 0xA6, 0x5A));
    HBRUSH violet = CreateSolidBrush(RGB(0x8E, 0x5C, 0xC8));
    HGDIOBJ op = SelectObject(dc, black), ob = SelectObject(dc, yellow);
    Rectangle(dc, 16, 52, 120, 132);
    SelectObject(dc, green);
    Ellipse(dc, 136, 52, 236, 132);
    SelectObject(dc, violet);
    RoundRect(dc, 252, 52, 380, 132, 24, 24);
    SelectObject(dc, thick);
    MoveToEx(dc, 16, 150, NULL);
    LineTo(dc, 200, 190);
    SelectObject(dc, dash);
    MoveToEx(dc, 16, 200, NULL);
    LineTo(dc, 200, 160);
    SelectObject(dc, black);
    SelectObject(dc, yellow);
    star(dc, 300, 180, 44);

    /* The DIB (a 32x32 gradient) twice as large. */
    HDC mem = CreateCompatibleDC(dc);
    HGDIOBJ old = SelectObject(mem, dib);
    SetStretchBltMode(dc, COLORONCOLOR);
    StretchBlt(dc, 16, 214, 64, 64, mem, 0, 0, 32, 32, SRCCOPY);
    BitBlt(dc, 96, 230, 32, 32, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    DeleteDC(mem);

    /* The progress bar. */
    RECT track = {150, 240, 380, 256};
    FrameRect(dc, &track, (HBRUSH)GetStockObject(BLACK_BRUSH));
    RECT fill = {151, 241, 151 + progress * 228 / 120, 255};
    HBRUSH accent = CreateSolidBrush(RGB(0x00, 0x78, 0xD4));
    FillRect(dc, &fill, accent);
    RECT rest = {fill.right, 241, 379, 255};
    FillRect(dc, &rest, (HBRUSH)(COLOR_WINDOW + 1));
    DeleteObject(accent);

    SelectObject(dc, op);
    SelectObject(dc, ob);
    DeleteObject(black);
    DeleteObject(thick);
    DeleteObject(dash);
    DeleteObject(yellow);
    DeleteObject(green);
    DeleteObject(violet);
}

static void paint_child(HWND h, HDC dc)
{
    /* A checkerboard pattern brush from an 8x8 monochrome bitmap. */
    static const WORD bits[8] = {0xF0, 0xF0, 0xF0, 0xF0, 0x0F, 0x0F, 0x0F, 0x0F};
    HBITMAP pat = CreateBitmap(8, 8, 1, 1, bits);
    HBRUSH b = CreatePatternBrush(pat);
    RECT c;
    GetClientRect(h, &c);
    SetTextColor(dc, RGB(0x1F, 0x3A, 0x60));
    SetBkColor(dc, RGB(0xDD, 0xE6, 0xF0));
    FillRect(dc, &c, b);
    DeleteObject(b);
    DeleteObject(pat);
}

static void paint_tool(HWND h, HDC dc)
{
    RECT c;
    GetClientRect(h, &c);
    HBRUSH hatch = CreateHatchBrush(HS_DIAGCROSS, RGB(0x90, 0x40, 0x20));
    SetBkColor(dc, RGB(0xFF, 0xF4, 0xE0));
    RECT r = {10, 10, c.right - 10, c.bottom - 10};
    FillRect(dc, &r, hatch);
    DeleteObject(hatch);
    HPEN p = CreatePen(PS_SOLID, 2, RGB(0x20, 0x20, 0x20));
    HGDIOBJ o = SelectObject(dc, p);
    HGDIOBJ ob = SelectObject(dc, GetStockObject(NULL_BRUSH));
    Rectangle(dc, 10, 10, c.right - 10, c.bottom - 10);
    SelectObject(dc, o);
    SelectObject(dc, ob);
    DeleteObject(p);
}

static HWND main_w, popup, child, tool;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(h, &ps);
        if (h == main_w)
            paint_main(h, dc);
        else if (h == child)
            paint_child(h, dc);
        else if (h == tool)
            paint_tool(h, dc);
        EndPaint(h, &ps);
        return 0;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static void pump(void)
{
    MSG m;
    while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
}

/* Handles messages until `e` is set (at once without the event). */
static void wait_for(HANDLE e)
{
    if (!e)
        return;
    while (MsgWaitForMultipleObjects(1, &e, FALSE, INFINITE, QS_ALLINPUT) != WAIT_OBJECT_0)
        pump();
}

int main(void)
{
    HANDLE painted = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, L"OpGuiPainted");
    HANDLE animate = OpenEventW(SYNCHRONIZE, FALSE, L"OpGuiAnimate");
    HANDLE animated = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, L"OpGuiAnimated");
    HANDLE quit = OpenEventW(SYNCHRONIZE, FALSE, L"OpGuiClose");

    BITMAPINFO bi = {0};
    bi.bmiHeader.biSize = sizeof bi.bmiHeader;
    bi.bmiHeader.biWidth = 32;
    bi.bmiHeader.biHeight = -32;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    DWORD *px;
    dib = CreateDIBSection(NULL, &bi, DIB_RGB_COLORS, (void **)&px, NULL, 0);
    for (int y = 0; y < 32; y++)
        for (int x = 0; x < 32; x++)
            px[y * 32 + x] = (DWORD)((x * 8) << 16 | (y * 8) << 8 | (255 - x * 4));

    WNDCLASSW c = {0};
    c.lpfnWndProc = proc;
    c.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    c.lpszClassName = L"WinPaint";
    RegisterClassW(&c);
    WNDCLASSW f = c;
    f.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1);
    f.lpszClassName = L"WinPaintFace";
    RegisterClassW(&f);

    main_w = CreateWindowExW(0, L"WinPaint", L"Shapes", WS_OVERLAPPEDWINDOW, 60, 60, 420, 330, NULL, NULL, NULL, NULL);
    popup = CreateWindowExW(0, L"WinPaintFace", L"Popup", WS_POPUP | WS_BORDER, 520, 120, 260, 200, NULL, NULL, NULL, NULL);
    child = CreateWindowExW(0, L"WinPaint", L"Child", WS_CHILD | WS_BORDER | WS_VISIBLE, 20, 20, 160, 120, popup, (HMENU)1, NULL, NULL);
    tool = CreateWindowExW(0, L"WinPaintFace", L"Tool", WS_CAPTION | WS_SYSMENU, 300, 420, 300, 170, NULL, NULL, NULL, NULL);
    ShowWindow(main_w, SW_SHOWNORMAL);
    ShowWindow(popup, SW_SHOWNOACTIVATE);
    ShowWindow(tool, SW_SHOW);
    UpdateWindow(main_w);
    UpdateWindow(popup);
    UpdateWindow(tool);
    pump();
    GdiFlush();
    if (painted)
        SetEvent(painted);
    wait_for(animate);
    for (int i = 1; i <= 120; i++) {
        SetWindowPos(tool, NULL, 300 + i * 3, 420 - i, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        progress = i;
        RECT bar = {150, 240, 380, 256};
        InvalidateRect(main_w, &bar, FALSE);
        UpdateWindow(main_w);
        pump();
        GdiFlush();
        Sleep(16);
    }
    if (animated)
        SetEvent(animated);
    wait_for(quit);
    DestroyWindow(tool);
    DestroyWindow(popup);
    DestroyWindow(main_w);
    pump();
    return 0;
}
