/* ChooseColor: the dialog's controls (classes, ids, styles, states, texts
   and rectangles, compact and fully open), the basic colours (each cell
   clicked, its colour read from the Red, Green and Blue boxes), the
   cells' edges, what Hue, Sat and Lum say for colours typed into Red,
   Green and Blue and the other way round, numbers out of range and not
   numbers, clicks in the spectrum and the luminosity bar, "Add to Custom
   Colors" and the custom cells, CC_RGBINIT, OK and Cancel, the hook's
   COLOROKSTRING (refusing once) and SETRGBSTRING, the ANSI call, and the
   errors. (Whether a control is visible or enabled is in its style;
   Windows has not shown the dialog yet when the first posted message
   comes.) The dialog is driven from its hook: messages posted to it run
   each step once it shows; clicks are WM_LBUTTONDOWN and WM_LBUTTONUP to
   the dialog, as the statics pass the mouse on. */
// libs: user32 comdlg32
#define _CRT_SECURE_NO_WARNINGS
#define UNICODE
#include <windows.h>
#include <commdlg.h>
#include <colordlg.h>
#include <stdio.h>
#include <string.h>

#define STEP (WM_APP + 1)

static int mode, refuse;
static UINT okmsg, setrgb;
static COLORREF cust[16];

static void controls(HWND d)
{
    wchar_t t[128];
    RECT cr;
    GetWindowTextW(d, t, 128);
    GetClientRect(d, &cr);
    printf(" dialog '%ls' style %08lx ex %08lx client %ld x %ld\n", t, GetWindowLongW(d, GWL_STYLE), GetWindowLongW(d, GWL_EXSTYLE), cr.right, cr.bottom);
    for (HWND c = GetWindow(d, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT)) {
        wchar_t cls[32];
        RECT r;
        GetClassNameW(c, cls, 32);
        GetWindowTextW(c, t, 128);
        GetWindowRect(c, &r);
        MapWindowPoints(NULL, d, (POINT *)&r, 2);
        printf("  %ls id %d style %08lx ex %08lx text '%ls' %ld,%ld,%ld,%ld\n", cls, GetDlgCtrlID(c), GetWindowLongW(c, GWL_STYLE),
               GetWindowLongW(c, GWL_EXSTYLE), t, r.left, r.top, r.right, r.bottom);
    }
}

static void boxes(HWND h, const char *what)
{
    wchar_t t[6][16];
    int ids[] = {COLOR_HUE, COLOR_SAT, COLOR_LUM, COLOR_RED, COLOR_GREEN, COLOR_BLUE};
    for (int i = 0; i < 6; i++)
        GetDlgItemTextW(h, ids[i], t[i], 16);
    printf("  %s: hsl '%ls' '%ls' '%ls' rgb '%ls' '%ls' '%ls'\n", what, t[0], t[1], t[2], t[3], t[4], t[5]);
}

static int val(HWND h, int id)
{
    wchar_t t[8];
    GetDlgItemTextW(h, id, t, 8);
    return _wtoi(t);
}

static void click(HWND h, int id, int x, int y)
{
    RECT r;
    GetWindowRect(GetDlgItem(h, id), &r);
    MapWindowPoints(NULL, h, (POINT *)&r, 2);
    LPARAM lp = MAKELPARAM(r.left + x, r.top + y);
    SendMessageW(h, WM_LBUTTONDOWN, MK_LBUTTON, lp);
    SendMessageW(h, WM_LBUTTONUP, 0, lp);
}

