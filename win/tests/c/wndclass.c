/* Window classes: RegisterClass(Ex) and its errors, GetClassInfo(Ex),
   the class longs and words, class extra bytes, class names, CS_GLOBALCLASS,
   UnregisterClass, and how class names share the atom table of
   RegisterWindowMessage. Also the menu name: RegisterClass copies it and
   gives it back as a copy in the caller's kind (an ANSI class read with
   GetClassInfoW gives wide text). Prints results and last errors only (no
   handles, atoms or addresses). */
// libs: user32
#include <windows.h>
#include <stdio.h>

static LRESULT CALLBACK proc_w(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return DefWindowProcW(h, m, wp, lp);
}

static LRESULT CALLBACK proc_a(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return DefWindowProcA(h, m, wp, lp);
}

static LRESULT CALLBACK proc_other(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return DefWindowProcW(h, m, wp, lp);
}

/* Prints a result and the last error it left. */
static void show(const char *what, long long v)
{
    DWORD e = GetLastError();
    printf("%-34s %lld (error %lu)\n", what, v, e);
}

static const char *kind(LONG_PTR p)
{
    if (p == (LONG_PTR)proc_w)
        return "proc_w";
    if (p == (LONG_PTR)proc_a)
        return "proc_a";
    if (p == (LONG_PTR)proc_other)
        return "proc_other";
    if (((ULONG_PTR)p >> 16) == 0xFFFF)
        return "a handle";
    return p ? "something else" : "null";
}

static const char *text_a(const char *p)
{
    if (!p)
        return "(null)";
    if (IS_INTRESOURCE(p))
        return "(an id)";
    return p;
}

static const WCHAR *text_w(const WCHAR *p)
{
    if (!p)
        return L"(null)";
    if (IS_INTRESOURCE(p))
        return L"(an id)";
    return p;
}

/* The class menu name is copied: changing the caller's buffer after
   RegisterClass changes nothing, and each kind of caller reads it in its
   own kind. */
