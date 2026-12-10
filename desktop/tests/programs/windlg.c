/* The desktop test's menus and dialogs program: a window whose class
   gives it a menu bar (windlg.rc), shown for the screenshots
   1. with its File menu open from the keyboard and the Recent submenu
      open from it ("menus"),
   2. with its system menu open ("menus-system"),
   3. with a dialog from a resource template, the focus in its first edit
      control ("dialog"),
   4. with message boxes: information with OK ("msgbox-info"), a warning
      asking Yes, No or Cancel ("msgbox-question"), an error with Retry and
      Cancel ("msgbox-error").

   It works with the compositor's test through named events: when state n
   (1-6) is drawn it sets "OpGuiDlgReady<n>", and at "OpGuiDlgNext<n>" it
   closes what it shows and goes on; it closes its window after the last.
   A thread timer does that from inside the menu, dialog and message box
   loops. Without the events (run alone) it goes on after two seconds. */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>

#define STATES 6

static HWND main_w, dlg;
static HANDLE ready[STATES + 1], next_[STATES + 1];
static int state, ticks, drawn_at, closed;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        HDC dc = BeginPaint(h, &ps);
        NONCLIENTMETRICSW nc = {sizeof nc};
        SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, sizeof nc, &nc, 0);
        HFONT f = CreateFontIndirectW(&nc.lfMessageFont);
        HGDIOBJ o = SelectObject(dc, f);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, RGB(0x1B, 0x1F, 0x26));
        RECT r;
        GetClientRect(h, &r);
        r.left += 16;
        r.top += 12;
        DrawTextW(dc, L"Notes are kept here.\nUse the File menu to open or save them.", -1, &r, DT_LEFT | DT_TOP);
        SelectObject(dc, o);
        DeleteObject(f);
        EndPaint(h, &ps);
        return 0;
    }
    if (m == WM_DESTROY)
        PostQuitMessage(0);
    return DefWindowProcW(h, m, wp, lp);
}

static INT_PTR CALLBACK dlg_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    (void)lp;
    switch (m) {
    case WM_INITDIALOG:
        dlg = h;
        SetDlgItemTextW(h, 100, L"Ada Lovelace");
        SetDlgItemTextW(h, 101, L"C:\\Notes");
        CheckDlgButton(h, 102, BST_CHECKED);
        CheckRadioButton(h, 104, 105, 104);
        SendDlgItemMessageW(h, 106, CB_ADDSTRING, 0, (LPARAM)L"UTF-8");
        SendDlgItemMessageW(h, 106, CB_ADDSTRING, 0, (LPARAM)L"UTF-16");
        SendDlgItemMessageW(h, 106, CB_SETCURSEL, 0, 0);
        return TRUE; /* the focus to the first control that takes it */
    case WM_COMMAND:
        if (LOWORD(wp) == IDOK || LOWORD(wp) == IDCANCEL) {
            EndDialog(h, LOWORD(wp));
            return TRUE;
        }
        break;
    }
    return FALSE;
}

/* How many popup menu windows are showing. */
static int menus_shown(void)
{
    int n = 0;
    HWND p = NULL;
    while ((p = FindWindowExW(NULL, p, L"#32768", NULL)) != NULL)
        if (IsWindowVisible(p))
            n++;
    return n;
}

/* A message box of this thread that is showing (class #32770 owned by the
   main window). */
static HWND msgbox(void)
{
    HWND p = NULL;
    while ((p = FindWindowExW(NULL, p, L"#32770", NULL)) != NULL)
        if (IsWindowVisible(p) && GetWindow(p, GW_OWNER) == main_w)
            return p;
    return NULL;
}

/* Whether state `state` is on the screen. */
static int shown(void)
{
    switch (state) {
    case 1:
        return menus_shown() == 2;
    case 2:
        return menus_shown() == 1;
    case 3:
        return dlg && IsWindowVisible(dlg);
    default:
        return msgbox() != NULL;
    }
}