static void steps(HWND h)
{
    if (mode == 1) {
        controls(h);
        boxes(h, "start");
        printf("  basic colours:\n");
        for (int r = 0; r < 6; r++) {
            printf("   ");
            for (int c = 0; c < 8; c++) {
                click(h, COLOR_BOX1, c * 26 + 13, r * 22 + 11);
                printf(" %02x%02x%02x", val(h, COLOR_RED), val(h, COLOR_GREEN), val(h, COLOR_BLUE));
            }
            printf("\n");
        }
        /* Where the cells start and end: across the first row, down the
           first column (a click between cells changes nothing). */
        int last = -1;
        printf("  across:");
        for (int x = 0; x < 64; x++) {
            SetDlgItemTextW(h, COLOR_RED, L"1");
            click(h, COLOR_BOX1, x, 11);
            int v = val(h, COLOR_RED) * 65536 + val(h, COLOR_GREEN) * 256 + val(h, COLOR_BLUE);
            if (v != last)
                printf(" %d:%06x", x, v);
            last = v;
        }
        printf("\n  down:");
        last = -1;
        for (int y = 0; y < 50; y++) {
            SetDlgItemTextW(h, COLOR_RED, L"1");
            click(h, COLOR_BOX1, 13, y);
            int v = val(h, COLOR_RED) * 65536 + val(h, COLOR_GREEN) * 256 + val(h, COLOR_BLUE);
            if (v != last)
                printf(" %d:%06x", y, v);
            last = v;
        }
        printf("\n");
        const wchar_t *rgb[][3] = {{L"10", L"200", L"30"}, {L"255", L"0", L"0"},   {L"128", L"128", L"128"}, {L"1", L"2", L"3"},
                                   {L"250", L"240", L"230"}, {L"12", L"34", L"200"}, {L"200", L"100", L"99"}, {L"7", L"255", L"254"},
                                   {L"300", L"0", L"0"},    {L"-5", L"0", L"0"},    {L"abc", L"0", L"0"},    {L"0x10", L"0", L"0"},
                                   {L"", L"9", L"9"}};
        for (int i = 0; i < 13; i++) {
            SetDlgItemTextW(h, COLOR_RED, rgb[i][0]);
            SetDlgItemTextW(h, COLOR_GREEN, rgb[i][1]);
            SetDlgItemTextW(h, COLOR_BLUE, rgb[i][2]);
            char w[48];
            sprintf(w, "typed rgb '%ls' '%ls' '%ls'", rgb[i][0], rgb[i][1], rgb[i][2]);
            boxes(h, w);
        }
        const wchar_t *hsl[][3] = {{L"0", L"240", L"120"}, {L"80", L"240", L"120"}, {L"160", L"240", L"120"}, {L"20", L"100", L"60"},
                                   {L"239", L"240", L"200"}, {L"100", L"0", L"77"},   {L"240", L"240", L"120"}, {L"33", L"123", L"222"},
                                   {L"10", L"250", L"9"}};
        for (int i = 0; i < 9; i++) {
            SetDlgItemTextW(h, COLOR_HUE, hsl[i][0]);
            SetDlgItemTextW(h, COLOR_SAT, hsl[i][1]);
            SetDlgItemTextW(h, COLOR_LUM, hsl[i][2]);
            char w[48];
            sprintf(w, "typed hsl '%ls' '%ls' '%ls'", hsl[i][0], hsl[i][1], hsl[i][2]);
            boxes(h, w);
        }
        SetDlgItemTextW(h, COLOR_RED, L"128");
        SetDlgItemTextW(h, COLOR_GREEN, L"64");
        SetDlgItemTextW(h, COLOR_BLUE, L"200");
        int sp[][2] = {{1, 1}, {175, 1}, {88, 94}, {1, 187}, {50, 20}, {120, 150}, {0, 50}, {176, 50}, {60, 188}};
        for (int i = 0; i < 9; i++) {
            click(h, COLOR_RAINBOW, sp[i][0], sp[i][1]);
            char w[48];
            sprintf(w, "spectrum %d,%d", sp[i][0], sp[i][1]);
            boxes(h, w);
        }
        int lb[][2] = {{6, 1}, {6, 2}, {6, 94}, {6, 187}, {6, 188}, {20, 50}, {22, 60}, {0, 70}};
        for (int i = 0; i < 8; i++) {
            click(h, COLOR_LUMSCROLL, lb[i][0], lb[i][1]);
            char w[48];
            sprintf(w, "bar %d,%d", lb[i][0], lb[i][1]);
            boxes(h, w);
        }
        SetDlgItemTextW(h, COLOR_RED, L"12");
        SetDlgItemTextW(h, COLOR_GREEN, L"34");
        SetDlgItemTextW(h, COLOR_BLUE, L"56");
        for (int i = 0; i < 3; i++) {
            SendMessageW(h, WM_COMMAND, MAKEWPARAM(COLOR_ADD, BN_CLICKED), (LPARAM)GetDlgItem(h, COLOR_ADD));
            SetDlgItemTextW(h, COLOR_RED, i == 0 ? L"99" : L"77");
        }
        click(h, COLOR_CUSTOM1, 5 * 26 + 13, 33);
        boxes(h, "custom cell 13");
        SendMessageW(h, WM_COMMAND, MAKEWPARAM(COLOR_ADD, BN_CLICKED), (LPARAM)GetDlgItem(h, COLOR_ADD));
        click(h, COLOR_CUSTOM1, 13, 11);
        boxes(h, "custom cell 0");
    }
    if (mode == 2 || mode == 3) {
        controls(h);
        boxes(h, "start");
    }
    if (mode == 3) {
        SendMessageW(h, WM_COMMAND, MAKEWPARAM(COLOR_MIX, BN_CLICKED), (LPARAM)GetDlgItem(h, COLOR_MIX));
        printf("  Define Custom Colors pressed\n");
        controls(h);
        boxes(h, "now");
    }
    if (mode == 4) {
        click(h, COLOR_BOX1, 2 * 26 + 13, 3 * 22 + 11);
        refuse = 1;
    }
    if (mode == 5) {
        SendMessageW(h, setrgb, 0, RGB(1, 2, 3));
        boxes(h, "SETRGBSTRING 010203");
    }
    PostMessageW(h, WM_COMMAND, MAKEWPARAM(IDOK, BN_CLICKED), (LPARAM)GetDlgItem(h, IDOK));
    if (mode == 4)
        PostMessageW(h, WM_COMMAND, MAKEWPARAM(IDOK, BN_CLICKED), (LPARAM)GetDlgItem(h, IDOK));
    if (mode == 6)
        PostMessageW(h, WM_COMMAND, MAKEWPARAM(IDCANCEL, BN_CLICKED), (LPARAM)GetDlgItem(h, IDCANCEL));
}