static void menu_names(HINSTANCE exe)
{
    char buf[32];
    WCHAR wbuf[32];
    WNDCLASSA c = {0}, o;
    WNDCLASSW cw = {0}, ow;
    HWND w;
    printf("-- menu names\n");
    lstrcpyA(buf, "MENUONE");
    c.lpfnWndProc = DefWindowProcA;
    c.lpszClassName = "WcMenuA";
    c.lpszMenuName = buf;
    show("RegisterClassA with a menu name", RegisterClassA(&c) != 0);
    lstrcpyA(buf, "XXXXXXX");
    GetClassInfoA(exe, "WcMenuA", &o);
    printf("A class, GetClassInfoA: same pointer %d text %s\n", o.lpszMenuName == buf, text_a(o.lpszMenuName));
    GetClassInfoW(exe, L"WcMenuA", &ow);
    printf("A class, GetClassInfoW: same pointer %d text %ls\n", (void *)ow.lpszMenuName == (void *)buf, text_w(ow.lpszMenuName));
    w = CreateWindowA("WcMenuA", "", 0, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    printf("A class, GetClassLongPtrA: %s\n", text_a((const char *)GetClassLongPtrA(w, GCLP_MENUNAME)));
    printf("A class, GetClassLongPtrW: %ls\n", text_w((const WCHAR *)GetClassLongPtrW(w, GCLP_MENUNAME)));
    {
        WNDCLASSEXA ea = {sizeof ea};
        GetClassInfoExA(exe, "WcMenuA", &ea);
        printf("A class, GetClassInfoExA: %s\n", text_a(ea.lpszMenuName));
    }
    SetLastError(0);
    printf("SetClassLongPtrA, old: %s\n", text_a((const char *)SetClassLongPtrA(w, GCLP_MENUNAME, (LONG_PTR)"SETNAME")));
    GetClassInfoA(exe, "WcMenuA", &o);
    printf("after it, GetClassInfoA: %s\n", text_a(o.lpszMenuName));
    GetClassInfoW(exe, L"WcMenuA", &ow);
    printf("after it, GetClassInfoW: %ls\n", text_w(ow.lpszMenuName));
    printf("SetClassLongPtrW, old: %ls\n", text_w((const WCHAR *)SetClassLongPtrW(w, GCLP_MENUNAME, (LONG_PTR)L"WIDENAME")));
    printf("after it, GetClassLongPtrA: %s\n", text_a((const char *)GetClassLongPtrA(w, GCLP_MENUNAME)));
    printf("SetClassLongPtrW an id, old: %ls\n", text_w((const WCHAR *)SetClassLongPtrW(w, GCLP_MENUNAME, 7)));
    printf("after it: %p\n", (void *)GetClassLongPtrA(w, GCLP_MENUNAME));
    DestroyWindow(w);

    lstrcpyW(wbuf, L"WMENU");
    cw.lpfnWndProc = DefWindowProcW;
    cw.lpszClassName = L"WcMenuW";
    cw.lpszMenuName = wbuf;
    show("RegisterClassW with a menu name", RegisterClassW(&cw) != 0);
    lstrcpyW(wbuf, L"YYYYY");
    GetClassInfoW(exe, L"WcMenuW", &ow);
    printf("W class, GetClassInfoW: same pointer %d text %ls\n", ow.lpszMenuName == wbuf, text_w(ow.lpszMenuName));
    GetClassInfoA(exe, "WcMenuW", &o);
    printf("W class, GetClassInfoA: %s\n", text_a(o.lpszMenuName));

    c.lpszClassName = "WcMenuId";
    c.lpszMenuName = MAKEINTRESOURCEA(42);
    RegisterClassA(&c);
    GetClassInfoA(exe, "WcMenuId", &o);
    printf("an id: %p\n", (void *)o.lpszMenuName);
    GetClassInfoW(exe, L"WcMenuId", &ow);
    printf("an id, read as W: %p\n", (void *)ow.lpszMenuName);
    c.lpszClassName = "WcMenuNull";
    c.lpszMenuName = NULL;
    RegisterClassA(&c);
    GetClassInfoA(exe, "WcMenuNull", &o);
    printf("none: %p\n", (void *)o.lpszMenuName);
    c.lpszClassName = "WcMenuEmpty";
    c.lpszMenuName = "";
    RegisterClassA(&c);
    GetClassInfoA(exe, "WcMenuEmpty", &o);
    printf("empty: %s '%s'\n", o.lpszMenuName ? "not null" : "null", o.lpszMenuName ? o.lpszMenuName : "");
    GetClassInfoW(exe, L"WcMenuEmpty", &ow);
    printf("empty, read as W: %s '%ls'\n", ow.lpszMenuName ? "not null" : "null", ow.lpszMenuName ? ow.lpszMenuName : L"");
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    HINSTANCE exe = GetModuleHandleA(NULL);

    printf("-- registering\n");
    WNDCLASSEXW wc = {0};
    wc.lpfnWndProc = proc_w;
    wc.lpszClassName = L"WcMain";
    wc.cbClsExtra = 12;
    wc.cbWndExtra = 16;
    wc.style = CS_HREDRAW | CS_DBLCLKS;
    SetLastError(0);
    show("RegisterClassExW cbSize 0", RegisterClassExW(&wc));
    wc.cbSize = sizeof wc;
    SetLastError(0);
    ATOM atom = RegisterClassExW(&wc);
    show("RegisterClassExW", atom != 0);
    SetLastError(0);
    show("again (duplicate)", RegisterClassExW(&wc));
    SetLastError(0);
    UINT msg = RegisterWindowMessageW(L"wcmain");
    show("RegisterWindowMessage same name", msg == atom);
    SetLastError(0);
    show("RegisterWindowMessage other", RegisterWindowMessageW(L"WcSomethingElse") != atom);

    WNDCLASSA wa = {0};
    wa.lpfnWndProc = proc_a;
    wa.lpszClassName = "WcAnsi";
    wa.hInstance = GetModuleHandleA("user32.dll");
    SetLastError(0);
    show("RegisterClassA, user32's module", RegisterClassA(&wa));
    wa.hInstance = exe;
    SetLastError(0);
    show("RegisterClassA", RegisterClassA(&wa) != 0);
    wa.lpszClassName = NULL;
    SetLastError(0);
    show("RegisterClassA no name", RegisterClassA(&wa));

    WNDCLASSW gw = {0};
    gw.lpfnWndProc = proc_other;
    gw.lpszClassName = L"WcMain";
    gw.style = CS_GLOBALCLASS;
    SetLastError(0);
    show("global class, same name", RegisterClassW(&gw) != 0);

    printf("-- looking up\n");
    WNDCLASSEXW out;
    memset(&out, 0x55, sizeof out);
    out.cbSize = sizeof out;
    static const WCHAR upper[] = L"WCMAIN";
    SetLastError(0);
    ATOM got = (ATOM)GetClassInfoExW(exe, upper, &out);
    show("GetClassInfoExW (case differs)", got == atom);
    printf("  style %x extra %d/%d proc %s instance %s name %s\n", out.style, out.cbClsExtra, out.cbWndExtra, kind((LONG_PTR)out.lpfnWndProc),
           out.hInstance == exe ? "exe" : out.hInstance ? "other" : "null", out.lpszClassName == upper ? "the argument" : "other");
    SetLastError(0);
    show("GetClassInfoExW NULL instance", GetClassInfoExW(NULL, L"WcMain", &out));
    SetLastError(0);
    show("GetClassInfoExW missing", GetClassInfoExW(exe, L"WcMissing", &out));
    SetLastError(0);
    show("GetClassInfoExW by atom", GetClassInfoExW(exe, (LPCWSTR)(ULONG_PTR)atom, &out) == atom);
    WNDCLASSEXA outa;
    outa.cbSize = sizeof outa;
    SetLastError(0);
    show("GetClassInfoExA", GetClassInfoExA(exe, "WcMain", &outa) == atom);
    printf("  proc seen by ANSI: %s\n", kind((LONG_PTR)outa.lpfnWndProc));
    WNDCLASSW plain;
    SetLastError(0);
    show("GetClassInfoW", GetClassInfoW(exe, L"WcAnsi", &plain) != 0);
    printf("  proc seen by Unicode: %s\n", kind((LONG_PTR)plain.lpfnWndProc));

    printf("-- class longs\n");
    HWND w = CreateWindowExW(0, L"WcMain", L"w", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    printf("window made: %s\n", w ? "yes" : "no");
    printf("proc (W) %s\n", kind(GetClassLongPtrW(w, GCLP_WNDPROC)));
    printf("proc (A) %s\n", kind(GetClassLongPtrA(w, GCLP_WNDPROC)));
    printf("style %lx\n", (unsigned long)GetClassLongPtrW(w, GCL_STYLE));
    printf("cbClsExtra %d cbWndExtra %d\n", (int)GetClassLongPtrW(w, GCL_CBCLSEXTRA), (int)GetClassLongPtrW(w, GCL_CBWNDEXTRA));
    printf("atom matches %d\n", GetClassWord(w, GCW_ATOM) == atom);
    printf("module is exe %d\n", (HINSTANCE)GetClassLongPtrW(w, GCLP_HMODULE) == exe);
    SetLastError(0);
    show("SetClassLongPtrW extra 0", SetClassLongPtrW(w, 0, 0x1122334455667788LL));
    SetLastError(0);
    show("GetClassLongPtrW extra 0", GetClassLongPtrW(w, 0) == 0x1122334455667788LL);
    SetLastError(0);
    show("GetClassLongW extra 4", GetClassLongW(w, 4));
    SetLastError(0);
    show("GetClassLongW extra 8", GetClassLongW(w, 8));
    SetLastError(0);
    show("GetClassLongW extra 9", GetClassLongW(w, 9));
    SetLastError(0);
    show("GetClassLongPtrW extra 4", GetClassLongPtrW(w, 4) == 0x11223344LL);
    SetLastError(0);
    show("GetClassLongPtrW extra 5", GetClassLongPtrW(w, 5));
    SetLastError(0);
    show("GetClassWord extra 10", GetClassWord(w, 10));
    SetLastError(0);
    show("GetClassWord extra 11", GetClassWord(w, 11));
    SetLastError(0);
    show("GetClassWord GCL_STYLE", GetClassWord(w, GCL_STYLE));
    SetLastError(0);
    show("GetClassLongW GCLP_WNDPROC", GetClassLongW(w, GCLP_WNDPROC) != 0);
    SetLastError(0);
    show("GetClassLongW GCLP_HMODULE", GetClassLongW(w, GCLP_HMODULE) != 0);
    SetLastError(0);
    show("GetClassLongW GCL_STYLE", GetClassLongW(w, GCL_STYLE));
    SetLastError(0);
    show("GetClassLongPtrW -100", GetClassLongPtrW(w, -100));
    SetLastError(0);
    show("SetClassLongPtrW GCL_STYLE", SetClassLongPtrW(w, GCL_STYLE, CS_HREDRAW));
    SetLastError(0);
    show("now", GetClassLongPtrW(w, GCL_STYLE));
    SetLastError(0);
    show("SetClassLongPtrA GCLP_WNDPROC", SetClassLongPtrA(w, GCLP_WNDPROC, (LONG_PTR)proc_a) == (LONG_PTR)proc_w);
    printf("proc (W) %s, (A) %s\n", kind(GetClassLongPtrW(w, GCLP_WNDPROC)), kind(GetClassLongPtrA(w, GCLP_WNDPROC)));
    printf("window's own proc still %s\n", kind(GetWindowLongPtrW(w, GWLP_WNDPROC)));
    SetClassLongPtrW(w, GCLP_WNDPROC, (LONG_PTR)proc_w);
    SetLastError(0);
    show("GetClassLongPtrW bad window", GetClassLongPtrW((HWND)(ULONG_PTR)0x12345678, GCL_STYLE));

    printf("-- names\n");
    char na[16];
    WCHAR nw[16];
    memset(na, 'x', sizeof na);
    SetLastError(0);
    int n = GetClassNameA(w, na, 2);
    show("GetClassNameA cap 2", n);
    printf("  [%s]\n", na);
    SetLastError(0);
    n = GetClassNameW(w, nw, 16);
    show("GetClassNameW", n);
    printf("  [%ls]\n", nw);
    SetLastError(0);
    n = GetClassNameA(w, na, 0);
    show("GetClassNameA cap 0", n);
    SetLastError(0);
    n = RealGetWindowClassW(w, nw, 16);
    show("RealGetWindowClassW", n);
    SetLastError(0);
    show("GetClassNameW bad window", GetClassNameW((HWND)(ULONG_PTR)0x12345678, nw, 16));

    printf("-- unregistering\n");
    SetLastError(0);
    show("UnregisterClassW with a window", UnregisterClassW(L"WcMain", exe));
    DestroyWindow(w);
    SetLastError(0);
    show("UnregisterClassW", UnregisterClassW(L"WcMain", exe));
    SetLastError(0);
    show("again", UnregisterClassW(L"WcMain", exe));
    SetLastError(0);
    show("the global one", UnregisterClassW(L"WcMain", NULL));
    SetLastError(0);
    show("UnregisterClassA, NULL instance", UnregisterClassA("WcAnsi", NULL));
    SetLastError(0);
    show("missing", UnregisterClassA("WcMissing", exe));
    SetLastError(0);
    show("RegisterWindowMessage still same", RegisterWindowMessageW(L"WcMain") == msg);
    menu_names(exe);
    return 0;
}
