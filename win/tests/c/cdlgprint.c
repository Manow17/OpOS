/* PrintDlg and PageSetupDlg with no printer installed: the errors and
   their order, the message box offering to install a printer (its
   caption, the owner's text or "Printing Error", its text and buttons;
   No is pressed), PD_NOWARNING and PSD_NOWARNING, the hooks and
   templates checked after it, that the structures are left as they were,
   and the ANSI calls. Windows 11 gives PrintDlg without a hook or a
   template to its modern print dialog, which waits on the print spooler:
   the cases here have one, except those that fail before any dialog.
   A host that has a printer cannot answer these (PD_RETURNDEFAULT then
   succeeds): the test says so and is not compared. */
// libs: user32 comdlg32
#define _CRT_SECURE_NO_WARNINGS
#define UNICODE
#include <windows.h>
#include <commdlg.h>
#include <stdio.h>
#include <string.h>

static HWND named, unnamed;

static BOOL CALLBACK findbox(HWND h, LPARAM lp)
{
    wchar_t c[16];
    GetClassNameW(h, c, 16);
    if (!wcscmp(c, L"#32770") && IsWindowVisible(h)) {
        *(HWND *)lp = h;
        return FALSE;
    }
    return TRUE;
}

static HWND no;

static BOOL CALLBACK kid(HWND c, LPARAM lp)
{
    wchar_t cl[32], t[300];
    GetClassNameW(c, cl, 32);
    GetWindowTextW(c, t, 300);
    if (!wcscmp(cl, L"Button")) {
        printf(" button '%ls'%s", t, GetWindowLongW(c, GWL_STYLE) & BS_DEFPUSHBUTTON ? " (default)" : "");
        if (GetDlgCtrlID(c) == IDNO)
            no = c;
    } else if (t[0])
        printf(" '%ls'", t);
    return TRUE;
}

static void CALLBACK tick(HWND hw, UINT m, UINT_PTR id, DWORD t)
{
    HWND box = NULL;
    EnumThreadWindows(GetCurrentThreadId(), findbox, (LPARAM)&box);
    if (!box)
        return;
    wchar_t c[64];
    GetWindowTextW(box, c, 64);
    printf("  box '%ls':", c);
    no = NULL;
    EnumChildWindows(box, kid, 0);
    printf("\n");
    if (no)
        PostMessageW(box, WM_COMMAND, MAKEWPARAM(IDNO, BN_CLICKED), (LPARAM)no);
}

static UINT_PTR CALLBACK hook(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_INITDIALOG)
        printf("  hook: WM_INITDIALOG\n");
    return 0;
}

static void pd(const char *what, HWND owner, DWORD flags, int size, int hooked, WORD from, WORD to, WORD min, WORD max, HGLOBAL devmode, const wchar_t *tpl)
{
    PRINTDLGW p;
    memset(&p, 0, sizeof p);
    p.lStructSize = size ? size : sizeof p;
    p.hwndOwner = owner;
    p.Flags = flags;
    p.nFromPage = from;
    p.nToPage = to;
    p.nMinPage = min;
    p.nMaxPage = max;
    p.nCopies = 3;
    p.hDevMode = devmode;
    p.hInstance = GetModuleHandleW(NULL);
    p.lpPrintTemplateName = tpl;
    p.lpSetupTemplateName = tpl;
    if (hooked) {
        p.lpfnPrintHook = hook;
        p.lpfnSetupHook = hook;
    }
    printf("PrintDlg: %s\n", what);
    BOOL r = PrintDlgW(&p);
    DWORD e = CommDlgExtendedError();
    printf(" = %d error %lx; flags %08lx pages %u-%u of %u-%u copies %u dc %d devmode %d devnames %d\n", r, e, p.Flags, p.nFromPage, p.nToPage, p.nMinPage,
           p.nMaxPage, p.nCopies, p.hDC != NULL, p.hDevMode != NULL, p.hDevNames != NULL);
}

