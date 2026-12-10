/* The system classes (what GetClassInfoEx says of each) and BUTTON: the
   styles, what each answers to WM_GETDLGCODE, the BM_* messages and
   their return values, clicks and keys as messages sent to the buttons
   (capture, focus, the state while pressed), the notifications the
   parent gets in order (BN_CLICKED, with BS_NOTIFY the focus and double
   click ones), check boxes and radio buttons of every kind (auto radio
   buttons uncheck the others of their group), owner-drawn buttons
   (WM_DRAWITEM), group boxes, and the WM_CTLCOLORBTN a visible button
   sends while it paints. Input is made by sending the messages, so no
   real input is needed and the host's desktop does not matter. */
// libs: user32 gdi32
#include "helpers/ctllog.h"

static void class_info(const char *name)
{
    WNDCLASSEXA c = {sizeof c};
    SetLastError(0);
    ATOM a = (ATOM)GetClassInfoExA(NULL, name, &c);
    DWORD e = GetLastError();
    if (!a) {
        printf("class %s: none (error %lu)\n", name, e);
        return;
    }
    const char *cursor = c.hCursor == LoadCursor(NULL, IDC_ARROW) ? "arrow" : c.hCursor == LoadCursor(NULL, IDC_IBEAM) ? "ibeam" : c.hCursor ? "other" : "null";
    printf("class %s: style %x cls %d wnd %d instance %s cursor %s icon %s background %lld menu %s\n", name, c.style, c.cbClsExtra, c.cbWndExtra,
           c.hInstance == GetModuleHandleA("user32.dll") ? "user32" : c.hInstance ? "other" : "null", cursor, c.hIcon ? "some" : "null",
           (long long)(INT_PTR)c.hbrBackground, c.lpszMenuName ? "some" : "null");
    WNDCLASSEXA d = {sizeof d};
    printf("  with the exe's instance: %s\n", GetClassInfoExA(GetModuleHandleA(NULL), name, &d) ? "found" : "not found");
}

static HWND make_button(const char *text, DWORD style, int y, UINT id, const char *name)
{
    return cl_make("BUTTON", text, WS_CHILD | WS_VISIBLE | style, 10, y, 100, 24, id, name);
}

static void dlgcode(HWND h)
{
    MSG m = {h, WM_KEYDOWN, VK_TAB, 0};
    printf("%s WM_GETDLGCODE = %llx, with a tab %llx, style %08lx\n", wl(h), (unsigned long long)SendMessageA(h, WM_GETDLGCODE, 0, 0),
           (unsigned long long)SendMessageA(h, WM_GETDLGCODE, VK_TAB, (LPARAM)&m), (unsigned long)GetWindowLongA(h, GWL_STYLE));
}

static void states(HWND h)
{
    printf("%s check %lld state %llx\n", wl(h), (long long)SendMessageA(h, BM_GETCHECK, 0, 0), (unsigned long long)SendMessageA(h, BM_GETSTATE, 0, 0));
}

