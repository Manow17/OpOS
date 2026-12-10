/* Accelerator tables: from resources (LoadAccelerators) and from code
   (CreateAcceleratorTable), copied back (CopyAcceleratorTable), destroyed,
   and what TranslateAccelerator does with key and character messages the
   test makes (the shift, control and alt keys' state set with
   SetKeyboardState; the windows stay hidden, so no input of the host's
   reaches this thread): its answer, the WM_COMMAND or WM_SYSCOMMAND it
   sends, and the WM_INITMENU and WM_INITMENUPOPUP that come first when
   the window's menu has the command - or not, for a disabled window, one
   with the mouse captured, a minimized one, and a grayed item. */
// libs: user32
#include "helpers/menulog.h"

static HWND w;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_SYSCOMMAND) {
        if (wl_on)
            wl_printf("  %s WM_SYSCOMMAND %llx %llx\n", wl(h), (unsigned long long)wp, (unsigned long long)lp);
        return 0;
    }
    return ml_common(h, m, wp, lp, 0);
}

static void modifiers(int shift, int ctrl, int alt)
{
    BYTE k[256];
    GetKeyboardState(k);
    k[VK_SHIFT] = k[VK_LSHIFT] = shift ? 0x80 : 0;
    k[VK_CONTROL] = k[VK_LCONTROL] = ctrl ? 0x80 : 0;
    k[VK_MENU] = k[VK_LMENU] = alt ? 0x80 : 0;
    k[VK_RSHIFT] = k[VK_RCONTROL] = k[VK_RMENU] = 0;
    SetKeyboardState(k);
}

static void translate(HWND to, HACCEL a, UINT msg, WPARAM wp, LPARAM lp, const char *what)
{
    MSG m = {0};
    m.hwnd = w;
    m.message = msg;
    m.wParam = wp;
    m.lParam = lp;
    printf("-- %s\n", what);
    SetLastError(0);
    int r = TranslateAcceleratorA(to, a, &m);
    DWORD e = GetLastError();
    printf("  TranslateAccelerator: %d (error %lu)\n", r, e);
}

static void dump(HACCEL a, int wide, const char *what)
{
    ACCEL t[32];
    SetLastError(0);
    int n = wide ? CopyAcceleratorTableW(a, NULL, 0) : CopyAcceleratorTableA(a, NULL, 0);
    int k = wide ? CopyAcceleratorTableW(a, t, 32) : CopyAcceleratorTableA(a, t, 32);
    DWORD e = GetLastError();
    printf("%s: %d entries, %d copied (error %lu)\n", what, n, k, e);
    for (int i = 0; i < k && i < 32; i++)
        printf("  %x %x %u\n", t[i].fVirt, t[i].key, t[i].cmd);
}