static void psd(const char *what, HWND owner, DWORD flags, int size, int setup_hook, int paint_hook, int margin, int min, HGLOBAL devnames, const wchar_t *tpl)
{
    PAGESETUPDLGW p;
    memset(&p, 0, sizeof p);
    p.lStructSize = size ? size : sizeof p;
    p.hwndOwner = owner;
    p.Flags = flags;
    SetRect(&p.rtMargin, margin, margin, margin, margin);
    SetRect(&p.rtMinMargin, min, min, min, min);
    p.hDevNames = devnames;
    p.hInstance = GetModuleHandleW(NULL);
    p.lpPageSetupTemplateName = tpl;
    if (setup_hook)
        p.lpfnPageSetupHook = hook;
    if (paint_hook)
        p.lpfnPagePaintHook = (LPPAGEPAINTHOOK)hook;
    printf("PageSetupDlg: %s\n", what);
    BOOL r = PageSetupDlgW(&p);
    DWORD e = CommDlgExtendedError();
    printf(" = %d error %lx; flags %08lx paper %ld x %ld margins %ld,%ld,%ld,%ld devmode %d devnames %d\n", r, e, p.Flags, p.ptPaperSize.x, p.ptPaperSize.y,
           p.rtMargin.left, p.rtMargin.top, p.rtMargin.right, p.rtMargin.bottom, p.hDevMode != NULL, p.hDevNames != NULL);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    {
        PRINTDLGW p;
        memset(&p, 0, sizeof p);
        p.lStructSize = sizeof p;
        p.Flags = PD_RETURNDEFAULT;
        if (PrintDlgW(&p)) {
            fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: this host has a printer\n");
            return 0;
        }
    }
    named = CreateWindowW(L"STATIC", L"Owner", WS_OVERLAPPEDWINDOW, 0, 0, 200, 100, NULL, NULL, NULL, NULL);
    unnamed = CreateWindowW(L"STATIC", L"", WS_OVERLAPPEDWINDOW, 0, 0, 200, 100, NULL, NULL, NULL, NULL);
    SetTimer(NULL, 0, 30, tick);
    HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE, 64);

    {
        BOOL r = PrintDlgW(NULL);
        DWORD e = CommDlgExtendedError();
        printf("PrintDlg NULL: %d error %lx\n", r, e);
    }
    pd("size - 1", named, PD_ENABLEPRINTHOOK, sizeof(PRINTDLGW) - 1, 1, 0, 0, 0, 0, NULL, NULL);
    pd("PD_RETURNDEFAULT", named, PD_RETURNDEFAULT, 0, 0, 0, 0, 0, 0, NULL, NULL);
    pd("PD_RETURNDEFAULT with hDevMode", named, PD_RETURNDEFAULT, 0, 0, 0, 0, 0, 0, g, NULL);
    pd("PD_RETURNDEFAULT, print hook NULL", named, PD_RETURNDEFAULT | PD_ENABLEPRINTHOOK, 0, 0, 0, 0, 0, 0, NULL, NULL);
    pd("PD_PAGENUMS, min above max", named, PD_PAGENUMS, 0, 0, 1, 1, 5, 2, NULL, NULL);
    pd("PD_PAGENUMS, to above max", named, PD_PAGENUMS, 0, 0, 1, 9, 1, 5, NULL, NULL);
    pd("PD_PAGENUMS, min above max, hooked", named, PD_PAGENUMS | PD_ENABLEPRINTHOOK, 0, 1, 1, 1, 5, 2, NULL, NULL);
    pd("hooked, owner 'Owner'", named, PD_ENABLEPRINTHOOK | PD_ALLPAGES, 0, 1, 1, 3, 1, 9, NULL, NULL);
    pd("hooked, owner without text", unnamed, PD_ENABLEPRINTHOOK, 0, 1, 0, 0, 0, 0, NULL, NULL);
    pd("hooked, no owner", NULL, PD_ENABLEPRINTHOOK, 0, 1, 0, 0, 0, 0, NULL, NULL);
    pd("hooked, PD_NOWARNING", named, PD_ENABLEPRINTHOOK | PD_NOWARNING, 0, 1, 0, 0, 0, 0, NULL, NULL);
    pd("print hook NULL", named, PD_ENABLEPRINTHOOK, 0, 0, 0, 0, 0, 0, NULL, NULL);
    pd("print hook NULL, PD_NOWARNING", named, PD_ENABLEPRINTHOOK | PD_NOWARNING, 0, 0, 0, 0, 0, 0, NULL, NULL);
    pd("PD_PRINTSETUP, setup hook NULL", named, PD_PRINTSETUP | PD_ENABLESETUPHOOK, 0, 0, 0, 0, 0, 0, NULL, NULL);
    pd("hooked, template missing", named, PD_ENABLEPRINTHOOK | PD_ENABLEPRINTTEMPLATE | PD_NOWARNING, 0, 1, 0, 0, 0, 0, NULL, L"NOPE");
    pd("hooked, template handle NULL", named, PD_ENABLEPRINTHOOK | PD_ENABLEPRINTTEMPLATEHANDLE | PD_NOWARNING, 0, 1, 0, 0, 0, 0, NULL, NULL);
    {
        PRINTDLGA p;
        memset(&p, 0, sizeof p);
        p.lStructSize = sizeof p;
        p.hwndOwner = named;
        p.Flags = PD_ENABLEPRINTHOOK;
        p.lpfnPrintHook = hook;
        printf("PrintDlgA: hooked\n");
        BOOL r = PrintDlgA(&p);
        DWORD e = CommDlgExtendedError();
        printf(" = %d error %lx\n", r, e);
    }

    {
        BOOL r = PageSetupDlgW(NULL);
        DWORD e = CommDlgExtendedError();
        printf("PageSetupDlg NULL: %d error %lx\n", r, e);
    }
    psd("size - 1", named, 0, sizeof(PAGESETUPDLGW) - 1, 0, 0, 0, 0, NULL, NULL);
    psd("margins below the minimum", named, PSD_MARGINS | PSD_MINMARGINS, 0, 0, 0, 500, 600, NULL, NULL);
    psd("margins below the minimum, setup hook NULL", named, PSD_MARGINS | PSD_MINMARGINS | PSD_ENABLEPAGESETUPHOOK, 0, 0, 0, 500, 600, NULL, NULL);
    psd("margins below a minimum not given", named, PSD_MARGINS, 0, 0, 0, 500, 600, NULL, NULL);
    psd("both units", named, PSD_INHUNDREDTHSOFMILLIMETERS | PSD_INTHOUSANDTHSOFINCHES, 0, 0, 0, 0, 0, NULL, NULL);
    psd("PSD_RETURNDEFAULT with hDevNames", named, PSD_RETURNDEFAULT, 0, 0, 0, 0, 0, g, NULL);
    psd("setup hook NULL", named, PSD_ENABLEPAGESETUPHOOK, 0, 0, 0, 0, 0, NULL, NULL);
    psd("paint hook NULL", named, PSD_ENABLEPAGEPAINTHOOK, 0, 0, 0, 0, 0, NULL, NULL);
    psd("PSD_RETURNDEFAULT", named, PSD_RETURNDEFAULT, 0, 0, 0, 0, 0, NULL, NULL);
    psd("plain, owner 'Owner'", named, PSD_MARGINS, 0, 0, 0, 1000, 0, NULL, NULL);
    psd("plain, no owner", NULL, 0, 0, 0, 0, 0, 0, NULL, NULL);
    psd("hooked, PSD_NOWARNING", named, PSD_ENABLEPAGESETUPHOOK | PSD_ENABLEPAGEPAINTHOOK | PSD_NOWARNING, 0, 1, 1, 0, 0, NULL, NULL);
    psd("template missing", named, PSD_ENABLEPAGESETUPTEMPLATE | PSD_NOWARNING, 0, 0, 0, 0, 0, NULL, L"NOPE");
    psd("template handle NULL", named, PSD_ENABLEPAGESETUPTEMPLATEHANDLE | PSD_NOWARNING, 0, 0, 0, 0, 0, NULL, NULL);
    {
        PAGESETUPDLGA p;
        memset(&p, 0, sizeof p);
        p.lStructSize = sizeof p;
        p.hwndOwner = unnamed;
        printf("PageSetupDlgA: plain\n");
        BOOL r = PageSetupDlgA(&p);
        DWORD e = CommDlgExtendedError();
        printf(" = %d error %lx\n", r, e);
    }
    return 0;
}
