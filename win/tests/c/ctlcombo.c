/* COMBOBOX: simple, drop-down and drop-down list combo boxes (sorted,
   owner drawn), their child edit and list windows (GetComboBoxInfo), the
   sizes they take with OpOS's fonts, the CB_* messages and their return
   values, the text the selection puts in the edit field, opening and
   closing the list (CB_SHOWDROPDOWN, F4, Alt+Down, clicks), choosing in
   it with the keys and the mouse, typing in the edit field, and the
   notifications the parent gets in order (CBN_*, WM_MEASUREITEM,
   WM_DRAWITEM, WM_DELETEITEM). Input is made by sending messages. */
// libs: user32 gdi32
#include "helpers/ctllog.h"

static void show(HWND h)
{
    cl_quiet();
    int n = (int)SendMessageA(h, CB_GETCOUNT, 0, 0);
    char t[256];
    GetWindowTextA(h, t, sizeof t);
    DWORD s = 0, e = 0;
    SendMessageA(h, CB_GETEDITSEL, (WPARAM)&s, (LPARAM)&e);
    printf("%s count %d cur %lld text \"%s\" editsel %lu %lu dropped %lld top %lld:", wl(h), n, (long long)SendMessageA(h, CB_GETCURSEL, 0, 0), t, s, e,
           (long long)SendMessageA(h, CB_GETDROPPEDSTATE, 0, 0), (long long)SendMessageA(h, CB_GETTOPINDEX, 0, 0));
    LONG style = GetWindowLongA(h, GWL_STYLE);
    int strings = !(style & (CBS_OWNERDRAWFIXED | CBS_OWNERDRAWVARIABLE)) || (style & CBS_HASSTRINGS);
    for (int i = 0; i < n && i < 20; i++) {
        char it[256] = "";
        if (strings)
            SendMessageA(h, CB_GETLBTEXT, i, (LPARAM)it);
        printf(" [%s len %lld data %llx]", it, (long long)SendMessageA(h, CB_GETLBTEXTLEN, i, 0), (unsigned long long)SendMessageA(h, CB_GETITEMDATA, i, 0));
    }
    printf("\n");
    cl_loud();
}

static HWND list_of(HWND h);

static void describe(HWND h)
{
    cl_quiet();
    COMBOBOXINFO ci = {sizeof ci};
    BOOL ok = GetComboBoxInfo(h, &ci);
    RECT r, c, lr, dr;
    GetWindowRect(h, &r);
    GetClientRect(h, &c);
    GetWindowRect(ci.hwndList, &lr);
    SendMessageA(h, CB_GETDROPPEDCONTROLRECT, 0, (LPARAM)&dr);
    printf("%s style %08lx size %ld %ld client %ld %ld dlgcode %llx itemheight sel %lld item %lld\n", wl(h), (unsigned long)GetWindowLongA(h, GWL_STYLE),
           r.right - r.left, r.bottom - r.top, c.right, c.bottom, (unsigned long long)SendMessageA(h, WM_GETDLGCODE, 0, 0),
           (long long)SendMessageA(h, CB_GETITEMHEIGHT, (WPARAM)-1, 0), (long long)SendMessageA(h, CB_GETITEMHEIGHT, 0, 0));
    printf("  info %d item rect %ld %ld %ld %ld button %ld %ld %ld %ld state %lx edit %s list %s\n", ok, ci.rcItem.left, ci.rcItem.top, ci.rcItem.right,
           ci.rcItem.bottom, ci.rcButton.left, ci.rcButton.top, ci.rcButton.right, ci.rcButton.bottom, ci.stateButton,
           ci.hwndItem == h ? "self" : ci.hwndItem ? "child" : "null", ci.hwndList ? "some" : "null");
    if (ci.hwndItem && ci.hwndItem != h) {
        char cls[32];
        GetClassNameA(ci.hwndItem, cls, sizeof cls);
        RECT er;
        GetWindowRect(ci.hwndItem, &er);
        printf("  edit class %s id %d style %08lx at %ld %ld size %ld %ld\n", cls, GetDlgCtrlID(ci.hwndItem), (unsigned long)GetWindowLongA(ci.hwndItem, GWL_STYLE),
               er.left - r.left, er.top - r.top, er.right - er.left, er.bottom - er.top);
    }
    if (ci.hwndList) {
        char cls[32];
        GetClassNameA(ci.hwndList, cls, sizeof cls);
        printf("  list class %s id %d style %08lx ex %08lx parent %s owner %s visible %d at %ld %ld size %ld %ld dropped rect %ld %ld %ld %ld\n", cls,
               GetDlgCtrlID(ci.hwndList), (unsigned long)GetWindowLongA(ci.hwndList, GWL_STYLE), (unsigned long)GetWindowLongA(ci.hwndList, GWL_EXSTYLE),
               wl(GetParent(ci.hwndList)), wl(GetWindow(ci.hwndList, GW_OWNER)), IsWindowVisible(ci.hwndList), lr.left - r.left, lr.top - r.top,
               lr.right - lr.left, lr.bottom - lr.top, dr.left - r.left, dr.top - r.top, dr.right - r.left, dr.bottom - r.top);
    }
    cl_loud();
}