static void tables(HINSTANCE inst)
{
    printf("-- tables\n");
    SetLastError(0);
    HACCEL a = LoadAcceleratorsA(inst, "KEYS");
    DWORD e = GetLastError();
    printf("LoadAccelerators KEYS: %s (error %lu)\n", a ? "ok" : "null", e);
    HACCEL a2 = LoadAcceleratorsA(inst, "keys");
    HACCEL aw = LoadAcceleratorsW(inst, L"KEYS");
    printf("  again: %s, by its wide name: %s\n", a2 == a ? "the same" : a2 ? "another" : "null", aw == a ? "the same" : aw ? "another" : "null");
    dump(a, 0, "KEYS (A)");
    dump(a, 1, "KEYS (W)");
    ACCEL two[2] = {{0}};
    int n = CopyAcceleratorTableA(a, two, 2);
    printf("  room for 2: %d: %x %x %u, %x %x %u\n", n, two[0].fVirt, two[0].key, two[0].cmd, two[1].fVirt, two[1].key, two[1].cmd);
    n = CopyAcceleratorTableA(a, two, 0);
    printf("  room for 0: %d\n", n);

    HACCEL b = LoadAcceleratorsA(inst, MAKEINTRESOURCEA(2));
    dump(b, 0, "2");
    SetLastError(0);
    HACCEL none = LoadAcceleratorsA(inst, "NONE");
    e = GetLastError();
    printf("LoadAccelerators NONE: %s (error %lu)\n", none ? "ok" : "null", e);
    SetLastError(0);
    HACCEL dflt = LoadAcceleratorsA(NULL, "KEYS");
    e = GetLastError();
    printf("LoadAccelerators(NULL, KEYS): %s (error %lu)\n", dflt == a ? "the same" : dflt ? "another" : "null", e);

    ACCEL c[4] = {{FVIRTKEY | FCONTROL, 'S', 501}, {0, 'z', 502}, {FVIRTKEY | FNOINVERT | FALT | FSHIFT, VK_F9, 503}, {FALT, 'k', 504}};
    SetLastError(0);
    HACCEL ca = CreateAcceleratorTableA(c, 4);
    e = GetLastError();
    printf("CreateAcceleratorTable: %s (error %lu)\n", ca ? "ok" : "null", e);
    dump(ca, 0, "created (A)");
    dump(ca, 1, "created (W)");
    HACCEL cw = CreateAcceleratorTableW(c, 1);
    dump(cw, 0, "created W, 1 entry");
    ACCEL odd[2] = {{0xFF, 'S', 601}, {0x80 | FVIRTKEY, 'T', 602}};
    HACCEL co = CreateAcceleratorTableA(odd, 2);
    dump(co, 0, "flags 0xff and 0x81");
    DestroyAcceleratorTable(co);

    /* (CreateAcceleratorTable(NULL, 1) and (c, -1) fault on Windows.) */
    SetLastError(0);
    HACCEL bad = CreateAcceleratorTableA(c, 0);
    e = GetLastError();
    printf("CreateAcceleratorTable(c, 0): %s (error %lu)\n", bad ? "ok" : "null", e);
    SetLastError(0);
    n = CopyAcceleratorTableA((HACCEL)(UINT_PTR)12345, NULL, 0);
    e = GetLastError();
    printf("CopyAcceleratorTable(12345): %d (error %lu)\n", n, e);
    SetLastError(0);
    BOOL ok = DestroyAcceleratorTable((HACCEL)(UINT_PTR)12345);
    e = GetLastError();
    printf("DestroyAcceleratorTable(12345): %d (error %lu)\n", ok, e);
    SetLastError(0);
    ok = DestroyAcceleratorTable(ca);
    e = GetLastError();
    printf("DestroyAcceleratorTable(created): %d (error %lu)\n", ok, e);
    SetLastError(0);
    ok = DestroyAcceleratorTable(ca);
    e = GetLastError();
    printf("  again: %d (error %lu)\n", ok, e);
    SetLastError(0);
    n = CopyAcceleratorTableA(ca, NULL, 0);
    e = GetLastError();
    printf("  then CopyAcceleratorTable: %d (error %lu)\n", n, e);
    DestroyAcceleratorTable(cw);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    HINSTANCE inst = GetModuleHandleA(NULL);
    tables(inst);

    WNDCLASSA wc = {0};
    wc.lpfnWndProc = proc;
    wc.hInstance = inst;
    wc.lpszClassName = "AccelTest";
    RegisterClassA(&wc);
    ml_only_menus = 1;

    HMENU bar = CreateMenu(), file = CreatePopupMenu(), recent = CreatePopupMenu(), edit = CreatePopupMenu();
    ml_add(bar, "bar");
    ml_add(file, "file");
    ml_add(recent, "recent");
    ml_add(edit, "edit");
    AppendMenuA(file, MF_STRING, 101, "&New\tCtrl+N");
    AppendMenuA(recent, MF_STRING, 201, "&1 a.txt");
    AppendMenuA(recent, MF_STRING, 105, "&Refresh\tF5");
    AppendMenuA(file, MF_POPUP, (UINT_PTR)recent, "&Recent");
    AppendMenuA(edit, MF_STRING | MF_GRAYED, 106, "&Delete\tShift+Del");
    AppendMenuA(edit, MF_STRING | MF_DISABLED, 109, "&Insert\tIns");
    AppendMenuA(edit, MF_STRING, 107, "E&xecute\tAlt+X");
    AppendMenuA(bar, MF_POPUP, (UINT_PTR)file, "&File");
    AppendMenuA(bar, MF_POPUP, (UINT_PTR)edit, "&Edit");
    AppendMenuA(bar, MF_STRING, 110, "&Go");

    wl_on = 0;
    w = CreateWindowExA(0, "AccelTest", "accel", WS_OVERLAPPEDWINDOW, 100, 100, 300, 200, NULL, bar, inst, (LPVOID) "w");
    HWND other = CreateWindowExA(0, "AccelTest", "other", WS_OVERLAPPEDWINDOW, 100, 100, 300, 200, NULL, NULL, inst, (LPVOID) "other");
    wl_on = 1;
    HACCEL a = LoadAcceleratorsA(inst, "KEYS");

    modifiers(0, 1, 0);
    translate(w, a, WM_KEYDOWN, 'N', 0x00310001, "ctrl+N key down");
    translate(w, a, WM_KEYUP, 'N', 0xC0310001, "ctrl+N key up");
    translate(w, a, WM_CHAR, 0x0E, 0x00310001, "ctrl+N's character");
    modifiers(0, 0, 0);
    translate(w, a, WM_KEYDOWN, 'N', 0x00310001, "N alone");
    modifiers(1, 1, 0);
    translate(w, a, WM_KEYDOWN, 'N', 0x00310001, "shift+ctrl+N");
    modifiers(0, 1, 1);
    translate(w, a, WM_KEYDOWN, 'N', 0x20310001, "ctrl+alt+N");
    modifiers(0, 0, 0);
    translate(w, a, WM_CHAR, 0x0F, 0x00180001, "character ^O");
    translate(w, a, WM_CHAR, 'a', 0x001E0001, "character a");
    translate(w, a, WM_CHAR, 'A', 0x001E0001, "character A");
    modifiers(0, 1, 0);
    translate(w, a, WM_CHAR, 'a', 0x001E0001, "character a with control down");
    modifiers(0, 0, 0);
    translate(w, a, WM_KEYDOWN, 'A', 0x001E0001, "key A");
    translate(w, a, WM_KEYDOWN, VK_F5, 0x003F0001, "F5 (in a submenu)");
    modifiers(1, 0, 0);
    translate(w, a, WM_KEYDOWN, VK_DELETE, 0x01530001, "shift+delete (a grayed item)");
    modifiers(0, 0, 0);
    translate(w, a, WM_KEYDOWN, VK_INSERT, 0x01520001, "insert (a disabled item)");
    translate(w, a, WM_SYSKEYDOWN, 'X', 0x202D0001, "alt+X as WM_SYSKEYDOWN, alt not down");
    modifiers(0, 0, 1);
    translate(w, a, WM_SYSKEYDOWN, 'X', 0x202D0001, "alt+X as WM_SYSKEYDOWN");
    translate(w, a, WM_KEYDOWN, 'X', 0x002D0001, "alt+X as WM_KEYDOWN");
    translate(w, a, WM_SYSCHAR, 'q', 0x20100001, "alt+q as WM_SYSCHAR");
    modifiers(0, 0, 0);
    translate(w, a, WM_SYSCHAR, 'q', 0x20100001, "alt+q as WM_SYSCHAR, alt not down");
    translate(w, a, WM_CHAR, 'q', 0x00100001, "q");
    modifiers(0, 0, 1);
    translate(w, a, WM_SYSKEYDOWN, VK_F4, 0x203E0001, "alt+F4 (the system menu's Close)");
    modifiers(1, 1, 0);
    translate(w, a, WM_KEYDOWN, VK_F6, 0x00400001, "shift+ctrl+F6 (the bar's own item)");
    modifiers(0, 0, 0);
    translate(other, a, WM_KEYDOWN, VK_F5, 0x003F0001, "F5 to a window without the menu");
    translate(NULL, a, WM_KEYDOWN, VK_F5, 0x003F0001, "F5 to no window");
    translate(w, NULL, WM_KEYDOWN, VK_F5, 0x003F0001, "no table");
    translate(w, (HACCEL)(UINT_PTR)12345, WM_KEYDOWN, VK_F5, 0x003F0001, "not a table");
    translate(w, a, WM_KEYDOWN, VK_F1, 0x003B0001, "a key the table does not have");

    EnableWindow(w, FALSE);
    translate(w, a, WM_KEYDOWN, VK_F5, 0x003F0001, "F5, the window disabled");
    EnableWindow(w, TRUE);
    SetCapture(w);
    translate(w, a, WM_KEYDOWN, VK_F5, 0x003F0001, "F5, the mouse captured");
    ReleaseCapture();

    wl_on = 0;
    DestroyWindow(w);
    DestroyWindow(other);
    wl_on = 1;
    printf("done\n");
    return 0;
}
