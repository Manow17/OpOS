/* Window longs, text and properties: GetWindowLong(Ptr)/SetWindowLong(Ptr)
   and their errors, extra window bytes, style changes and their
   WM_STYLECHANGING/WM_STYLECHANGED, subclassing with GWLP_WNDPROC and
   CallWindowProc, the handles a window procedure of the other character
   set is shown as, ANSI/Unicode conversion of text messages, window text
   (also through another thread), and SetProp/GetProp/RemoveProp/EnumProps. */
// libs: user32
#include "helpers/wndlog.h"

static WNDPROC old_proc;
static LRESULT CALLBACK sub_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_USER + 1) {
        QPRINTF("  sub_proc WM_USER+1 %lld\n", (long long)wp);
        return CallWindowProcA(old_proc, h, m, wp + 100, lp) + 1;
    }
    return CallWindowProcA(old_proc, h, m, wp, lp);
}

/* Procedures that print what text and characters they see. */
static LRESULT CALLBACK seen_a(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_SETTEXT)
        QPRINTF("  seen_a WM_SETTEXT \"%s\"\n", (const char *)lp);
    if (m == WM_CHAR)
        QPRINTF("  seen_a WM_CHAR %02llx\n", (unsigned long long)wp);
    if (m == WM_GETTEXT) {
        LRESULT r = DefWindowProcA(h, m, wp, lp);
        QPRINTF("  seen_a WM_GETTEXT cap %lld -> %lld \"%s\"\n", (long long)wp, (long long)r, (const char *)lp);
        return r;
    }
    return DefWindowProcA(h, m, wp, lp);
}

static LRESULT CALLBACK seen_w(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_SETTEXT)
        QPRINTF("  seen_w WM_SETTEXT \"%ls\" (first unit %04x)\n", (const WCHAR *)lp, ((const WCHAR *)lp)[0]);
    if (m == WM_CHAR)
        QPRINTF("  seen_w WM_CHAR %04llx\n", (unsigned long long)wp);
    if (m == WM_GETTEXT) {
        LRESULT r = DefWindowProcW(h, m, wp, lp);
        QPRINTF("  seen_w WM_GETTEXT cap %lld -> %lld\n", (long long)wp, (long long)r);
        return r;
    }
    if (m == WM_GETTEXTLENGTH) {
        LRESULT r = DefWindowProcW(h, m, wp, lp);
        QPRINTF("  seen_w WM_GETTEXTLENGTH -> %lld\n", (long long)r);
        return r;
    }
    return DefWindowProcW(h, m, wp, lp);
}

static const char *pk(LONG_PTR p)
{
    if (p == (LONG_PTR)seen_a)
        return "seen_a";
    if (p == (LONG_PTR)seen_w)
        return "seen_w";
    if (p == (LONG_PTR)wl_proc_a)
        return "wl_proc_a";
    if (p == (LONG_PTR)sub_proc)
        return "sub_proc";
    if (((ULONG_PTR)p >> 16) == 0xFFFF)
        return "a handle";
    return p ? "other" : "null";
}

static BOOL CALLBACK props_cb(HWND h, LPSTR name, HANDLE data, ULONG_PTR lp)
{
    (void)h;
    (void)lp;
    if ((ULONG_PTR)name < 0x10000)
        QPRINTF(" #%llu=%lld", (unsigned long long)(ULONG_PTR)name, (long long)(LONG_PTR)data);
    else
        QPRINTF(" %s=%lld", name, (long long)(LONG_PTR)data);
    return TRUE;
}

static BOOL CALLBACK props_stop(HWND h, LPSTR name, HANDLE data, ULONG_PTR lp)
{
    (void)h;
    (void)name;
    (void)lp;
    return (LONG_PTR)data != 2;
}

static HWND text_target;
static HANDLE text_ready, text_done;
static DWORD WINAPI text_owner(void *a)
{
    (void)a;
    text_target = CreateWindowExW(0, L"SeenW", L"owned elsewhere", WS_POPUP, 0, 0, 1, 1, NULL, NULL, NULL, NULL);
    SetEvent(text_ready);
    MSG m;
    for (;;) {
        DWORD w = MsgWaitForMultipleObjects(1, &text_done, FALSE, INFINITE, QS_ALLINPUT);
        if (w == WAIT_OBJECT_0)
            break;
        while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE))
            DispatchMessageW(&m);
    }
    DestroyWindow(text_target);
    return 0;
}

