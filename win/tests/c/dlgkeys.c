/* The dialog manager's keyboard interface, with key messages built here
   and given to IsDialogMessage (no input is made): Tab and Shift+Tab
   among tab stops (passing over disabled and hidden controls, and into
   and out of a nested DS_CONTROL dialog), arrows in a group (radio
   buttons checked as the focus reaches them), Return (the focused push
   button, else the default id), Escape, mnemonics (WM_CHAR and
   WM_SYSCHAR: statics give the focus to the control after them, push
   buttons are pressed, other buttons clicked; WM_SYSCHAR without one
   becomes SC_KEYMENU), the default push button following the focus,
   WM_NEXTDLGCTL, DM_SETDEFID, a multi-line edit control's Tab and
   Return, GetNextDlgTabItem and GetNextDlgGroupItem, and the UI state
   (WM_CHANGEUISTATE and the first Tab). A Windows run in which another
   program on the host takes the activation (the focus goes) says it
   cannot be compared. */
// libs: user32 gdi32
#include "helpers/dlglog.h"

static HWND dlg, inner;

static INT_PTR CALLBACK dproc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    switch (m) {
    case WM_COMMAND:
    case WM_NEXTDLGCTL:
        dl_print("dlg", h, m, wp, lp);
        break;
    case WM_SYSCOMMAND:
        dl_print("dlg", h, m, wp & 0xFFF0, lp);
        SetWindowLongPtrW(h, DWLP_MSGRESULT, 0);
        return TRUE; /* no menu loop */
    case WM_CHANGEUISTATE:
    case WM_UPDATEUISTATE:
        if (h == dlg)
            dl_print("dlg", h, m, wp, lp);
        break;
    }
    return m == WM_INITDIALOG;
}

static void state(void)
{
    static int warned;
    /* The focus is always in the dialog here, unless another program on
       the host took the activation from this thread (Windows only). */
    if (!GetFocus() && !warned) {
        fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the dialog lost the focus to another program on the host\n");
        warned = 1;
    }
    printf("   focus %s defid %llx def", dl_nm(GetFocus()), (unsigned long long)SendMessageW(dlg, DM_GETDEFID, 0, 0));
    for (HWND c = GetWindow(dlg, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT)) {
        wchar_t cls[16];
        GetClassNameW(c, cls, 16);
        DWORD s = GetWindowLongW(c, GWL_STYLE);
        if (!lstrcmpiW(cls, L"Button") && (s & 0xF) == BS_DEFPUSHBUTTON)
            printf(" %d", GetDlgCtrlID(c));
    }
    printf(" checked");
    for (int id = 103; id <= 106; id++)
        if (IsDlgButtonChecked(dlg, id))
            printf(" %d", id);
    printf("\n");
}

