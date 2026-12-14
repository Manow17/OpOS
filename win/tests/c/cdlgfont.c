/* ChooseFont: the dialog's controls (classes, ids, styles, texts and
   rectangles; Windows 11's "Show more fonts" link, id 0x638, is left
   out), the lists after WM_INITDIALOG and after each step (the faces
   shown are OpOS's own, Op Sans and Op Mono, loaded here from their
   files; a face's styles, the real ones first and then the simulated
   ones; the sizes, LIMITSIZE's range; the colours and their values; the
   scripts), what is selected and what the boxes say, which controls are
   hidden or disabled (from their styles), WM_CHOOSEFONT_GETLOGFONT, the
   result (LOGFONT, iPointSize, Flags, nFontType, rgbColors, lpszStyle),
   sizes typed out of range or not numbers (the message box and what it
   says), faces typed, Apply sent to the hook, the ANSI call, and the
   errors and their order. A thread timer drives the dialog: it selects
   in the boxes and sends the notifications a person's choice sends. */
// libs: user32 comdlg32 gdi32
#define _CRT_SECURE_NO_WARNINGS
#define UNICODE
#include <windows.h>
#include <commdlg.h>
#include <dlgs.h>
#include <stdio.h>
#include <string.h>

static HWND dlg;
static const wchar_t **steps;
static int stepi, ansi;

static void list(HWND h, int id)
{
    HWND c = GetDlgItem(h, id);
    int n = (int)SendMessageW(c, CB_GETCOUNT, 0, 0);
    int sel = (int)SendMessageW(c, CB_GETCURSEL, 0, 0);
    wchar_t t[128];
    GetWindowTextW(c, t, 128);
    printf("   %x: text '%ls':", id, t);
    for (int i = 0; i < n; i++) {
        wchar_t s[128] = L"";
        SendMessageW(c, CB_GETLBTEXT, i, (LPARAM)s);
        if (id == cmb1 && wcsncmp(s, L"Op ", 3) && wcsncmp(s, L"@Op", 3))
            continue;
        printf(" '%ls'", s);
        if (id == cmb4)
            printf("=%llx", (unsigned long long)SendMessageW(c, CB_GETITEMDATA, i, 0));
        if (i == sel)
            printf("*");
    }
    printf("\n");
}

static void dumpstate(HWND h)
{
    list(h, cmb1);
    list(h, cmb2);
    list(h, cmb3);
    list(h, cmb4);
    list(h, cmb5);
    wchar_t t[256];
    GetDlgItemTextW(h, stc6, t, 256);
    printf("   stc6 '%ls' chx1 %u chx2 %u sample '", t, IsDlgButtonChecked(h, chx1), IsDlgButtonChecked(h, chx2));
    GetDlgItemTextW(h, stc5, t, 256);
    printf("%ls' hidden or disabled:", t);
    int ids[] = {stc1, cmb1, stc2, cmb2, stc3, cmb3, grp1, chx1, chx2, stc4, cmb4, grp2, stc5, stc6, stc7, cmb5, IDOK, IDCANCEL, psh3, pshHelp};
    for (int i = 0; i < 20; i++) {
        HWND c = GetDlgItem(h, ids[i]);
        LONG s = c ? GetWindowLongW(c, GWL_STYLE) : 0;
        if (!c || !(s & WS_VISIBLE) || (s & WS_DISABLED))
            printf(" %x%s", ids[i], !c ? "x" : !(s & WS_VISIBLE) ? "h" : "d");
    }
    printf("\n");
    if (ansi) {
        /* The ANSI dialog gives a LOGFONTA. */
        LOGFONTA l;
        memset(&l, 0, sizeof l);
        SendMessageW(h, WM_CHOOSEFONT_GETLOGFONT, 0, (LPARAM)&l);
        printf("   GETLOGFONT (A) h%ld wt%ld pf%02x '%s'\n", l.lfHeight, l.lfWeight, l.lfPitchAndFamily, l.lfFaceName);
        return;
    }
    LOGFONTW l;
    memset(&l, 0, sizeof l);
    SendMessageW(h, WM_CHOOSEFONT_GETLOGFONT, 0, (LPARAM)&l);
    printf("   GETLOGFONT h%ld wt%ld it%u ul%u so%u cs%u op%u cp%u q%u pf%02x '%ls'\n", l.lfHeight, l.lfWeight, l.lfItalic, l.lfUnderline, l.lfStrikeOut,
           l.lfCharSet, l.lfOutPrecision, l.lfClipPrecision, l.lfQuality, l.lfPitchAndFamily, l.lfFaceName);
}

