/* EDIT: single-line and multi-line controls with OpOS's fonts (loaded
   privately on both systems, so text is measured the same way), the
   EM_* messages and their return values, the selection, the caret's
   position, the text after scripted typing (characters, Backspace,
   Delete, arrows with Shift and Ctrl held through SetKeyboardState,
   Home, End, Enter, Tab), clicks and drags, double clicks, undo, the text
   limit, ES_NUMBER, ES_PASSWORD, ES_UPPERCASE and ES_LOWERCASE,
   ES_READONLY, word wrapping and soft line breaks, scrolling (and the
   window scroll bar's state), tab stops and margins, and the EN_*
   notifications the parent gets, in order. Input is made by sending the
   messages, so the host's desktop does not matter. */
// libs: user32 gdi32
#include "helpers/ctllog.h"

static void sel(HWND h)
{
    cl_quiet();
    DWORD s = 0, e = 0;
    LRESULT r = SendMessageA(h, EM_GETSEL, (WPARAM)&s, (LPARAM)&e);
    POINT caret;
    GetCaretPos(&caret);
    printf("%s sel %lu %lu (%08llx) caret %ld %ld\n", wl(h), s, e, (unsigned long long)(DWORD)r, caret.x, caret.y);
    cl_loud();
}

/* The selection without the caret's place. */
static void sel_only(HWND h)
{
    cl_quiet();
    DWORD s = 0, e = 0;
    LRESULT r = SendMessageA(h, EM_GETSEL, (WPARAM)&s, (LPARAM)&e);
    printf("%s sel %lu %lu (%08llx)\n", wl(h), s, e, (unsigned long long)(DWORD)r);
    cl_loud();
}

static void text(HWND h)
{
    cl_quiet();
    char t[1024];
    int n = GetWindowTextA(h, t, sizeof t);
    printf("%s text \"", wl(h));
    for (int i = 0; i < n; i++) {
        if (t[i] == '\r')
            printf("\\r");
        else if (t[i] == '\n')
            printf("\\n");
        else if (t[i] == '\t')
            printf("\\t");
        else
            putchar(t[i]);
    }
    printf("\" (%d)\n", n);
    cl_loud();
}

static void lines(HWND h)
{
    cl_quiet();
    int count = (int)SendMessageA(h, EM_GETLINECOUNT, 0, 0);
    printf("%s lines %d first %lld:", wl(h), count, (long long)SendMessageA(h, EM_GETFIRSTVISIBLELINE, 0, 0));
    for (int i = 0; i < count; i++) {
        LRESULT at = SendMessageA(h, EM_LINEINDEX, i, 0);
        char buf[256];
        *(WORD *)buf = sizeof buf - 1;
        LRESULT n = SendMessageA(h, EM_GETLINE, i, (LPARAM)buf);
        buf[n] = 0;
        printf(" [%lld %lld \"%s\"]", (long long)at, (long long)SendMessageA(h, EM_LINELENGTH, at, 0), buf);
    }
    printf(" index(-1) %lld fromchar(-1) %lld\n", (long long)SendMessageA(h, EM_LINEINDEX, (WPARAM)-1, 0),
           (long long)SendMessageA(h, EM_LINEFROMCHAR, (WPARAM)-1, 0));
    cl_loud();
}

static void scrollinfo(HWND h, int bar)
{
    cl_quiet();
    SCROLLINFO si = {sizeof si, SIF_ALL};
    BOOL ok = GetScrollInfo(h, bar, &si);
    printf("%s %s scroll: %d min %d max %d page %u pos %d track %d\n", wl(h), bar == SB_VERT ? "vert" : "horz", ok, si.nMin, si.nMax, si.nPage,
           si.nPos, si.nTrackPos);
    cl_loud();
}

static void type(HWND h, const char *s)
{
    for (; *s; s++)
        SendMessageA(h, WM_CHAR, (BYTE)*s, 1);
}

static void key(HWND h, UINT vk)
{
    SendMessageA(h, WM_KEYDOWN, vk, 1 | (MapVirtualKeyA(vk, MAPVK_VK_TO_VSC) << 16));
    SendMessageA(h, WM_KEYUP, vk, 0xC0000001 | (MapVirtualKeyA(vk, MAPVK_VK_TO_VSC) << 16));
}