static UINT_PTR CALLBACK hook(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_INITDIALOG) {
        CHOOSECOLORW *c = (CHOOSECOLORW *)lp;
        printf("  hook: WM_INITDIALOG lParam ours %d lCustData %lld\n", c != NULL, (long long)c->lCustData);
        PostMessageW(h, STEP, 0, 0);
        return TRUE;
    }
    if (m == STEP) {
        if (mode != 6)
            steps(h);
        else
            PostMessageW(h, WM_COMMAND, MAKEWPARAM(IDCANCEL, BN_CLICKED), (LPARAM)GetDlgItem(h, IDCANCEL));
        return TRUE;
    }
    if (m == okmsg) {
        CHOOSECOLORW *c = (CHOOSECOLORW *)lp;
        printf("  hook: COLOROKSTRING rgbResult %06lx%s\n", c->rgbResult, refuse ? " (refused)" : "");
        if (refuse) {
            refuse = 0;
            return 1;
        }
        return 0;
    }
    return 0;
}

static void show(const char *what, BOOL r, CHOOSECOLORW *c)
{
    printf("%s -> %d error %#lx rgbResult %06lx flags %08lx custom", what, r, CommDlgExtendedError(), c->rgbResult, c->Flags);
    for (int i = 0; i < 16; i++)
        printf(" %06lx", cust[i]);
    printf("\n");
}