static void controls(HWND d)
{
    wchar_t t[128];
    RECT cr;
    GetWindowTextW(d, t, 128);
    GetClientRect(d, &cr);
    printf(" dialog '%ls' style %08lx ex %08lx client %ld x %ld\n", t, GetWindowLongW(d, GWL_STYLE), GetWindowLongW(d, GWL_EXSTYLE), cr.right, cr.bottom);
    for (HWND c = GetWindow(d, GW_CHILD); c; c = GetWindow(c, GW_HWNDNEXT)) {
        if (GetDlgCtrlID(c) == 0x638)
            continue;
        wchar_t cls[32];
        RECT r;
        GetClassNameW(c, cls, 32);
        GetWindowTextW(c, t, 128);
        GetWindowRect(c, &r);
        MapWindowPoints(NULL, d, (POINT *)&r, 2);
        printf("  %ls id %x style %08lx ex %08lx text '%ls' %ld,%ld,%ld,%ld\n", cls, GetDlgCtrlID(c), GetWindowLongW(c, GWL_STYLE), GetWindowLongW(c, GWL_EXSTYLE), t,
               r.left, r.top, r.right, r.bottom);
    }
}

static void sel(HWND h, int id, const wchar_t *s)
{
    LRESULT r = SendDlgItemMessageW(h, id, CB_SELECTSTRING, (WPARAM)-1, (LPARAM)s);
    printf("  select %x '%ls': %s\n", id, s, r < 0 ? "not there" : "selected");
    SendMessageW(h, WM_COMMAND, MAKEWPARAM(id, CBN_SELCHANGE), (LPARAM)GetDlgItem(h, id));
}

static BOOL CALLBACK findbox(HWND h, LPARAM lp)
{
    wchar_t c[16];
    GetClassNameW(h, c, 16);
    if (!wcscmp(c, L"#32770") && IsWindowVisible(h) && h != dlg) {
        *(HWND *)lp = h;
        return FALSE;
    }
    return TRUE;
}

static HWND button;

static BOOL CALLBACK kid(HWND c, LPARAM lp)
{
    wchar_t cl[32], t[300];
    GetClassNameW(c, cl, 32);
    GetWindowTextW(c, t, 300);
    if (!wcscmp(cl, L"Button")) {
        printf(" button '%ls'", t);
        button = c;
    } else if (t[0])
        printf(" '%ls'", t);
    return TRUE;
}

static void step(HWND h);

static void CALLBACK tick(HWND hw, UINT m, UINT_PTR id, DWORD t)
{
    if (!dlg || !IsWindow(dlg))
        return;
    if (!IsWindowEnabled(dlg)) {
        HWND box = NULL;
        EnumThreadWindows(GetCurrentThreadId(), findbox, (LPARAM)&box);
        if (!box)
            return;
        wchar_t c[64];
        GetWindowTextW(box, c, 64);
        printf("  box '%ls':", c);
        button = NULL;
        EnumChildWindows(box, kid, 0);
        printf("\n");
        if (button)
            PostMessageW(box, WM_COMMAND, MAKEWPARAM(GetDlgCtrlID(button), BN_CLICKED), (LPARAM)button);
        return;
    }
    if (IsWindowVisible(dlg))
        step(dlg);
}

