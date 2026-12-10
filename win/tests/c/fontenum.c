/* Font enumeration and dialog base units: EnumFontFamiliesEx (W and A)
   by face and character set, EnumFontFamilies (all families, the styles
   of one), what each callback gets (ENUMLOGFONTEX, NEWTEXTMETRICEX and
   the font type), the return values (the last callback's; none called),
   stopping early, and GetDialogBaseUnits. The test loads OpOS's own fonts
   privately from the files next to it so that both sides enumerate the
   same font files; of all the families, only those are printed (the
   host's own fonts differ). */
// libs: gdi32 user32
#include <windows.h>
#include <stdio.h>
#include <string.h>

static int calls;
static int stop_after;

static int ours(const wchar_t *face)
{
    return wcsncmp(face, L"Op ", 3) == 0;
}

static int CALLBACK cb_w(const LOGFONTW *lf0, const TEXTMETRICW *tm0, DWORD type, LPARAM lp)
{
    const ENUMLOGFONTEXW *e = (const ENUMLOGFONTEXW *)lf0;
    const NEWTEXTMETRICEXW *n = (const NEWTEXTMETRICEXW *)tm0;
    const LOGFONTW *lf = &e->elfLogFont;
    const NEWTEXTMETRICW *t = &n->ntmTm;
    calls++;
    if (lp == 1 && !ours(lf->lfFaceName))
        return 1;
    printf("  '%ls' full '%ls' style '%ls' script '%ls' type %lu\n", lf->lfFaceName, e->elfFullName, e->elfStyle, e->elfScript, type);
    printf("    lf h%ld w%ld esc%ld or%ld wt%ld it%u ul%u so%u cs%u op%u cp%u q%u pf%02x\n", lf->lfHeight, lf->lfWidth, lf->lfEscapement,
           lf->lfOrientation, lf->lfWeight, lf->lfItalic, lf->lfUnderline, lf->lfStrikeOut, lf->lfCharSet, lf->lfOutPrecision,
           lf->lfClipPrecision, lf->lfQuality, lf->lfPitchAndFamily);
    printf("    tm H%ld A%ld D%ld IL%ld EL%ld avg%ld max%ld wt%ld ov%ld asp%ld/%ld fc%u lc%u dc%u bc%u it%u ul%u so%u pf%02x cs%u\n",
           t->tmHeight, t->tmAscent, t->tmDescent, t->tmInternalLeading, t->tmExternalLeading, t->tmAveCharWidth, t->tmMaxCharWidth,
           t->tmWeight, t->tmOverhang, t->tmDigitizedAspectX, t->tmDigitizedAspectY, t->tmFirstChar, t->tmLastChar, t->tmDefaultChar,
           t->tmBreakChar, t->tmItalic, t->tmUnderlined, t->tmStruckOut, t->tmPitchAndFamily, t->tmCharSet);
    printf("    ntm flags %08lx em %u cell %u avg %u usb %08lx %08lx %08lx %08lx csb %08lx %08lx\n", t->ntmFlags, t->ntmSizeEM,
           t->ntmCellHeight, t->ntmAvgWidth, n->ntmFontSig.fsUsb[0], n->ntmFontSig.fsUsb[1], n->ntmFontSig.fsUsb[2],
           n->ntmFontSig.fsUsb[3], n->ntmFontSig.fsCsb[0], n->ntmFontSig.fsCsb[1]);
    if (stop_after && calls >= stop_after)
        return 0;
    return 7;
}

static int CALLBACK cb_a(const LOGFONTA *lf0, const TEXTMETRICA *tm0, DWORD type, LPARAM lp)
{
    const ENUMLOGFONTEXA *e = (const ENUMLOGFONTEXA *)lf0;
    const NEWTEXTMETRICEXA *n = (const NEWTEXTMETRICEXA *)tm0;
    calls++;
    if (lp == 1 && strncmp(e->elfLogFont.lfFaceName, "Op ", 3) != 0)
        return 1;
    printf("  A '%s' full '%s' style '%s' script '%s' type %lu h%ld cs%u tm H%ld avg%ld fc%u lc%u dc%u bc%u flags %08lx\n", e->elfLogFont.lfFaceName,
           (const char *)e->elfFullName, (const char *)e->elfStyle, (const char *)e->elfScript, type, e->elfLogFont.lfHeight,
           e->elfLogFont.lfCharSet, n->ntmTm.tmHeight, n->ntmTm.tmAveCharWidth, n->ntmTm.tmFirstChar, n->ntmTm.tmLastChar,
           n->ntmTm.tmDefaultChar, n->ntmTm.tmBreakChar, n->ntmTm.ntmFlags);
    return 5;
}