int main(void)
{
    okmsg = RegisterWindowMessageW(COLOROKSTRINGW);
    setrgb = RegisterWindowMessageW(SETRGBSTRINGW);
    for (int i = 0; i < 16; i++)
        cust[i] = RGB(i * 16, 255 - i, i);
    CHOOSECOLORW c = {0};
    c.lStructSize = sizeof c;
    c.lpCustColors = cust;
    c.lpfnHook = hook;
    c.lCustData = 42;
    BOOL r;

    printf("fully open, driven:\n");
    mode = 1;
    c.Flags = CC_ENABLEHOOK | CC_FULLOPEN;
    c.rgbResult = RGB(0x80, 0, 0x80);
    r = ChooseColorW(&c);
    show(" fully open", r, &c);

    printf("compact, CC_RGBINIT 800080:\n");
    mode = 3;
    c.Flags = CC_ENABLEHOOK | CC_RGBINIT;
    c.rgbResult = RGB(0x80, 0, 0x80);
    r = ChooseColorW(&c);
    show(" compact", r, &c);

    printf("CC_SHOWHELP | CC_PREVENTFULLOPEN, no CC_RGBINIT:\n");
    mode = 2;
    c.Flags = CC_ENABLEHOOK | CC_SHOWHELP | CC_PREVENTFULLOPEN;
    c.rgbResult = RGB(1, 2, 3);
    r = ChooseColorW(&c);
    show(" help", r, &c);

    printf("a basic cell clicked, the first OK refused:\n");
    mode = 4;
    c.Flags = CC_ENABLEHOOK;
    r = ChooseColorW(&c);
    show(" refused once", r, &c);

    printf("SETRGBSTRING:\n");
    mode = 5;
    c.Flags = CC_ENABLEHOOK | CC_FULLOPEN;
    r = ChooseColorW(&c);
    show(" setrgb", r, &c);

    printf("Cancel:\n");
    mode = 6;
    c.Flags = CC_ENABLEHOOK | CC_RGBINIT;
    c.rgbResult = RGB(9, 9, 9);
    r = ChooseColorW(&c);
    show(" cancel", r, &c);

    {
        CHOOSECOLORA a = {0};
        a.lStructSize = sizeof a;
        a.lpCustColors = cust;
        a.lpfnHook = (LPCCHOOKPROC)hook;
        a.Flags = CC_ENABLEHOOK | CC_RGBINIT;
        a.rgbResult = RGB(0x40, 0x80, 0x80);
        mode = 0;
        r = ChooseColorA(&a);
        printf("ChooseColorA -> %d error %#lx rgbResult %06lx\n", r, CommDlgExtendedError(), a.rgbResult);
    }

    CHOOSECOLORW bad = c;
    bad.lStructSize = sizeof bad - 1;
    r = ChooseColorW(&bad);
    printf("lStructSize short -> %d error %#lx\n", r, CommDlgExtendedError());
    bad = c;
    bad.lpfnHook = NULL;
    r = ChooseColorW(&bad);
    printf("CC_ENABLEHOOK without a hook -> %d error %#lx\n", r, CommDlgExtendedError());
    bad = c;
    bad.Flags = CC_ENABLETEMPLATEHANDLE | CC_ENABLEHOOK;
    bad.hInstance = NULL;
    r = ChooseColorW(&bad);
    printf("CC_ENABLETEMPLATEHANDLE with hInstance NULL -> %d error %#lx\n", r, CommDlgExtendedError());
    bad = c;
    bad.Flags = CC_ENABLETEMPLATE | CC_ENABLEHOOK;
    bad.hInstance = (HWND)GetModuleHandleW(NULL);
    bad.lpTemplateName = L"NOSUCHTEMPLATE";
    r = ChooseColorW(&bad);
    printf("CC_ENABLETEMPLATE, not found -> %d error %#lx\n", r, CommDlgExtendedError());
    bad = c;
    bad.Flags = CC_ENABLEHOOK;
    bad.lpfnHook = NULL;
    bad.lStructSize = 8;
    r = ChooseColorW(&bad);
    printf("lStructSize 8 and no hook -> %d error %#lx\n", r, CommDlgExtendedError());
    r = ChooseColorW(NULL);
    printf("no structure -> %d error %#lx\n", r, CommDlgExtendedError());
    return 0;
}