static void step(HWND h)
{
    const wchar_t *s = steps[stepi];
    if (!s) {
        printf("  (cancel)\n");
        PostMessageW(h, WM_COMMAND, MAKEWPARAM(IDCANCEL, BN_CLICKED), (LPARAM)GetDlgItem(h, IDCANCEL));
        dlg = NULL;
        return;
    }
    stepi++;
    switch (s[0]) {
    case 'f': sel(h, cmb1, s + 2); break;
    case 's': sel(h, cmb2, s + 2); break;
    case 'Z': sel(h, cmb3, s + 2); break;
    case 'c': sel(h, cmb4, s + 2); break;
    case 'r': sel(h, cmb5, s + 2); break;
    case 'F':
        printf("  type face '%ls'\n", s + 2);
        SetDlgItemTextW(h, cmb1, s + 2);
        SendMessageW(h, WM_COMMAND, MAKEWPARAM(cmb1, CBN_EDITCHANGE), (LPARAM)GetDlgItem(h, cmb1));
        break;
    case 'z':
        printf("  type size '%ls'\n", s + 2);
        SetDlgItemTextW(h, cmb3, s + 2);
        SendMessageW(h, WM_COMMAND, MAKEWPARAM(cmb3, CBN_EDITCHANGE), (LPARAM)GetDlgItem(h, cmb3));
        break;
    case 'k': CheckDlgButton(h, chx1, 1); SendMessageW(h, WM_COMMAND, MAKEWPARAM(chx1, BN_CLICKED), (LPARAM)GetDlgItem(h, chx1)); break;
    case 'u': CheckDlgButton(h, chx2, 1); SendMessageW(h, WM_COMMAND, MAKEWPARAM(chx2, BN_CLICKED), (LPARAM)GetDlgItem(h, chx2)); break;
    case 'd': printf("  state:\n"); dumpstate(h); break;
    case 'C': printf("  controls:\n"); controls(h); break;
    case 'a': printf("  apply\n"); PostMessageW(h, WM_COMMAND, MAKEWPARAM(psh3, BN_CLICKED), (LPARAM)GetDlgItem(h, psh3)); break;
    case 'o': printf("  ok\n"); PostMessageW(h, WM_COMMAND, MAKEWPARAM(IDOK, BN_CLICKED), (LPARAM)GetDlgItem(h, IDOK)); break;
    }
}

static UINT_PTR CALLBACK hook(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_INITDIALOG) {
        dlg = h;
        printf("  init: lParam is the structure %d\n", ((CHOOSEFONTW *)lp)->lCustData == 77);
        dumpstate(h);
        return TRUE;
    }
    if (m == WM_COMMAND && LOWORD(wp) == psh3)
        printf("  hook got Apply\n");
    return 0;
}

static void printlf(const LOGFONTW *l)
{
    printf("  lf h%ld w%ld esc%ld or%ld wt%ld it%u ul%u so%u cs%u op%u cp%u q%u pf%02x '%ls'\n", l->lfHeight, l->lfWidth, l->lfEscapement, l->lfOrientation,
           l->lfWeight, l->lfItalic, l->lfUnderline, l->lfStrikeOut, l->lfCharSet, l->lfOutPrecision, l->lfClipPrecision, l->lfQuality, l->lfPitchAndFamily,
           l->lfFaceName);
}

static void run(const char *what, DWORD flags, const wchar_t *face, LONG h, LONG wt, int min, int max, const wchar_t **script)
{
    static LOGFONTW lf;
    CHOOSEFONTW c;
    static wchar_t style[64];
    memset(&c, 0, sizeof c);
    memset(&lf, 0, sizeof lf);
    wcscpy(style, L"Bold");
    wcscpy(lf.lfFaceName, face);
    lf.lfHeight = h;
    lf.lfWeight = wt;
    c.lStructSize = sizeof c;
    c.lpLogFont = &lf;
    c.Flags = flags | CF_ENABLEHOOK;
    c.lpfnHook = hook;
    c.lCustData = 77;
    c.nSizeMin = min;
    c.nSizeMax = max;
    c.lpszStyle = style;
    c.rgbColors = RGB(0, 0, 0x80);
    steps = script;
    stepi = 0;
    printf("%s (flags %08lx):\n", what, c.Flags);
    BOOL r = ChooseFontW(&c);
    DWORD e = CommDlgExtendedError();
    printf(" = %d error %lx pt %d flags %08lx type %04x colour %06lx style '%ls'\n", r, e, c.iPointSize, c.Flags, c.nFontType, c.rgbColors, style);
    printlf(&lf);
}