static void ex(HDC dc, const wchar_t *face, int charset, LPARAM lp)
{
    LOGFONTW lf = {0};
    lf.lfCharSet = (BYTE)charset;
    wcscpy(lf.lfFaceName, face);
    calls = 0;
    printf("EnumFontFamiliesExW '%ls' charset %d:\n", face, charset);
    int r = EnumFontFamiliesExW(dc, &lf, (FONTENUMPROCW)cb_w, lp, 0);
    printf("  = %d%s\n", r, lp == 1 ? "" : calls ? "" : " (no calls)");
}

static void ex_a(HDC dc, const char *face, int charset)
{
    LOGFONTA lf = {0};
    lf.lfCharSet = (BYTE)charset;
    strcpy(lf.lfFaceName, face);
    calls = 0;
    printf("EnumFontFamiliesExA '%s' charset %d:\n", face, charset);
    int r = EnumFontFamiliesExA(dc, &lf, (FONTENUMPROCA)cb_a, 0, 0);
    printf("  = %d calls %d\n", r, calls);
}

int main(void)
{
    wchar_t dir[MAX_PATH];
    GetModuleFileNameW(NULL, dir, MAX_PATH);
    wchar_t *slash = wcsrchr(dir, L'\\');
    if (slash)
        slash[1] = 0;
    const wchar_t *files[] = {L"OpSans-Regular.ttf", L"OpSans-Bold.ttf", L"OpMono-Regular.ttf"};
    for (int i = 0; i < 3; i++) {
        wchar_t p[MAX_PATH];
        wcscpy(p, dir);
        wcscat(p, files[i]);
        if (!AddFontResourceExW(p, FR_PRIVATE, 0))
            printf("cannot load %ls\n", files[i]);
    }
    HDC dc = GetDC(NULL);

    printf("-- one family, every character set\n");
    ex(dc, L"Op Sans", DEFAULT_CHARSET, 0);
    ex(dc, L"Op Mono", DEFAULT_CHARSET, 0);
    printf("-- one character set\n");
    ex(dc, L"Op Sans", ANSI_CHARSET, 0);
    ex(dc, L"Op Sans", RUSSIAN_CHARSET, 0);
    ex(dc, L"Op Sans", SHIFTJIS_CHARSET, 0);
    printf("-- none\n");
    ex(dc, L"No Such Font", DEFAULT_CHARSET, 0);
    printf("-- all families (ours)\n");
    ex(dc, L"", DEFAULT_CHARSET, 1);
    ex(dc, L"", ANSI_CHARSET, 1);
    printf("-- stopping\n");
    stop_after = 2;
    ex(dc, L"Op Sans", DEFAULT_CHARSET, 0);
    stop_after = 0;
    printf("-- ANSI\n");
    ex_a(dc, "Op Sans", ANSI_CHARSET);
    ex_a(dc, "Op Mono", DEFAULT_CHARSET);

    printf("-- EnumFontFamilies\n");
    calls = 0;
    printf("EnumFontFamiliesW 'Op Sans':\n");
    int r = EnumFontFamiliesW(dc, L"Op Sans", (FONTENUMPROCW)cb_w, 0);
    printf("  = %d calls %d\n", r, calls);
    calls = 0;
    printf("EnumFontFamiliesW null (ours):\n");
    r = EnumFontFamiliesW(dc, NULL, (FONTENUMPROCW)cb_w, 1);
    printf("  = %d\n", r);
    calls = 0;
    printf("EnumFontFamiliesA 'Op Mono':\n");
    r = EnumFontFamiliesA(dc, "Op Mono", (FONTENUMPROCA)cb_a, 0);
    printf("  = %d calls %d\n", r, calls);

    printf("-- dialog base units\n");
    LONG u = GetDialogBaseUnits();
    printf("GetDialogBaseUnits = %d x %d\n", LOWORD(u), HIWORD(u));

    ReleaseDC(NULL, dc);
    return 0;
}
