/* Window relationships: GetWindow, GetParent, GetAncestor, owners, the
   z-order of new windows, IsChild, GetDlgItem and GetDlgCtrlID,
   EnumWindows, EnumChildWindows, EnumThreadWindows, FindWindow(Ex) with
   classes, titles and message-only windows, SetParent and its messages,
   GWLP_HWNDPARENT (owner loops refused), how deep children nest. Only
   this program's windows are printed, by name. */
// libs: user32
#include "helpers/wndlog.h"

static BOOL CALLBACK print_one(HWND h, LPARAM lp)
{
    if (strcmp(wl(h), "?") != 0)
        QPRINTF(" %s", wl(h));
    return lp == 0 || strcmp(wl(h), (const char *)lp) != 0;
}

static void children(HWND h)
{
    printf("  children of %s:", wl(h));
    for (HWND c = GetWindow(h, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT))
        printf(" %s", wl(c));
    printf(" | last %s, back:", wl(GetWindow(GetWindow(h, GW_CHILD), GW_HWNDLAST)));
    for (HWND c = GetWindow(GetWindow(h, GW_CHILD), GW_HWNDLAST); c; c = GetWindow(c, GW_HWNDPREV))
        printf(" %s", wl(c));
    printf("\n");
}

/* This program's top-level windows in z-order. */
static void tops(void)
{
    printf("  top-level:");
    for (HWND c = GetTopWindow(NULL); c; c = GetWindow(c, GW_HWNDNEXT))
        if (strcmp(wl(c), "?") != 0)
            printf(" %s", wl(c));
    printf("\n");
}

static DWORD WINAPI other_thread(void *a)
{
    HANDLE ev = a;
    HWND t = wl_make("thr", 0, WS_POPUP, 0, 0, 1, 1, NULL, 0);
    (void)t;
    SetEvent(ev);
    MSG m;
    while (GetMessageA(&m, NULL, 0, 0) > 0)
        DispatchMessageA(&m);
    return 0;
}