static void err(const char *what, CHOOSEFONTW *c)
{
    static const wchar_t *s[] = {L"o", 0};
    steps = s;
    stepi = 0;
    BOOL r = ChooseFontW(c);
    DWORD e = CommDlgExtendedError();
    printf("%s: %d error %lx\n", what, r, e);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    wchar_t dir[MAX_PATH];
    GetModuleFileNameW(NULL, dir, MAX_PATH);
    wcsrchr(dir, L'\\')[1] = 0;
    const wchar_t *files[] = {L"OpSans-Regular.ttf", L"OpSans-Bold.ttf", L"OpMono-Regular.ttf"};
    for (int i = 0; i < 3; i++) {
        wchar_t p[MAX_PATH];
        wcscpy(p, dir);
        wcscat(p, files[i]);
        if (!AddFontResourceExW(p, FR_PRIVATE, 0))
            printf("cannot load %ls\n", files[i]);
    }
    SetTimer(NULL, 1, 30, tick);
    {
        static const wchar_t *s[] = {L"C", L"o", 0};
        run("Op Sans -16 bold, OK", CF_SCREENFONTS | CF_EFFECTS | CF_INITTOLOGFONTSTRUCT, L"Op Sans", -16, 700, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"f:Op Mono", L"d", L"s:Bold Italic", L"s:Bold", L"Z:14", L"k", L"u", L"c:Red", L"d", L"o", 0};
        run("Op Mono bold 14 red", CF_SCREENFONTS | CF_EFFECTS | CF_INITTOLOGFONTSTRUCT, L"Op Sans", -16, 400, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"f:Op Sans", L"s:Oblique", L"d", L"o", 0};
        run("Op Sans oblique (simulated)", CF_SCREENFONTS, L"", 0, 0, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"f:Op Sans", L"s:Bold Oblique", L"Z:9", L"o", 0};
        run("Op Sans bold oblique 9", CF_SCREENFONTS | CF_EFFECTS, L"", 0, 0, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"f:Op Sans", L"z:13.5", L"d", L"o", 0};
        run("size 13.5", CF_SCREENFONTS, L"", 0, 0, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"f:Op Sans", L"d", L"z:20", L"o", L"z:7", L"o", L"z:abc", L"o", L"z:10", L"o", 0};
        run("limit 8-12", CF_SCREENFONTS | CF_LIMITSIZE, L"", 0, 0, 8, 12, s);
    }
    {
        static const wchar_t *s[] = {L"f:Op Mono", L"z:", L"o", L"z:11", L"o", 0};
        run("size empty", CF_SCREENFONTS, L"", 0, 0, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"F:Nope", L"o", 0};
        run("typed face not there", CF_SCREENFONTS | CF_EFFECTS, L"", 0, 0, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"F:op mono", L"o", 0};
        run("typed face in other case", CF_SCREENFONTS | CF_EFFECTS, L"", 0, 0, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"d", L"o", 0};
        run("fixed pitch only, starting with Op Sans", CF_SCREENFONTS | CF_FIXEDPITCHONLY | CF_INITTOLOGFONTSTRUCT, L"Op Sans", -12, 400, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"d", L"o", 0};
        run("no face, size or style chosen", CF_SCREENFONTS | CF_NOFACESEL | CF_NOSIZESEL | CF_NOSTYLESEL | CF_INITTOLOGFONTSTRUCT, L"Op Sans", -16, 700, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"d", L"a", L"o", 0};
        run("CF_USESTYLE, Apply and Help", CF_SCREENFONTS | CF_USESTYLE | CF_APPLY | CF_SHOWHELP | CF_INITTOLOGFONTSTRUCT, L"Op Sans", -16, 400, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"d", 0};
        run("Op Mono height 20, cancelled", CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT, L"Op Mono", 20, 400, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"o", 0};
        run("Op Sans height 20 bold", CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT, L"Op Sans", 20, 700, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"d", L"f:Op Sans", L"d", L"o", 0};
        run("Op Mono -16 italic weight 700", CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_EFFECTS, L"Op Mono", -16, 700, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"r:Cyrillic", L"d", L"o", 0};
        run("no script choice", CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_NOSCRIPTSEL, L"Op Sans", -16, 400, 0, 0, s);
    }
    {
        static const wchar_t *s[] = {L"f:Op Sans", L"s:Italic", L"d", L"o", 0};
        run("TrueType, scalable, no vertical", CF_SCREENFONTS | CF_TTONLY | CF_SCALABLEONLY | CF_NOVERTFONTS, L"", 0, 0, 0, 0, s);
    }

    {
        printf("ChooseFontA, Op Mono -13 bold, CF_USESTYLE:\n");
        static const wchar_t *s[] = {L"o", 0};
        steps = s;
        stepi = 0;
        LOGFONTA la;
        char st[32] = "Regular";
        CHOOSEFONTA a;
        memset(&a, 0, sizeof a);
        memset(&la, 0, sizeof la);
        strcpy(la.lfFaceName, "Op Mono");
        la.lfHeight = -13;
        la.lfWeight = 700;
        a.lStructSize = sizeof a;
        a.lpLogFont = &la;
        a.Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_USESTYLE | CF_ENABLEHOOK;
        a.lpfnHook = hook;
        a.lCustData = 77;
        a.lpszStyle = st;
        ansi = 1;
        BOOL r = ChooseFontA(&a);
        DWORD e = CommDlgExtendedError();
        ansi = 0;
        printf(" = %d error %lx pt %d flags %08lx type %04x style '%s' lf h%ld wt%ld pf%02x '%s'\n", r, e, a.iPointSize, a.Flags, a.nFontType, st, la.lfHeight,
               la.lfWeight, la.lfPitchAndFamily, la.lfFaceName);
    }

    {
        printf("lpLogFont NULL with CF_INITTOLOGFONTSTRUCT:\n");
        CHOOSEFONTW c;
        memset(&c, 0, sizeof c);
        c.lStructSize = sizeof c;
        c.Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_ENABLEHOOK;
        c.lpfnHook = hook;
        c.lCustData = 77;
        err(" result", &c);
    }

    dlg = NULL;
    CHOOSEFONTW c;
    LOGFONTW l;
    memset(&l, 0, sizeof l);
    err("NULL", NULL);
    memset(&c, 0, sizeof c);
    c.lStructSize = sizeof c - 1;
    c.lpLogFont = &l;
    err("size - 1", &c);
    c.lStructSize = sizeof c;
    c.Flags = CF_ENABLEHOOK;
    err("hook NULL", &c);
    c.Flags = CF_LIMITSIZE | CF_SCREENFONTS;
    c.nSizeMin = 12;
    c.nSizeMax = 8;
    err("max below min", &c);
    c.Flags = CF_LIMITSIZE | CF_SCREENFONTS | CF_ENABLEHOOK;
    err("max below min, hook NULL", &c);
    c.Flags = CF_ENABLETEMPLATEHANDLE;
    err("template handle NULL", &c);
    c.Flags = CF_ENABLETEMPLATEHANDLE | CF_ENABLEHOOK;
    err("template handle NULL, hook NULL", &c);
    c.Flags = CF_ENABLETEMPLATEHANDLE | CF_LIMITSIZE;
    err("template handle NULL, max below min", &c);
    c.Flags = CF_ENABLETEMPLATE;
    c.hInstance = GetModuleHandleW(NULL);
    c.lpTemplateName = L"NOPE";
    err("template missing", &c);
    c.Flags = CF_ENABLETEMPLATE | CF_LIMITSIZE;
    err("template missing, max below min", &c);
    return 0;
}
