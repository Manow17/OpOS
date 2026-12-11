/* Swatches: a small palette editor, written the way an ordinary Win32
   program is written (it is one of the real programs of the desktop's exit
   tests and has nothing of OpOS in it).

   WinMain registers a window class (its icon, cursor, background brush and
   menu from swatches.rc), makes the main window and runs a message loop
   with the accelerators of the resource script. The window paints a grid
   of colour swatches with their names (WM_PAINT), lays them out again
   when its size changes (WM_SIZE), keeps a status bar (a STATIC child
   control) along its bottom edge, and answers its menu (WM_COMMAND): a
   new palette, saving it as text next to the program, adding and removing
   swatches, choosing one, three sizes of swatch, the status bar on or off
   and an About box (a dialog from the resource script, with the icon).
   A click or the arrow keys choose a swatch. Closing it with changes not
   saved asks first (WM_CLOSE): Yes saves, No discards, Cancel keeps the
   window open.

   It says what it does on its standard output, one line at a time
   ("swatches: ..."), when it has one: who starts it from a console or
   with its output redirected sees it; started from a desktop it writes
   nothing. */
// libs: user32 gdi32
// subsystem: windows
#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>
#include "swatches.h"

#define CLASS_NAME L"SwatchesWindow"
#define STATUS_ID 50
#define STATUS_HEIGHT 22
#define GAP 14
#define LABEL 20

typedef struct {
    const WCHAR *name;
    COLORREF color;
} Swatch;

/* The colours Add Swatch takes, in turn. */
static const Swatch POOL[] = {
    {L"Coral", RGB(0xE0, 0x6F, 0x5F)},  {L"Saffron", RGB(0xF2, 0xB1, 0x34)}, {L"Teal", RGB(0x2E, 0xA0, 0x8F)},
    {L"Cobalt", RGB(0x3B, 0x6E, 0xD8)}, {L"Plum", RGB(0x8E, 0x4F, 0xA8)},    {L"Moss", RGB(0x6B, 0x8E, 0x23)},
    {L"Slate", RGB(0x5A, 0x67, 0x7D)},  {L"Rose", RGB(0xD8, 0x4F, 0x7A)},    {L"Sand", RGB(0xD9, 0xC2, 0x9C)},
    {L"Ink", RGB(0x22, 0x2A, 0x3A)},    {L"Mint", RGB(0x9F, 0xDF, 0xC0)},    {L"Rust", RGB(0xA8, 0x4A, 0x20)},
};
#define POOL_SIZE (sizeof POOL / sizeof POOL[0])
#define START 6
#define MAX_SWATCHES 24

static HINSTANCE inst;
static HWND main_window, status;
static Swatch swatches[MAX_SWATCHES];
static int count, selected = -1, next_from_pool, modified;
static int tile = 72; /* the swatch's side in pixels */
static int status_on = 1;

/* One line on standard output (one write, so that lines from several
   programs on one console never cut into each other). */
static void say(const char *fmt, ...)
{
    char line[600];
    DWORD done;
    int n;
    va_list a;
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    if (out == NULL || out == INVALID_HANDLE_VALUE)
        return;
    strcpy(line, "swatches: ");
    va_start(a, fmt);
    n = vsnprintf(line + 10, sizeof line - 13, fmt, a);
    va_end(a);
    if (n < 0 || n > (int)sizeof line - 13)
        n = (int)sizeof line - 13;
    n += 10;
    line[n++] = '\r';
    line[n++] = '\n';
    WriteFile(out, line, n, &done, NULL);
}

/* A wide name as ANSI, for the log. */
static const char *narrow(const WCHAR *w)
{
    static char b[64];
    WideCharToMultiByte(CP_ACP, 0, w, -1, b, sizeof b, NULL, NULL);
    return b;
}

static void new_palette(void)
{
    int i;
    for (i = 0; i < START; i++)
        swatches[i] = POOL[i];
    count = START;
    next_from_pool = START;
    selected = 0;
    modified = 0;
}

/* Where swatch i is drawn in a client area `width` wide. */
static RECT tile_rect(int i, int width)
{
    RECT r;
    int per_row = (width - GAP) / (tile + GAP);
    if (per_row < 1)
        per_row = 1;
    r.left = GAP + (i % per_row) * (tile + GAP);
    r.top = GAP + (i / per_row) * (tile + GAP + LABEL);
    r.right = r.left + tile;
    r.bottom = r.top + tile;
    return r;
}

static void update_status(void)
{
    WCHAR text[160];
    const WCHAR *size = tile == 48 ? L"Small" : tile == 72 ? L"Medium" : L"Large";
    if (selected >= 0)
        wsprintfW(text, L" %d swatches    %s    %s  #%02X%02X%02X", count, size, swatches[selected].name, GetRValue(swatches[selected].color),
                  GetGValue(swatches[selected].color), GetBValue(swatches[selected].color));
    else
        wsprintfW(text, L" %d swatches    %s    nothing chosen", count, size);
    SetWindowTextW(status, text);
}

