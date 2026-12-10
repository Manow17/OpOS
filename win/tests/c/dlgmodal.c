/* Modal dialogs (DialogBoxIndirectParam): the owner disabled before the
   dialog is made and enabled again by EndDialog, the dialog shown only
   when the queue is first empty, WM_ENTERIDLE to the owner (not with
   DS_NOIDLEMSG), IsDialogMessage in the loop (Escape), EndDialog (twice:
   the second result wins; in WM_INITDIALOG: never shown), WM_QUIT (ends
   the loop and is posted again), a dialog destroyed by its procedure, an
   owner that is a child window or already disabled, and no owner. Every
   dialog is closed by the program. */
// libs: user32 gdi32
#include "helpers/dlglog.h"

static HWND owner, top, dlg;
static int mode, idles;

/* Whether the owner is enabled (-1 without one, leaving the last error alone). */
static int en(void)
{
    return top ? IsWindowEnabled(top) : -1;
}

static void say(const char *who, HWND h, const char *what)
{
    printf("  %s %s %s\n", who, dl_nm(h), what);
}

static LRESULT CALLBACK ownerproc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_ENABLE)
        printf("  owner %s WM_ENABLE %d\n", dl_nm(h), (int)wp);
    if (m == WM_ENTERIDLE) {
        if (idles++ == 0) {
            printf("  owner %s WM_ENTERIDLE %d %s (dialog visible %d, owner enabled %d)\n", dl_nm(h), (int)wp, (HWND)lp == dlg ? "dialog" : "other",
                   IsWindowVisible(dlg), en());
            PostMessageW(dlg, WM_USER + 2, 0, 0);
        }
    }
    return DefWindowProcW(h, m, wp, lp);
}

static INT_PTR CALLBACK dproc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    switch (m) {
    case WM_INITDIALOG:
        dlg = h;
        printf("  dialog WM_INITDIALOG %lld (owner enabled %d, visible %d, owner %s)\n", (long long)lp, en(), IsWindowVisible(h),
               dl_nm(GetWindow(h, GW_OWNER)));
        if (mode == 1) {
            printf("  EndDialog in WM_INITDIALOG: %d\n", EndDialog(h, 5));
            return TRUE;
        }
        if (mode == 2)
            SetTimer(h, 1, 30, NULL);
        else
            PostMessageW(h, WM_USER + 1, 0, 0);
        return TRUE;
    case WM_SHOWWINDOW:
        printf("  dialog WM_SHOWWINDOW %d\n", (int)wp);
        break;
    case WM_TIMER:
        KillTimer(h, 1);
        printf("  dialog WM_TIMER (owner idles %d)\n", idles);
        EndDialog(h, 77);
        break;
    case WM_USER + 1:
        printf("  dialog WM_USER+1 (visible %d)\n", IsWindowVisible(h));
        if (mode == 3) {
            /* Escape, as a key message for the loop's IsDialogMessage. */
            HWND f = GetFocus();
            printf("  posting Escape to %s\n", dl_nm(f));
            PostMessageW(f ? f : h, WM_KEYDOWN, VK_ESCAPE, 1 | (MapVirtualKeyW(VK_ESCAPE, 0) << 16));
        }
        if (mode == 4) {
            printf("  PostQuitMessage(9)\n");
            PostQuitMessage(9);
        }
        if (mode == 5) {
            printf("  DestroyWindow: %d\n", DestroyWindow(h));
        }
        break;
    case WM_USER + 2: {
        BOOL a = EndDialog(h, 42);
        int vis = IsWindowVisible(h), on = en();
        BOOL b = EndDialog(h, 43);
        printf("  dialog WM_USER+2: EndDialog %d (visible %d, owner enabled %d), again %d\n", a, vis, on, b);
        break;
    }
    case WM_COMMAND:
        printf("  dialog WM_COMMAND id %d code %d\n", LOWORD(wp), HIWORD(wp));
        if (LOWORD(wp) == IDCANCEL)
            EndDialog(h, IDCANCEL);
        break;
    case WM_DESTROY:
        printf("  dialog WM_DESTROY (owner enabled %d)\n", en());
        break;
    }
    return FALSE;
}

static void run(const char *what, int m, DWORD style, HWND parent)
{
    printf("== %s\n", what);
    mode = m;
    idles = 0;
    dlg = NULL;
    dl_head(WS_POPUP | WS_CAPTION | DS_MODALFRAME | DS_SETFONT | style, 0, 0, 0, 120, 60, NULL, NULL, L"Modal", 8, L"Op Sans");
    dl_item(WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON, 0, 5, 40, 50, 14, IDOK, DL_BUTTON, L"OK");
    dl_item(WS_CHILD | WS_VISIBLE | WS_TABSTOP, 0, 60, 40, 50, 14, IDCANCEL, DL_BUTTON, L"Cancel");
    SetLastError(0);
    INT_PTR r = DialogBoxIndirectParamW(GetModuleHandleW(NULL), (DLGTEMPLATE *)dl_tpl, parent, dproc, 1234);
    DWORD e = GetLastError();
    printf("  DialogBox returned %lld (error %lu); dialog exists %d, owner enabled %d, owner idles %s\n", (long long)r, e, IsWindow(dlg), en(),
           idles ? "some" : "none");
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    dl_fonts();
    dl_watchdog(20000);
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = ownerproc;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"Owner";
    RegisterClassW(&wc);
    top = owner = CreateWindowW(L"Owner", L"owner", WS_OVERLAPPEDWINDOW, 50, 50, 300, 200, NULL, NULL, wc.hInstance, NULL);

    run("ended from the loop", 0, 0, owner);
    run("EndDialog in WM_INITDIALOG", 1, 0, owner);
    run("DS_NOIDLEMSG", 2, DS_NOIDLEMSG, owner);
    run("Escape through the loop", 3, 0, owner);

    run("WM_QUIT", 4, 0, owner);
    {
        MSG m;
        BOOL got = PeekMessageW(&m, NULL, WM_QUIT, WM_QUIT, PM_REMOVE);
        printf("  WM_QUIT in the queue afterwards: %d wParam %lld\n", got, got ? (long long)m.wParam : 0LL);
        if (dlg && IsWindow(dlg))
            DestroyWindow(dlg);
        EnableWindow(owner, TRUE);
    }
    run("destroyed by its procedure", 5, 0, owner);
    EnableWindow(owner, TRUE);

    HWND kid = CreateWindowW(L"Owner", L"kid", WS_CHILD | WS_VISIBLE, 0, 0, 50, 50, owner, (HMENU)7, wc.hInstance, NULL);
    run("a child window as the parent", 0, 0, kid);
    printf("  child enabled %d\n", IsWindowEnabled(kid));

    EnableWindow(owner, FALSE);
    run("an owner already disabled", 0, 0, owner);
    EnableWindow(owner, TRUE);

    top = NULL;
    run("no owner (ended by a timer)", 2, 0, NULL);

    SetLastError(0);
    INT_PTR r = DialogBoxIndirectParamW(GetModuleHandleW(NULL), (DLGTEMPLATE *)dl_tpl, (HWND)(ULONG_PTR)0x123456, dproc, 0);
    DWORD e = GetLastError();
    printf("== a parent that is not a window: %lld (error %lu)\n", (long long)r, e);

    DestroyWindow(owner);
    return 0;
}
