/* CreateWindowEx and DestroyWindow: the messages a window gets as it is
   made and destroyed and their order (popups, overlapped, children,
   message-only windows, owned windows), the styles Windows adds, default
   and clamped sizes, the errors, failing WM_NCCREATE and WM_CREATE,
   destroying a tree and from another thread. Windows stay hidden (showing
   a top-level window activates and paints it, which is not covered). */
// libs: user32
#include "helpers/wndlog.h"

static void err(const char *what, long long v)
{
    DWORD e = GetLastError();
    printf("%s: %lld (error %lu)\n", what, v, e);
}

static void styles(HWND h)
{
    printf("  %s style %08lx ex %08lx\n", wl(h), (unsigned long)GetWindowLongA(h, GWL_STYLE), (unsigned long)GetWindowLongA(h, GWL_EXSTYLE));
}

static HWND other_target;
static DWORD WINAPI destroy_other(void *a)
{
    (void)a;
    SetLastError(0);
    BOOL r = DestroyWindow(other_target);
    err("DestroyWindow from another thread", r);
    return 0;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    wl_register();

    printf("-- popup\n");
    HWND p = wl_make("p", 0, WS_POPUP, 10, 20, 300, 200, NULL, 0);
    styles(p);
    wl_rect(p);

    printf("-- overlapped\n");
    HWND o = wl_make("o", 0, WS_OVERLAPPED, 30, 40, 300, 200, NULL, 0);
    styles(o);
    wl_rect(o);

    printf("-- overlapped window, default position and size\n");
    wl_on = 0;
    HWND od = CreateWindowExA(0, "LogA", "od", WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, NULL, NULL, NULL, "od");
    wl_on = 1;
    RECT r;
    GetWindowRect(od, &r);
    printf("  has a size: %d\n", r.right > r.left && r.bottom > r.top);
    styles(od);

    printf("-- sizing frame, too small\n");
    HWND t = wl_make("t", 0, WS_POPUP | WS_THICKFRAME, 0, 0, 300, 1, NULL, 0);
    styles(t);
    printf("-- sizing frame, too big\n");
    wl_on = 0;
    HWND t2 = wl_make("t2", 0, WS_POPUP | WS_THICKFRAME, 0, 0, 100000, 1, NULL, 0);
    wl_on = 1;
    GetWindowRect(t2, &r);
    printf("  size screen%+ld %ld\n", r.right - r.left - GetSystemMetrics(SM_CXSCREEN), r.bottom - r.top);
    DestroyWindow(t2);

    printf("-- popup, too big and negative\n");
    wl_on = 0;
    HWND big = wl_make("big", 0, WS_POPUP, 0, 0, 100000, 70000, NULL, 0);
    HWND neg = wl_make("neg", 0, WS_POPUP, 5, 5, -10, -20, NULL, 0);
    wl_on = 1;
    wl_rect(big);
    wl_rect(neg);

    printf("-- children\n");
    HWND c1 = wl_make("c1", 0, WS_CHILD, 1, 2, 30, 40, p, 7);
    styles(c1);
    wl_rect(c1);
    HWND c2 = wl_make("c2", WS_EX_NOPARENTNOTIFY, WS_CHILD | WS_THICKFRAME, 5, 6, 50, 60, p, 8);
    styles(c2);
    wl_rect(c2);
    HWND g = wl_make("g", 0, WS_CHILD | WS_BORDER, 3, 3, 10, 10, c1, 9);
    wl_rect(g);
    HWND g2 = wl_make("g2", 0, WS_CHILD, 1, 1, 5, 5, c2, 10);
    (void)g2;
    printf("-- child, default position\n");
    HWND cd = wl_make("cd", 0, WS_CHILD, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, p, 11);
    wl_rect(cd);
    printf("-- visible child of a hidden window\n");
    HWND cv = wl_make("cv", 0, WS_CHILD | WS_VISIBLE, 0, 0, 5, 5, p, 12);
    printf("  visible: style %d IsWindowVisible %d\n", (GetWindowLongA(cv, GWL_STYLE) & WS_VISIBLE) != 0, IsWindowVisible(cv));

    printf("-- popup with a child as parent\n");
    HWND pc = wl_make("pc", 0, WS_POPUP | WS_CHILD | WS_DLGFRAME, 0, 0, 20, 20, c1, 0);
    styles(pc);
    printf("  GetParent %s owner %s GA_PARENT %s\n", wl(GetParent(pc)), wl(GetWindow(pc, GW_OWNER)), wl(GetAncestor(pc, GA_PARENT)));

    printf("-- Unicode class\n");
    HWND u = CreateWindowExW(WS_EX_TOOLWINDOW, L"LogW", L"Unicode name", WS_POPUP | WS_CAPTION, 1, 1, 200, 100, NULL, NULL, NULL, "u");
    wl_add(u, "u");
    styles(u);
    wl_rect(u);

    printf("-- message-only\n");
    HWND m = wl_make("m", 0, WS_POPUP, 5, 6, 7, 8, HWND_MESSAGE, 0);
    printf("  GetParent %s GA_PARENT is message root: %d\n", wl(GetParent(m)), GetAncestor(m, GA_PARENT) != NULL && GetAncestor(m, GA_PARENT) != GetDesktopWindow());
    wl_rect(m);
    HWND m0 = wl_make("m0", 0, 0, 5, 6, 7, 8, HWND_MESSAGE, 0);
    styles(m0);

    printf("-- errors\n");
    SetLastError(0);
    err("child without a parent", (LONG_PTR)wl_make("x", 0, WS_CHILD, 0, 0, 1, 1, NULL, 0));
    SetLastError(0);
    err("missing class", (LONG_PTR)CreateWindowExA(0, "NoSuchClass", "x", WS_POPUP, 0, 0, 1, 1, NULL, NULL, NULL, NULL));
    SetLastError(0);
    err("bad parent", (LONG_PTR)wl_make("x", 0, WS_CHILD, 0, 0, 1, 1, (HWND)(ULONG_PTR)0x1234567, 0));
    SetLastError(0);
    err("other module's instance", (LONG_PTR)CreateWindowExA(0, "LogA", "x", WS_POPUP, 0, 0, 1, 1, NULL, NULL, GetModuleHandleA("user32.dll"), NULL));
    SetLastError(0);
    wl_on = 0;
    HWND ex = CreateWindowExA(0, "LogA", "x", WS_POPUP, 0, 0, 1, 1, NULL, NULL, GetModuleHandleA(NULL), "ex");
    wl_on = 1;
    err("the exe's instance", ex != NULL);
    printf("  GWLP_HINSTANCE is exe: %d\n", (HINSTANCE)GetWindowLongPtrA(ex, GWLP_HINSTANCE) == GetModuleHandleA(NULL));
    printf("  NULL instance stored as null: %d\n", GetWindowLongPtrA(p, GWLP_HINSTANCE) == 0);
    DestroyWindow(ex);

    printf("-- WM_NCCREATE fails\n");
    wl_nccreate_result = 0;
    SetLastError(0);
    err("CreateWindowEx", (LONG_PTR)wl_make("f1", 0, WS_POPUP, 0, 0, 1, 1, NULL, 0));
    printf("-- WM_CREATE fails (a child)\n");
    wl_create_result = -1;
    SetLastError(0);
    err("CreateWindowEx", (LONG_PTR)wl_make("f2", 0, WS_CHILD, 0, 0, 1, 1, p, 13));

    printf("-- WM_CLOSE\n");
    SendMessageA(cd, WM_CLOSE, 0, 0);
    printf("  IsWindow %d\n", IsWindow(cd));

    printf("-- destroying a child\n");
    DestroyWindow(cv);

    printf("-- destroying a tree with owned windows\n");
    HWND a = wl_make("a", 0, WS_POPUP, 0, 0, 100, 100, NULL, 0);
    wl_on = 0;
    HWND b = wl_make("b", 0, WS_CHILD, 0, 0, 10, 10, a, 1);
    wl_make("bc", 0, WS_CHILD, 0, 0, 5, 5, b, 1);
    wl_make("d", 0, WS_CHILD, 0, 0, 10, 10, a, 2);
    HWND e = wl_make("e", 0, WS_POPUP, 0, 0, 10, 10, a, 0);
    wl_make("ec", 0, WS_CHILD, 0, 0, 5, 5, e, 1);
    wl_make("e2", 0, WS_POPUP, 0, 0, 10, 10, e, 0);
    wl_on = 1;
    printf("  e owned by %s\n", wl(GetWindow(e, GW_OWNER)));
    SetLastError(0);
    err("DestroyWindow", DestroyWindow(a));
    printf("  IsWindow a %d b %d e %d\n", IsWindow(a), IsWindow(b), IsWindow(e));
    SetLastError(0);
    err("GetWindowLongPtr of a destroyed window", GetWindowLongPtrA(a, GWL_STYLE));
    SetLastError(0);
    err("DestroyWindow again", DestroyWindow(a));

    printf("-- from another thread\n");
    other_target = p;
    HANDLE th = CreateThread(NULL, 0, destroy_other, NULL, 0, NULL);
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);
    printf("  IsWindow %d\n", IsWindow(p));

    printf("-- the rest\n");
    DestroyWindow(p);
    wl_on = 0;
    DestroyWindow(o);
    DestroyWindow(od);
    DestroyWindow(t);
    DestroyWindow(big);
    DestroyWindow(neg);
    DestroyWindow(u);
    DestroyWindow(m);
    DestroyWindow(m0);
    printf("done\n");
    return 0;
}