/* Changing a child's style leaves ERROR_INVALID_HANDLE on Windows (from
   what it does for the frame); only the value is printed. */
#define VAL(what, expr) printf("%s: %lld\n", what, (long long)(expr))

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    wl_register();
    WNDCLASSA ca = {0};
    ca.lpfnWndProc = seen_a;
    ca.lpszClassName = "SeenA";
    ca.cbWndExtra = 16;
    RegisterClassA(&ca);
    WNDCLASSW cw = {0};
    cw.lpfnWndProc = seen_w;
    cw.lpszClassName = L"SeenW";
    RegisterClassW(&cw);

    printf("-- longs\n");
    wl_on = 0;
    HWND p = wl_make("p", 0, WS_POPUP, 0, 0, 100, 100, NULL, 0);
    HWND c = wl_make("c", 0, WS_CHILD, 0, 0, 10, 10, p, 5);
    wl_on = 1;
    HWND x = CreateWindowExA(0, "SeenA", "x", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    wl_add(x, "x");
    SetLastError(0);
    CHECK("SetWindowLongPtrA extra 0", SetWindowLongPtrA(x, 0, 0x0102030405060708LL));
    SetLastError(0);
    CHECK("GetWindowLongPtrA extra 0 ok", GetWindowLongPtrA(x, 0) == 0x0102030405060708LL);
    SetLastError(0);
    CHECK("GetWindowLongA extra 0", GetWindowLongA(x, 0));
    SetLastError(0);
    CHECK("GetWindowLongA extra 12", GetWindowLongA(x, 12));
    SetLastError(0);
    CHECK("GetWindowLongA extra 13", GetWindowLongA(x, 13));
    SetLastError(0);
    CHECK("GetWindowLongPtrA extra 8", GetWindowLongPtrA(x, 8));
    SetLastError(0);
    CHECK("GetWindowLongPtrA extra 9", GetWindowLongPtrA(x, 9));
    SetLastError(0);
    CHECK("GetWindowWord extra 14", GetWindowWord(x, 14));
    SetLastError(0);
    CHECK("GetWindowWord extra 15", GetWindowWord(x, 15));
    SetLastError(0);
    CHECK("GetWindowWord GWL_STYLE", GetWindowWord(x, GWL_STYLE));
    SetLastError(0);
    CHECK("GetWindowLongA GWLP_WNDPROC", GetWindowLongA(x, GWLP_WNDPROC));
    SetLastError(0);
    CHECK("GetWindowLongA GWLP_HINSTANCE", GetWindowLongA(x, GWLP_HINSTANCE));
    SetLastError(0);
    CHECK("GetWindowLongPtrA -100", GetWindowLongPtrA(x, -100));
    SetLastError(0);
    CHECK("GetWindowLongPtrA bad window", GetWindowLongPtrA((HWND)(ULONG_PTR)0x1234567, GWL_STYLE));
    SetLastError(0);
    CHECK("SetWindowLongPtrA GWLP_USERDATA", SetWindowLongPtrA(x, GWLP_USERDATA, -5));
    SetLastError(0);
    CHECK("GetWindowLongPtrA GWLP_USERDATA", GetWindowLongPtrA(x, GWLP_USERDATA));
    SetLastError(0);
    CHECK("GetWindowLongA GWLP_USERDATA", GetWindowLongA(x, GWLP_USERDATA));
    SetLastError(0);
    CHECK("SetWindowLongPtrA GWLP_ID popup", SetWindowLongPtrA(x, GWLP_ID, 44));
    SetLastError(0);
    CHECK("GetWindowLongPtrA GWLP_ID popup", GetWindowLongPtrA(x, GWLP_ID));
    SetLastError(0);
    CHECK("SetWindowLongPtrA GWLP_ID child", SetWindowLongPtrA(c, GWLP_ID, 45));
    SetLastError(0);
    CHECK("GetWindowLongPtrA GWLP_ID child", GetWindowLongPtrA(c, GWLP_ID));
    printf("style of a popup via Ptr: %llx\n", (unsigned long long)GetWindowLongPtrA(x, GWL_STYLE));

    printf("-- styles\n");
    SetLastError(0);
    VAL("SetWindowLongA GWL_STYLE +WS_BORDER", SetWindowLongA(c, GWL_STYLE, GetWindowLongA(c, GWL_STYLE) | WS_BORDER));
    printf("  now %08lx\n", (unsigned long)GetWindowLongA(c, GWL_STYLE));
    VAL("SetWindowLongA GWL_STYLE same", SetWindowLongA(c, GWL_STYLE, GetWindowLongA(c, GWL_STYLE)));
    VAL("SetWindowLongA GWL_STYLE +WS_THICKFRAME", SetWindowLongA(c, GWL_STYLE, GetWindowLongA(c, GWL_STYLE) | WS_THICKFRAME));
    printf("  ex now %08lx\n", (unsigned long)GetWindowLongA(c, GWL_EXSTYLE));
    VAL("SetWindowLongA GWL_EXSTYLE toolwindow", SetWindowLongA(c, GWL_EXSTYLE, WS_EX_TOOLWINDOW));
    printf("  ex now %08lx\n", (unsigned long)GetWindowLongA(c, GWL_EXSTYLE));
    VAL("SetWindowLongA popup's style to 0", SetWindowLongA(p, GWL_STYLE, 0));
    printf("  now %08lx\n", (unsigned long)GetWindowLongA(p, GWL_STYLE));
    SetWindowLongA(p, GWL_STYLE, WS_POPUP);

    printf("-- subclassing\n");
    printf("  proc (A) %s, (W) %s\n", pk(GetWindowLongPtrA(p, GWLP_WNDPROC)), pk(GetWindowLongPtrW(p, GWLP_WNDPROC)));
    old_proc = (WNDPROC)SetWindowLongPtrA(p, GWLP_WNDPROC, (LONG_PTR)sub_proc);
    printf("  old %s, now %s\n", pk((LONG_PTR)old_proc), pk(GetWindowLongPtrA(p, GWLP_WNDPROC)));
    CHECK("SendMessageA WM_USER+1", SendMessageA(p, WM_USER + 1, 7, 0));
    SetWindowLongPtrA(p, GWLP_WNDPROC, (LONG_PTR)old_proc);
    printf("  restored %s\n", pk(GetWindowLongPtrA(p, GWLP_WNDPROC)));
    printf("  IsWindowUnicode %d\n", IsWindowUnicode(p));
    LONG_PTR wp_handle = GetWindowLongPtrW(p, GWLP_WNDPROC);
    printf("  CallWindowProcW through the handle:\n");
    CallWindowProcW((WNDPROC)wp_handle, p, WM_USER + 2, 1, 2);
    LONG_PTR prev = SetWindowLongPtrW(p, GWLP_WNDPROC, (LONG_PTR)seen_w);
    printf("  set a Unicode proc: old (as W) %s, IsWindowUnicode %d, as A %s\n", pk(prev), IsWindowUnicode(p), pk(GetWindowLongPtrA(p, GWLP_WNDPROC)));
    SetWindowLongPtrW(p, GWLP_WNDPROC, prev);
    printf("  back: %s, IsWindowUnicode %d\n", pk(GetWindowLongPtrA(p, GWLP_WNDPROC)), IsWindowUnicode(p));

    printf("-- text conversion\n");
    HWND w = CreateWindowExW(0, L"SeenW", L"caf\x00e9", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    wl_add(w, "w");
    char buf[32];
    WCHAR wbuf[32];
    SetWindowTextA(w, "na\xefve");
    memset(buf, 'x', sizeof buf);
    CHECK("GetWindowTextA", GetWindowTextA(w, buf, 32));
    printf("  [%s]\n", buf);
    CHECK("GetWindowTextLengthA", GetWindowTextLengthA(w));
    CHECK("GetWindowTextLengthW", GetWindowTextLengthW(w));
    SetWindowTextW(x, L"\x00e0 la \x20ac");
    CHECK("GetWindowTextW", GetWindowTextW(x, wbuf, 32));
    printf("  first units %04x %04x\n", wbuf[0], wbuf[5]);
    memset(buf, 'x', sizeof buf);
    CHECK("GetWindowTextA cap 3", GetWindowTextA(x, buf, 3));
    printf("  [%s]\n", buf);
    CHECK("GetWindowTextA cap 0", GetWindowTextA(x, buf, 0));
    CHECK("InternalGetWindowText", InternalGetWindowText(x, wbuf, 32));
    SendMessageW(x, WM_CHAR, 0x00e9, 0);
    SendMessageA(w, WM_CHAR, 0xe9, 0);
    SendMessageA(x, WM_CHAR, 0xe9, 0);
    SetLastError(0);
    CHECK("SetWindowTextA bad window", SetWindowTextA((HWND)(ULONG_PTR)0x1234567, "x"));
    SetLastError(0);
    CHECK("GetWindowTextA bad window", GetWindowTextA((HWND)(ULONG_PTR)0x1234567, buf, 32));
    SetWindowTextA(x, NULL);
    CHECK("text after NULL", GetWindowTextLengthA(x));

    printf("-- text of another thread's window\n");
    text_ready = CreateEventA(NULL, FALSE, FALSE, NULL);
    text_done = CreateEventA(NULL, FALSE, FALSE, NULL);
    HANDLE th = CreateThread(NULL, 0, text_owner, NULL, 0, NULL);
    WaitForSingleObject(text_ready, INFINITE);
    wl_add(text_target, "t");
    CHECK("GetWindowTextW", GetWindowTextW(text_target, wbuf, 32));
    printf("  [%ls]\n", wbuf);
    CHECK("SetWindowTextW", SetWindowTextW(text_target, L"changed"));
    CHECK("GetWindowTextLengthW", GetWindowTextLengthW(text_target));
    SetEvent(text_done);
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);

    printf("-- properties\n");
    SetLastError(0);
    CHECK("SetPropA one", SetPropA(p, "one", (HANDLE)1));
    CHECK("SetPropA two", SetPropA(p, "two", (HANDLE)2));
    CHECK("SetPropA three", SetPropA(p, "Three", (HANDLE)3));
    CHECK("SetPropA atom 77", SetPropA(p, (LPCSTR)77, (HANDLE)77));
    CHECK("SetPropA ONE (replace)", SetPropA(p, "ONE", (HANDLE)11));
    printf("  list:");
    CHECK(" =", EnumPropsExA(p, props_cb, 0));
    CHECK("GetPropA one", (LONG_PTR)GetPropA(p, "one"));
    CHECK("GetPropA three", (LONG_PTR)GetPropA(p, "three"));
    CHECK("GetPropA missing", (LONG_PTR)GetPropA(p, "missing"));
    CHECK("GetPropA atom 77", (LONG_PTR)GetPropA(p, (LPCSTR)77));
    CHECK("GetPropW two", (LONG_PTR)GetPropW(p, L"two"));
    CHECK("RemovePropA one", (LONG_PTR)RemovePropA(p, "one"));
    printf("  list:");
    CHECK(" =", EnumPropsExA(p, props_cb, 0));
    CHECK("RemovePropA one again", (LONG_PTR)RemovePropA(p, "one"));
    CHECK("EnumPropsExA stopping at 2", EnumPropsExA(p, props_stop, 0));
    SetLastError(0);
    CHECK("SetPropA NULL name", SetPropA(p, NULL, (HANDLE)5));
    SetLastError(0);
    CHECK("SetPropA bad window", SetPropA((HWND)(ULONG_PTR)0x1234567, "x", (HANDLE)5));
    SetLastError(0);
    CHECK("GetPropA bad window", (LONG_PTR)GetPropA((HWND)(ULONG_PTR)0x1234567, "x"));
    CHECK("EnumPropsExA none", EnumPropsExA(c, props_cb, 0));

    wl_on = 0;
    DestroyWindow(p);
    DestroyWindow(x);
    DestroyWindow(w);
    printf("done\n");
    return 0;
}