static DWORD WINAPI idle_thread(void *a)
{
    WaitForSingleObject(a, INFINITE);
    return 0;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    wl_register();
    wl_on = 0;
    HWND a = wl_make("a", 0, WS_POPUP, 0, 0, 100, 100, NULL, 0);
    HWND b = wl_make("b", 0, WS_POPUP, 0, 0, 100, 100, NULL, 0);
    HWND a1 = wl_make("a1", 0, WS_CHILD, 0, 0, 10, 10, a, 101);
    HWND a2 = wl_make("a2", 0, WS_CHILD, 0, 0, 10, 10, a, 102);
    HWND a3 = wl_make("a3", 0, WS_CHILD, 0, 0, 10, 10, a, 103);
    HWND a21 = wl_make("a21", 0, WS_CHILD, 0, 0, 5, 5, a2, 201);
    HWND a22 = wl_make("a22", 0, WS_CHILD, 0, 0, 5, 5, a2, 202);
    HWND o = wl_make("o", 0, WS_POPUP, 0, 0, 10, 10, a2, 0);
    HWND oo = wl_make("oo", 0, WS_OVERLAPPED, 0, 0, 200, 100, o, 0);
    HWND m = wl_make("m", 0, WS_POPUP, 0, 0, 10, 10, HWND_MESSAGE, 0);
    HWND m1 = wl_make("m1", 0, WS_CHILD, 0, 0, 1, 1, m, 1);
    SetWindowTextA(b, "Title B");
    wl_add(GetAncestor(m, GA_PARENT), "msgroot");
    wl_on = 1;

    printf("-- z-order\n");
    tops();
    children(a);
    children(a2);
    printf("  first/last sibling of a2: %s %s\n", wl(GetWindow(a2, GW_HWNDFIRST)), wl(GetWindow(a2, GW_HWNDLAST)));
    printf("  GW_CHILD of a leaf: %s\n", wl(GetWindow(a1, GW_CHILD)));
    SetLastError(0);
    CHECK("GetWindow command 7", (LONG_PTR)GetWindow(a, 7));
    SetLastError(0);
    CHECK("GetWindow bad window", (LONG_PTR)GetWindow((HWND)(ULONG_PTR)0x1234567, GW_CHILD));

    printf("-- parents and owners\n");
    HWND all[] = {a, a2, a21, o, oo, m, m1};
    for (int i = 0; i < 7; i++) {
        HWND h = all[i];
        printf("  %-3s GetParent %-4s owner %-4s GA_PARENT %-7s GA_ROOT %-3s GA_ROOTOWNER %-3s HWNDPARENT %s\n", wl(h), wl(GetParent(h)),
               wl(GetWindow(h, GW_OWNER)), wl(GetAncestor(h, GA_PARENT)), wl(GetAncestor(h, GA_ROOT)), wl(GetAncestor(h, GA_ROOTOWNER)),
               wl((HWND)GetWindowLongPtrA(h, GWLP_HWNDPARENT)));
    }
    printf("  desktop's parent %s, GA_ROOT %s\n", wl(GetParent(GetDesktopWindow())), wl(GetAncestor(GetDesktopWindow(), GA_ROOT)));
    printf("  GW_ENABLEDPOPUP of a2: %s\n", wl(GetWindow(a2, GW_ENABLEDPOPUP)));

    printf("-- IsChild\n");
    printf("  a,a21 %d a2,a21 %d a1,a21 %d a,o %d a21,a %d a,a %d\n", IsChild(a, a21), IsChild(a2, a21), IsChild(a1, a21), IsChild(a, o), IsChild(a21, a), IsChild(a, a));

    printf("-- dialog items\n");
    printf("  GetDlgItem(a, 102) %s\n", wl(GetDlgItem(a, 102)));
    SetLastError(0);
    CHECK("GetDlgItem(a, 201) (a grandchild)", (LONG_PTR)GetDlgItem(a, 201));
    SetLastError(0);
    CHECK("GetDlgItem(a, 999)", (LONG_PTR)GetDlgItem(a, 999));
    printf("  GetDlgCtrlID a22 %d, popup %d\n", GetDlgCtrlID(a22), GetDlgCtrlID(o));
    printf("  GWLP_ID a3 %lld\n", (long long)GetWindowLongPtrA(a3, GWLP_ID));
    SetWindowLongPtrA(a3, GWLP_ID, 333);
    printf("  after SetWindowLongPtr: %d, found %s\n", GetDlgCtrlID(a3), wl(GetDlgItem(a, 333)));

    printf("-- enumeration\n");
    printf("  EnumWindows:");
    CHECK(" =", EnumWindows(print_one, 0));
    printf("  EnumWindows, stop at a:");
    CHECK(" =", EnumWindows(print_one, (LPARAM) "a"));
    printf("  EnumChildWindows(a):");
    CHECK(" =", EnumChildWindows(a, print_one, 0));
    printf("  EnumChildWindows(a), stop at a2:");
    CHECK(" =", EnumChildWindows(a, print_one, (LPARAM) "a2"));
    printf("  EnumChildWindows(a1):");
    CHECK(" =", EnumChildWindows(a1, print_one, 0));
    printf("  EnumChildWindows(m):");
    CHECK(" =", EnumChildWindows(m, print_one, 0));
    printf("  EnumThreadWindows:");
    CHECK(" =", EnumThreadWindows(GetCurrentThreadId(), print_one, 0));
    HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL);
    DWORD tid;
    wl_on = 0;
    HANDLE th = CreateThread(NULL, 0, other_thread, ev, 0, &tid);
    WaitForSingleObject(ev, INFINITE);
    wl_on = 1;
    printf("  EnumThreadWindows(other):");
    CHECK(" =", EnumThreadWindows(tid, print_one, 0));
    printf("  EnumThreadWindows(no windows):");
    HANDLE idle_ev = CreateEventA(NULL, TRUE, FALSE, NULL);
    DWORD idle_tid;
    HANDLE idle = CreateThread(NULL, 0, idle_thread, idle_ev, 0, &idle_tid);
    SetLastError(0);
    CHECK(" =", EnumThreadWindows(idle_tid, print_one, 0));
    SetEvent(idle_ev);
    WaitForSingleObject(idle, INFINITE);
    CloseHandle(idle);
    PostThreadMessageA(tid, WM_QUIT, 0, 0);
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);

    printf("-- FindWindow\n");
    printf("  FindWindowA(LogA, Title B) %s\n", wl(FindWindowA("LogA", "Title B")));
    printf("  FindWindowA(NULL, title b) %s\n", wl(FindWindowA(NULL, "title b")));
    printf("  FindWindowW(logw, NULL) %s\n", wl(FindWindowW(L"logw", NULL)));
    SetLastError(0);
    CHECK("FindWindowA(LogA, no such title)", (LONG_PTR)FindWindowA("LogA", "No Such Title"));
    SetLastError(0);
    CHECK("FindWindowA(no such class)", (LONG_PTR)FindWindowA("NoSuchClass", NULL));
    printf("  FindWindowExA(a, NULL, LogA, NULL) %s\n", wl(FindWindowExA(a, NULL, "LogA", NULL)));
    printf("  FindWindowExA(a, a1, LogA, NULL) %s\n", wl(FindWindowExA(a, a1, "LogA", NULL)));
    printf("  FindWindowExA(a, a3, LogA, NULL) %s\n", wl(FindWindowExA(a, a3, "LogA", NULL)));
    printf("  FindWindowExA(a, NULL, NULL, a22) %s\n", wl(FindWindowExA(a, NULL, NULL, "a22")));
    printf("  FindWindowExA(a2, NULL, NULL, a22) %s\n", wl(FindWindowExA(a2, NULL, NULL, "a22")));
    printf("  FindWindowExA(a2, NULL, NULL, \"\") %s\n", wl(FindWindowExA(a2, NULL, NULL, "")));
    printf("  FindWindowExA(HWND_MESSAGE, NULL, NULL, m) %s\n", wl(FindWindowExA(HWND_MESSAGE, NULL, NULL, "m")));
    printf("  FindWindowA(NULL, m) %s\n", wl(FindWindowA(NULL, "m")));
    ATOM at = (ATOM)GetClassLongPtrA(a, GCW_ATOM);
    printf("  FindWindowExA(a, NULL, atom, a3) %s\n", wl(FindWindowExA(a, NULL, (LPCSTR)(ULONG_PTR)at, "a3")));
    SetLastError(0);
    CHECK("FindWindowExA(a, b) (b not a child)", (LONG_PTR)FindWindowExA(a, b, NULL, NULL));

    printf("-- SetParent\n");
    HWND old = SetParent(a3, b);
    printf("  returned %s\n", wl(old));
    children(a);
    children(b);
    printf("  GetParent %s\n", wl(GetParent(a3)));
    old = SetParent(a3, NULL);
    printf("  to NULL: returned %s, GetParent %s, GA_PARENT %s, style %08lx\n", wl(old), wl(GetParent(a3)), wl(GetAncestor(a3, GA_PARENT)),
           (unsigned long)GetWindowLongA(a3, GWL_STYLE));
    old = SetParent(a3, a);
    printf("  back: returned %s\n", wl(old));
    children(a);
    SetLastError(0);
    CHECK("SetParent into its own child", (LONG_PTR)SetParent(a2, a21));
    SetLastError(0);
    CHECK("SetParent bad parent", (LONG_PTR)SetParent(a2, (HWND)(ULONG_PTR)0x1234567));

    printf("-- owner by GWLP_HWNDPARENT\n");
    SetWindowLongPtrA(b, GWLP_HWNDPARENT, (LONG_PTR)a21);
    printf("  b owner %s\n", wl(GetWindow(b, GW_OWNER)));
    SetWindowLongPtrA(b, GWLP_HWNDPARENT, 0);
    printf("  b owner %s\n", wl(GetWindow(b, GW_OWNER)));

    wl_on = 0;
    printf("-- owner loops\n");
    {
        HWND o1 = wl_make("o1", 0, WS_POPUP, 0, 0, 1, 1, b, 0);
        HWND o2 = wl_make("o2", 0, WS_POPUP, 0, 0, 1, 1, o1, 0);
        LONG_PTR r;
        DWORD e;
        SetLastError(0);
        r = SetWindowLongPtrA(b, GWLP_HWNDPARENT, (LONG_PTR)b);
        e = GetLastError();
        printf("  b owned by itself: %d (error %lu), b owner %s\n", r != 0, e, wl(GetWindow(b, GW_OWNER)));
        SetLastError(0);
        r = SetWindowLongPtrA(b, GWLP_HWNDPARENT, (LONG_PTR)o2);
        e = GetLastError();
        printf("  b owned by o2 (o2 by o1, o1 by b): %d (error %lu), b owner %s\n", r != 0, e, wl(GetWindow(b, GW_OWNER)));
        SetLastError(0);
        r = SetWindowLongPtrA(o1, GWLP_HWNDPARENT, (LONG_PTR)o2);
        e = GetLastError();
        printf("  o1 owned by o2 (o2 by o1): %d (error %lu), o1 owner %s\n", r != 0, e, wl(GetWindow(o1, GW_OWNER)));
        printf("  root owner of o2: %s\n", wl(GetAncestor(o2, GA_ROOTOWNER)));
        DestroyWindow(o2);
        DestroyWindow(o1);
    }
    printf("-- nesting\n");
    {
        HWND top = CreateWindowExA(0, "STATIC", "top", WS_POPUP | WS_VISIBLE, 0, 0, 50, 50, NULL, NULL, NULL, NULL);
        HWND deepest = top, c;
        int n = 0;
        DWORD e = 0;
        for (; n < 200; n++) {
            SetLastError(0);
            c = CreateWindowExA(0, "STATIC", "c", WS_CHILD | WS_VISIBLE, 0, 0, 50, 50, deepest, NULL, NULL, NULL);
            if (!c) {
                e = GetLastError();
                break;
            }
            deepest = c;
        }
        printf("  nested children made: %d, then error %lu\n", n, e);
        HWND q = CreateWindowExA(0, "STATIC", "q", WS_CHILD | WS_VISIBLE, 0, 0, 5, 5, top, NULL, NULL, NULL);
        SetLastError(0);
        c = SetParent(q, deepest);
        e = GetLastError();
        printf("  SetParent below the deepest: %d (error %lu)\n", c != NULL, e);
        SetLastError(0);
        c = SetParent(q, GetParent(deepest));
        e = GetLastError();
        printf("  SetParent beside it: %d (error %lu)\n", c != NULL, e);
        printf("  RedrawWindow, all children: %d\n", RedrawWindow(top, NULL, NULL, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW));
        printf("  validated, all children: %d\n", RedrawWindow(top, NULL, NULL, RDW_VALIDATE | RDW_ALLCHILDREN));
        DestroyWindow(top);
        printf("  all gone: %d\n", !IsWindow(deepest) && !IsWindow(q));
    }
    DestroyWindow(a);
    DestroyWindow(b);
    DestroyWindow(m);
    (void)oo;
    (void)m1;
    printf("done\n");
    return 0;
}
