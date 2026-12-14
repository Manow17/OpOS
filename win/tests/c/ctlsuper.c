/* Superclassed controls: classes registered under names of their own with
   the procedure GetClassInfoEx gives for ScrollBar and ComboBox (called
   through CallWindowProc by a procedure of the program's). The scroll bar
   functions with SB_CTL and GetScrollBarInfo, and GetComboBoxInfo, know
   them as scroll bars and combo boxes; GetClassName gives their own
   names. */
// libs: user32
#include <windows.h>
#include <stdio.h>

static WNDPROC bar_proc, combo_proc;
static int bar_calls, combo_calls;

static LRESULT CALLBACK super_bar(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    bar_calls++;
    return CallWindowProcW(bar_proc, h, m, wp, lp);
}

static LRESULT CALLBACK super_combo(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    combo_calls++;
    return CallWindowProcW(combo_proc, h, m, wp, lp);
}

static ATOM superclass(const WCHAR *base, const WCHAR *name, WNDPROC mine, WNDPROC *orig)
{
    WNDCLASSEXW c = {sizeof c};
    if (!GetClassInfoExW(NULL, base, &c)) {
        printf("GetClassInfoEx %ls failed (%lu)\n", base, GetLastError());
        return 0;
    }
    *orig = c.lpfnWndProc;
    c.lpfnWndProc = mine;
    c.lpszClassName = name;
    c.hInstance = GetModuleHandleW(NULL);
    ATOM a = RegisterClassExW(&c);
    printf("superclass %ls of %ls: %d\n", name, base, a != 0);
    return a;
}

static void bar(HWND parent, const WCHAR *cls)
{
    HWND b = CreateWindowExW(0, cls, L"", WS_CHILD | WS_VISIBLE | SBS_HORZ, 10, 10, 200, 20, parent, (HMENU)7, NULL, NULL);
    WCHAR name[32] = L"";
    GetClassNameW(b, name, 32);
    printf("-- %ls: created %d, class name %ls\n", cls, b != NULL, name);
    SCROLLINFO si = {sizeof si, SIF_RANGE | SIF_PAGE | SIF_POS, 0, 100, 10, 30};
    SetLastError(0);
    printf("SetScrollInfo SB_CTL: %d (error %lu)\n", SetScrollInfo(b, SB_CTL, &si, FALSE), GetLastError());
    SCROLLINFO got = {sizeof got, SIF_ALL};
    SetLastError(0);
    int ok = GetScrollInfo(b, SB_CTL, &got);
    printf("GetScrollInfo SB_CTL: %d (error %lu) %d-%d page %u pos %d\n", ok, GetLastError(), got.nMin, got.nMax, got.nPage, got.nPos);
    printf("SetScrollPos: %d\n", SetScrollPos(b, SB_CTL, 50, FALSE));
    printf("GetScrollPos: %d\n", GetScrollPos(b, SB_CTL));
    printf("SetScrollRange: %d\n", SetScrollRange(b, SB_CTL, 5, 60, FALSE));
    int lo = -1, hi = -1;
    printf("GetScrollRange: %d %d-%d\n", GetScrollRange(b, SB_CTL, &lo, &hi), lo, hi);
    printf("SBM_GETPOS: %lld\n", (long long)SendMessageW(b, SBM_GETPOS, 0, 0));
    SCROLLBARINFO bi = {sizeof bi};
    SetLastError(0);
    ok = GetScrollBarInfo(b, OBJID_CLIENT, &bi);
    printf("GetScrollBarInfo OBJID_CLIENT: %d (error %lu) thumb %ld-%ld\n", ok, GetLastError(), bi.xyThumbTop, bi.xyThumbBottom);
    printf("EnableScrollBar: %d\n", EnableScrollBar(b, SB_CTL, ESB_DISABLE_BOTH) != 0);
    DestroyWindow(b);
}

static void combo(HWND parent, const WCHAR *cls)
{
    HWND c = CreateWindowExW(0, cls, L"", WS_CHILD | WS_VISIBLE | CBS_DROPDOWN, 10, 40, 150, 120, parent, (HMENU)8, NULL, NULL);
    WCHAR name[32] = L"";
    GetClassNameW(c, name, 32);
    printf("-- %ls: created %d, class name %ls\n", cls, c != NULL, name);
    SendMessageW(c, CB_ADDSTRING, 0, (LPARAM)L"one");
    SendMessageW(c, CB_ADDSTRING, 0, (LPARAM)L"two");
    printf("CB_GETCOUNT: %lld\n", (long long)SendMessageW(c, CB_GETCOUNT, 0, 0));
    printf("CB_SETCURSEL: %lld\n", (long long)SendMessageW(c, CB_SETCURSEL, 1, 0));
    COMBOBOXINFO ci = {sizeof ci};
    SetLastError(0);
    int ok = GetComboBoxInfo(c, &ci);
    printf("GetComboBoxInfo: %d (error %lu) field %d list %d", ok, GetLastError(), ci.hwndItem != NULL, ci.hwndList != NULL);
    if (ci.hwndList) {
        GetClassNameW(ci.hwndList, name, 32);
        printf(" (%ls)", name);
    }
    if (ci.hwndCombo)
        printf(" combo is it %d", ci.hwndCombo == c);
    printf("\n");
    WCHAR t[16] = L"";
    GetWindowTextW(c, t, 16);
    printf("text %ls\n", t);
    DestroyWindow(c);
}

int main(void)
{
    WNDCLASSW pc = {0};
    pc.lpfnWndProc = DefWindowProcW;
    pc.lpszClassName = L"SuperParent";
    RegisterClassW(&pc);
    HWND p = CreateWindowExW(0, L"SuperParent", L"", WS_POPUP, 0, 0, 300, 200, NULL, NULL, NULL, NULL);
    superclass(L"ScrollBar", L"SuperBar", super_bar, &bar_proc);
    superclass(L"ComboBox", L"SuperCombo", super_combo, &combo_proc);
    bar(p, L"ScrollBar");
    bar(p, L"SuperBar");
    combo(p, L"ComboBox");
    combo(p, L"SuperCombo");
    printf("the programs' procedures were called: %d %d\n", bar_calls > 0, combo_calls > 0);
    {
        /* A plain window is no combo box, whatever its extra bytes hold. */
        WNDCLASSW xc = {0};
        xc.lpfnWndProc = DefWindowProcW;
        xc.lpszClassName = L"NotABar";
        xc.cbWndExtra = 16;
        RegisterClassW(&xc);
        HWND x = CreateWindowExW(0, L"NotABar", L"", WS_CHILD, 0, 0, 10, 10, p, NULL, NULL, NULL);
        SetWindowLongPtrW(x, 0, (LONG_PTR)0x1234);
        COMBOBOXINFO ci = {sizeof ci};
        SetLastError(0);
        int ok = GetComboBoxInfo(x, &ci);
        printf("GetComboBoxInfo of a plain window: %d (error %lu)\n", ok, GetLastError());
        DestroyWindow(x);
    }
    DestroyWindow(p);
    return 0;
}
