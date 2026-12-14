/* Dialogs made from templates: the dialog class (#32770), the order in
   which the dialog and its controls are made and told things, the styles
   the dialog manager adds, dialog units from the template's font (Op
   Sans, loaded privately, so that both sides measure the same font),
   MapDialogRect, where pop-up, child and centred dialogs go, DLGTEMPLATEEX
   (DWORD ids, italic, weight, character set), creation data and ordinal
   titles, templates from the program's resources (dlgcreate.rc: a
   DIALOGEX by number, a DIALOG by name, an ICON control by number),
   failures (a class that does not exist, DS_NOFAILCREATE, a missing
   resource), DefDlgProc (DWLP_MSGRESULT, its defaults, WM_CLOSE,
   DM_GETDEFID and DM_SETDEFID), an ANSI dialog, and the helpers for a
   dialog's items (GetDlgItemInt and the rest, with their errors). */
// libs: user32 gdi32
#include "helpers/dlglog.h"

static HINSTANCE inst;
static INT_PTR init_result = TRUE;
static int proc_mode;

static INT_PTR CALLBACK dproc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_COMMAND)
        dl_print("proc", h, m, wp, lp);
    if (m == WM_INITDIALOG)
        return init_result;
    if (m == WM_USER + 100) {
        printf("  proc sees DWLP_MSGRESULT %lld\n", (long long)GetWindowLongPtrW(h, DWLP_MSGRESULT));
        switch (proc_mode) {
        case 1:
            SetWindowLongPtrW(h, DWLP_MSGRESULT, 0x77);
            return TRUE;
        case 2:
            return TRUE;
        case 3:
            return 5;
        }
        return FALSE;
    }
    if (m == WM_CTLCOLORSTATIC && proc_mode == 4)
        return 0x99;
    return FALSE;
}

/* The dialog class of the creation test: prints what the dialog is told. */
static LRESULT CALLBACK logdlg(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    switch (m) {
    case WM_NCCREATE:
    case WM_CREATE:
        dl_print("dlg", h, m, 0, 0);
        break;
    case WM_SETFONT:
    case WM_INITDIALOG:
    case WM_SHOWWINDOW:
    case DM_GETDEFID:
    case WM_SETFOCUS:
    case WM_SIZE:
        dl_print("dlg", h, m, wp, lp);
        break;
    case WM_CHANGEUISTATE:
    case WM_UPDATEUISTATE:
        dl_print("dlg", h, m, 0, 0);
        break;
    }
    LRESULT r = DefDlgProcW(h, m, wp, lp);
    /* UIS_INITIALIZE hides the focus rectangles and the mnemonics' lines
       when the host's last input came from the mouse, and shows them
       (sending no WM_UPDATEUISTATE) when it came from the keyboard; OpOS
       has no keyboard input before the test, so the second case is not
       compared. */
    if (m == WM_CHANGEUISTATE && LOWORD(wp) == UIS_INITIALIZE && !(GetWindowLongW(h, GWL_STYLE) & WS_CHILD)) {
        static int told;
        LRESULT ui = SendMessageW(h, WM_QUERYUISTATE, 0, 0);
        if ((ui & (UISF_HIDEFOCUS | UISF_HIDEACCEL)) != (UISF_HIDEFOCUS | UISF_HIDEACCEL) && !told) {
            told = 1;
            fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the host's last input came from the keyboard (dialogs show keyboard cues)\n");
        }
    }
    return r;
}

/* Controls of the creation test: superclasses that print what they are
   told. */
static WNDPROC base[3];
static const wchar_t *names[3] = {L"LBtn", L"LEdit", L"LStat"};
static LRESULT CALLBACK logctl(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    wchar_t cls[16];
    GetClassNameW(h, cls, 16);
    int i = 0;
    while (i < 2 && lstrcmpW(cls, names[i]))
        i++;
    switch (m) {
    case WM_CREATE:
        dl_print("ctl", h, m, 0, 0);
        break;
    case WM_SETFONT:
    case WM_GETDLGCODE:
    case EM_SETSEL:
    case WM_SETFOCUS:
    case BM_SETSTYLE:
    case WM_SHOWWINDOW:
        dl_print("ctl", h, m, wp, lp);
        break;
    case WM_UPDATEUISTATE:
        dl_print("ctl", h, m, 0, 0);
        break;
    }
    return CallWindowProcW(base[i], h, m, wp, lp);
}

