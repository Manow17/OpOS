/* The desktop test's controls program: a dialog-like window of user32's
   standard controls in their main states, shown for the screenshots —
   push buttons (default, normal, pushed, disabled), check boxes
   (unchecked, checked, indeterminate, disabled), radio buttons, group
   boxes, static text (left, centred, right, sunken), static frames and
   an etched line, edit controls (text, a focused selection with its
   caret, a password, read-only, disabled, several lines with a scroll
   bar), list boxes (a selection, an extended selection, owner-drawn
   items), combo boxes (simple, drop-down, drop-down list, disabled) and
   scroll bars (horizontal, vertical, disabled).

   It works with the compositor's test through named events: it sets
   "OpGuiCtlPainted" once its window is drawn; at "OpGuiCtlDrop" it gives
   the drop-down list combo box the focus and drops its list, and sets
   "OpGuiCtlDropped"; it closes its window at "OpGuiCtlClose". Without
   the events (run alone) it skips the waits. */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>

static HWND main_w;
static HFONT ui_font;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_DRAWITEM) {
        DRAWITEMSTRUCT *d = (DRAWITEMSTRUCT *)lp;
        if (d->CtlType == ODT_LISTBOX && d->itemID != (UINT)-1) {
            static const COLORREF swatch[] = {RGB(0xE5, 0x48, 0x4D), RGB(0x30, 0xA4, 0x6C), RGB(0x3E, 0x7B, 0xFA), RGB(0xF5, 0xA6, 0x23)};
            static const wchar_t *names[] = {L"Red", L"Green", L"Blue", L"Amber"};
            int sel = (d->itemState & ODS_SELECTED) != 0;
            HBRUSH bg = CreateSolidBrush(sel ? RGB(0xD5, 0xDC, 0xE8) : RGB(0xFF, 0xFF, 0xFF));
            FillRect(d->hDC, &d->rcItem, bg);
            DeleteObject(bg);
            RECT sw = {d->rcItem.left + 4, d->rcItem.top + 3, d->rcItem.left + 18, d->rcItem.bottom - 3};
            HBRUSH b = CreateSolidBrush(swatch[d->itemID % 4]);
            FillRect(d->hDC, &sw, b);
            DeleteObject(b);
            SetBkMode(d->hDC, TRANSPARENT);
            SetTextColor(d->hDC, RGB(0x1B, 0x1F, 0x26));
            HGDIOBJ o = SelectObject(d->hDC, ui_font);
            RECT t = d->rcItem;
            t.left += 24;
            DrawTextW(d->hDC, names[d->itemID % 4], -1, &t, DT_SINGLELINE | DT_VCENTER);
            SelectObject(d->hDC, o);
            if (d->itemState & ODS_FOCUS)
                DrawFocusRect(d->hDC, &d->rcItem);
            return TRUE;
        }
    }
    if (m == WM_MEASUREITEM) {
        ((MEASUREITEMSTRUCT *)lp)->itemHeight = 20;
        return TRUE;
    }
    if (m == WM_DESTROY)
        PostQuitMessage(0);
    return DefWindowProcW(h, m, wp, lp);
}