static HWND list_of(HWND h)
{
    COMBOBOXINFO ci = {sizeof ci};
    GetComboBoxInfo(h, &ci);
    return ci.hwndList;
}

static HWND edit_of(HWND h)
{
    COMBOBOXINFO ci = {sizeof ci};
    GetComboBoxInfo(h, &ci);
    return ci.hwndItem;
}

static void key(HWND h, UINT vk)
{
    SendMessageA(h, WM_KEYDOWN, vk, 1 | (MapVirtualKeyA(vk, MAPVK_VK_TO_VSC) << 16));
    SendMessageA(h, WM_KEYUP, vk, 0xC0000001 | (MapVirtualKeyA(vk, MAPVK_VK_TO_VSC) << 16));
}

static const char *words[] = {"pear", "Apple", "fig", "banana", "apricot", "cherry", "date", "Grape", "kiwi", "lemon"};

int main(void)
{
    cl_setup();
    HFONT sans = cl_font(L"Op Sans", -12);
    cl_show();

    printf("-- creating\n");
    HWND simple = cl_make("COMBOBOX", "", WS_CHILD | WS_VISIBLE | CBS_SIMPLE | CBS_SORT, 10, 10, 120, 120, 501, "simple");
    HWND drop = cl_make("COMBOBOX", "", WS_CHILD | WS_VISIBLE | WS_VSCROLL | CBS_DROPDOWN | CBS_AUTOHSCROLL, 140, 10, 120, 150, 502, "drop");
    HWND dlist = cl_make("COMBOBOX", "", WS_CHILD | WS_VISIBLE | WS_VSCROLL | CBS_DROPDOWNLIST, 270, 10, 120, 150, 503, "dlist");
    cl_measure_height = 18;
    HWND owner = cl_make("COMBOBOX", "", WS_CHILD | WS_VISIBLE | CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS, 10, 150, 120, 150, 504, "owner");
    cl_measure_height = 0;
    HWND all[] = {simple, drop, dlist, owner};
    int n = 4;
    for (int i = 0; i < n; i++) {
        wl_add(list_of(all[i]), i == 0 ? "simple.list" : i == 1 ? "drop.list" : i == 2 ? "dlist.list" : "owner.list");
        if (edit_of(all[i]) && edit_of(all[i]) != all[i])
            wl_add(edit_of(all[i]), i == 0 ? "simple.edit" : "drop.edit");
    }
    for (int i = 0; i < n; i++)
        describe(all[i]);
    printf("-- fonts\n");
    for (int i = 0; i < n; i++)
        SendMessageA(all[i], WM_SETFONT, (WPARAM)sans, FALSE);
    for (int i = 0; i < n; i++)
        describe(all[i]);
    /* (Only the combo boxes: what they and their list and edit windows
       say to each other is their own business.) */
    for (int i = 0; i < n; i++)
        cl_subclass(all[i]);
    cl_sub_on = 1;

    printf("-- adding\n");
    for (int i = 0; i < 10; i++) {
        LRESULT a = SendMessageA(simple, CB_ADDSTRING, 0, (LPARAM)words[i]);
        LRESULT b = SendMessageA(drop, CB_ADDSTRING, 0, (LPARAM)words[i]);
        LRESULT c = SendMessageA(dlist, CB_ADDSTRING, 0, (LPARAM)words[i]);
        printf("add %s: %lld %lld %lld\n", words[i], (long long)a, (long long)b, (long long)c);
    }
    for (int i = 0; i < 4; i++)
        SendMessageA(owner, CB_ADDSTRING, 0, (LPARAM)words[i]);
    for (int i = 0; i < n; i++)
        show(all[i]);
    cl_send(drop, "CB_INSERTSTRING 1", CB_INSERTSTRING, 1, (LPARAM) "inserted");
    cl_send(drop, "CB_DELETESTRING 0", CB_DELETESTRING, 0, 0);
    cl_send(drop, "CB_DELETESTRING 99", CB_DELETESTRING, 99, 0);
    cl_send(drop, "CB_SETITEMDATA", CB_SETITEMDATA, 2, 0x42);
    cl_send(drop, "CB_FINDSTRING ap", CB_FINDSTRING, (WPARAM)-1, (LPARAM) "ap");
    cl_send(drop, "CB_FINDSTRINGEXACT fig", CB_FINDSTRINGEXACT, (WPARAM)-1, (LPARAM) "FIG");
    cl_send(drop, "CB_GETLBTEXTLEN 99", CB_GETLBTEXTLEN, 99, 0);
    show(drop);

    printf("-- selection\n");
    cl_send(drop, "CB_SETCURSEL 2", CB_SETCURSEL, 2, 0);
    show(drop);
    cl_send(drop, "CB_SETCURSEL 99", CB_SETCURSEL, 99, 0);
    show(drop);
    cl_send(drop, "CB_SETCURSEL 3", CB_SETCURSEL, 3, 0);
    cl_send(drop, "CB_SETCURSEL -1", CB_SETCURSEL, (WPARAM)-1, 0);
    show(drop);
    cl_send(dlist, "CB_SELECTSTRING ch", CB_SELECTSTRING, (WPARAM)-1, (LPARAM) "ch");
    show(dlist);
    cl_send(simple, "CB_SETCURSEL 4", CB_SETCURSEL, 4, 0);
    show(simple);
    cl_send(drop, "WM_SETTEXT", WM_SETTEXT, 0, (LPARAM) "typed");
    show(drop);
    cl_send(dlist, "WM_SETTEXT", WM_SETTEXT, 0, (LPARAM) "kiwi");
    show(dlist);
    cl_send(drop, "CB_SETEDITSEL", CB_SETEDITSEL, 0, MAKELPARAM(1, 3));
    show(drop);
    cl_send(dlist, "CB_SETEDITSEL", CB_SETEDITSEL, 0, MAKELPARAM(1, 3));
    cl_send(drop, "CB_LIMITTEXT", CB_LIMITTEXT, 4, 0);
    cl_send(dlist, "CB_LIMITTEXT", CB_LIMITTEXT, 4, 0);
    cl_send(drop, "CB_GETEXTENDEDUI", CB_GETEXTENDEDUI, 0, 0);

    printf("-- dropping down\n");
    SetFocus(dlist);
    printf("focus %s\n", wl(GetFocus()));
    cl_send(dlist, "CB_SHOWDROPDOWN 1", CB_SHOWDROPDOWN, TRUE, 0);
    show(dlist);
    describe(dlist);
    printf("capture %s focus %s\n", wl(GetCapture()), wl(GetFocus()));
    cl_send(dlist, "CB_SHOWDROPDOWN 1 again", CB_SHOWDROPDOWN, TRUE, 0);
    key(dlist, VK_DOWN);
    show(dlist);
    key(dlist, VK_RETURN);
    show(dlist);
    printf("capture %s focus %s\n", wl(GetCapture()), wl(GetFocus()));
    printf("-- keys while closed\n");
    key(dlist, VK_DOWN);
    show(dlist);
    key(dlist, VK_UP);
    show(dlist);
    key(dlist, VK_END);
    show(dlist);
    SendMessageA(dlist, WM_CHAR, 'b', 1);
    show(dlist);
    key(dlist, VK_F4);
    show(dlist);
    key(dlist, VK_UP);
    show(dlist);
    key(dlist, VK_ESCAPE);
    show(dlist);
    SendMessageA(dlist, WM_SYSKEYDOWN, VK_DOWN, 0x20000001 | (MapVirtualKeyA(VK_DOWN, MAPVK_VK_TO_VSC) << 16));
    show(dlist);
    SendMessageA(dlist, WM_SYSKEYDOWN, VK_UP, 0x20000001 | (MapVirtualKeyA(VK_UP, MAPVK_VK_TO_VSC) << 16));
    show(dlist);

    printf("-- the drop-down's edit field\n");
    SetFocus(drop);
    printf("focus %s\n", wl(GetFocus()));
    show(drop);
    SendMessageA(edit_of(drop), WM_CHAR, 'f', 1);
    show(drop);
    SendMessageA(edit_of(drop), WM_CHAR, 'i', 1);
    show(drop);
    key(edit_of(drop), VK_DOWN);
    show(drop);
    key(edit_of(drop), VK_F4);
    show(drop);
    key(edit_of(drop), VK_DOWN);
    show(drop);
    key(edit_of(drop), VK_ESCAPE);
    show(drop);
    key(edit_of(drop), VK_F4);
    key(edit_of(drop), VK_DOWN);
    key(edit_of(drop), VK_RETURN);
    show(drop);

    printf("-- clicks\n");
    SendMessageA(dlist, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(50, 8));
    show(dlist);
    printf("capture %s focus %s\n", wl(GetCapture()), wl(GetFocus()));
    SendMessageA(dlist, WM_LBUTTONUP, 0, cl_pt(50, 8));
    show(dlist);
    printf("capture %s focus %s\n", wl(GetCapture()), wl(GetFocus()));
    {
        HWND l = list_of(dlist);
        SendMessageA(l, WM_MOUSEMOVE, 0, cl_pt(20, 20));
        show(dlist);
        SendMessageA(l, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(20, 20));
        SendMessageA(l, WM_LBUTTONUP, 0, cl_pt(20, 20));
        show(dlist);
        printf("capture %s focus %s\n", wl(GetCapture()), wl(GetFocus()));
    }
    SetFocus(simple);
    printf("focus %s\n", wl(GetFocus()));
    {
        HWND l = list_of(simple);
        SendMessageA(l, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(20, 20));
        SendMessageA(l, WM_LBUTTONUP, 0, cl_pt(20, 20));
        show(simple);
        SendMessageA(l, WM_LBUTTONDBLCLK, MK_LBUTTON, cl_pt(20, 35));
        SendMessageA(l, WM_LBUTTONUP, 0, cl_pt(20, 35));
        show(simple);
    }
    SendMessageA(edit_of(simple), WM_CHAR, 'x', 1);
    show(simple);

    printf("-- owner-drawn\n");
    cl_print_colors = 1;
    cl_sub_paint = 1;
    SendMessageA(owner, CB_SETCURSEL, 1, 0);
    InvalidateRect(owner, NULL, TRUE);
    UpdateWindow(owner);
    cl_sub_paint = 0;
    cl_print_colors = 0;
    SetFocus(owner);
    key(owner, VK_DOWN);
    show(owner);
    cl_send(owner, "CB_RESETCONTENT", CB_RESETCONTENT, 0, 0);
    show(owner);
    SetFocus(NULL);
    printf("-- destroying\n");
    DestroyWindow(drop);
    cl_sub_on = 0;
    DestroyWindow(cl_parent);
    printf("done\n");
    return 0;
}