static void superclasses(void)
{
    const wchar_t *from[3] = {L"Button", L"Edit", L"Static"};
    for (int i = 0; i < 3; i++) {
        WNDCLASSEXW wc = {sizeof wc};
        GetClassInfoExW(NULL, from[i], &wc);
        base[i] = wc.lpfnWndProc;
        wc.lpfnWndProc = logctl;
        wc.lpszClassName = names[i];
        wc.hInstance = inst;
        wc.style &= ~CS_GLOBALCLASS;
        RegisterClassExW(&wc);
    }
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = logdlg;
    wc.cbWndExtra = DLGWINDOWEXTRA;
    wc.hInstance = inst;
    wc.lpszClassName = L"LogDlg";
    RegisterClassW(&wc);
}

/* Window rectangle relative to the parent's client area (the owner's for
   a pop-up), and the client size. */
static void rect(const char *what, HWND h)
{
    RECT r, c;
    GetWindowRect(h, &r);
    GetClientRect(h, &c);
    HWND p = (GetWindowLongW(h, GWL_STYLE) & WS_CHILD) ? GetParent(h) : GetWindow(h, GW_OWNER);
    if (p)
        MapWindowPoints(NULL, p, (POINT *)&r, 2);
    printf("%s: at %ld,%ld size %ldx%ld client %ldx%ld\n", what, r.left, r.top, r.right - r.left, r.bottom - r.top, c.right, c.bottom);
}

static void styles(const char *what, HWND h)
{
    printf("%s: %s style %08lx ex %08lx id %d\n", what, dl_nm(h), (unsigned long)GetWindowLongW(h, GWL_STYLE), (unsigned long)GetWindowLongW(h, GWL_EXSTYLE),
           GetDlgCtrlID(h));
}

static void controls(HWND dlg, int with_rects)
{
    for (HWND c = GetWindow(dlg, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT)) {
        char t[64];
        GetWindowTextA(c, t, sizeof t);
        printf("  %s style %08lx ex %08lx text '%s' unicode %d", dl_nm(c), (unsigned long)GetWindowLongW(c, GWL_STYLE),
               (unsigned long)GetWindowLongW(c, GWL_EXSTYLE), t, IsWindowUnicode(c));
        if (with_rects) {
            RECT r;
            GetWindowRect(c, &r);
            MapWindowPoints(NULL, dlg, (POINT *)&r, 2);
            printf(" at %ld,%ld %ldx%ld", r.left, r.top, r.right - r.left, r.bottom - r.top);
        }
        printf(" font %s\n", SendMessageW(c, WM_GETFONT, 0, 0) == SendMessageW(dlg, WM_GETFONT, 0, 0) ? "dialog's" : "other");
    }
}

static void units(const char *what, HWND d)
{
    RECT a = {0, 0, 4, 8}, b = {1, 2, 200, 100};
    MapDialogRect(d, &a);
    MapDialogRect(d, &b);
    HFONT f = (HFONT)SendMessageW(d, WM_GETFONT, 0, 0);
    LOGFONTW lf = {0};
    int made = f && f != GetStockObject(SYSTEM_FONT);
    int got = made ? GetObjectW(f, sizeof lf, &lf) : 0;
    printf("%s: units %ldx%ld, {1,2,200,100} -> {%ld,%ld,%ld,%ld}; font %s", what, a.right, a.bottom, b.left, b.top, b.right, b.bottom,
           !f ? "none" : made ? "made" : "SYSTEM_FONT");
    if (got)
        printf(" '%ls' %ld weight %ld italic %d charset %d", lf.lfFaceName, lf.lfHeight, lf.lfWeight, lf.lfItalic, lf.lfCharSet);
    printf("\n");
}

static void font_case(const char *what, DWORD style, int pt, const wchar_t *face)
{
    dl_head(WS_POPUP | style, 0, 0, 0, 100, 50, NULL, NULL, L"f", pt, face);
    dl_item(WS_CHILD | WS_VISIBLE, 0, 1, 1, 20, 10, 1, DL_STATIC, L"s");
    HWND d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
    if (!d) {
        printf("%s: failed\n", what);
        return;
    }
    units(what, d);
    DestroyWindow(d);
}

static void fontex_case(const char *what, int pt, int weight, int italic, int charset, const wchar_t *face)
{
    dl_headex(WS_POPUP | DS_SETFONT, 0, 0, 0, 100, 50, L"f", pt, weight, italic, charset, face);
    dl_itemex(WS_CHILD | WS_VISIBLE, 0, 1, 1, 20, 10, 1, DL_STATIC, L"s");
    HWND d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
    if (!d) {
        printf("%s: failed\n", what);
        return;
    }
    units(what, d);
    DestroyWindow(d);
}

