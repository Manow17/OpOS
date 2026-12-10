/* LISTBOX: the styles (sorted, multiple and extended selection, owner
   drawn with fixed and variable heights, with and without strings,
   integral heights, multiple columns, LBS_NODATA, LBS_NOSEL,
   LBS_WANTKEYBOARDINPUT), the LB_* messages and their return values
   (LB_ERR for bad indexes), searching, selection by messages, clicks,
   drags and keys (sent as messages; Shift and Ctrl held through
   SetKeyboardState), the notifications the parent gets in order
   (LBN_*, WM_MEASUREITEM, WM_DRAWITEM, WM_DELETEITEM, WM_COMPAREITEM,
   WM_VKEYTOITEM, WM_CHARTOITEM), item heights with OpOS's fonts, and the
   window scroll bar's state. */
// libs: user32 gdi32
#include "helpers/ctllog.h"

static void show_items(HWND h)
{
    cl_quiet();
    int n = (int)SendMessageA(h, LB_GETCOUNT, 0, 0);
    LONG style = GetWindowLongA(h, GWL_STYLE);
    int strings = !(style & (LBS_OWNERDRAWFIXED | LBS_OWNERDRAWVARIABLE)) || (style & LBS_HASSTRINGS);
    printf("%s count %d cur %lld top %lld caret %lld anchor %lld selcount %lld:", wl(h), n, (long long)SendMessageA(h, LB_GETCURSEL, 0, 0),
           (long long)SendMessageA(h, LB_GETTOPINDEX, 0, 0), (long long)SendMessageA(h, LB_GETCARETINDEX, 0, 0),
           (long long)SendMessageA(h, LB_GETANCHORINDEX, 0, 0), (long long)SendMessageA(h, LB_GETSELCOUNT, 0, 0));
    for (int i = 0; i < n && i < 40; i++) {
        char t[256] = "";
        LRESULT len = SendMessageA(h, LB_GETTEXTLEN, i, 0);
        if (strings && !(style & LBS_NODATA))
            SendMessageA(h, LB_GETTEXT, i, (LPARAM)t);
        printf(" [%s%s len %lld data %llx]", SendMessageA(h, LB_GETSEL, i, 0) > 0 ? "*" : "", t, (long long)len,
               (unsigned long long)SendMessageA(h, LB_GETITEMDATA, i, 0));
    }
    printf("\n");
    cl_loud();
}

static void rects(HWND h, int n)
{
    cl_quiet();
    printf("%s item rects:", wl(h));
    for (int i = 0; i < n; i++) {
        RECT r = {0};
        LRESULT ok = SendMessageA(h, LB_GETITEMRECT, i, (LPARAM)&r);
        printf(" %d:%lld %ld,%ld,%ld,%ld h%lld", i, (long long)ok, r.left, r.top, r.right, r.bottom, (long long)SendMessageA(h, LB_GETITEMHEIGHT, i, 0));
    }
    printf("\n");
    cl_loud();
}

static void scrollinfo(HWND h, int bar)
{
    SCROLLINFO si = {sizeof si, SIF_ALL};
    BOOL ok = GetScrollInfo(h, bar, &si);
    printf("%s %s scroll: %d min %d max %d page %u pos %d\n", wl(h), bar == SB_VERT ? "vert" : "horz", ok, si.nMin, si.nMax, si.nPage, si.nPos);
}

static void describe(HWND h)
{
    cl_quiet();
    RECT r, c;
    GetWindowRect(h, &r);
    GetClientRect(h, &c);
    printf("%s style %08lx size %ld %ld client %ld %ld dlgcode %llx itemheight %lld\n", wl(h), (unsigned long)GetWindowLongA(h, GWL_STYLE),
           r.right - r.left, r.bottom - r.top, c.right, c.bottom, (unsigned long long)SendMessageA(h, WM_GETDLGCODE, 0, 0),
           (long long)SendMessageA(h, LB_GETITEMHEIGHT, 0, 0));
    cl_loud();
}

static void key(HWND h, UINT vk)
{
    SendMessageA(h, WM_KEYDOWN, vk, 1 | (MapVirtualKeyA(vk, MAPVK_VK_TO_VSC) << 16));
    SendMessageA(h, WM_KEYUP, vk, 0xC0000001 | (MapVirtualKeyA(vk, MAPVK_VK_TO_VSC) << 16));
}