static void close_state(void)
{
    switch (state) {
    case 1:
    case 2:
        EndMenu();
        break;
    case 3:
        EndDialog(dlg, IDOK);
        break;
    case 4:
        PostMessageW(msgbox(), WM_COMMAND, IDOK, 0);
        break;
    default:
        PostMessageW(msgbox(), WM_COMMAND, IDCANCEL, 0);
        break;
    }
}

/* Every 50 ms, in whatever loop runs: says when the state is drawn (half
   a second after it shows, for its painting), and closes it when told. */
static VOID CALLBACK tick(HWND h, UINT m, UINT_PTR id, DWORD t)
{
    (void)h, (void)m, (void)id, (void)t;
    if (state == 0 || closed == state)
        return;
    ticks++;
    if (!drawn_at) {
        if (shown())
            drawn_at = ticks;
        return;
    }
    if (ticks == drawn_at + 10 && ready[state])
        SetEvent(ready[state]);
    int go = next_[state] ? WaitForSingleObject(next_[state], 0) == WAIT_OBJECT_0 : ticks > drawn_at + 40;
    if (ticks > drawn_at + 10 && go) {
        closed = state;
        close_state();
    }
}

static void begin(int s)
{
    state = s;
    ticks = 0;
    drawn_at = 0;
}

static void post_key(UINT vk)
{
    PostMessageW(main_w, WM_KEYDOWN, vk, 1);
    PostMessageW(main_w, WM_KEYUP, vk, 0xC0000001);
}

/* Handles messages until state `s` has been closed. */
static void until_closed(int s)
{
    MSG m;
    while (closed != s && GetMessageW(&m, NULL, 0, 0) > 0) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
}

int main(void)
{
    for (int i = 1; i <= STATES; i++) {
        wchar_t n[32];
        swprintf(n, 32, L"OpGuiDlgReady%d", i);
        ready[i] = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, n);
        swprintf(n, 32, L"OpGuiDlgNext%d", i);
        next_[i] = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, n);
    }
    HINSTANCE inst = GetModuleHandleW(NULL);
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = proc;
    wc.hInstance = inst;
    wc.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    wc.lpszMenuName = L"MAINMENU";
    wc.lpszClassName = L"DlgTest";
    RegisterClassW(&wc);
    main_w = CreateWindowExW(0, L"DlgTest", L"Notes", WS_OVERLAPPEDWINDOW, 120, 90, 560, 380, NULL, NULL, inst, NULL);
    ShowWindow(main_w, SW_SHOWNORMAL);
    UpdateWindow(main_w);
    SetTimer(NULL, 0, 50, tick);

    /* 1: Alt+F opens File; down to Recent (over the separator), right
       opens it. */
    begin(1);
    PostMessageW(main_w, WM_SYSCOMMAND, SC_KEYMENU, 'f');
    for (int i = 0; i < 4; i++)
        post_key(VK_DOWN);
    post_key(VK_RIGHT);
    until_closed(1);

    /* 2: Alt+Space opens the system menu. */
    begin(2);
    PostMessageW(main_w, WM_SYSCOMMAND, SC_KEYMENU, ' ');
    until_closed(2);

    begin(3);
    DialogBoxParamW(inst, L"SETTINGS", main_w, dlg_proc, 0);

    begin(4);
    MessageBoxW(main_w, L"The notes were saved.", L"Notes", MB_OK | MB_ICONINFORMATION);
    begin(5);
    MessageBoxW(main_w, L"Do you want to save the changes to notes.txt?", L"Notes", MB_YESNOCANCEL | MB_ICONWARNING);
    begin(6);
    MessageBoxW(main_w, L"notes.txt could not be opened.\nAnother program may be using it.", L"Notes", MB_RETRYCANCEL | MB_ICONERROR);
    state = 0;

    DestroyWindow(main_w);
    MSG m;
    while (GetMessageW(&m, NULL, 0, 0) > 0)
        DispatchMessageW(&m);
    printf("windlg done\n");
    return 0;
}