/* Lays out the status bar for a client area of cx by cy. */
static void layout(int cx, int cy)
{
    if (status_on)
        MoveWindow(status, 0, cy - STATUS_HEIGHT, cx, STATUS_HEIGHT, TRUE);
    ShowWindow(status, status_on ? SW_SHOW : SW_HIDE);
}

static void relayout(HWND h)
{
    RECT c;
    GetClientRect(h, &c);
    layout(c.right, c.bottom);
    InvalidateRect(h, NULL, TRUE);
    update_status();
}

static void choose(HWND h, int i)
{
    if (i < 0 || i >= count || i == selected)
        return;
    selected = i;
    say("chose %s", narrow(swatches[i].name));
    InvalidateRect(h, NULL, TRUE);
    update_status();
}

/* The palette as text next to the program: "name #rrggbb" lines. */
static int save(void)
{
    WCHAR path[MAX_PATH];
    char line[64];
    DWORD done;
    HANDLE f;
    WCHAR *slash;
    int i;
    GetModuleFileNameW(NULL, path, MAX_PATH);
    slash = wcsrchr(path, L'\\');
    lstrcpyW(slash ? slash + 1 : path, L"swatches.txt");
    f = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    if (f == INVALID_HANDLE_VALUE) {
        say("cannot save: error %lu", GetLastError());
        MessageBoxW(main_window, L"The palette could not be saved.", L"Swatches", MB_OK | MB_ICONERROR);
        return 0;
    }
    for (i = 0; i < count; i++) {
        int n = wsprintfA(line, "%s #%02X%02X%02X\r\n", narrow(swatches[i].name), GetRValue(swatches[i].color), GetGValue(swatches[i].color),
                          GetBValue(swatches[i].color));
        WriteFile(f, line, n, &done, NULL);
    }
    CloseHandle(f);
    modified = 0;
    say("saved %d swatches to swatches.txt", count);
    return 1;
}

static INT_PTR CALLBACK about_proc(HWND d, UINT msg, WPARAM wp, LPARAM lp)
{
    (void)lp;
    switch (msg) {
    case WM_INITDIALOG:
        return TRUE;
    case WM_COMMAND:
        if (LOWORD(wp) == IDOK || LOWORD(wp) == IDCANCEL) {
            EndDialog(d, LOWORD(wp));
            return TRUE;
        }
        break;
    }
    return FALSE;
}

static void command(HWND h, int id)
{
    switch (id) {
    case IDM_NEW:
        new_palette();
        say("new palette");
        relayout(h);
        break;
    case IDM_SAVE:
        save();
        break;
    case IDM_EXIT:
        SendMessageW(h, WM_CLOSE, 0, 0);
        break;
    case IDM_ADD:
        if (count == MAX_SWATCHES) {
            say("the palette is full");
            MessageBeep(MB_ICONWARNING);
            break;
        }
        swatches[count] = POOL[next_from_pool++ % POOL_SIZE];
        selected = count++;
        modified = 1;
        say("added %s (%d swatches)", narrow(swatches[selected].name), count);
        relayout(h);
        break;
    case IDM_REMOVE:
        if (selected < 0) {
            MessageBeep(MB_OK);
            break;
        }
        say("removed %s (%d swatches)", narrow(swatches[selected].name), count - 1);
        memmove(&swatches[selected], &swatches[selected + 1], (count - selected - 1) * sizeof(Swatch));
        count--;
        if (selected >= count)
            selected = count - 1;
        modified = 1;
        relayout(h);
        break;
    case IDM_NEXT:
        choose(h, selected + 1);
        break;
    case IDM_PREV:
        choose(h, selected - 1);
        break;
    case IDM_SMALL:
    case IDM_MEDIUM:
    case IDM_LARGE:
        tile = id == IDM_SMALL ? 48 : id == IDM_MEDIUM ? 72 : 104;
        CheckMenuRadioItem(GetMenu(h), IDM_SMALL, IDM_LARGE, id, MF_BYCOMMAND);
        say("view %s", id == IDM_SMALL ? "small" : id == IDM_MEDIUM ? "medium" : "large");
        relayout(h);
        break;
    case IDM_STATUS:
        status_on = !status_on;
        CheckMenuItem(GetMenu(h), IDM_STATUS, MF_BYCOMMAND | (status_on ? MF_CHECKED : MF_UNCHECKED));
        say("status bar %s", status_on ? "on" : "off");
        relayout(h);
        break;
    case IDM_ABOUT: {
        INT_PTR r;
        say("about");
        r = DialogBoxW(inst, MAKEINTRESOURCEW(IDD_ABOUT), h, about_proc);
        say("about box closed (%d)", (int)r);
        break;
    }
    }
}