int main(void)
{
    const char *classes[] = {"Button", "Static", "Edit", "ListBox", "ComboBox", "ComboLBox", "ScrollBar", "NoSuchClass"};
    for (int i = 0; i < (int)(sizeof classes / sizeof classes[0]); i++)
        class_info(classes[i]);

    /* A program may have a class of the same name as a system class. */
    WNDCLASSA own = {0};
    own.lpfnWndProc = DefWindowProcA;
    own.lpszClassName = "Button";
    own.hInstance = GetModuleHandleA(NULL);
    SetLastError(0);
    ATOM a = RegisterClassA(&own);
    DWORD e = GetLastError();
    printf("own Button class: %s (error %lu)\n", a ? "registered" : "refused", e);
    if (a)
        printf("unregistered: %d\n", UnregisterClassA("Button", GetModuleHandleA(NULL)));

    cl_setup();
    printf("-- creating buttons\n");
    HWND push = make_button("&Push", BS_PUSHBUTTON, 10, 101, "push");
    HWND def = make_button("Default", BS_DEFPUSHBUTTON, 40, 102, "def");
    HWND check = make_button("Check", BS_CHECKBOX, 70, 103, "check");
    HWND acheck = make_button("Auto check", BS_AUTOCHECKBOX | BS_NOTIFY, 100, 104, "acheck");
    HWND three = make_button("Three", BS_3STATE, 130, 105, "three");
    HWND athree = make_button("Auto three", BS_AUTO3STATE, 160, 106, "athree");
    HWND radio = make_button("Radio", BS_RADIOBUTTON, 190, 107, "radio");
    HWND r1 = make_button("R1", BS_AUTORADIOBUTTON | WS_GROUP, 220, 108, "r1");
    HWND r2 = make_button("R2", BS_AUTORADIOBUTTON, 250, 109, "r2");
    HWND r3 = make_button("R3", BS_AUTORADIOBUTTON, 280, 110, "r3");
    HWND r4 = make_button("R4", BS_AUTORADIOBUTTON | WS_GROUP, 310, 111, "r4");
    HWND group = make_button("Group", BS_GROUPBOX, 340, 112, "group");
    HWND owner = make_button("Owner", BS_OWNERDRAW, 370, 113, "owner");
    HWND npush = make_button("Notify", BS_PUSHBUTTON | BS_NOTIFY, 400, 114, "npush");
    HWND user = make_button("User", BS_USERBUTTON, 430, 115, "user");
    HWND like = make_button("Like", BS_AUTOCHECKBOX | BS_PUSHLIKE, 460, 116, "like");
    HWND split = make_button("Split", 0xC /* BS_SPLITBUTTON */, 490, 117, "split");
    HWND all[] = {push, def, check, acheck, three, athree, radio, r1, r2, r3, r4, group, owner, npush, user, like, split};
    int n = (int)(sizeof all / sizeof all[0]);

    printf("-- dialog codes and first states\n");
    for (int i = 0; i < n; i++) {
        dlgcode(all[i]);
        states(all[i]);
    }
    printf("-- fonts\n");
    printf("push WM_GETFONT = %s\n", SendMessageA(push, WM_GETFONT, 0, 0) ? "some" : "null");
    HFONT f = (HFONT)GetStockObject(DEFAULT_GUI_FONT);
    SendMessageA(push, WM_SETFONT, (WPARAM)f, 0);
    printf("push WM_GETFONT after WM_SETFONT = %s\n", SendMessageA(push, WM_GETFONT, 0, 0) == (LRESULT)f ? "it" : "other");

    printf("-- BM_SETCHECK\n");
    for (int i = 0; i < n; i++) {
        HWND h = all[i];
        LRESULT r1_ = SendMessageA(h, BM_SETCHECK, BST_CHECKED, 0);
        LRESULT g1 = SendMessageA(h, BM_GETCHECK, 0, 0);
        LRESULT r2_ = SendMessageA(h, BM_SETCHECK, BST_INDETERMINATE, 0);
        LRESULT g2 = SendMessageA(h, BM_GETCHECK, 0, 0);
        LRESULT r3_ = SendMessageA(h, BM_SETCHECK, 7, 0);
        LRESULT g3 = SendMessageA(h, BM_GETCHECK, 0, 0);
        LRESULT r4_ = SendMessageA(h, BM_SETCHECK, BST_UNCHECKED, 0);
        LRESULT g4 = SendMessageA(h, BM_GETCHECK, 0, 0);
        printf("%s set 1 -> %lld get %lld, set 2 -> %lld get %lld, set 7 -> %lld get %lld, set 0 -> %lld get %lld, state %llx\n", wl(h),
               (long long)r1_, (long long)g1, (long long)r2_, (long long)g2, (long long)r3_, (long long)g3, (long long)r4_, (long long)g4,
               (unsigned long long)SendMessageA(h, BM_GETSTATE, 0, 0));
    }
    printf("-- BM_SETSTATE\n");
    for (int i = 0; i < n; i++) {
        HWND h = all[i];
        LRESULT s1 = SendMessageA(h, BM_SETSTATE, TRUE, 0);
        LRESULT g1 = SendMessageA(h, BM_GETSTATE, 0, 0);
        LRESULT s2 = SendMessageA(h, BM_SETSTATE, FALSE, 0);
        LRESULT g2 = SendMessageA(h, BM_GETSTATE, 0, 0);
        printf("%s set TRUE -> %lld state %llx, set FALSE -> %lld state %llx\n", wl(h), (long long)s1, (unsigned long long)g1, (long long)s2,
               (unsigned long long)g2);
    }

    printf("-- BM_SETSTYLE\n");
    for (int i = 0; i < 2; i++)
        cl_subclass(all[i]);
    cl_sub_on = 1;
    cl_send(push, "BM_SETSTYLE def", BM_SETSTYLE, BS_DEFPUSHBUTTON, TRUE);
    dlgcode(push);
    cl_send(push, "BM_SETSTYLE push", BM_SETSTYLE, BS_PUSHBUTTON, TRUE);
    cl_send(def, "BM_SETSTYLE checkbox", BM_SETSTYLE, BS_CHECKBOX | 0x10000, FALSE);
    dlgcode(def);
    cl_send(def, "BM_SETSTYLE def", BM_SETSTYLE, BS_DEFPUSHBUTTON, FALSE);
    cl_sub_on = 0;

    printf("-- clicks\n");
    for (int i = 2; i < n; i++)
        cl_subclass(all[i]);
    cl_sub_on = 1;
    for (int i = 0; i < n; i++) {
        HWND h = all[i];
        printf("click %s\n", wl(h));
        SendMessageA(h, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(5, 5));
        printf("  down: capture %s focus %s state %llx\n", wl(GetCapture()), wl(GetFocus()), (unsigned long long)SendMessageA(h, BM_GETSTATE, 0, 0));
        SendMessageA(h, WM_LBUTTONUP, 0, cl_pt(5, 5));
        printf("  up: capture %s focus %s state %llx check %lld\n", wl(GetCapture()), wl(GetFocus()), (unsigned long long)SendMessageA(h, BM_GETSTATE, 0, 0),
               (long long)SendMessageA(h, BM_GETCHECK, 0, 0));
    }
    printf("-- a second click on the auto check box and the auto 3-state\n");
    cl_click(acheck, 5, 5);
    states(acheck);
    cl_click(athree, 5, 5);
    states(athree);
    cl_click(athree, 5, 5);
    states(athree);
    cl_click(athree, 5, 5);
    states(athree);
    printf("-- auto radio buttons\n");
    cl_click(r2, 5, 5);
    for (int i = 7; i < 11; i++)
        states(all[i]);
    cl_click(r3, 5, 5);
    for (int i = 7; i < 11; i++)
        states(all[i]);
    cl_click(r4, 5, 5);
    for (int i = 7; i < 11; i++)
        states(all[i]);

    printf("-- release outside, moves while pressed\n");
    SendMessageA(push, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(5, 5));
    states(push);
    SendMessageA(push, WM_MOUSEMOVE, MK_LBUTTON, cl_pt(200, 5));
    states(push);
    SendMessageA(push, WM_MOUSEMOVE, MK_LBUTTON, cl_pt(6, 6));
    states(push);
    SendMessageA(push, WM_MOUSEMOVE, MK_LBUTTON, cl_pt(-3, 6));
    states(push);
    SendMessageA(push, WM_LBUTTONUP, 0, cl_pt(-3, 6));
    states(push);
    printf("  capture %s\n", wl(GetCapture()));
    printf("-- capture taken away while pressed\n");
    SendMessageA(npush, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(5, 5));
    ReleaseCapture();
    states(npush);
    SendMessageA(npush, WM_LBUTTONUP, 0, cl_pt(5, 5));
    states(npush);
    printf("-- double clicks\n");
    SendMessageA(npush, WM_LBUTTONDBLCLK, MK_LBUTTON, cl_pt(5, 5));
    SendMessageA(npush, WM_LBUTTONUP, 0, cl_pt(5, 5));
    SendMessageA(push, WM_LBUTTONDBLCLK, MK_LBUTTON, cl_pt(5, 5));
    SendMessageA(push, WM_LBUTTONUP, 0, cl_pt(5, 5));
    SendMessageA(r1, WM_LBUTTONDBLCLK, MK_LBUTTON, cl_pt(5, 5));
    SendMessageA(r1, WM_LBUTTONUP, 0, cl_pt(5, 5));
    SendMessageA(acheck, WM_LBUTTONDBLCLK, MK_LBUTTON, cl_pt(5, 5));
    SendMessageA(acheck, WM_LBUTTONUP, 0, cl_pt(5, 5));
    states(acheck);
    printf("-- right button\n");
    SendMessageA(push, WM_RBUTTONDOWN, MK_RBUTTON, cl_pt(5, 5));
    SendMessageA(push, WM_RBUTTONUP, 0, cl_pt(5, 5));
    states(push);

    printf("-- keys\n");
    SetFocus(push);
    cl_key(push, VK_SPACE, ' ');
    states(push);
    SendMessageA(push, WM_KEYDOWN, VK_SPACE, 0x390001);
    states(push);
    SendMessageA(push, WM_KEYDOWN, VK_SPACE, 0x40390001);
    states(push);
    SendMessageA(push, WM_KILLFOCUS, 0, 0);
    states(push);
    SendMessageA(push, WM_KEYUP, VK_SPACE, 0xC0390001);
    states(push);
    SetFocus(acheck);
    cl_key(acheck, VK_SPACE, ' ');
    states(acheck);
    cl_key(acheck, VK_RETURN, '\r');
    cl_key(acheck, 'A', 'a');
    cl_key(acheck, VK_ADD, '+');
    states(acheck);
    cl_key(acheck, VK_SUBTRACT, '-');
    states(acheck);
    cl_key(acheck, VK_OEM_PLUS, '=');
    states(acheck);
    SetFocus(r2);
    cl_key(r2, VK_SPACE, ' ');
    cl_key(r2, VK_DOWN, 0);
    for (int i = 7; i < 11; i++)
        states(all[i]);

    printf("-- BM_CLICK\n");
    cl_send(push, "BM_CLICK", BM_CLICK, 0, 0);
    cl_send(acheck, "BM_CLICK", BM_CLICK, 0, 0);
    states(acheck);
    cl_send(r1, "BM_CLICK", BM_CLICK, 0, 0);
    for (int i = 7; i < 11; i++)
        states(all[i]);
    printf("capture %s focus %s\n", wl(GetCapture()), wl(GetFocus()));

    printf("-- focus\n");
    SetFocus(npush);
    SetFocus(r3);
    SetFocus(acheck);
    SetFocus(push);
    states(push);
    printf("-- radio buttons getting the focus\n");
    SendMessageA(r1, BM_SETCHECK, 1, 0);
    SendMessageA(r2, BM_SETCHECK, 0, 0);
    SendMessageA(r3, BM_SETCHECK, 0, 0);
    SendMessageA(radio, BM_SETCHECK, 0, 0);
    SetFocus(r1);
    states(r1);
    SetFocus(r2);
    states(r2);
    states(r1);
    SetFocus(radio);
    states(radio);
    SendMessageA(radio, BM_SETCHECK, 1, 0);
    SetFocus(push);
    SetFocus(radio);
    states(radio);
    SetFocus(NULL);

    printf("-- disabled\n");
    EnableWindow(npush, FALSE);
    states(npush);
    cl_click(npush, 5, 5);
    EnableWindow(npush, TRUE);
    cl_sub_on = 0;

    printf("-- text\n");
    cl_text(push);
    SetWindowTextA(push, "New text");
    cl_text(push);
    cl_send(push, "WM_SETTEXT", WM_SETTEXT, 0, (LPARAM) "x");
    cl_text(push);

    printf("-- hit tests\n");
    printf("group WM_NCHITTEST = %lld\n", (long long)SendMessageA(group, WM_NCHITTEST, 0, MAKELPARAM(115, 345)));
    printf("push WM_NCHITTEST = %lld\n", (long long)SendMessageA(push, WM_NCHITTEST, 0, MAKELPARAM(115, 115)));

    printf("-- painting\n");
    cl_print_colors = 1;
    ShowWindow(cl_parent, SW_SHOWNOACTIVATE);
    UpdateWindow(cl_parent);
    printf("(after UpdateWindow)\n");
    cl_sub_on = 1;
    cl_sub_paint = 1;
    SendMessageA(owner, BM_SETSTATE, TRUE, 0);
    SendMessageA(owner, BM_SETSTATE, FALSE, 0);
    SendMessageA(owner, BM_SETCHECK, 1, 0);
    SetFocus(owner);
    SendMessageA(owner, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(5, 5));
    SendMessageA(owner, WM_LBUTTONUP, 0, cl_pt(5, 5));
    EnableWindow(owner, FALSE);
    UpdateWindow(owner);
    EnableWindow(owner, TRUE);
    UpdateWindow(owner);
    printf("(check box)\n");
    SendMessageA(acheck, BM_SETCHECK, 1, 0);
    UpdateWindow(acheck);
    SendMessageA(push, BM_SETSTATE, TRUE, 0);
    UpdateWindow(push);
    SetWindowTextA(group, "G2");
    UpdateWindow(group);
    SetFocus(NULL);
    cl_sub_on = 0;
    cl_sub_paint = 0;
    cl_print_colors = 0;
    printf("-- user brush\n");
    cl_ctlcolor = CreateSolidBrush(RGB(10, 20, 30));
    InvalidateRect(check, NULL, TRUE);
    UpdateWindow(check);
    cl_ctlcolor = 0;
    DestroyWindow(cl_parent);
    printf("done\n");
    return 0;
}