static void click(HWND h, int x, int y, WPARAM keys)
{
    SendMessageA(h, WM_LBUTTONDOWN, MK_LBUTTON | keys, cl_pt(x, y));
    SendMessageA(h, WM_LBUTTONUP, keys, cl_pt(x, y));
}

static const char *words[] = {"pear", "Apple", "fig", "banana", "apricot", "cherry", "date", "Grape", "kiwi", "lemon", "mango", "apple"};

int main(void)
{
    cl_setup();
    HFONT sans = cl_font(L"Op Sans", -12);
    cl_show();

    printf("-- creating\n");
    HWND plain = cl_make("LISTBOX", "", WS_CHILD | WS_VISIBLE | WS_VSCROLL | LBS_NOTIFY, 10, 10, 120, 100, 401, "plain");
    HWND sorted = cl_make("LISTBOX", "", WS_CHILD | WS_VISIBLE | LBS_STANDARD, 140, 10, 120, 100, 402, "sorted");
    HWND multi = cl_make("LISTBOX", "", WS_CHILD | WS_VISIBLE | LBS_MULTIPLESEL | LBS_NOTIFY, 270, 10, 120, 100, 403, "multi");
    HWND ext = cl_make("LISTBOX", "", WS_CHILD | WS_VISIBLE | LBS_EXTENDEDSEL | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT, 10, 120, 120, 100, 404, "ext");
    cl_measure_height = 0;
    HWND fixed = cl_make("LISTBOX", "", WS_CHILD | WS_VISIBLE | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY, 140, 120, 120, 100, 405, "fixed");
    cl_measure_height = 15;
    HWND var = cl_make("LISTBOX", "", WS_CHILD | WS_VISIBLE | LBS_OWNERDRAWVARIABLE | LBS_SORT | LBS_NOTIFY, 270, 120, 120, 100, 406, "var");
    cl_measure_height = 0;
    HWND keys = cl_make("LISTBOX", "", WS_CHILD | WS_VISIBLE | LBS_WANTKEYBOARDINPUT | LBS_NOTIFY, 10, 230, 120, 60, 407, "keys");
    HWND cols = cl_make("LISTBOX", "", WS_CHILD | WS_VISIBLE | WS_HSCROLL | LBS_MULTICOLUMN, 140, 230, 120, 60, 408, "cols");
    HWND nodata = cl_make("LISTBOX", "", WS_CHILD | WS_VISIBLE | LBS_NODATA | LBS_OWNERDRAWFIXED | LBS_NOTIFY, 270, 230, 60, 60, 409, "nodata");
    HWND nosel = cl_make("LISTBOX", "", WS_CHILD | WS_VISIBLE | LBS_NOSEL, 330, 230, 60, 60, 410, "nosel");
    HWND all[] = {plain, sorted, multi, ext, fixed, var, keys, cols, nodata, nosel};
    int n = (int)(sizeof all / sizeof all[0]);
    for (int i = 0; i < n; i++)
        describe(all[i]);
    printf("-- fonts\n");
    for (int i = 0; i < n; i++)
        SendMessageA(all[i], WM_SETFONT, (WPARAM)sans, FALSE);
    for (int i = 0; i < n; i++)
        describe(all[i]);
    for (int i = 0; i < n; i++)
        cl_subclass(all[i]);
    cl_sub_on = 1;

    printf("-- adding\n");
    for (int i = 0; i < 12; i++) {
        LRESULT a = SendMessageA(plain, LB_ADDSTRING, 0, (LPARAM)words[i]);
        LRESULT b = SendMessageA(sorted, LB_ADDSTRING, 0, (LPARAM)words[i]);
        LRESULT c = SendMessageA(multi, LB_ADDSTRING, 0, (LPARAM)words[i]);
        LRESULT d = SendMessageA(ext, LB_ADDSTRING, 0, (LPARAM)words[i]);
        printf("add %s: %lld %lld %lld %lld\n", words[i], (long long)a, (long long)b, (long long)c, (long long)d);
    }
    for (int i = 0; i < 6; i++)
        printf("fixed add %lld\n", (long long)SendMessageA(fixed, LB_ADDSTRING, 0, (LPARAM)words[i]));
    for (int i = 0; i < 5; i++)
        printf("var add %lld\n", (long long)SendMessageA(var, LB_ADDSTRING, 0, (LPARAM)(0x100 * (i * 7 % 5) + i)));
    for (int i = 0; i < 6; i++)
        SendMessageA(keys, LB_ADDSTRING, 0, (LPARAM)words[i]);
    for (int i = 0; i < 12; i++)
        SendMessageA(cols, LB_ADDSTRING, 0, (LPARAM)words[i]);
    cl_send(nodata, "LB_SETCOUNT", LB_SETCOUNT, 20, 0);
    cl_send(nodata, "LB_ADDSTRING", LB_ADDSTRING, 0, (LPARAM) "x");
    cl_send(plain, "LB_SETCOUNT", LB_SETCOUNT, 3, 0);
    for (int i = 0; i < 3; i++)
        SendMessageA(nosel, LB_ADDSTRING, 0, (LPARAM)words[i]);
    for (int i = 0; i < n; i++)
        show_items(all[i]);
    scrollinfo(plain, SB_VERT);
    scrollinfo(sorted, SB_VERT);
    scrollinfo(cols, SB_HORZ);
    rects(plain, 3);
    rects(var, 5);
    rects(cols, 6);
    rects(nodata, 2);

    printf("-- inserting, deleting, data\n");
    cl_send(plain, "LB_INSERTSTRING 2", LB_INSERTSTRING, 2, (LPARAM) "inserted");
    cl_send(plain, "LB_INSERTSTRING -1", LB_INSERTSTRING, (WPARAM)-1, (LPARAM) "last");
    cl_send(plain, "LB_INSERTSTRING 99", LB_INSERTSTRING, 99, (LPARAM) "bad");
    cl_send(sorted, "LB_INSERTSTRING 0", LB_INSERTSTRING, 0, (LPARAM) "zzz first");
    cl_send(plain, "LB_DELETESTRING 0", LB_DELETESTRING, 0, 0);
    cl_send(plain, "LB_DELETESTRING 99", LB_DELETESTRING, 99, 0);
    cl_send(plain, "LB_SETITEMDATA 1", LB_SETITEMDATA, 1, 0x1234);
    cl_send(plain, "LB_SETITEMDATA 99", LB_SETITEMDATA, 99, 1);
    cl_send(plain, "LB_GETITEMDATA 99", LB_GETITEMDATA, 99, 0);
    cl_send(plain, "LB_SETITEMDATA -1", LB_SETITEMDATA, (WPARAM)-1, 0x77);
    cl_send(plain, "LB_GETTEXTLEN 99", LB_GETTEXTLEN, 99, 0);
    char buf[64] = "unchanged";
    cl_send(plain, "LB_GETTEXT 99", LB_GETTEXT, 99, (LPARAM)buf);
    printf("buf \"%s\"\n", buf);
    cl_send(fixed, "LB_DELETESTRING 1", LB_DELETESTRING, 1, 0);
    cl_send(var, "LB_DELETESTRING 0", LB_DELETESTRING, 0, 0);
    show_items(plain);
    show_items(sorted);
    show_items(var);

    printf("-- finding\n");
    const char *finds[] = {"ap", "APPLE", "b", "zz", "", "kiwi"};
    for (int i = 0; i < 6; i++) {
        printf("find \"%s\": from -1 %lld, from 3 %lld, exact %lld, exact from 5 %lld\n", finds[i],
               (long long)SendMessageA(sorted, LB_FINDSTRING, (WPARAM)-1, (LPARAM)finds[i]),
               (long long)SendMessageA(sorted, LB_FINDSTRING, 3, (LPARAM)finds[i]),
               (long long)SendMessageA(sorted, LB_FINDSTRINGEXACT, (WPARAM)-1, (LPARAM)finds[i]),
               (long long)SendMessageA(sorted, LB_FINDSTRINGEXACT, 5, (LPARAM)finds[i]));
    }
    printf("var find data 0x402: %lld\n", (long long)SendMessageA(var, LB_FINDSTRING, (WPARAM)-1, 0x402));
    cl_send(sorted, "LB_SELECTSTRING ch", LB_SELECTSTRING, (WPARAM)-1, (LPARAM) "ch");
    cl_send(sorted, "LB_SELECTSTRING nothing", LB_SELECTSTRING, (WPARAM)-1, (LPARAM) "nothing");
    show_items(sorted);

    printf("-- single selection\n");
    cl_send(plain, "LB_SETCURSEL 2", LB_SETCURSEL, 2, 0);
    cl_send(plain, "LB_SETCURSEL 99", LB_SETCURSEL, 99, 0);
    show_items(plain);
    cl_send(plain, "LB_SETCURSEL -1", LB_SETCURSEL, (WPARAM)-1, 0);
    cl_send(plain, "LB_SETSEL", LB_SETSEL, TRUE, 1);
    cl_send(plain, "LB_GETSELCOUNT", LB_GETSELCOUNT, 0, 0);
    cl_send(plain, "LB_SETTOPINDEX 5", LB_SETTOPINDEX, 5, 0);
    cl_send(plain, "LB_SETTOPINDEX 99", LB_SETTOPINDEX, 99, 0);
    show_items(plain);
    scrollinfo(plain, SB_VERT);
    cl_send(plain, "LB_SETCURSEL 0", LB_SETCURSEL, 0, 0);
    show_items(plain);
    cl_send(plain, "LB_SETCARETINDEX 8", LB_SETCARETINDEX, 8, 0);
    show_items(plain);
    cl_send(plain, "LB_ITEMFROMPOINT", LB_ITEMFROMPOINT, 0, MAKELPARAM(5, 20));
    cl_send(plain, "LB_ITEMFROMPOINT below", LB_ITEMFROMPOINT, 0, MAKELPARAM(5, 500));

    printf("-- multiple selection\n");
    cl_send(multi, "LB_SETSEL 1 3", LB_SETSEL, TRUE, 3);
    cl_send(multi, "LB_SETSEL 1 5", LB_SETSEL, TRUE, 5);
    cl_send(multi, "LB_SETSEL 1 99", LB_SETSEL, TRUE, 99);
    cl_send(multi, "LB_SETCURSEL", LB_SETCURSEL, 2, 0);
    show_items(multi);
    int items[16];
    LRESULT got = SendMessageA(multi, LB_GETSELITEMS, 16, (LPARAM)items);
    printf("selitems %lld:", (long long)got);
    for (int i = 0; i < got; i++)
        printf(" %d", items[i]);
    printf("\n");
    cl_send(multi, "LB_SELITEMRANGE", LB_SELITEMRANGE, TRUE, MAKELPARAM(7, 9));
    cl_send(multi, "LB_SELITEMRANGEEX", LB_SELITEMRANGEEX, 10, 8);
    show_items(multi);
    cl_send(multi, "LB_SETSEL 0 -1", LB_SETSEL, FALSE, -1);
    show_items(multi);
    cl_send(ext, "LB_SETSEL 1 -1", LB_SETSEL, TRUE, -1);
    show_items(ext);
    cl_send(ext, "LB_SETSEL 0 -1", LB_SETSEL, FALSE, -1);
    cl_send(ext, "LB_SETANCHORINDEX", LB_SETANCHORINDEX, 4, 0);
    show_items(ext);

    printf("-- clicks\n");
    SetFocus(plain);
    click(plain, 10, 25, 0);
    show_items(plain);
    click(plain, 10, 25, 0);
    SendMessageA(plain, WM_LBUTTONDBLCLK, MK_LBUTTON, cl_pt(10, 40));
    SendMessageA(plain, WM_LBUTTONUP, 0, cl_pt(10, 40));
    show_items(plain);
    SendMessageA(plain, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(10, 5));
    printf("capture %s\n", wl(GetCapture()));
    SendMessageA(plain, WM_MOUSEMOVE, MK_LBUTTON, cl_pt(10, 50));
    show_items(plain);
    SendMessageA(plain, WM_LBUTTONUP, 0, cl_pt(10, 50));
    printf("capture %s\n", wl(GetCapture()));
    show_items(plain);
    click(plain, 10, 95, 0);
    show_items(plain);
    SetFocus(multi);
    click(multi, 10, 5, 0);
    click(multi, 10, 35, 0);
    show_items(multi);
    click(multi, 10, 5, 0);
    show_items(multi);
    SetFocus(ext);
    click(ext, 10, 5, 0);
    show_items(ext);
    cl_hold(VK_SHIFT, 1);
    click(ext, 10, 50, MK_SHIFT);
    show_items(ext);
    cl_hold(VK_SHIFT, 0);
    cl_hold(VK_CONTROL, 1);
    click(ext, 10, 20, MK_CONTROL);
    show_items(ext);
    cl_hold(VK_CONTROL, 0);
    click(ext, 10, 80, 0);
    show_items(ext);
    SetFocus(nosel);
    click(nosel, 10, 5, 0);
    show_items(nosel);

    printf("-- keys\n");
    SetFocus(sorted);
    SendMessageA(sorted, LB_SETCURSEL, 0, 0);
    key(sorted, VK_DOWN);
    show_items(sorted);
    key(sorted, VK_END);
    show_items(sorted);
    key(sorted, VK_PRIOR);
    show_items(sorted);
    key(sorted, VK_HOME);
    show_items(sorted);
    key(sorted, VK_NEXT);
    show_items(sorted);
    key(sorted, VK_UP);
    show_items(sorted);
    SendMessageA(sorted, WM_CHAR, 'k', 1);
    show_items(sorted);
    SendMessageA(sorted, WM_CHAR, 'a', 1);
    show_items(sorted);
    SendMessageA(sorted, WM_CHAR, 'a', 1);
    show_items(sorted);
    SendMessageA(sorted, WM_CHAR, 'z', 1);
    show_items(sorted);
    SetFocus(multi);
    key(multi, VK_DOWN);
    show_items(multi);
    key(multi, VK_SPACE);
    SendMessageA(multi, WM_CHAR, ' ', 1);
    show_items(multi);
    SetFocus(ext);
    SendMessageA(ext, LB_SETCURSEL, 2, 0);
    key(ext, VK_DOWN);
    show_items(ext);
    cl_hold(VK_SHIFT, 1);
    key(ext, VK_DOWN);
    key(ext, VK_DOWN);
    show_items(ext);
    cl_hold(VK_SHIFT, 0);
    SetFocus(keys);
    key(keys, VK_DOWN);
    SendMessageA(keys, WM_CHAR, 'c', 1);
    show_items(keys);
    cl_vkey_result = -2;
    cl_char_result = 4;
    key(keys, VK_DOWN);
    SendMessageA(keys, WM_CHAR, 'c', 1);
    show_items(keys);
    cl_vkey_result = cl_char_result = -1;
    SetFocus(fixed);
    key(fixed, VK_DOWN);
    show_items(fixed);

    printf("-- painting\n");
    cl_print_colors = 1;
    cl_sub_paint = 1;
    InvalidateRect(fixed, NULL, TRUE);
    UpdateWindow(fixed);
    InvalidateRect(var, NULL, TRUE);
    UpdateWindow(var);
    InvalidateRect(sorted, NULL, TRUE);
    UpdateWindow(sorted);
    cl_sub_paint = 0;
    cl_print_colors = 0;
    SetFocus(var);
    click(var, 5, 20, 0);
    SetFocus(NULL);

    printf("-- resetting\n");
    cl_send(fixed, "LB_RESETCONTENT", LB_RESETCONTENT, 0, 0);
    cl_send(var, "LB_RESETCONTENT", LB_RESETCONTENT, 0, 0);
    cl_send(plain, "LB_RESETCONTENT", LB_RESETCONTENT, 0, 0);
    show_items(plain);
    scrollinfo(plain, SB_VERT);
    printf("-- destroying\n");
    SendMessageA(fixed, LB_ADDSTRING, 0, (LPARAM) "one");
    SendMessageA(var, LB_ADDSTRING, 0, 0x55);
    DestroyWindow(fixed);
    DestroyWindow(var);
    cl_sub_on = 0;
    DestroyWindow(cl_parent);
    printf("done\n");
    return 0;
}