static void pump(void)
{
    MSG m;
    while (PeekMessageW(&m, 0, 0, 0, PM_REMOVE)) {
        if (!IsDialogMessageW(dlg, &m)) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

/* A key message through IsDialogMessage, what it led to, and the state. */
static void key(const char *what, UINT msg, WPARAM vk, int shift)
{
    printf("-- %s (focus %s)\n", what, dl_nm(GetFocus()));
    dl_on = 1;
    BOOL r = dl_key(dlg, msg, vk, shift);
    pump();
    dl_on = 0;
    printf("   IsDialogMessage %d\n", r);
    state();
}

static void focus(int id)
{
    HWND c = GetDlgItem(dlg, id);
    if (!c)
        c = GetDlgItem(inner, id);
    SetFocus(c);
}

static void tables(void)
{
    printf("== GetNextDlgTabItem / GetNextDlgGroupItem\n");
    HWND all[64];
    int n = 0;
    /* (Not the nested dialog itself: Windows answers oddly for it.) */
    for (HWND c = GetWindow(dlg, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT)) {
        if (c != inner)
            all[n++] = c;
        else
            for (HWND k = GetWindow(inner, GW_CHILD); k; k = GetWindow(k, GW_HWNDNEXT))
                all[n++] = k;
    }
    printf("null: tab next %s prev %s group next %s prev %s\n", dl_nm(GetNextDlgTabItem(dlg, NULL, FALSE)), dl_nm(GetNextDlgTabItem(dlg, NULL, TRUE)),
           dl_nm(GetNextDlgGroupItem(dlg, NULL, FALSE)), dl_nm(GetNextDlgGroupItem(dlg, NULL, TRUE)));
    for (int i = 0; i < n; i++) {
        HWND p = GetParent(all[i]);
        printf("%s: tab next %s prev %s group next %s prev %s", dl_nm(all[i]), dl_nm(GetNextDlgTabItem(dlg, all[i], FALSE)),
               dl_nm(GetNextDlgTabItem(dlg, all[i], TRUE)), dl_nm(GetNextDlgGroupItem(p, all[i], FALSE)), dl_nm(GetNextDlgGroupItem(p, all[i], TRUE)));
        if (p == inner)
            printf(" (inner: tab next %s prev %s)", dl_nm(GetNextDlgTabItem(inner, all[i], FALSE)), dl_nm(GetNextDlgTabItem(inner, all[i], TRUE)));
        printf("\n");
    }
    SetLastError(0);
    HWND x = GetNextDlgTabItem(dlg, GetDesktopWindow(), FALSE);
    DWORD e = GetLastError();
    printf("a window outside the dialog: %s error %lu\n", dl_nm(x), e);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    dl_fonts();
    dl_watchdog(20000);
    HINSTANCE inst = GetModuleHandleW(NULL);
    const DWORD C = WS_CHILD | WS_VISIBLE;
    dl_head(WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_SETFONT | DS_MODALFRAME, 0, 0, 0, 260, 200, NULL, NULL, L"Keys", 8, L"Op Sans");
    dl_item(C | SS_LEFT, 0, 5, 5, 40, 10, 100, DL_STATIC, L"&Name:");
    dl_item(C | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL, 0, 50, 5, 80, 12, 101, DL_EDIT, L"abc");
    dl_item(C | BS_GROUPBOX | WS_GROUP, 0, 5, 20, 120, 60, 102, DL_BUTTON, L"C&hoice");
    dl_item(C | BS_AUTORADIOBUTTON | WS_GROUP | WS_TABSTOP, 0, 10, 30, 60, 10, 103, DL_BUTTON, L"&One");
    dl_item(C | BS_AUTORADIOBUTTON, 0, 10, 42, 60, 10, 104, DL_BUTTON, L"T&wo");
    dl_item(C | BS_AUTORADIOBUTTON | WS_DISABLED, 0, 10, 54, 60, 10, 105, DL_BUTTON, L"Th&ree");
    dl_item(C | BS_AUTOCHECKBOX | WS_GROUP | WS_TABSTOP, 0, 5, 85, 60, 10, 106, DL_BUTTON, L"&Check");
    dl_item(C | BS_PUSHBUTTON | WS_TABSTOP, 0, 5, 100, 50, 14, 107, DL_BUTTON, L"&Push");
    dl_item(C | SS_LEFT | WS_GROUP, 0, 5, 120, 40, 10, 108, DL_STATIC, L"&Later");
    dl_item(C | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL | WS_DISABLED, 0, 50, 120, 80, 12, 109, DL_EDIT, L"off");
    dl_item(C | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL, 0, 50, 135, 80, 12, 110, DL_EDIT, L"on");
    dl_item(WS_CHILD | BS_PUSHBUTTON | WS_TABSTOP, 0, 140, 5, 50, 14, 111, DL_BUTTON, L"&Zed");
    dl_item(C | WS_TABSTOP | WS_BORDER | ES_MULTILINE | WS_GROUP, 0, 140, 25, 80, 40, 112, DL_EDIT, L"multi");
    dl_item(C | BS_DEFPUSHBUTTON | WS_TABSTOP | WS_GROUP, 0, 140, 180, 50, 14, IDOK, DL_BUTTON, L"OK");
    dl_item(C | BS_PUSHBUTTON | WS_TABSTOP, 0, 200, 180, 50, 14, IDCANCEL, DL_BUTTON, L"Cancel");
    dlg = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);

    /* The nested dialog, between Push and the static Later. */
    dl_head(WS_CHILD | WS_VISIBLE | DS_CONTROL | DS_SETFONT, WS_EX_CONTROLPARENT, 140, 100, 100, 40, NULL, NULL, L"", 8, L"Op Sans");
    dl_item(C | BS_PUSHBUTTON | WS_TABSTOP | WS_GROUP, 0, 5, 5, 40, 14, 201, DL_BUTTON, L"&X");
    dl_item(C | BS_PUSHBUTTON | WS_TABSTOP, 0, 50, 5, 40, 14, 202, DL_BUTTON, L"&Y");
    inner = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, dlg, dproc, 0);
    SetWindowPos(inner, GetDlgItem(dlg, 107), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    printf("inner: %s style %08lx ex %08lx\n", dl_nm(inner), (unsigned long)GetWindowLongW(inner, GWL_STYLE), (unsigned long)GetWindowLongW(inner, GWL_EXSTYLE));

    dl_subclass(dlg);
    UINT w[] = {WM_SETFOCUS, BM_SETSTYLE, BM_CLICK, BM_SETSTATE, EM_SETSEL, BM_SETCHECK, WM_CHAR, WM_KEYDOWN};
    for (int i = 0; i < (int)(sizeof w / sizeof w[0]); i++)
        dl_watch[dl_nwatch++] = w[i];

    tables();

    printf("== the UI state\n");
    SendMessageW(dlg, WM_CHANGEUISTATE, MAKEWPARAM(UIS_SET, UISF_HIDEFOCUS | UISF_HIDEACCEL), 0);
    printf("set on the dialog: dialog %lld, Push %lld\n", (long long)SendMessageW(dlg, WM_QUERYUISTATE, 0, 0),
           (long long)SendDlgItemMessageW(dlg, 107, WM_QUERYUISTATE, 0, 0));
    dl_on = 1;
    SendDlgItemMessageW(dlg, 107, WM_CHANGEUISTATE, MAKEWPARAM(UIS_CLEAR, UISF_HIDEACCEL), 0);
    SendDlgItemMessageW(dlg, 107, WM_CHANGEUISTATE, MAKEWPARAM(UIS_CLEAR, UISF_HIDEACCEL), 0);
    dl_on = 0;
    printf("cleared HIDEACCEL from Push (twice): dialog %lld, Push %lld, inner X %lld\n", (long long)SendMessageW(dlg, WM_QUERYUISTATE, 0, 0),
           (long long)SendDlgItemMessageW(dlg, 107, WM_QUERYUISTATE, 0, 0), (long long)SendDlgItemMessageW(inner, 201, WM_QUERYUISTATE, 0, 0));

    printf("== Tab\n");
    focus(101);
    state();
    key("tab", WM_KEYDOWN, VK_TAB, 0);
    printf("   UI state now %lld\n", (long long)SendMessageW(dlg, WM_QUERYUISTATE, 0, 0));
    for (int i = 0; i < 8; i++)
        key("tab", WM_KEYDOWN, VK_TAB, 0);
    for (int i = 0; i < 9; i++)
        key("shift+tab", WM_KEYDOWN, VK_TAB, 1);

    printf("== arrows\n");
    focus(103);
    key("down", WM_KEYDOWN, VK_DOWN, 0);
    key("down (past the disabled one)", WM_KEYDOWN, VK_DOWN, 0);
    key("up", WM_KEYDOWN, VK_UP, 0);
    key("right", WM_KEYDOWN, VK_RIGHT, 0);
    focus(106);
    key("down on a group of one", WM_KEYDOWN, VK_DOWN, 0);
    focus(IDOK);
    key("right on OK", WM_KEYDOWN, VK_RIGHT, 0);
    key("left", WM_KEYDOWN, VK_LEFT, 0);
    focus(101);
    key("left in an edit control", WM_KEYDOWN, VK_LEFT, 0);

    printf("== Return and Escape\n");
    focus(107);
    key("return on a push button", WM_KEYDOWN, VK_RETURN, 0);
    focus(101);
    key("return in an edit control", WM_KEYDOWN, VK_RETURN, 0);
    focus(106);
    key("return on a check box", WM_KEYDOWN, VK_RETURN, 0);
    key("escape", WM_KEYDOWN, VK_ESCAPE, 0);
    SendMessageW(dlg, DM_SETDEFID, 107, 0);
    focus(101);
    key("return, DM_SETDEFID 107", WM_KEYDOWN, VK_RETURN, 0);
    SendMessageW(dlg, DM_SETDEFID, IDOK, 0);
    focus(112);
    key("tab in a multi-line edit control", WM_KEYDOWN, VK_TAB, 0);
    focus(112);
    key("return in a multi-line edit control", WM_KEYDOWN, VK_RETURN, 0);
    {
        char t[32];
        GetDlgItemTextA(dlg, 112, t, sizeof t);
        printf("   its text '%s'\n", t);
    }

    printf("== mnemonics\n");
    focus(107);
    key("char n", WM_CHAR, 'n', 0);
    key("char x in the edit control", WM_CHAR, 'x', 0);
    key("syschar w in the edit control", WM_SYSCHAR, 'w', 0);
    key("char c", WM_CHAR, 'c', 0);
    key("char C", WM_CHAR, 'C', 0);
    key("char p", WM_CHAR, 'p', 0);
    key("char h (group box)", WM_CHAR, 'h', 0);
    key("char r (disabled)", WM_CHAR, 'r', 0);
    key("char l (static before a disabled edit)", WM_CHAR, 'l', 0);
    focus(106);
    key("char z (hidden push button)", WM_CHAR, 'z', 0);
    focus(106);
    key("char y (nested dialog)", WM_CHAR, 'y', 0);
    focus(201);
    key("char p from the nested dialog", WM_CHAR, 'p', 0);
    key("char o from the nested dialog", WM_CHAR, 'o', 0);
    focus(107);
    key("char o from Push (not default)", WM_CHAR, 'o', 0);
    focus(106);
    key("char q (none)", WM_CHAR, 'q', 0);
    key("syschar q (none)", WM_SYSCHAR, 'q', 0);
    key("char tab", WM_CHAR, 9, 0);

    printf("== WM_NEXTDLGCTL\n");
    focus(101);
    dl_on = 1;
    printf("next: %lld\n", (long long)SendMessageW(dlg, WM_NEXTDLGCTL, 0, 0));
    state();
    printf("previous: %lld\n", (long long)SendMessageW(dlg, WM_NEXTDLGCTL, 1, 0));
    state();
    printf("Cancel: %lld\n", (long long)SendMessageW(dlg, WM_NEXTDLGCTL, (WPARAM)GetDlgItem(dlg, IDCANCEL), 1));
    state();
    printf("the edit control: %lld\n", (long long)SendMessageW(dlg, WM_NEXTDLGCTL, (WPARAM)GetDlgItem(dlg, 110), 1));
    state();
    dl_on = 0;

    printf("== IsDialogMessage\n");
    {
        MSG m = {0};
        m.hwnd = GetDesktopWindow();
        m.message = WM_KEYDOWN;
        m.wParam = VK_TAB;
        printf("a window outside: %d\n", IsDialogMessageW(dlg, &m));
        m.hwnd = GetDlgItem(dlg, 101);
        m.message = WM_USER + 5;
        printf("another message: %d\n", IsDialogMessageW(dlg, &m));
        m.hwnd = GetDlgItem(inner, 201);
        m.message = WM_KEYDOWN;
        m.wParam = VK_TAB;
        focus(201);
        dl_on = 1;
        printf("tab given to the nested dialog's IsDialogMessage: %d\n", IsDialogMessageW(inner, &m));
        dl_on = 0;
        state();
    }

    DestroyWindow(dlg);
    printf("done, dialog %d\n", IsWindow(dlg));
    return 0;
}