static void paint(HWND h)
{
    PAINTSTRUCT ps;
    RECT c;
    int i;
    HDC dc = BeginPaint(h, &ps);
    HFONT old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
    HBRUSH edge = CreateSolidBrush(RGB(0x40, 0x40, 0x48));
    HPEN ring = CreatePen(PS_SOLID, 3, RGB(0x1A, 0x73, 0xE8));
    GetClientRect(h, &c);
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, RGB(0x30, 0x30, 0x38));
    for (i = 0; i < count; i++) {
        RECT r = tile_rect(i, c.right), label;
        HBRUSH fill = CreateSolidBrush(swatches[i].color);
        FillRect(dc, &r, fill);
        FrameRect(dc, &r, edge);
        DeleteObject(fill);
        if (i == selected) {
            HGDIOBJ op = SelectObject(dc, ring), ob = SelectObject(dc, GetStockObject(NULL_BRUSH));
            Rectangle(dc, r.left - 4, r.top - 4, r.right + 4, r.bottom + 4);
            SelectObject(dc, op);
            SelectObject(dc, ob);
        }
        SetRect(&label, r.left - GAP / 2, r.bottom + 4, r.right + GAP / 2, r.bottom + 4 + LABEL);
        DrawTextW(dc, swatches[i].name, -1, &label, DT_CENTER | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS);
    }
    if (count == 0)
        TextOutW(dc, GAP, GAP, L"The palette is empty: Edit, Add Swatch.", 39);
    SelectObject(dc, old);
    DeleteObject(edge);
    DeleteObject(ring);
    EndPaint(h, &ps);
}

static LRESULT CALLBACK window_proc(HWND h, UINT msg, WPARAM wp, LPARAM lp)
{
    switch (msg) {
    case WM_CREATE:
        status = CreateWindowExW(0, L"STATIC", L"", WS_CHILD | WS_VISIBLE | SS_LEFTNOWORDWRAP | SS_CENTERIMAGE | SS_SUNKEN, 0, 0, 0, 0, h,
                                 (HMENU)(INT_PTR)STATUS_ID, inst, NULL);
        SendMessageW(status, WM_SETFONT, (WPARAM)GetStockObject(DEFAULT_GUI_FONT), FALSE);
        new_palette();
        update_status();
        say("WM_CREATE");
        return 0;
    case WM_SIZE:
        say("WM_SIZE %d %dx%d", (int)wp, LOWORD(lp), HIWORD(lp));
        layout(LOWORD(lp), HIWORD(lp));
        return 0;
    case WM_PAINT:
        paint(h);
        return 0;
    case WM_LBUTTONDOWN: {
        RECT c;
        int i;
        POINT p;
        p.x = (short)LOWORD(lp);
        p.y = (short)HIWORD(lp);
        GetClientRect(h, &c);
        for (i = 0; i < count; i++) {
            RECT r = tile_rect(i, c.right);
            if (PtInRect(&r, p))
                choose(h, i);
        }
        return 0;
    }
    case WM_INITMENUPOPUP:
        EnableMenuItem((HMENU)wp, IDM_REMOVE, MF_BYCOMMAND | (selected >= 0 ? MF_ENABLED : MF_GRAYED));
        return 0;
    case WM_COMMAND:
        if (lp == 0)
            command(h, LOWORD(wp));
        return 0;
    case WM_CLOSE:
        if (modified) {
            int r = MessageBoxW(h, L"Save the changes to the palette?", L"Swatches", MB_YESNOCANCEL | MB_ICONQUESTION);
            say("WM_CLOSE: asked to save, answer %d", r);
            if (r == IDCANCEL || (r == IDYES && !save()))
                return 0;
        } else {
            say("WM_CLOSE");
        }
        DestroyWindow(h);
        return 0;
    case WM_DESTROY:
        say("WM_DESTROY");
        PostQuitMessage(0);
        return 0;
    }
    return DefWindowProcW(h, msg, wp, lp);
}

int WINAPI WinMain(HINSTANCE instance, HINSTANCE prev, LPSTR cmdline, int show)
{
    WNDCLASSEXW wc;
    HACCEL accel;
    MSG m;
    int r;
    (void)prev;
    (void)cmdline;
    inst = instance;
    memset(&wc, 0, sizeof wc);
    wc.cbSize = sizeof wc;
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = window_proc;
    wc.hInstance = instance;
    wc.hIcon = LoadIconW(instance, MAKEINTRESOURCEW(IDI_APP));
    wc.hIconSm = (HICON)LoadImageW(instance, MAKEINTRESOURCEW(IDI_APP), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), 0);
    wc.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    wc.lpszMenuName = MAKEINTRESOURCEW(IDR_MENU);
    wc.lpszClassName = CLASS_NAME;
    if (!RegisterClassExW(&wc)) {
        say("RegisterClassEx failed: error %lu", GetLastError());
        return 1;
    }
    accel = LoadAcceleratorsW(instance, MAKEINTRESOURCEW(IDR_ACCEL));
    main_window = CreateWindowExW(0, CLASS_NAME, L"Swatches", WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 560, 420, NULL, NULL, instance, NULL);
    if (main_window == NULL) {
        say("CreateWindowEx failed: error %lu", GetLastError());
        return 1;
    }
    ShowWindow(main_window, show);
    UpdateWindow(main_window);
    say("shown");
    while ((r = GetMessageW(&m, NULL, 0, 0)) > 0) {
        if (!TranslateAcceleratorW(main_window, accel, &m)) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    say("exit %d", (int)m.wParam);
    return (int)m.wParam;
}