static void dlgcode(HWND h)
{
    cl_quiet();
    MSG tab = {h, WM_KEYDOWN, VK_TAB, 0}, ret = {h, WM_KEYDOWN, VK_RETURN, 0}, esc = {h, WM_KEYDOWN, VK_ESCAPE, 0}, ch = {h, WM_CHAR, 'a', 0};
    printf("%s WM_GETDLGCODE %llx tab %llx return %llx escape %llx char %llx\n", wl(h), (unsigned long long)SendMessageA(h, WM_GETDLGCODE, 0, 0),
           (unsigned long long)SendMessageA(h, WM_GETDLGCODE, VK_TAB, (LPARAM)&tab),
           (unsigned long long)SendMessageA(h, WM_GETDLGCODE, VK_RETURN, (LPARAM)&ret),
           (unsigned long long)SendMessageA(h, WM_GETDLGCODE, VK_ESCAPE, (LPARAM)&esc),
           (unsigned long long)SendMessageA(h, WM_GETDLGCODE, 'a', (LPARAM)&ch));
    cl_loud();
}

static void info(HWND h)
{
    cl_quiet();
    RECT r = {0};
    SendMessageA(h, EM_GETRECT, 0, (LPARAM)&r);
    LRESULT m = SendMessageA(h, EM_GETMARGINS, 0, 0);
    RECT c;
    GetClientRect(h, &c);
    printf("%s style %08lx ex %08lx client %ld %ld rect %ld %ld %ld %ld margins %d %d limit %lld password %lld modify %lld canundo %lld\n", wl(h),
           (unsigned long)GetWindowLongA(h, GWL_STYLE), (unsigned long)GetWindowLongA(h, GWL_EXSTYLE), c.right, c.bottom, r.left, r.top, r.right,
           r.bottom, LOWORD(m), HIWORD(m), (long long)SendMessageA(h, EM_GETLIMITTEXT, 0, 0), (long long)SendMessageA(h, EM_GETPASSWORDCHAR, 0, 0),
           (long long)SendMessageA(h, EM_GETMODIFY, 0, 0), (long long)SendMessageA(h, EM_CANUNDO, 0, 0));
    cl_loud();
}

static void positions(HWND h, int n)
{
    cl_quiet();
    printf("%s positions:", wl(h));
    for (int i = 0; i <= n; i++) {
        LRESULT p = SendMessageA(h, EM_POSFROMCHAR, i, 0);
        printf(" %d:%d,%d", i, (short)LOWORD(p), (short)HIWORD(p));
    }
    printf("\n");
    cl_loud();
}

static void charfrompos(HWND h, int x, int y)
{
    cl_quiet();
    LRESULT r = SendMessageA(h, EM_CHARFROMPOS, 0, MAKELPARAM(x, y));
    printf("%s charfrompos %d %d = char %d line %d\n", wl(h), x, y, LOWORD(r), HIWORD(r));
    cl_loud();
}

