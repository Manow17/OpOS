/* FindText and ReplaceText: the modeless dialogs' controls (classes, ids,
   styles, texts, states and rectangles: the dialogs use "MS Shell Dlg"
   8, whose dialog units both systems compute the same), the focus, what
   the owner gets with FINDMSGSTRING for each button (flags and texts),
   Find Next enabled by the text, Cancel and WM_CLOSE (FR_DIALOGTERM),
   FR_DIALOGTERM kept when the FINDREPLACE is used again, the hide and
   disable flags, a hook, a hook that destroys the dialog in
   WM_INITDIALOG (FindText returns NULL with no error, and the heap stays
   whole), the ANSI calls and the errors and their order.
   Buttons are pressed with WM_COMMAND, as a click sends it. */
// libs: user32 comdlg32
#define _CRT_SECURE_NO_WARNINGS
#define UNICODE
#include <windows.h>
#include <commdlg.h>
#include <dlgs.h>
#include <stdio.h>
#include <stdlib.h>

static UINT findmsg;
static HWND owner, dlg;
static FINDREPLACEW fr;
static wchar_t what[80], with[80];
static int ansi;

static UINT_PTR CALLBACK destroying_hook(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_INITDIALOG) {
        DestroyWindow(h);
        return TRUE;
    }
    return 0;
}

static void list(HWND d)
{
    wchar_t t[128];
    GetWindowTextW(d, t, 128);
    RECT wr;
    GetClientRect(d, &wr);
    printf(" dialog '%ls' style %08lx ex %08lx client %ld x %ld owned %d\n", t, GetWindowLongW(d, GWL_STYLE), GetWindowLongW(d, GWL_EXSTYLE), wr.right,
           wr.bottom, GetWindow(d, GW_OWNER) == owner);
    for (HWND c = GetWindow(d, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT)) {
        wchar_t cls[32];
        GetClassNameW(c, cls, 32);
        GetWindowTextW(c, t, 128);
        RECT r;
        GetWindowRect(c, &r);
        MapWindowPoints(NULL, d, (POINT *)&r, 2);
        printf("  %ls id %#x style %08lx ex %08lx visible %d enabled %d checked %d text '%ls' %ld,%ld,%ld,%ld\n", cls, GetDlgCtrlID(c),
               GetWindowLongW(c, GWL_STYLE), GetWindowLongW(c, GWL_EXSTYLE), IsWindowVisible(c), IsWindowEnabled(c),
               (int)SendMessageW(c, BM_GETCHECK, 0, 0), t, r.left, r.top, r.right, r.bottom);
    }
    printf("  focus %#x\n", GetDlgCtrlID(GetFocus()));
}

static LRESULT CALLBACK wp(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == findmsg) {
        if (ansi) {
            FINDREPLACEA *f = (FINDREPLACEA *)l;
            printf("  FINDMSGSTRING (A) wParam %d flags %08lx what '%s' with '%s'\n", (int)w, f->Flags, f->lpstrFindWhat,
                   f->lpstrReplaceWith ? f->lpstrReplaceWith : "-");
        } else {
            FINDREPLACEW *f = (FINDREPLACEW *)l;
            printf("  FINDMSGSTRING wParam %d ours %d flags %08lx what '%ls' with '%ls'\n", (int)w, f == &fr, f->Flags, f->lpstrFindWhat,
                   f->lpstrReplaceWith ? f->lpstrReplaceWith : L"-");
        }
        return 0;
    }
    return DefWindowProcW(h, m, w, l);
}