/* A control that prints its creation parameters. */
static LRESULT CALLBACK dataproc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_CREATE) {
        CREATESTRUCTW *cs = (CREATESTRUCTW *)lp;
        const WORD *p = cs->lpCreateParams;
        const WORD *n = (const WORD *)cs->lpszName;
        printf("  data control %d: params ", (int)(ULONG_PTR)cs->hMenu);
        if (p)
            printf("%04x %04x %04x", p[0], p[1], p[2]);
        else
            printf("null");
        if (n && n[0] == 0xFFFF)
            printf(" name ordinal %u", n[1]);
        else if (n)
            printf(" name '%ls'", (const wchar_t *)n);
        printf("\n");
    }
    return DefWindowProcW(h, m, wp, lp);
}

static void pump(void)
{
    MSG m;
    while (PeekMessageW(&m, 0, 0, 0, PM_REMOVE)) {
        if (m.message == WM_COMMAND)
            printf("  posted WM_COMMAND id %d code %d from %s\n", LOWORD(m.wParam), HIWORD(m.wParam), dl_nm((HWND)m.lParam));
        DispatchMessageW(&m);
    }
}

static void int_case(HWND d, const char *text)
{
    SetDlgItemTextA(d, 1, text);
    BOOL t1 = 77, t2 = 77;
    UINT a = GetDlgItemInt(d, 1, &t1, TRUE);
    UINT b = GetDlgItemInt(d, 1, &t2, FALSE);
    printf("GetDlgItemInt '%s': signed %d (%d) unsigned %u (%d)\n", text, (int)a, t1, b, t2);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    inst = GetModuleHandleW(NULL);
    dl_fonts();
    superclasses();
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = dataproc;
    wc.hInstance = inst;
    wc.lpszClassName = L"Data";
    RegisterClassW(&wc);
    wc.lpfnWndProc = DefWindowProcW;
    wc.lpszClassName = L"Plain";
    RegisterClassW(&wc);

    printf("== the dialog class\n");
    {
        WNDCLASSEXW c = {sizeof c};
        BOOL ok = GetClassInfoExW(NULL, L"#32770", &c);
        printf("#32770: %d style %x cls %d wnd %d instance %d icon %d cursor arrow %d background %lld menu %d proc DefDlgProcW %d\n", ok, c.style,
               c.cbClsExtra, c.cbWndExtra, c.hInstance != NULL, c.hIcon != NULL, c.hCursor == LoadCursorW(NULL, (LPCWSTR)IDC_ARROW),
               (long long)(ULONG_PTR)c.hbrBackground, c.lpszMenuName != NULL, c.lpfnWndProc == (WNDPROC)DefDlgProcW);
        WNDCLASSEXA a = {sizeof a};
        GetClassInfoExA(NULL, "#32770", &a);
        printf("#32770 (A): proc DefDlgProcA %d\n", a.lpfnWndProc == (WNDPROC)DefDlgProcA);
        WNDCLASSEXW o = {sizeof o};
        printf("WC_DIALOG atom: %d\n", GetClassInfoExW(NULL, (LPCWSTR)WC_DIALOG, &o));
        HWND w = CreateWindowW((LPCWSTR)WC_DIALOG, L"x", WS_POPUP, 0, 0, 100, 100, NULL, NULL, NULL, NULL);
        char cls[16] = "";
        GetClassNameA(w, cls, sizeof cls);
        RECT r = {0, 0, 4, 8};
        BOOL m = MapDialogRect(w, &r);
        printf("CreateWindow(WC_DIALOG): class '%s' defid %llx font %lld MapDialogRect %d -> %ld,%ld\n", cls,
               (unsigned long long)SendMessageW(w, DM_GETDEFID, 0, 0), (long long)SendMessageW(w, WM_GETFONT, 0, 0), m, r.right, r.bottom);
        BOOL ended = EndDialog(w, 3);
        printf("EndDialog of it: %d visible %d exists %d\n", ended, IsWindowVisible(w), IsWindow(w));
        DestroyWindow(w);
    }

    printf("== creation order\n");
    dl_head(WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_SETFONT | DS_MODALFRAME, 0, 10, 20, 200, 100, NULL, L"LogDlg", L"Order", 8, L"Op Sans");
    dl_item(WS_CHILD | WS_VISIBLE, 0, 5, 5, 40, 10, 100, L"LStat", L"&Label:");
    dl_item(WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL, 0, 50, 5, 100, 12, 101, L"LEdit", L"");
    dl_item(WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON, 0, 5, 80, 50, 14, IDOK, L"LBtn", L"OK");
    dl_item(WS_CHILD | WS_TABSTOP, 0, 60, 80, 50, 14, IDCANCEL, L"LBtn", L"Cancel");
    dl_on = 1;
    HWND d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 42);
    dl_on = 0;
    printf("focus %s defid %llx visible %d\n", dl_nm(GetFocus()), (unsigned long long)SendMessageW(d, DM_GETDEFID, 0, 0), IsWindowVisible(d));
    styles("dialog", d);
    rect("dialog", d);
    controls(d, 1);
    units("units", d);
    DestroyWindow(d);

    printf("== WM_INITDIALOG returning FALSE\n");
    init_result = FALSE;
    dl_on = 1;
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 7);
    dl_on = 0;
    printf("focus %s\n", dl_nm(GetFocus()));
    DestroyWindow(d);
    init_result = TRUE;

    printf("== no tab stop: WM_INITDIALOG's control\n");
    dl_head(WS_POPUP | DS_SETFONT, 0, 0, 0, 100, 50, NULL, L"LogDlg", L"t", 8, L"Op Sans");
    dl_item(WS_CHILD | WS_VISIBLE, 0, 1, 1, 20, 10, 5, L"LStat", L"a");
    dl_item(WS_CHILD | WS_VISIBLE, 0, 1, 12, 20, 10, 6, L"LStat", L"b");
    dl_on = 1;
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
    dl_on = 0;
    DestroyWindow(d);
    dl_head(WS_POPUP, 0, 0, 0, 100, 50, NULL, L"LogDlg", L"t", 0, NULL);
    dl_on = 1;
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
    dl_on = 0;
    printf("no controls, no DS_SETFONT: focus %s\n", dl_nm(GetFocus()));
    units("no DS_SETFONT", d);
    DestroyWindow(d);

    printf("== fonts and units\n");
    font_case("Op Sans 8", DS_SETFONT, 8, L"Op Sans");
    font_case("Op Sans 9", DS_SETFONT, 9, L"Op Sans");
    font_case("Op Sans 10", DS_SETFONT, 10, L"Op Sans");
    font_case("Op Sans 12", DS_SETFONT, 12, L"Op Sans");
    font_case("Op Sans 0", DS_SETFONT, 0, L"Op Sans");
    font_case("MS Shell Dlg, DS_SHELLFONT", DS_SHELLFONT, 8, L"MS Shell Dlg");
    font_case("0x7FFF points (no face)", DS_SETFONT, 0x7FFF, NULL);
    fontex_case("EX 0x7FFF points (no face)", 0x7FFF, 0, 0, 0, NULL);
    font_case("no such face", DS_SETFONT, 8, L"Nonexistent Face");
    font_case("empty face", DS_SETFONT, 8, L"");
    fontex_case("EX italic 9", 9, 700, 1, 1, L"Op Sans");
    fontex_case("EX symbol charset", 8, 400, 0, SYMBOL_CHARSET, L"Op Sans");

    printf("== styles\n");
    dl_head(WS_POPUP | WS_CAPTION | DS_SETFONT, 0, 0, 0, 100, 50, NULL, NULL, L"t", 8, L"Op Sans");
    dl_item(WS_CHILD | WS_VISIBLE | WS_BORDER | ES_AUTOHSCROLL, 0, 1, 1, 40, 12, 1, DL_EDIT, L"");
    dl_item(WS_CHILD | WS_VISIBLE | WS_BORDER, 0, 1, 15, 40, 12, 2, L"EDIT", L"");
    dl_item(WS_CHILD | WS_VISIBLE | WS_BORDER, 0, 1, 30, 40, 12, 3, DL_STATIC, L"");
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
    styles("popup with a caption", d);
    controls(d, 0);
    DestroyWindow(d);
    HWND own = CreateWindowW(L"Plain", L"owner", WS_OVERLAPPEDWINDOW, 100, 100, 400, 300, NULL, NULL, inst, NULL);
    HWND kid = CreateWindowW(L"Plain", L"kid", WS_CHILD | WS_VISIBLE, 30, 40, 200, 150, own, (HMENU)9, inst, NULL);
    DWORD kinds[][2] = {{WS_POPUP | DS_MODALFRAME | WS_CAPTION | WS_SYSMENU, 0},
                        {WS_POPUP | DS_SYSMODAL | DS_CONTEXTHELP, 0},
                        {WS_CHILD, 0},
                        {WS_CHILD | DS_CONTROL | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME, 0},
                        {WS_CAPTION | DS_NOFAILCREATE, 0},
                        {0, 0},
                        {WS_POPUP | DS_ABSALIGN, 0},
                        {WS_POPUP, WS_EX_TOOLWINDOW}};
    const char *kname[] = {"modal frame", "sysmodal, context help", "child", "DS_CONTROL", "caption only", "overlapped", "DS_ABSALIGN",
                           "tool window"};
    for (int i = 0; i < 8; i++) {
        dl_head(kinds[i][0] | DS_SETFONT, kinds[i][1], 10, 20, 100, 50, NULL, NULL, L"t", 8, L"Op Sans");
        d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, (kinds[i][0] & WS_CHILD) ? kid : own, dproc, 0);
        styles(kname[i], d);
        rect(kname[i], d);
        printf("  parent %s owner %s\n", dl_nm(GetParent(d)), dl_nm(GetWindow(d, GW_OWNER)));
        DestroyWindow(d);
    }
    dl_head(WS_POPUP | DS_SETFONT, 0, 10, 20, 100, 50, NULL, NULL, L"t", 8, L"Op Sans");
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, kid, dproc, 0);
    rect("pop-up of a child window", d);
    printf("  parent %s owner %s\n", dl_nm(GetParent(d)), dl_nm(GetWindow(d, GW_OWNER)));
    RECT kr;
    GetWindowRect(d, &kr);
    POINT kp = {0, 0};
    ClientToScreen(kid, &kp);
    printf("  from the child's client origin: %ld,%ld\n", kr.left - kp.x, kr.top - kp.y);
    DestroyWindow(d);
    dl_head(WS_POPUP | DS_SETFONT | DS_CENTER, 0, 10, 20, 100, 50, NULL, NULL, L"t", 8, L"Op Sans");
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, own, dproc, 0);
    {
        RECT wa, r;
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &wa, 0);
        GetWindowRect(d, &r);
        long w = r.right - r.left, h = r.bottom - r.top;
        printf("DS_CENTER: centred on the work area %d %d\n", r.left == wa.left + (wa.right - wa.left - w) / 2, r.top == wa.top + (wa.bottom - wa.top - h) / 2);
    }
    DestroyWindow(d);

    printf("== visible template\n");
    dl_head(WS_POPUP | WS_VISIBLE | DS_SETFONT, 0, 0, 0, 100, 50, NULL, NULL, L"t", 8, L"Op Sans");
    dl_item(WS_CHILD | WS_VISIBLE | WS_TABSTOP, 0, 1, 1, 40, 12, 1, DL_BUTTON, L"b");
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, own, dproc, 0);
    printf("visible %d focus %s\n", IsWindowVisible(d), dl_nm(GetFocus()));
    DestroyWindow(d);

    printf("== creation data, ordinal titles, DWORD ids\n");
    for (int ex = 0; ex < 2; ex++) {
        if (ex)
            dl_headex(WS_POPUP | DS_SETFONT, 0, 0, 0, 100, 50, L"t", 8, 400, 0, 1, L"Op Sans");
        else
            dl_head(WS_POPUP | DS_SETFONT, 0, 0, 0, 100, 50, NULL, NULL, L"t", 8, L"Op Sans");
        /* an item with 4 bytes of creation data */
        dl_align();
        if (ex) {
            dl_dw(0); dl_dw(0); dl_dw(WS_CHILD);
            dl_w(0); dl_w(0); dl_w(10); dl_w(10); dl_dw(51);
        } else {
            dl_dw(WS_CHILD); dl_dw(0);
            dl_w(0); dl_w(0); dl_w(10); dl_w(10); dl_w(51);
        }
        dl_str(L"Data");
        dl_str(L"a");
        dl_w(4); dl_w(0x1111); dl_w(0x2222);
        dl_tpl[dl_count_at]++;
        if (ex)
            dl_itemex(WS_CHILD, 0, 0, 20, 10, 10, 0x12345, L"Data", (const wchar_t *)7);
        else
            dl_item(WS_CHILD, 0, 0, 20, 10, 10, 52, L"Data", (const wchar_t *)7);
        d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
        printf("%s: made %d, second item id %d\n", ex ? "EX" : "plain", d != NULL, d ? GetDlgCtrlID(GetWindow(GetWindow(d, GW_CHILD), GW_HWNDNEXT)) : 0);
        if (d)
            DestroyWindow(d);
    }

    printf("== failures\n");
    dl_head(WS_POPUP | DS_SETFONT, 0, 0, 0, 100, 50, NULL, NULL, L"t", 8, L"Op Sans");
    dl_item(WS_CHILD | WS_VISIBLE, 0, 1, 1, 20, 10, 1, DL_STATIC, L"a");
    dl_item(WS_CHILD | WS_VISIBLE, 0, 1, 12, 20, 10, 2, L"NoSuchClass", L"b");
    dl_item(WS_CHILD | WS_VISIBLE, 0, 1, 24, 20, 10, 3, DL_STATIC, L"c");
    SetLastError(0);
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
    DWORD e = GetLastError();
    printf("unknown class: %s error %lu\n", d ? "made" : "null", e);
    ((DLGTEMPLATE *)dl_tpl)->style |= DS_NOFAILCREATE;
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
    printf("DS_NOFAILCREATE: %s, items 1 %d 2 %d 3 %d\n", d ? "made" : "null", GetDlgItem(d, 1) != NULL, GetDlgItem(d, 2) != NULL, GetDlgItem(d, 3) != NULL);
    DestroyWindow(d);
    SetLastError(0);
    d = CreateDialogParamW(inst, MAKEINTRESOURCEW(999), NULL, dproc, 0);
    e = GetLastError();
    printf("missing resource: %s error %lu\n", d ? "made" : "null", e);
    SetLastError(0);
    INT_PTR r = DialogBoxParamW(inst, L"NOSUCH", NULL, dproc, 0);
    e = GetLastError();
    printf("DialogBoxParam of a missing resource: %lld error %lu\n", (long long)r, e);
    SetLastError(0);
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, (HWND)(ULONG_PTR)0x123456, dproc, 0);
    e = GetLastError();
    printf("bad parent: %s error %lu\n", d ? "made" : "null", e);

    printf("== resources\n");
    d = CreateDialogParamW(inst, MAKEINTRESOURCEW(100), own, dproc, 0);
    styles("DIALOGEX 100", d);
    rect("DIALOGEX 100", d);
    controls(d, 1);
    printf("  icon control's icon: %d\n", SendDlgItemMessageW(d, 1003, STM_GETICON, 0, 0) != 0);
    printf("  defid %llx focus %s\n", (unsigned long long)SendMessageW(d, DM_GETDEFID, 0, 0), dl_nm(GetFocus()));
    units("DIALOGEX 100", d);
    DestroyWindow(d);
    d = CreateDialogParamW(inst, L"NAMED", own, dproc, 0);
    styles("DIALOG NAMED", d);
    controls(d, 0);
    units("DIALOG NAMED", d);
    DestroyWindow(d);
    d = CreateDialogParamA(inst, "NAMED", own, dproc, 0);
    printf("CreateDialogParamA NAMED: %s unicode %d\n", d ? "made" : "null", d ? IsWindowUnicode(d) : -1);
    DestroyWindow(d);

    printf("== ANSI dialog\n");
    dl_head(WS_POPUP | DS_SETFONT, 0, 0, 0, 100, 50, NULL, NULL, L"t", 8, L"Op Sans");
    dl_item(WS_CHILD | WS_VISIBLE | WS_TABSTOP, 0, 1, 1, 40, 12, 1, DL_BUTTON, L"b");
    dl_item(WS_CHILD | WS_VISIBLE | SS_ICON, 0, 1, 20, 20, 20, 2, DL_STATIC, (const wchar_t *)300);
    d = CreateDialogIndirectParamA(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
    printf("dialog unicode %d, button unicode %d, DWLP_DLGPROC (A) %d, icon %d, icon text length %d\n", IsWindowUnicode(d), IsWindowUnicode(GetDlgItem(d, 1)),
           GetWindowLongPtrA(d, DWLP_DLGPROC) == (LONG_PTR)dproc, SendDlgItemMessageW(d, 2, STM_GETICON, 0, 0) != 0,
           GetWindowTextLengthW(GetDlgItem(d, 2)));
    DestroyWindow(d);

    printf("== DefDlgProc\n");
    dl_head(WS_POPUP | DS_SETFONT, 0, 0, 0, 100, 50, NULL, NULL, L"t", 8, L"Op Sans");
    dl_item(WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL, 0, 1, 1, 40, 12, 1, DL_EDIT, L"");
    dl_item(WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON, 0, 1, 15, 40, 12, 100, DL_BUTTON, L"d1");
    dl_item(WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON, 0, 1, 30, 40, 12, 101, DL_BUTTON, L"d2");
    dl_item(WS_CHILD | WS_VISIBLE | WS_TABSTOP, 0, 1, 45, 40, 12, IDCANCEL, DL_BUTTON, L"c");
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
    printf("two default buttons: defid %llx styles %08lx %08lx\n", (unsigned long long)SendMessageW(d, DM_GETDEFID, 0, 0),
           (unsigned long)GetWindowLongW(GetDlgItem(d, 100), GWL_STYLE), (unsigned long)GetWindowLongW(GetDlgItem(d, 101), GWL_STYLE));
    for (proc_mode = 0; proc_mode < 4; proc_mode++) {
        SetWindowLongPtrW(d, DWLP_MSGRESULT, 0x55);
        LRESULT lr = SendMessageW(d, WM_USER + 100, 0, 0);
        printf("mode %d: answer %llx, DWLP_MSGRESULT %llx\n", proc_mode, (unsigned long long)lr, (unsigned long long)GetWindowLongPtrW(d, DWLP_MSGRESULT));
    }
    {
        HDC dc = GetDC(d);
        SetWindowLongPtrW(d, DWLP_MSGRESULT, 0x55);
        LRESULT lr = SendMessageW(d, WM_CTLCOLORSTATIC, (WPARAM)dc, (LPARAM)GetDlgItem(d, 1));
        printf("WM_CTLCOLORSTATIC answered by the procedure: %llx, DWLP_MSGRESULT %llx\n", (unsigned long long)lr,
               (unsigned long long)GetWindowLongPtrW(d, DWLP_MSGRESULT));
        proc_mode = 0;
        printf("defaults: CTLCOLORDLG face %d, CTLCOLORSTATIC face %d, CTLCOLORBTN face %d, CTLCOLOREDIT window %d, WM_GETDLGCODE %lld\n",
               SendMessageW(d, WM_CTLCOLORDLG, (WPARAM)dc, (LPARAM)d) == (LRESULT)GetSysColorBrush(COLOR_3DFACE),
               SendMessageW(d, WM_CTLCOLORSTATIC, (WPARAM)dc, (LPARAM)d) == (LRESULT)GetSysColorBrush(COLOR_3DFACE),
               SendMessageW(d, WM_CTLCOLORBTN, (WPARAM)dc, (LPARAM)d) == (LRESULT)GetSysColorBrush(COLOR_3DFACE),
               SendMessageW(d, WM_CTLCOLOREDIT, (WPARAM)dc, (LPARAM)d) == (LRESULT)GetSysColorBrush(COLOR_WINDOW),
               (long long)SendMessageW(d, WM_GETDLGCODE, 0, 0));
        ReleaseDC(d, dc);
    }
    printf("WM_CLOSE: %lld\n", (long long)SendMessageW(d, WM_CLOSE, 0, 0));
    pump();
    EnableWindow(GetDlgItem(d, IDCANCEL), FALSE);
    printf("WM_CLOSE, Cancel disabled: %lld\n", (long long)SendMessageW(d, WM_CLOSE, 0, 0));
    pump();
    DestroyWindow(GetDlgItem(d, IDCANCEL));
    printf("WM_CLOSE, no Cancel: %lld\n", (long long)SendMessageW(d, WM_CLOSE, 0, 0));
    pump();
    printf("DM_SETDEFID 100: %lld\n", (long long)SendMessageW(d, DM_SETDEFID, 100, 0));
    printf("  defid %llx styles %08lx %08lx\n", (unsigned long long)SendMessageW(d, DM_GETDEFID, 0, 0),
           (unsigned long)GetWindowLongW(GetDlgItem(d, 100), GWL_STYLE), (unsigned long)GetWindowLongW(GetDlgItem(d, 101), GWL_STYLE));

    printf("== the items' helpers\n");
    int_case(d, "123");
    int_case(d, " 45");
    int_case(d, "-12");
    int_case(d, "+7");
    int_case(d, "12abc");
    int_case(d, "abc");
    int_case(d, "");
    int_case(d, "4294967295");
    int_case(d, "4294967296");
    int_case(d, "2147483648");
    int_case(d, "-2147483648");
    int_case(d, "-2147483649");
    int_case(d, "  -0");
    int_case(d, "0x10");
    int_case(d, "\t9");
    int_case(d, "1 2");
    {
        BOOL t = 77;
        SetLastError(0);
        UINT u = GetDlgItemInt(d, 999, &t, TRUE);
        e = GetLastError();
        printf("GetDlgItemInt missing: %u (%d) error %lu\n", u, t, e);
    }
    char buf[64];
    CHECK("SetDlgItemInt -5 signed", SetDlgItemInt(d, 1, (UINT)-5, TRUE));
    GetDlgItemTextA(d, 1, buf, 64);
    printf("  text '%s'\n", buf);
    SetDlgItemInt(d, 1, (UINT)-5, FALSE);
    GetDlgItemTextA(d, 1, buf, 64);
    printf("SetDlgItemInt -5 unsigned: '%s'\n", buf);
    SetDlgItemTextA(d, 1, "hello world");
    CHECK("GetDlgItemTextA 5", GetDlgItemTextA(d, 1, buf, 5));
    printf("  '%s'\n", buf);
    wchar_t wb[8];
    CHECK("GetDlgItemTextW 5", GetDlgItemTextW(d, 1, wb, 5));
    printf("  '%ls'\n", wb);
    strcpy(buf, "junk");
    CHECK("GetDlgItemTextA missing", GetDlgItemTextA(d, 999, buf, 64));
    printf("  '%s'\n", buf);
    CHECK("SetDlgItemTextA missing", SetDlgItemTextA(d, 999, "x"));
    CHECK("SendDlgItemMessage missing", SendDlgItemMessageW(d, 999, WM_USER, 0, 0));
    CHECK("GetDlgItem missing", GetDlgItem(d, 999) != NULL);
    CHECK("GetDlgItem bad window", GetDlgItem((HWND)(ULONG_PTR)0x123456, 1) != NULL);
    CHECK("CheckDlgButton missing", CheckDlgButton(d, 999, BST_CHECKED));
    CHECK("IsDlgButtonChecked missing", IsDlgButtonChecked(d, 999));
    DestroyWindow(d);

    dl_head(WS_POPUP | DS_SETFONT, 0, 0, 0, 100, 80, NULL, NULL, L"t", 8, L"Op Sans");
    dl_item(WS_CHILD | WS_VISIBLE | BS_AUTORADIOBUTTON | WS_GROUP | WS_TABSTOP, 0, 1, 1, 40, 10, 10, DL_BUTTON, L"r0");
    dl_item(WS_CHILD | WS_VISIBLE | BS_AUTORADIOBUTTON, 0, 1, 12, 40, 10, 11, DL_BUTTON, L"r1");
    dl_item(WS_CHILD | WS_VISIBLE | BS_RADIOBUTTON, 0, 1, 23, 40, 10, 12, DL_BUTTON, L"r2");
    dl_item(WS_CHILD | WS_VISIBLE | BS_AUTOCHECKBOX | WS_GROUP | WS_TABSTOP, 0, 1, 34, 40, 10, 13, DL_BUTTON, L"c");
    d = CreateDialogIndirectParamW(inst, (DLGTEMPLATE *)dl_tpl, NULL, dproc, 0);
    CHECK("CheckDlgButton 13, 3", CheckDlgButton(d, 13, 3));
    printf("  IsDlgButtonChecked %u\n", IsDlgButtonChecked(d, 13));
    CHECK("CheckRadioButton 10-12, 11", CheckRadioButton(d, 10, 12, 11));
    for (int i = 10; i <= 12; i++)
        printf("  %d: checked %u style %08lx\n", i, IsDlgButtonChecked(d, i), (unsigned long)GetWindowLongW(GetDlgItem(d, i), GWL_STYLE));
    CHECK("CheckRadioButton 10-12, 12", CheckRadioButton(d, 10, 12, 12));
    for (int i = 10; i <= 12; i++)
        printf("  %d: checked %u style %08lx\n", i, IsDlgButtonChecked(d, i), (unsigned long)GetWindowLongW(GetDlgItem(d, i), GWL_STYLE));
    CHECK("CheckRadioButton 12-10 (backwards)", CheckRadioButton(d, 12, 10, 10));
    printf("  10 checked %u\n", IsDlgButtonChecked(d, 10));
    CHECK("SendDlgItemMessageW BM_GETCHECK 12", SendDlgItemMessageW(d, 12, BM_GETCHECK, 0, 0));
    {
        RECT rr = {1, 1, 4, 8};
        SetLastError(0);
        BOOL ok = MapDialogRect(own, &rr);
        e = GetLastError();
        printf("MapDialogRect of a window that is not a dialog: %d error %lu rect %ld %ld %ld %ld\n", ok, e, rr.left, rr.top, rr.right, rr.bottom);
    }
    CHECK("EndDialog of a window that is not a dialog", EndDialog(own, 1));
    CHECK("EndDialog of no window", EndDialog((HWND)(ULONG_PTR)0x123456, 1));
    CHECK("EndDialog of a modeless dialog", EndDialog(d, 5));
    printf("  visible %d exists %d\n", IsWindowVisible(d), IsWindow(d));
    DestroyWindow(d);
    DestroyWindow(own);
    return 0;
}