int main(void)
{
    cl_setup();
    HFONT mono = cl_font(L"Op Mono", -16);
    HFONT sans = cl_font(L"Op Sans", -12);

    printf("-- creating\n");
    HWND e1 = cl_make("EDIT", "Hello", WS_CHILD | WS_VISIBLE | WS_BORDER | ES_AUTOHSCROLL, 10, 10, 200, 24, 301, "e1");
    HWND e2 = cl_make_ex(WS_EX_CLIENTEDGE, "EDIT", "", WS_CHILD | WS_VISIBLE | ES_NUMBER, 10, 40, 120, 24, 302, "e2");
    HWND e3 = cl_make("EDIT", "secret", WS_CHILD | WS_VISIBLE | ES_PASSWORD, 10, 70, 120, 24, 303, "e3");
    HWND e4 = cl_make("EDIT", "MiXeD", WS_CHILD | WS_VISIBLE | ES_UPPERCASE, 10, 100, 120, 24, 304, "e4");
    HWND e5 = cl_make("EDIT", "MiXeD", WS_CHILD | WS_VISIBLE | ES_LOWERCASE | ES_READONLY, 10, 130, 120, 24, 305, "e5");
    HWND m1 = cl_make("EDIT", "", WS_CHILD | WS_VISIBLE | WS_VSCROLL | ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN, 150, 10, 200, 100, 306, "m1");
    HWND m2 = cl_make("EDIT", "", WS_CHILD | WS_VISIBLE | WS_HSCROLL | WS_VSCROLL | ES_MULTILINE | ES_AUTOHSCROLL | ES_AUTOVSCROLL, 150, 120, 200, 80,
                      307, "m2");
    HWND e6 = cl_make("EDIT", "centre", WS_CHILD | WS_VISIBLE | ES_CENTER, 10, 160, 120, 24, 308, "e6");
    HWND all[] = {e1, e2, e3, e4, e5, m1, m2, e6};
    int n = (int)(sizeof all / sizeof all[0]);
    for (int i = 0; i < n; i++) {
        info(all[i]);
        dlgcode(all[i]);
        sel(all[i]);
    }
    text(e4);
    text(e5);
    printf("-- fonts\n");
    printf("e1 WM_GETFONT %s\n", SendMessageA(e1, WM_GETFONT, 0, 0) ? "some" : "null");
    for (int i = 0; i < n; i++)
        SendMessageA(all[i], WM_SETFONT, (WPARAM)(all[i] == e6 ? sans : mono), FALSE);
    printf("e1 WM_GETFONT after %s\n", SendMessageA(e1, WM_GETFONT, 0, 0) == (LRESULT)mono ? "mono" : "other");
    for (int i = 0; i < n; i++)
        info(all[i]);
    cl_show();
    SendMessageA(e1, EM_SETMARGINS, EC_LEFTMARGIN | EC_RIGHTMARGIN, MAKELPARAM(3, 4));
    info(e1);
    SendMessageA(e1, EM_SETMARGINS, EC_USEFONTINFO, 0);
    info(e1);
    SendMessageA(e1, EM_SETMARGINS, EC_LEFTMARGIN | EC_RIGHTMARGIN, 0);
    info(e1);

    for (int i = 0; i < n; i++)
        cl_subclass(all[i]);
    cl_sub_on = 1;

    printf("-- selection\n");
    cl_send(e1, "WM_SETTEXT", WM_SETTEXT, 0, (LPARAM) "Hello world");
    sel(e1);
    int sels[][2] = {{0, -1}, {-1, 0}, {3, 1}, {5, 100}, {-1, -1}, {2, 2}, {100, 4}, {-5, 3}, {7, 7}};
    for (int i = 0; i < (int)(sizeof sels / sizeof sels[0]); i++) {
        printf("EM_SETSEL %d %d\n", sels[i][0], sels[i][1]);
        SendMessageA(e1, EM_SETSEL, sels[i][0], sels[i][1]);
        sel(e1);
    }
    printf("EM_GETSEL with nulls %llx\n", (unsigned long long)SendMessageA(e1, EM_GETSEL, 0, 0));
    positions(e1, 12);
    charfrompos(e1, 0, 5);
    charfrompos(e1, 22, 5);
    charfrompos(e1, 23, 5);
    charfrompos(e1, 150, 5);
    charfrompos(e1, -5, 5);

    printf("-- replacing\n");
    SendMessageA(e1, EM_SETSEL, 6, 11);
    cl_send(e1, "EM_REPLACESEL", EM_REPLACESEL, TRUE, (LPARAM) "there");
    text(e1);
    sel(e1);
    info(e1);
    cl_send(e1, "EM_UNDO", EM_UNDO, 0, 0);
    text(e1);
    sel(e1);
    cl_send(e1, "EM_UNDO again", EM_UNDO, 0, 0);
    text(e1);
    sel(e1);
    cl_send(e1, "EM_SETMODIFY", EM_SETMODIFY, FALSE, 0);
    SendMessageA(e1, EM_SETSEL, 0, 0);
    cl_send(e1, "EM_REPLACESEL no undo", EM_REPLACESEL, FALSE, (LPARAM) ">> ");
    text(e1);
    info(e1);
    cl_send(e1, "EM_EMPTYUNDOBUFFER", EM_EMPTYUNDOBUFFER, 0, 0);
    info(e1);
    cl_send(e1, "EM_UNDO empty", EM_UNDO, 0, 0);
    cl_send(e1, "WM_UNDO", WM_UNDO, 0, 0);

    printf("-- typing\n");
    SetFocus(e1);
    sel(e1);
    SendMessageA(e1, EM_SETSEL, 3, 3);
    type(e1, "ab");
    text(e1);
    sel(e1);
    info(e1);
    SendMessageA(e1, WM_CHAR, VK_BACK, 1);
    text(e1);
    sel(e1);
    key(e1, VK_DELETE);
    text(e1);
    sel(e1);
    key(e1, VK_HOME);
    sel(e1);
    key(e1, VK_END);
    sel(e1);
    key(e1, VK_LEFT);
    key(e1, VK_LEFT);
    sel(e1);
    cl_hold(VK_SHIFT, 1);
    key(e1, VK_LEFT);
    key(e1, VK_LEFT);
    key(e1, VK_LEFT);
    sel(e1);
    key(e1, VK_RIGHT);
    sel(e1);
    key(e1, VK_HOME);
    sel(e1);
    cl_hold(VK_CONTROL, 1);
    key(e1, VK_RIGHT);
    sel(e1);
    key(e1, VK_RIGHT);
    sel(e1);
    cl_hold(VK_SHIFT, 0);
    key(e1, VK_RIGHT);
    sel(e1);
    key(e1, VK_LEFT);
    sel(e1);
    key(e1, VK_LEFT);
    sel(e1);
    key(e1, VK_END);
    sel(e1);
    /* Ctrl+Backspace types a DEL character, a glyph the font does not
       have: Windows's edit control measures it in a fallback font, so the
       caret's x is not printed while it is in the text. */
    SendMessageA(e1, WM_CHAR, 0x7F, 1);
    text(e1);
    sel_only(e1);
    SendMessageA(e1, WM_CHAR, 1, 1); /* Ctrl+A */
    sel_only(e1);
    key(e1, 'A');
    sel_only(e1);
    cl_hold(VK_CONTROL, 0);
    type(e1, "Z");
    text(e1);
    sel_only(e1);
    SendMessageA(e1, WM_CHAR, 0x1A, 1); /* Ctrl+Z */
    text(e1);
    sel(e1);
    SendMessageA(e1, WM_CHAR, '\r', 1);
    SendMessageA(e1, WM_CHAR, '\t', 1);
    SendMessageA(e1, WM_CHAR, 27, 1);
    text(e1);
    sel(e1);
    key(e1, VK_RETURN);
    key(e1, VK_UP);
    key(e1, VK_DOWN);
    sel(e1);
    key(e1, VK_INSERT);
    type(e1, "q");
    text(e1);

    printf("-- the limit\n");
    cl_send(e1, "EM_LIMITTEXT", EM_LIMITTEXT, 12, 0);
    info(e1);
    SendMessageA(e1, EM_SETSEL, -1, -1);
    type(e1, "123456789");
    text(e1);
    sel(e1);
    SendMessageA(e1, EM_SETSEL, 0, 2);
    cl_send(e1, "EM_REPLACESEL long", EM_REPLACESEL, TRUE, (LPARAM) "LONGER TEXT");
    text(e1);
    sel(e1);
    cl_send(e1, "WM_SETTEXT long", WM_SETTEXT, 0, (LPARAM) "A text longer than twelve");
    text(e1);
    cl_send(e1, "EM_SETLIMITTEXT 0", EM_SETLIMITTEXT, 0, 0);
    info(e1);

    printf("-- clicks\n");
    SetWindowTextA(e1, "one two three");
    SendMessageA(e1, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(40, 10));
    printf("capture %s\n", wl(GetCapture()));
    sel(e1);
    SendMessageA(e1, WM_MOUSEMOVE, MK_LBUTTON, cl_pt(80, 10));
    sel(e1);
    SendMessageA(e1, WM_LBUTTONUP, 0, cl_pt(80, 10));
    sel(e1);
    printf("capture %s\n", wl(GetCapture()));
    cl_hold(VK_SHIFT, 1);
    SendMessageA(e1, WM_LBUTTONDOWN, MK_LBUTTON | MK_SHIFT, cl_pt(10, 10));
    SendMessageA(e1, WM_LBUTTONUP, MK_SHIFT, cl_pt(10, 10));
    sel(e1);
    cl_hold(VK_SHIFT, 0);
    SendMessageA(e1, WM_LBUTTONDBLCLK, MK_LBUTTON, cl_pt(50, 10));
    sel(e1);
    SendMessageA(e1, WM_LBUTTONUP, 0, cl_pt(50, 10));
    sel(e1);
    SendMessageA(e1, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(300, 10));
    SendMessageA(e1, WM_LBUTTONUP, 0, cl_pt(300, 10));
    sel(e1);

    printf("-- number, password, case, read-only\n");
    SetFocus(e2);
    type(e2, "12a3");
    text(e2);
    SetWindowTextA(e2, "x9");
    text(e2);
    info(e3);
    text(e3);
    SetFocus(e3);
    type(e3, "Q");
    text(e3);
    positions(e3, 7);
    cl_send(e3, "EM_SETPASSWORDCHAR", EM_SETPASSWORDCHAR, '#', 0);
    info(e3);
    cl_send(e3, "EM_SETPASSWORDCHAR 0", EM_SETPASSWORDCHAR, 0, 0);
    info(e3);
    SetFocus(e4);
    SendMessageA(e4, EM_SETSEL, -1, -1);
    type(e4, "abc");
    text(e4);
    SetWindowTextA(e4, "lower");
    text(e4);
    SetFocus(e5);
    type(e5, "QQ");
    key(e5, VK_DELETE);
    SendMessageA(e5, WM_CHAR, VK_BACK, 1);
    text(e5);
    dlgcode(e5);
    cl_send(e5, "EM_SETREADONLY 0", EM_SETREADONLY, FALSE, 0);
    info(e5);
    dlgcode(e5);
    type(e5, "QQ");
    text(e5);
    cl_send(e5, "EM_SETREADONLY 1", EM_SETREADONLY, TRUE, 0);
    info(e5);
    positions(e6, 6);

    printf("-- multi-line\n");
    SetFocus(m1);
    cl_send(m1, "WM_SETTEXT", WM_SETTEXT, 0, (LPARAM) "The quick brown fox jumps over the lazy dog.\r\nSecond line\r\n\r\nFourth");
    text(m1);
    lines(m1);
    sel(m1);
    scrollinfo(m1, SB_VERT);
    positions(m1, 50);
    charfrompos(m1, 30, 30);
    charfrompos(m1, 300, 30);
    charfrompos(m1, 5, 200);
    printf("linefromchar 20 %lld 45 %lld 46 %lld 60 %lld\n", (long long)SendMessageA(m1, EM_LINEFROMCHAR, 20, 0),
           (long long)SendMessageA(m1, EM_LINEFROMCHAR, 45, 0), (long long)SendMessageA(m1, EM_LINEFROMCHAR, 46, 0),
           (long long)SendMessageA(m1, EM_LINEFROMCHAR, 60, 0));
    SendMessageA(m1, EM_SETSEL, 10, 10);
    key(m1, VK_DOWN);
    sel(m1);
    key(m1, VK_DOWN);
    sel(m1);
    key(m1, VK_DOWN);
    sel(m1);
    key(m1, VK_END);
    sel(m1);
    key(m1, VK_UP);
    sel(m1);
    SendMessageA(m1, WM_CHAR, '\r', 1);
    text(m1);
    sel(m1);
    SendMessageA(m1, WM_CHAR, '\t', 1);
    type(m1, "tab");
    text(m1);
    lines(m1);
    cl_hold(VK_CONTROL, 1);
    key(m1, VK_HOME);
    sel(m1);
    key(m1, VK_END);
    sel(m1);
    cl_hold(VK_CONTROL, 0);
    printf("-- soft breaks\n");
    cl_send(m1, "EM_FMTLINES 1", EM_FMTLINES, TRUE, 0);
    text(m1);
    printf("length %d\n", GetWindowTextLengthA(m1));
    cl_send(m1, "EM_FMTLINES 0", EM_FMTLINES, FALSE, 0);
    text(m1);
    printf("-- scrolling\n");
    SetWindowTextA(m1, "1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9\r\n10\r\n11\r\n12");
    lines(m1);
    scrollinfo(m1, SB_VERT);
    cl_send(m1, "EM_LINESCROLL 0 3", EM_LINESCROLL, 0, 3);
    scrollinfo(m1, SB_VERT);
    printf("first %lld\n", (long long)SendMessageA(m1, EM_GETFIRSTVISIBLELINE, 0, 0));
    cl_send(m1, "EM_SCROLL page down", EM_SCROLL, SB_PAGEDOWN, 0);
    cl_send(m1, "EM_SCROLL line up", EM_SCROLL, SB_LINEUP, 0);
    cl_send(m1, "EM_SCROLL page up", EM_SCROLL, SB_PAGEUP, 0);
    cl_send(m1, "EM_SCROLL top", EM_SCROLL, SB_TOP, 0);
    cl_send(m1, "EM_LINESCROLL 0 100", EM_LINESCROLL, 0, 100);
    printf("first %lld\n", (long long)SendMessageA(m1, EM_GETFIRSTVISIBLELINE, 0, 0));
    scrollinfo(m1, SB_VERT);
    cl_send(m1, "EM_GETTHUMB", EM_GETTHUMB, 0, 0);
    SendMessageA(m1, EM_SETSEL, 0, 0);
    cl_send(m1, "EM_SCROLLCARET", EM_SCROLLCARET, 0, 0);
    printf("first %lld\n", (long long)SendMessageA(m1, EM_GETFIRSTVISIBLELINE, 0, 0));
    cl_send(m1, "WM_VSCROLL line down", WM_VSCROLL, SB_LINEDOWN, 0);
    cl_send(m1, "WM_VSCROLL thumb 5", WM_VSCROLL, MAKEWPARAM(SB_THUMBPOSITION, 5), 0);
    printf("first %lld\n", (long long)SendMessageA(m1, EM_GETFIRSTVISIBLELINE, 0, 0));
    scrollinfo(m1, SB_VERT);
    SendMessageA(m1, EM_SETSEL, 60, 60);
    sel(m1);
    printf("first %lld\n", (long long)SendMessageA(m1, EM_GETFIRSTVISIBLELINE, 0, 0));
    type(m1, "x");
    printf("first %lld\n", (long long)SendMessageA(m1, EM_GETFIRSTVISIBLELINE, 0, 0));
    sel(m1);
    printf("-- the mouse wheel\n");
    {
        static const struct {
            int which, delta, keys;
        } turns[] = {
            {0, -120, 0}, {0, -60, 0}, {0, -60, 0}, {0, 240, 0}, {0, -120, MK_CONTROL}, {0, -120, MK_SHIFT}, {0, -360, 0}, {0, -30, 0},
            {0, -30, 0}, {0, -30, 0}, {0, -30, 0}, {0, -100, 0}, {0, 50, 0}, {0, -60, 0}, {1, -20, 0}, {0, -20, 0}, {1, -120, 0},
            {1, -12000, 0}, {1, -120, 0}, {1, 50, 0}, {1, -50, MK_LBUTTON}, {2, -120, 0},
        };
        char many[600] = "";
        int i;
        HWND to[3] = {m1, m2, e1};
        for (i = 0; i < 40; i++)
            sprintf(many + strlen(many), "%d\r\n", i);
        SetWindowTextA(m1, many);
        SetWindowTextA(m2, many);
        SendMessageA(m1, EM_SCROLL, SB_TOP, 0);
        SendMessageA(m2, EM_SCROLL, SB_TOP, 0);
        for (i = 0; i < (int)(sizeof turns / sizeof turns[0]); i++) {
            char what[64];
            sprintf(what, "WM_MOUSEWHEEL %d keys %d", turns[i].delta, turns[i].keys);
            cl_send(to[turns[i].which], what, WM_MOUSEWHEEL, MAKEWPARAM(turns[i].keys, turns[i].delta), MAKELPARAM(200, 60));
            printf("first %lld / %lld\n", (long long)SendMessageA(m1, EM_GETFIRSTVISIBLELINE, 0, 0),
                   (long long)SendMessageA(m2, EM_GETFIRSTVISIBLELINE, 0, 0));
        }
    }
    printf("-- tab stops\n");
    SetWindowTextA(m1, "a\tb\tc\r\n\tx");
    positions(m1, 8);
    cl_send(m1, "EM_SETTABSTOPS 1", EM_SETTABSTOPS, 1, (LPARAM)(int[]){20});
    positions(m1, 8);
    int stops[] = {10, 30};
    cl_send(m1, "EM_SETTABSTOPS 2", EM_SETTABSTOPS, 2, (LPARAM)stops);
    positions(m1, 8);
    cl_send(m1, "EM_SETTABSTOPS 0", EM_SETTABSTOPS, 0, 0);
    positions(m1, 8);

    printf("-- no word wrap\n");
    SetFocus(m2);
    SetWindowTextA(m2, "A line long enough to need scrolling to the side when the caret goes to its end\r\nshort");
    lines(m2);
    scrollinfo(m2, SB_HORZ);
    scrollinfo(m2, SB_VERT);
    SendMessageA(m2, EM_SETSEL, 70, 70);
    sel(m2);
    cl_send(m2, "EM_SCROLLCARET", EM_SCROLLCARET, 0, 0);
    scrollinfo(m2, SB_HORZ);
    positions(m2, 3);
    cl_send(m2, "EM_LINESCROLL -3 0", EM_LINESCROLL, (WPARAM)-3, 0);
    scrollinfo(m2, SB_HORZ);
    positions(m2, 3);
    cl_send(m2, "WM_HSCROLL page left", WM_HSCROLL, SB_PAGELEFT, 0);
    scrollinfo(m2, SB_HORZ);
    cl_send(m2, "WM_HSCROLL left", WM_HSCROLL, SB_LEFT, 0);
    scrollinfo(m2, SB_HORZ);

    printf("-- EM_REPLACESEL past the limit\n");
    {
        static const char *names[] = {"rs0", "rs1", "rs2", "rs3", "rs4", "rs5", "rs6", "rm0", "rm1", "rm2", "rm3", "rm4", "rm5", "rm6"};
        int sub = cl_sub_on;
        cl_sub_on = 0;
        for (int ml = 0; ml < 2; ml++) {
            for (int k = 0; k < 7; k++) {
                HWND r = cl_make("EDIT", "", WS_CHILD | WS_VISIBLE | (ml ? ES_MULTILINE : ES_AUTOHSCROLL), 10, 220, 300, ml ? 60 : 24, 320 + ml * 7 + k,
                                 names[ml * 7 + k]);
                SendMessageA(r, WM_SETFONT, (WPARAM)mono, FALSE);
                SendMessageA(r, EM_LIMITTEXT, 10, 0);
                SendMessageA(r, WM_SETTEXT, 0, (LPARAM)(k < 2 || k == 5 ? "abcdef" : k == 6 ? "abcdefghijkl" : "0123456789"));
                if (k == 3 || k == 4) {
                    SendMessageA(r, EM_SETSEL, 0, 1);
                    cl_send(r, "EM_REPLACESEL TRUE \"Q\" (fits)", EM_REPLACESEL, TRUE, (LPARAM) "Q");
                }
                SendMessageA(r, EM_SETMODIFY, FALSE, 0);
                if (k == 6) {
                    /* The text is past the limit already: nothing fits. */
                    SendMessageA(r, EM_SETSEL, 0, 2);
                    cl_send(r, "EM_REPLACESEL TRUE \"LONGER\" at 0-2, past the limit", EM_REPLACESEL, TRUE, (LPARAM) "LONGER");
                } else if (k == 5) {
                    SendMessageA(r, EM_SETSEL, 2, 4);
                    cl_send(r, "EM_REPLACESEL TRUE \"XY\" at 2-4 (fits)", EM_REPLACESEL, TRUE, (LPARAM) "XY");
                } else if (k < 2) {
                    SendMessageA(r, EM_SETSEL, 2, 4);
                    cl_send(r, k ? "EM_REPLACESEL FALSE \"WXYZ1234\" at 2-4" : "EM_REPLACESEL TRUE \"WXYZ1234\" at 2-4", EM_REPLACESEL, k == 0,
                            (LPARAM) "WXYZ1234");
                } else {
                    SendMessageA(r, EM_SETSEL, 5, 5);
                    cl_send(r, k != 3 ? "EM_REPLACESEL TRUE \"xyz\" at 5, full" : "EM_REPLACESEL FALSE \"xyz\" at 5, full", EM_REPLACESEL, k != 3,
                            (LPARAM) "xyz");
                }
                text(r);
                sel_only(r);
                cl_send(r, "EM_GETMODIFY", EM_GETMODIFY, 0, 0);
                cl_send(r, "EM_CANUNDO", EM_CANUNDO, 0, 0);
                cl_send(r, "EM_UNDO", EM_UNDO, 0, 0);
                text(r);
                sel_only(r);
                DestroyWindow(r);
            }
        }
        cl_sub_on = sub;
    }

    printf("-- focus\n");
    SetFocus(e1);
    SetFocus(NULL);
    cl_sub_on = 0;
    DestroyWindow(cl_parent);
    printf("done\n");
    return 0;
}