static HWND make(const wchar_t *cls, const wchar_t *text, DWORD style, DWORD ex, int x, int y, int w, int h, int id)
{
    HWND c = CreateWindowExW(ex, cls, text, WS_CHILD | WS_VISIBLE | style, x, y, w, h, main_w, (HMENU)(INT_PTR)id, NULL, NULL);
    SendMessageW(c, WM_SETFONT, (WPARAM)ui_font, FALSE);
    return c;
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

static const wchar_t *fruit[] = {L"Apple", L"Banana", L"Cherry", L"Date", L"Elderberry", L"Fig", L"Grape", L"Kiwi", L"Lemon", L"Mango"};

static void fill(HWND h, UINT msg, int n)
{
    for (int i = 0; i < n; i++)
        SendMessageW(h, msg, 0, (LPARAM)fruit[i]);
}

int main(void)
{
    HANDLE painted = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, L"OpGuiCtlPainted");
    HANDLE drop = OpenEventW(SYNCHRONIZE, FALSE, L"OpGuiCtlDrop");
    HANDLE dropped = OpenEventW(EVENT_MODIFY_STATE | SYNCHRONIZE, FALSE, L"OpGuiCtlDropped");
    HANDLE quit = OpenEventW(SYNCHRONIZE, FALSE, L"OpGuiCtlClose");
    /* A steady caret: the screenshots must not catch it blinking. */
    SetCaretBlinkTime(INFINITE);

    WNDCLASSW c = {0};
    c.lpfnWndProc = proc;
    c.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1);
    c.hCursor = LoadCursorW(NULL, (LPCWSTR)IDC_ARROW);
    c.lpszClassName = L"WinCtl";
    RegisterClassW(&c);
    ui_font = CreateFontW(-12, 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, DEFAULT_QUALITY,
                          DEFAULT_PITCH, L"Op Sans");
    main_w = CreateWindowExW(0, L"WinCtl", L"Controls", WS_OVERLAPPEDWINDOW, 40, 30, 880, 600, NULL, NULL, NULL, NULL);

    /* Buttons. */
    make(L"Button", L"Buttons", BS_GROUPBOX, 0, 16, 8, 256, 236, 100);
    make(L"Button", L"OK", BS_DEFPUSHBUTTON | WS_TABSTOP, 0, 32, 32, 104, 28, 101);
    make(L"Button", L"Cancel", BS_PUSHBUTTON | WS_TABSTOP, 0, 148, 32, 104, 28, 102);
    HWND pushed = make(L"Button", L"Pushed", BS_PUSHBUTTON, 0, 32, 68, 104, 28, 103);
    SendMessageW(pushed, BM_SETSTATE, TRUE, 0);
    make(L"Button", L"Disabled", BS_PUSHBUTTON | WS_DISABLED, 0, 148, 68, 104, 28, 104);
    make(L"Button", L"Check box", BS_AUTOCHECKBOX, 0, 32, 106, 110, 22, 105);
    HWND checked = make(L"Button", L"Checked", BS_AUTOCHECKBOX, 0, 148, 106, 110, 22, 106);
    SendMessageW(checked, BM_SETCHECK, BST_CHECKED, 0);
    HWND three = make(L"Button", L"Indeterminate", BS_AUTO3STATE, 0, 32, 132, 110, 22, 107);
    SendMessageW(three, BM_SETCHECK, BST_INDETERMINATE, 0);
    HWND dis_check = make(L"Button", L"Disabled", BS_AUTOCHECKBOX | WS_DISABLED, 0, 148, 132, 110, 22, 108);
    SendMessageW(dis_check, BM_SETCHECK, BST_CHECKED, 0);
    HWND r1 = make(L"Button", L"Radio on", BS_AUTORADIOBUTTON | WS_GROUP, 0, 32, 162, 110, 22, 109);
    SendMessageW(r1, BM_SETCHECK, BST_CHECKED, 0);
    make(L"Button", L"Radio off", BS_AUTORADIOBUTTON, 0, 148, 162, 110, 22, 110);
    make(L"Button", L"Disabled", BS_AUTORADIOBUTTON | WS_DISABLED, 0, 32, 188, 110, 22, 111);
    make(L"Button", L"Flat push", BS_PUSHBUTTON | BS_FLAT, 0, 148, 190, 104, 28, 112);

    /* Statics. */
    make(L"Button", L"Static text", BS_GROUPBOX, 0, 16, 252, 256, 200, 120);
    make(L"Static", L"Left-aligned text", SS_LEFT, 0, 32, 276, 224, 18, 121);
    make(L"Static", L"Centred text", SS_CENTER, 0, 32, 298, 224, 18, 122);
    make(L"Static", L"Right-aligned text", SS_RIGHT, 0, 32, 320, 224, 18, 123);
    make(L"Static", L"Sunken", SS_SUNKEN | SS_CENTER | SS_CENTERIMAGE, 0, 32, 346, 104, 24, 124);
    make(L"Static", L"Disabled text", SS_LEFT | WS_DISABLED, 0, 148, 350, 110, 18, 125);
    make(L"Static", L"", SS_ETCHEDHORZ, 0, 32, 382, 224, 2, 126);
    make(L"Static", L"", SS_BLACKFRAME, 0, 32, 396, 40, 40, 127);
    make(L"Static", L"", SS_GRAYRECT, 0, 84, 396, 40, 40, 128);
    make(L"Static", L"", SS_WHITERECT, 0, 136, 396, 40, 40, 129);
    make(L"Static", L"", SS_ETCHEDFRAME, 0, 188, 396, 40, 40, 130);

    /* Edits. */
    make(L"Static", L"Edit controls", SS_LEFT, 0, 296, 12, 240, 18, 140);
    make(L"Edit", L"Edit control", ES_AUTOHSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 296, 34, 250, 24, 141);
    HWND focus_edit = make(L"Edit", L"Selected words here", ES_AUTOHSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 296, 66, 250, 24, 142);
    make(L"Edit", L"secret", ES_PASSWORD | ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 296, 98, 250, 24, 143);
    make(L"Edit", L"Read-only text", ES_READONLY | ES_AUTOHSCROLL, WS_EX_CLIENTEDGE, 296, 130, 250, 24, 144);
    make(L"Edit", L"Disabled text", ES_AUTOHSCROLL | WS_DISABLED, WS_EX_CLIENTEDGE, 296, 162, 250, 24, 145);
    make(L"Edit",
         L"A multi-line edit control\r\nwraps its words at the edge of its format rectangle and scrolls "
         L"with its bar.\r\nLine three\r\nLine four\r\nLine five\r\nLine six\r\nLine seven",
         ES_MULTILINE | ES_AUTOVSCROLL | WS_VSCROLL, WS_EX_CLIENTEDGE, 296, 196, 250, 110, 146);

    /* Scroll bars. */
    make(L"Static", L"Scroll bars", SS_LEFT, 0, 296, 318, 240, 18, 150);
    HWND hs = make(L"ScrollBar", L"", SBS_HORZ, 0, 296, 340, 250, 17, 151);
    SCROLLINFO si = {sizeof si, SIF_RANGE | SIF_PAGE | SIF_POS, 0, 100, 20, 30, 0};
    SetScrollInfo(hs, SB_CTL, &si, FALSE);
    HWND hd = make(L"ScrollBar", L"", SBS_HORZ, 0, 296, 364, 250, 17, 152);
    SetScrollInfo(hd, SB_CTL, &si, FALSE);
    EnableScrollBar(hd, SB_CTL, ESB_DISABLE_BOTH);
    HWND vs = make(L"ScrollBar", L"", SBS_VERT, 0, 296, 392, 17, 130, 153);
    si.nPos = 60;
    SetScrollInfo(vs, SB_CTL, &si, FALSE);
    HWND vs2 = make(L"ScrollBar", L"", SBS_VERT, 0, 324, 392, 17, 130, 154);
    si.nPage = 50;
    si.nPos = 0;
    SetScrollInfo(vs2, SB_CTL, &si, FALSE);

    /* List boxes. */
    make(L"Static", L"List boxes", SS_LEFT, 0, 576, 12, 280, 18, 160);
    HWND lb = make(L"ListBox", L"", LBS_NOTIFY | WS_VSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 576, 34, 132, 124, 161);
    fill(lb, LB_ADDSTRING, 10);
    SendMessageW(lb, LB_SETCURSEL, 2, 0);
    HWND lx = make(L"ListBox", L"", LBS_EXTENDEDSEL | LBS_NOINTEGRALHEIGHT, WS_EX_CLIENTEDGE, 720, 34, 132, 124, 162);
    fill(lx, LB_ADDSTRING, 6);
    SendMessageW(lx, LB_SELITEMRANGE, TRUE, MAKELPARAM(1, 3));
    HWND lo = make(L"ListBox", L"", LBS_OWNERDRAWFIXED | LBS_NOINTEGRALHEIGHT, WS_EX_CLIENTEDGE, 576, 166, 132, 88, 163);
    for (int i = 0; i < 4; i++)
        SendMessageW(lo, LB_ADDSTRING, 0, (LPARAM)(INT_PTR)(i + 1));
    SendMessageW(lo, LB_SETCURSEL, 1, 0);
    HWND ld = make(L"ListBox", L"", WS_DISABLED | LBS_NOINTEGRALHEIGHT, WS_EX_CLIENTEDGE, 720, 166, 132, 88, 164);
    fill(ld, LB_ADDSTRING, 4);

    /* Combo boxes. */
    make(L"Static", L"Combo boxes", SS_LEFT, 0, 576, 266, 280, 18, 170);
    HWND simple = make(L"ComboBox", L"", CBS_SIMPLE | CBS_SORT, 0, 576, 288, 132, 150, 171);
    fill(simple, CB_ADDSTRING, 10);
    SendMessageW(simple, CB_SETCURSEL, 3, 0);
    HWND dd = make(L"ComboBox", L"", CBS_DROPDOWN | CBS_AUTOHSCROLL | WS_VSCROLL, 0, 720, 288, 132, 200, 172);
    fill(dd, CB_ADDSTRING, 10);
    SetWindowTextW(dd, L"Typed text");
    HWND dl = make(L"ComboBox", L"", CBS_DROPDOWNLIST | WS_VSCROLL | WS_TABSTOP, 0, 720, 324, 132, 200, 173);
    fill(dl, CB_ADDSTRING, 10);
    SendMessageW(dl, CB_SETCURSEL, 5, 0);
    HWND dc = make(L"ComboBox", L"", CBS_DROPDOWNLIST | WS_DISABLED, 0, 720, 360, 132, 200, 174);
    fill(dc, CB_ADDSTRING, 3);
    SendMessageW(dc, CB_SETCURSEL, 0, 0);

    ShowWindow(main_w, SW_SHOWNORMAL);
    SetFocus(focus_edit);
    SendMessageW(focus_edit, EM_SETSEL, 0, 8);
    UpdateWindow(main_w);
    pump();
    GdiFlush();
    if (painted)
        SetEvent(painted);
    wait_for(drop);
    SetFocus(dl);
    SendMessageW(dl, CB_SHOWDROPDOWN, TRUE, 0);
    pump();
    GdiFlush();
    if (dropped)
        SetEvent(dropped);
    wait_for(quit);
    DestroyWindow(main_w);
    pump();
    printf("winctl: done\n");
    return 0;
}
