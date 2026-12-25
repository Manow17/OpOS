/* What DefWindowProc answers to each message below WM_USER whose parameters
   are both 0, for a message-only window without a frame (Windows gives its
   frame the look before themes, which OpOS does not have): the answers that
   are not 0. Left out are messages that take a pointer, end the window,
   start a menu or a move, whose answer is a handle, or that no header
   names. */
// libs: user32
#include <windows.h>
#include <stdio.h>

static BOOL left_out(UINT m)
{
    static const UINT list[] = {
        WM_CREATE, WM_DESTROY, WM_SETTEXT, WM_GETTEXT, WM_PAINT, WM_CLOSE, WM_ERASEBKGND, WM_SYSCOLORCHANGE, WM_GETMINMAXINFO, WM_DRAWITEM,
        WM_MEASUREITEM, WM_DELETEITEM, WM_COMPAREITEM, WM_WINDOWPOSCHANGING, WM_WINDOWPOSCHANGED, WM_COPYDATA, WM_HELP, WM_CONTEXTMENU,
        WM_STYLECHANGING, WM_STYLECHANGED, WM_GETICON, WM_SETICON, WM_NCCREATE, WM_NCDESTROY, WM_NCCALCSIZE, WM_NCPAINT, WM_SETCURSOR,
        WM_SYSCOMMAND, WM_INITDIALOG, WM_SIZING, WM_MOVING, WM_MDICREATE, WM_PRINT, WM_PRINTCLIENT, WM_RENDERFORMAT, WM_RENDERALLFORMATS,
    };
    if (m == 0x19 || m == 0x3B || m == 0x8B || m >= 0x90 && m <= 0x95 || m >= 0xAE && m <= 0xAF || m == 0x22A || m == 0x24D || m == 0x31B)
        return TRUE;
    if (m >= WM_CTLCOLORMSGBOX && m <= WM_CTLCOLORSTATIC)
        return TRUE;
    for (int i = 0; i < (int)(sizeof list / sizeof *list); i++)
        if (list[i] == m)
            return TRUE;
    return FALSE;
}

int main(void)
{
    WNDCLASSW c = {0};
    HWND h;
    c.lpfnWndProc = DefWindowProcW;
    c.lpszClassName = L"default";
    RegisterClassW(&c);
    h = CreateWindowExW(0, L"default", L"", WS_POPUP, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
    printf("window %d\n", h != NULL);
    for (UINT m = 0; m < WM_USER; m++) {
        LRESULT w, a;
        if (left_out(m))
            continue;
        w = DefWindowProcW(h, m, 0, 0);
        a = DefWindowProcA(h, m, 0, 0);
        if (w || a)
            printf("%03x: %lld %lld\n", m, (long long)w, (long long)a);
    }
    printf("window %d\n", IsWindow(h));
    DestroyWindow(h);
    return 0;
}
