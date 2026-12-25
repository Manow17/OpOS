/* Visual styles where there is no theme: a class without one, a theme
   handle that is none, the system's values that "no theme" answers. */
// libs: uxtheme user32 gdi32
#include <windows.h>
#include <uxtheme.h>
#include <vssym32.h>
#include <stdio.h>
#include <string.h>

static void opened(const char *what, HTHEME t)
{
    DWORD e = GetLastError();
    printf("%s: %d %lx\n", what, t != NULL, e);
}

static void with(const char *what, HTHEME t, HDC dc)
{
    RECT r = {0, 0, 50, 20}, out;
    SIZE size;
    COLORREF color = 0x55;
    MARGINS margins;
    LOGFONTW font;
    POINT p = {1, 1};
    WORD hit = 5;
    int number = 5;
    memset(&out, 0x55, sizeof out);
    memset(&size, 0x55, sizeof size);
    printf("-- %s\nclose %lx, background %lx, text %lx, edge %lx, icon %lx\n", what, CloseThemeData(t), DrawThemeBackground(t, dc, 1, 1, &r, NULL), DrawThemeText(t, dc, 1, 1, L"a", 1, 0, 0, &r), DrawThemeEdge(t, dc, 1, 1, &r, BDR_RAISEDINNER, BF_RECT, NULL), DrawThemeIcon(t, dc, 1, 1, &r, NULL, 0));
    printf("size %lx, content %lx, extent %lx, colour %lx, number %lx, margins %lx, font %lx, hit %lx\n", GetThemePartSize(t, dc, 1, 1, NULL, TS_TRUE, &size), GetThemeBackgroundContentRect(t, dc, 1, 1, &r, &out), GetThemeBackgroundExtent(t, dc, 1, 1, &r, &out), GetThemeColor(t, 1, 1, TMT_TEXTCOLOR, &color), GetThemeInt(t, 1, 1, TMT_ALPHALEVEL, &number), GetThemeMargins(t, dc, 1, 1, TMT_CONTENTMARGINS, NULL, &margins), GetThemeFont(t, dc, 1, 1, TMT_FONT, &font), HitTestThemeBackground(t, dc, 1, 1, 0, &r, NULL, p, &hit));
    printf("nothing stored: %d %d %d %d %d\n", out.left == 0x55555555, size.cx == 0x55555555, color == 0x55, number == 5, hit == 5);
    printf("defined %d, transparent %d\n", IsThemePartDefined(t, 1, 0), IsThemeBackgroundPartiallyTransparent(t, 1, 1));
}

static void system_values(void)
{
    NONCLIENTMETRICSW m;
    LOGFONTW f;
    int i, same = 0;
    m.cbSize = sizeof m;
    SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, sizeof m, &m, 0);
    for (i = 0; i < 31; i++)
        same += GetThemeSysColor(NULL, i) == GetSysColor(i) && GetThemeSysColorBrush(NULL, i) == GetSysColorBrush(i);
    printf("colours: %d", same);
    printf(", sizes: %d %d", GetThemeSysSize(NULL, SM_CXVSCROLL) == GetSystemMetrics(SM_CXVSCROLL), GetThemeSysSize(NULL, SM_CXSIZE) == GetSystemMetrics(SM_CYSIZE));
    printf(", flat menus: %d %d\nfonts:", GetThemeSysBool(NULL, TMT_FLATMENUS), GetThemeSysBool(NULL, TMT_FLATMENUS + 1));
    for (i = TMT_CAPTIONFONT - 1; i <= TMT_ICONTITLEFONT; i++) {
        const LOGFONTW *of[] = {NULL, &m.lfCaptionFont, &m.lfSmCaptionFont, &m.lfMenuFont, &m.lfStatusFont, &m.lfMessageFont, NULL};
        const LOGFONTW *same_as = of[i - (TMT_CAPTIONFONT - 1)];
        HRESULT h;
        memset(&f, 0, sizeof f);
        h = GetThemeSysFont(NULL, i, &f);
        printf(" %lx %d", h, same_as ? f.lfHeight == same_as->lfHeight && lstrcmpW(f.lfFaceName, same_as->lfFaceName) == 0 : f.lfHeight != 0);
    }
    printf("\nof a bad one: %lx %d %d %lx\n", GetThemeSysColor((HTHEME)(ULONG_PTR)0x1234, COLOR_WINDOW), GetThemeSysSize((HTHEME)(ULONG_PTR)0x1234, SM_CXVSCROLL), GetThemeSysBool((HTHEME)(ULONG_PTR)0x1234, TMT_FLATMENUS), GetThemeSysFont((HTHEME)(ULONG_PTR)0x1234, TMT_MENUFONT, &f));
}

int main(void)
{
    HWND w = CreateWindowExW(0, L"STATIC", L"", WS_POPUP, 0, 0, 50, 50, NULL, NULL, NULL, NULL), bad = (HWND)(ULONG_PTR)0x1234;
    HDC dc = CreateCompatibleDC(NULL);
    WTA_OPTIONS options = {0, WTNCA_NODRAWCAPTION};
    HRESULT h;
    opened("unknown class", OpenThemeData(w, L"NoSuchClass"));
    opened("no window", OpenThemeData(NULL, L"NoSuchClass"));
    opened("no name", OpenThemeData(w, NULL));
    opened("empty name", OpenThemeData(w, L""));
    opened("bad window", OpenThemeData(bad, L"BUTTON"));
    opened("ex", OpenThemeDataEx(w, L"NoSuchClass", 0));
    h = SetWindowTheme(w, L"", L"");
    printf("off: %lx", h);
    opened(", then", OpenThemeData(w, L"BUTTON"));
    printf("other name: %lx, none: %lx, no window: %lx, bad: %lx\n", SetWindowTheme(w, L"Explorer", NULL), SetWindowTheme(w, NULL, NULL), SetWindowTheme(NULL, L"", L""), SetWindowTheme(bad, L"", L""));
    printf("attribute: %lx, no window: %lx, kind: %lx, size: %lx\n", SetWindowThemeAttribute(w, WTA_NONCLIENT, &options, sizeof options), SetWindowThemeAttribute(NULL, WTA_NONCLIENT, &options, sizeof options), SetWindowThemeAttribute(w, 2, &options, sizeof options), SetWindowThemeAttribute(w, WTA_NONCLIENT, &options, 4));
    printf("dialog texture: %lx, bad: %lx, is: %d\n", EnableThemeDialogTexture(w, ETDT_DISABLE), EnableThemeDialogTexture(bad, ETDT_ENABLE), IsThemeDialogTextureEnabled(NULL));
    printf("properties: %lx", GetThemeAppProperties());
    SetThemeAppProperties(STAP_ALLOW_WEBCONTENT);
    printf(" %lx, window's: %d, composed: %d\n", GetThemeAppProperties(), GetWindowTheme(NULL) != NULL, IsCompositionActive());
    with("null", NULL, dc);
    with("bad", (HTHEME)(ULONG_PTR)0x1234, dc);
    system_values();
    return 0;
}
