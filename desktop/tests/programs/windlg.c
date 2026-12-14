/* The desktop test's menus and dialogs program: a window whose class
   gives it a menu bar (windlg.rc), shown for the screenshots
   1. with its File menu open from the keyboard and the Recent submenu
      open from it ("menus"),
   2. with its system menu open ("menus-system"),
   3. with a dialog from a resource template, the focus in its first edit
      control ("dialog"),
   4. with message boxes: information with OK ("msgbox-info"), a warning
      asking Yes, No or Cancel ("msgbox-question"), an error with Retry and
      Cancel ("msgbox-error"),
   7. with comdlg32's dialogs: ChooseColor fully open, a colour and three
      custom ones given ("comdlg-color"); ChooseFont with Op Sans 12 bold
      and its effects ("comdlg-font"); GetOpenFileName with several files
      chosen in the list of a folder the program makes beside itself
      (and takes away after) ("comdlg-open-several"); PrintDlg's box saying there is no printer
      ("comdlg-print").

   It works with the compositor's test through named events: when state n
   (1-10) is drawn it sets "OpGuiDlgReady<n>", and at "OpGuiDlgNext<n>" it
   closes what it shows and goes on; it closes its window after the last.
   A thread timer does that from inside the menu, dialog and message box
   loops. Without the events (run alone) it goes on after two seconds. */
// libs: user32 gdi32 comdlg32
#include <windows.h>
#include <commdlg.h>
#include <dlgs.h>
#include <stdio.h>

#define STATES 10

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

/* The comdlg32 dialogs' hook: remembers the dialog (the Explorer-style
   Open dialog's hook gets a child dialog of it). */
static UINT_PTR CALLBACK hook(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    (void)wp, (void)lp;
    if (m == WM_INITDIALOG)
        dlg = state == 9 ? GetParent(h) : h;
    return 0;
}

/* Chooses `name` in the Open dialog's list of files, as a click with Ctrl
   held does. */
static void choose(const wchar_t *name)
{
    HWND l = GetDlgItem(dlg, lst1);
    LRESULT i = SendMessageW(l, LB_FINDSTRINGEXACT, (WPARAM)-1, (LPARAM)name);
    if (i < 0)
        return;
    SendMessageW(l, LB_SETSEL, TRUE, i);
    SendMessageW(l, LB_SETCARETINDEX, i, 0);
    SendMessageW(dlg, WM_COMMAND, MAKEWPARAM(lst1, LBN_SELCHANGE), (LPARAM)l);
}

static int chosen;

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
    case 7:
    case 8:
        return dlg && IsWindowVisible(dlg);
    case 9:
        if (!dlg || !IsWindowVisible(dlg))
            return 0;
        if (!chosen) {
            chosen = 1;
            choose(L"letter.txt");
            choose(L"plan.txt");
            choose(L"todo.txt");
            return 0;
        }
        return 1;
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
    case 7:
    case 8:
    case 9:
        PostMessageW(dlg, WM_COMMAND, IDCANCEL, (LPARAM)GetDlgItem(dlg, IDCANCEL));
        break;
    case 10:
        PostMessageW(msgbox(), WM_COMMAND, IDNO, 0);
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
    dlg = NULL;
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

    begin(7);
    static COLORREF custom[16];
    for (int i = 0; i < 16; i++)
        custom[i] = RGB(255, 255, 255);
    custom[0] = RGB(0xE0, 0x60, 0x30);
    custom[1] = RGB(0x30, 0xA0, 0x60);
    custom[8] = RGB(0x60, 0x40, 0xC0);
    CHOOSECOLORW cc = {sizeof cc};
    cc.hwndOwner = main_w;
    cc.rgbResult = RGB(0x30, 0x80, 0xC0);
    cc.lpCustColors = custom;
    cc.Flags = CC_FULLOPEN | CC_RGBINIT | CC_ENABLEHOOK;
    cc.lpfnHook = hook;
    ChooseColorW(&cc);

    begin(8);
    LOGFONTW lf = {0};
    lf.lfHeight = -16;
    lf.lfWeight = FW_BOLD;
    wcscpy(lf.lfFaceName, L"Op Sans");
    CHOOSEFONTW cf = {sizeof cf};
    cf.hwndOwner = main_w;
    cf.lpLogFont = &lf;
    cf.rgbColors = RGB(0, 0, 0); /* Black, the first of the sixteen */
    cf.Flags = CF_SCREENFONTS | CF_EFFECTS | CF_INITTOLOGFONTSTRUCT | CF_ENABLEHOOK;
    cf.lpfnHook = hook;
    ChooseFontW(&cf);

    /* A folder beside the program with five files, two of them logs. */
    begin(9);
    wchar_t folder[MAX_PATH];
    GetModuleFileNameW(NULL, folder, MAX_PATH);
    wcscpy(wcsrchr(folder, L'\\') + 1, L"several");
    CreateDirectoryW(folder, NULL);
    const wchar_t *names[] = {L"budget.txt", L"letter.txt", L"plan.txt", L"todo.txt", L"week.log"};
    for (int i = 0; i < 5; i++) {
        wchar_t p[MAX_PATH];
        swprintf(p, MAX_PATH, L"%ls\\%ls", folder, names[i]);
        HANDLE f = CreateFileW(p, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
        if (f == INVALID_HANDLE_VALUE)
            printf("windlg: cannot make %ls\n", p);
        else
            CloseHandle(f);
    }
    wchar_t files[512] = L"";
    OPENFILENAMEW of = {sizeof of};
    of.hwndOwner = main_w;
    of.lpstrFilter = L"Text files (*.txt)\0*.txt\0All files\0*.*\0";
    of.lpstrFile = files;
    of.nMaxFile = 512;
    of.lpstrInitialDir = folder;
    of.Flags = OFN_EXPLORER | OFN_ALLOWMULTISELECT | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_ENABLEHOOK;
    of.lpfnHook = hook;
    GetOpenFileNameW(&of);
    /* The folder goes again (other scenes list this directory). */
    for (int i = 0; i < 5; i++) {
        wchar_t p[MAX_PATH];
        swprintf(p, MAX_PATH, L"%ls\\%ls", folder, names[i]);
        DeleteFileW(p);
    }
    RemoveDirectoryW(folder);

    begin(10);
    PRINTDLGW pd = {sizeof pd};
    pd.hwndOwner = main_w;
    pd.Flags = PD_ENABLEPRINTHOOK;
    pd.lpfnPrintHook = hook;
    PrintDlgW(&pd);
    state = 0;

    DestroyWindow(main_w);
    MSG m;
    while (GetMessageW(&m, NULL, 0, 0) > 0)
        DispatchMessageW(&m);
    printf("windlg done\n");
    return 0;
}