static void pump(void)
{
    MSG m;
    while (PeekMessageW(&m, NULL, 0, 0, PM_REMOVE)) {
        if (!dlg || !IsWindow(dlg) || !IsDialogMessageW(dlg, &m)) {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

static void click(int id)
{
    printf(" press %#x (enabled %d)\n", id, IsWindowEnabled(GetDlgItem(dlg, id)));
    SendMessageW(dlg, WM_COMMAND, MAKEWPARAM(id, BN_CLICKED), (LPARAM)GetDlgItem(dlg, id));
    pump();
}

static int hooked;

static UINT_PTR CALLBACK hook(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_INITDIALOG)
        printf("  hook: WM_INITDIALOG lParam ours %d lCustData %lld\n", l == (LPARAM)&fr, (long long)((FINDREPLACEW *)l)->lCustData);
    if (m == WM_COMMAND && LOWORD(w) == IDOK && hooked++ == 0) {
        printf("  hook: takes the first Find Next\n");
        return TRUE;
    }
    return 0;
}

static void reset(DWORD flags, const wchar_t *w0)
{
    memset(&fr, 0, sizeof fr);
    fr.lStructSize = sizeof fr;
    fr.hwndOwner = owner;
    wcscpy(what, w0);
    wcscpy(with, L"new");
    fr.lpstrFindWhat = what;
    fr.wFindWhatLen = 80;
    fr.lpstrReplaceWith = with;
    fr.wReplaceWithLen = 80;
    fr.Flags = flags;
}

int main(void)
{
    findmsg = RegisterWindowMessageW(FINDMSGSTRINGW);
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = wp;
    wc.lpszClassName = L"FindOwner";
    RegisterClassW(&wc);
    owner = CreateWindowW(L"FindOwner", L"owner", WS_OVERLAPPEDWINDOW, 0, 0, 300, 200, NULL, NULL, NULL, NULL);

    reset(FR_DOWN, L"abc");
    dlg = FindTextW(&fr);
    printf("FindText -> %d error %#lx\n", dlg != NULL, CommDlgExtendedError());
    list(dlg);
    pump();
    click(IDOK);
    CheckDlgButton(dlg, chx2, 1);
    SendMessageW(dlg, WM_COMMAND, MAKEWPARAM(chx2, BN_CLICKED), (LPARAM)GetDlgItem(dlg, chx2));
    CheckDlgButton(dlg, chx1, 1);
    SendMessageW(dlg, WM_COMMAND, MAKEWPARAM(chx1, BN_CLICKED), (LPARAM)GetDlgItem(dlg, chx1));
    CheckRadioButton(dlg, rad1, rad2, rad1);
    SendMessageW(dlg, WM_COMMAND, MAKEWPARAM(rad1, BN_CLICKED), (LPARAM)GetDlgItem(dlg, rad1));
    printf(" flags after the boxes changed %08lx\n", fr.Flags);
    click(IDOK);
    SetDlgItemTextW(dlg, edt1, L"");
    pump();
    printf(" empty: Find Next enabled %d, flags %08lx\n", IsWindowEnabled(GetDlgItem(dlg, IDOK)), fr.Flags);
    SetDlgItemTextW(dlg, edt1, L"xyz");
    pump();
    printf(" xyz: Find Next enabled %d, lpstrFindWhat '%ls'\n", IsWindowEnabled(GetDlgItem(dlg, IDOK)), what);
    click(IDOK);
    click(IDCANCEL);
    printf(" after Cancel: window %d flags %08lx\n", IsWindow(dlg), fr.Flags);
    dlg = FindTextW(&fr);
    printf("FindText again with the same FINDREPLACE (FR_DIALOGTERM still set) -> %d\n", dlg != NULL);
    click(IDOK);
    click(IDCANCEL);

    reset(FR_MATCHCASE | FR_HIDEWHOLEWORD, L"");
    dlg = ReplaceTextW(&fr);
    printf("ReplaceText -> %d error %#lx\n", dlg != NULL, CommDlgExtendedError());
    list(dlg);
    pump();
    SetDlgItemTextW(dlg, edt1, L"old");
    pump();
    printf(" Find Next, Replace, Replace All enabled %d %d %d\n", IsWindowEnabled(GetDlgItem(dlg, IDOK)), IsWindowEnabled(GetDlgItem(dlg, psh1)),
           IsWindowEnabled(GetDlgItem(dlg, psh2)));
    click(IDOK);
    click(psh1);
    SetDlgItemTextW(dlg, edt2, L"other");
    click(psh2);
    SendMessageW(dlg, WM_CLOSE, 0, 0);
    pump();
    printf(" after WM_CLOSE: window %d flags %08lx\n", IsWindow(dlg), fr.Flags);

    reset(FR_NOUPDOWN | FR_NOMATCHCASE | FR_HIDEWHOLEWORD | FR_WHOLEWORD, L"q");
    dlg = FindTextW(&fr);
    printf("FindText with FR_NOUPDOWN, FR_NOMATCHCASE, FR_HIDEWHOLEWORD -> %d\n", dlg != NULL);
    list(dlg);
    click(IDOK);
    click(IDCANCEL);

    reset(FR_HIDEUPDOWN | FR_HIDEMATCHCASE | FR_NOWHOLEWORD | FR_SHOWHELP, L"q");
    dlg = FindTextW(&fr);
    printf("FindText with FR_HIDEUPDOWN, FR_HIDEMATCHCASE, FR_NOWHOLEWORD, FR_SHOWHELP -> %d\n", dlg != NULL);
    list(dlg);
    click(IDCANCEL);

    reset(FR_DOWN | FR_ENABLEHOOK, L"hooked");
    fr.lpfnHook = hook;
    fr.lCustData = 77;
    dlg = FindTextW(&fr);
    printf("FindText with a hook -> %d\n", dlg != NULL);
    click(IDOK);
    click(IDOK);
    click(IDCANCEL);

    {
        static char wa[16] = "Abc", wb[16] = "Def";
        FINDREPLACEA a = {0};
        a.lStructSize = sizeof a;
        a.hwndOwner = owner;
        a.lpstrFindWhat = wa;
        a.wFindWhatLen = 16;
        a.lpstrReplaceWith = wb;
        a.wReplaceWithLen = 16;
        ansi = 1;
        dlg = ReplaceTextA(&a);
        printf("ReplaceTextA -> %d\n", dlg != NULL);
        SetDlgItemTextA(dlg, edt1, "long text that does not fit");
        click(psh2);
        click(IDCANCEL);
        ansi = 0;
    }

    FINDREPLACEW bad;
    HWND r;
    reset(FR_DOWN | FR_ENABLEHOOK, L"x");
    bad = fr;
    bad.lpfnHook = destroying_hook;
    r = FindTextW(&bad);
    printf("a hook that destroys the dialog in WM_INITDIALOG -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    for (int i = 0; i < 64; i++)
        free(malloc(48 + i));
    printf("  the heap after it: %d\n", HeapValidate(GetProcessHeap(), 0, NULL));
    reset(FR_DOWN, L"x");
    bad = fr;
    bad.lStructSize = 10;
    r = FindTextW(&bad);
    printf("lStructSize 10 -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    bad = fr;
    bad.wFindWhatLen = 0;
    r = FindTextW(&bad);
    printf("wFindWhatLen 0 -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    bad = fr;
    bad.hwndOwner = NULL;
    r = FindTextW(&bad);
    printf("no owner -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    bad = fr;
    bad.lpstrFindWhat = NULL;
    r = ReplaceTextW(&bad);
    printf("lpstrFindWhat NULL -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    /* The order of the checks: the owner comes right after the size. */
    bad = fr;
    bad.hwndOwner = (HWND)0x1234;
    bad.wFindWhatLen = 0;
    r = FindTextW(&bad);
    printf("a bad owner and wFindWhatLen 0 -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    bad = fr;
    bad.hwndOwner = (HWND)0x1234;
    bad.Flags |= FR_ENABLEHOOK;
    bad.lpfnHook = NULL;
    r = FindTextW(&bad);
    printf("a bad owner and FR_ENABLEHOOK without a hook -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    bad = fr;
    bad.hwndOwner = (HWND)0x1234;
    bad.lpstrFindWhat = NULL;
    r = FindTextW(&bad);
    printf("a bad owner and lpstrFindWhat NULL -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    bad = fr;
    bad.wFindWhatLen = 0;
    bad.Flags |= FR_ENABLEHOOK;
    bad.lpfnHook = NULL;
    r = FindTextW(&bad);
    printf("wFindWhatLen 0 and FR_ENABLEHOOK without a hook -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    bad = fr;
    bad.lStructSize = 10;
    bad.wFindWhatLen = 0;
    r = FindTextW(&bad);
    printf("lStructSize 10 and wFindWhatLen 0 -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    bad = fr;
    bad.Flags |= FR_ENABLEHOOK;
    bad.lpfnHook = NULL;
    r = FindTextW(&bad);
    printf("FR_ENABLEHOOK without a hook -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    bad = fr;
    bad.wReplaceWithLen = 0;
    r = ReplaceTextW(&bad);
    printf("wReplaceWithLen 0 -> %d error %#lx\n", r != NULL, CommDlgExtendedError());
    if (r)
        DestroyWindow(r);
    DestroyWindow(owner);
    return 0;
}
