/* The common file dialogs: GetOpenFileName and GetSaveFileName with a
   hook and without OFN_EXPLORER, the one style of Windows's dialog that
   can run on the host without changing its settings (the Explorer and
   Vista styles show a shell view, which remembers folders and recent
   files in the registry; OFN_DONTADDTORECENT keeps the old style from
   adding to the recent documents too). A thread timer drives the dialog
   as a person would: it types a name into edt1 and presses OK, and
   answers each message box the dialog shows with a planned button.

   Printed: the result, CommDlgExtendedError, the OPENFILENAME fields
   (the path relative to the current directory, nFileOffset and
   nFileExtension relative to its length), what the hook sees with
   FILEOKSTRING, each message box's caption and buttons (Windows 11 shows
   them as task dialogs, whose text cannot be read: OpOS's are message
   boxes with Windows's captions and buttons), the current directory
   after OK, and the errors before a dialog shows. Not printed: the
   dialog's own controls and look (OpOS's dialog is its own), the
   current directory after Cancel (Windows leaves it in capitals).

   Several files (OFN_ALLOWMULTISELECT, the old style's results): names
   typed with spaces between them or chosen in the list (lst1 takes an
   extended selection; edt1 shows them), the buffer as written (each NUL
   shown as |, the buffer filled with # first, so one NUL and two can be
   told apart), the offsets, a buffer too small, a missing file. The
   current directory after them is not printed (Windows sets it from the
   folder's short name, in capitals); names with spaces are not used (the
   old style gives their short names, which OpOS's disks do not have). */
// libs: user32 comdlg32
#define _CRT_SECURE_NO_WARNINGS
#define UNICODE
#include <windows.h>
#include <commdlg.h>
#include <dlgs.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

static wchar_t cwd[MAX_PATH];
static size_t cwdlen;
static HWND dlg;
static UINT fileok;
static const wchar_t **steps; /* a name to type, "!n" answer a box with n, "^" refuse the next name, "#" check chx1 */
static int stepi, reject, ansi_case;
static DWORD titlemax;

static void pr(const wchar_t *s)
{
    if (s && !_wcsnicmp(s, cwd, cwdlen))
        printf("<cwd>%ls", s + cwdlen);
    else
        printf("%ls", s ? s : L"(null)");
}

static void off(const char *what, unsigned v)
{
    if (v >= cwdlen)
        printf(" %s c+%u", what, (unsigned)(v - cwdlen));
    else
        printf(" %s %u", what, v);
}

static BOOL CALLBACK findbox(HWND h, LPARAM lp)
{
    wchar_t c[16];
    GetClassNameW(h, c, 16);
    if (!wcscmp(c, L"#32770") && h != dlg) {
        *(HWND *)lp = h;
        return FALSE;
    }
    return TRUE;
}

static int nbuttons;
static HWND buttons[8];

static BOOL CALLBACK kid(HWND c, LPARAM lp)
{
    wchar_t cl[16], t[64];
    GetClassNameW(c, cl, 16);
    if (wcscmp(cl, L"Button"))
        return TRUE;
    GetWindowTextW(c, t, 64);
    printf(" '%ls'", t);
    if (nbuttons < 8)
        buttons[nbuttons++] = c;
    return TRUE;
}

/* Presses button `id` of a box: Windows's task dialog takes
   TDM_CLICK_BUTTON; a message box (OpOS) its button's WM_COMMAND (an
   "OK" alone has the id IDCANCEL there, as MessageBox's does). */
static void press(HWND box, int id)
{
    HWND direct = NULL;
    for (int i = 0; i < nbuttons; i++)
        if (GetParent(buttons[i]) == box && (GetDlgCtrlID(buttons[i]) == id || nbuttons == 1))
            direct = buttons[i];
    if (direct)
        PostMessageW(box, WM_COMMAND, MAKEWPARAM(GetDlgCtrlID(direct), BN_CLICKED), (LPARAM)direct);
    else
        PostMessageW(box, WM_USER + 102, id, 0);
}

static void CALLBACK tick(HWND h, UINT m, UINT_PTR id, DWORD t)
{
    HWND box = NULL;
    if (dlg && IsWindow(dlg) && !IsWindowEnabled(dlg)) {
        EnumThreadWindows(GetCurrentThreadId(), findbox, (LPARAM)&box);
        if (!box || !IsWindowVisible(box))
            return;
        wchar_t c[128];
        GetWindowTextW(box, c, 128);
        printf("  box '%ls':", c);
        nbuttons = 0;
        EnumChildWindows(box, kid, 0);
        printf("\n");
        const wchar_t *s = steps[stepi];
        int b = IDOK;
        if (s && s[0] == '!') {
            b = _wtoi(s + 1);
            stepi++;
        }
        press(box, b);
        return;
    }
    if (!dlg || !IsWindow(dlg))
        return;
    const wchar_t *s = steps[stepi];
    if (!s) {
        printf("  (cancel)\n");
        PostMessageW(dlg, WM_COMMAND, MAKEWPARAM(IDCANCEL, BN_CLICKED), (LPARAM)GetDlgItem(dlg, IDCANCEL));
        dlg = NULL;
        return;
    }
    stepi++;
    if (s[0] == '#') {
        CheckDlgButton(dlg, chx1, BST_CHECKED);
        return;
    }
    if (s[0] == 'L') {
        HWND l = GetDlgItem(dlg, lst1);
        for (const wchar_t *q = s + 1; *q; q += wcslen(q) + 1)
            SendMessageW(l, LB_SETSEL, TRUE, SendMessageW(l, LB_FINDSTRINGEXACT, (WPARAM)-1, (LPARAM)q));
        SendMessageW(dlg, WM_COMMAND, MAKEWPARAM(lst1, LBN_SELCHANGE), (LPARAM)l);
        wchar_t t[200];
        GetDlgItemTextW(dlg, edt1, t, 200);
        printf("  chosen in the list, edt1 '%ls'\n", t);
        return;
    }
    if (s[0] == 'O') {
        printf("  press OK\n");
        PostMessageW(dlg, WM_COMMAND, MAKEWPARAM(IDOK, BN_CLICKED), (LPARAM)GetDlgItem(dlg, IDOK));
        return;
    }
    if (s[0] == '^') {
        reject = 1;
        return;
    }
    printf("  type '%ls'\n", s);
    SetDlgItemTextW(dlg, edt1, s);
    PostMessageW(dlg, WM_COMMAND, MAKEWPARAM(IDOK, BN_CLICKED), (LPARAM)GetDlgItem(dlg, IDOK));
}

static void dump(OPENFILENAMEW *o)
{
    if (ansi_case) {
        OPENFILENAMEA *a = (OPENFILENAMEA *)o;
        char *p = strstr(a->lpstrFile, "\\cd\\");
        if (a->nMaxFile < 40)
            printf("    first word c+%d", (int)(*(WORD *)a->lpstrFile - cwdlen));
        else
            printf("    file '...%s'", p ? p : a->lpstrFile);
        off("off", a->nFileOffset);
        off("ext", a->nFileExtension);
        printf(" title '%s' filter %lu flags %08lx\n", a->lpstrFileTitle ? a->lpstrFileTitle : "(none)", a->nFilterIndex, a->Flags);
        return;
    }
    if (o->Flags & OFN_ALLOWMULTISELECT && o->lpstrFile && o->nMaxFile >= cwdlen + 20) {
        const wchar_t *p = o->lpstrFile;
        printf("    files '");
        if (!_wcsnicmp(p, cwd, cwdlen)) {
            printf("<cwd>");
            p += cwdlen;
        }
        for (int i = 0; p + i < o->lpstrFile + o->nMaxFile; i++) {
            printf("%lc", p[i] ? p[i] : '|');
            if (p[i] == '#' || (!p[i] && i > 0 && !p[i - 1]))
                break;
        }
        printf("'");
    } else if (o->lpstrFile && o->nMaxFile < cwdlen + 20) {
        printf("    first word c+%d", (int)(*(WORD *)o->lpstrFile - cwdlen));
    } else {
        printf("    file '");
        pr(o->lpstrFile);
        printf("'");
    }
    off("off", o->nFileOffset);
    off("ext", o->nFileExtension);
    if (o->lpstrFileTitle)
        printf(" title '%ls'", o->lpstrFileTitle);
    printf(" filter %lu flags %08lx", o->nFilterIndex, o->Flags);
    if (o->lpstrCustomFilter) {
        printf(" custom '");
        for (wchar_t *p = o->lpstrCustomFilter; *p || p[1]; p++)
            printf("%lc", *p ? *p : '|');
        printf("'");
    }
    printf("\n");
}

static UINT_PTR CALLBACK hook(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_INITDIALOG) {
        dlg = h;
        OPENFILENAMEW *o = (OPENFILENAMEW *)lp;
        printf("  WM_INITDIALOG lParam is the structure %d, lCustData %llx\n", o != NULL, (unsigned long long)o->lCustData);
        return TRUE;
    }
    if (m == fileok) {
        printf("  FILEOKSTRING wParam %llx\n", (unsigned long long)wp);
        dump((OPENFILENAMEW *)lp);
        if (reject) {
            reject = 0;
            printf("  (refused)\n");
            return 1;
        }
        return 0;
    }
    return 0;
}

static wchar_t file[MAX_PATH], title[MAX_PATH], custom[64];

static void run(const char *what, int save, DWORD flags, const wchar_t *filter, DWORD index, const wchar_t *defext, const wchar_t *init,
                const wchar_t *dir, DWORD maxfile, const wchar_t **script)
{
    OPENFILENAMEW o = {0};
    printf("%s\n", what);
    o.lStructSize = sizeof o;
    o.Flags = flags | OFN_ENABLEHOOK | OFN_DONTADDTORECENT;
    o.lpfnHook = hook;
    o.lpstrFilter = filter;
    o.nFilterIndex = index;
    o.lpstrDefExt = defext;
    if (flags & OFN_ALLOWMULTISELECT) {
        wmemset(file, L'#', MAX_PATH);
        file[MAX_PATH - 1] = 0;
    }
    wcscpy(file, init ? init : L"");
    o.lpstrFile = file;
    o.nMaxFile = maxfile ? maxfile : MAX_PATH;
    o.lpstrFileTitle = title;
    o.nMaxFileTitle = titlemax ? titlemax : MAX_PATH;
    title[0] = 0;
    memset(custom, 0, sizeof custom);
    wcscpy(custom, L"Mine");
    o.lpstrCustomFilter = custom;
    o.nMaxCustFilter = 64;
    o.lpstrInitialDir = dir;
    o.lCustData = 0x1234;
    steps = script;
    stepi = 0;
    dlg = NULL;
    BOOL r = save ? GetSaveFileNameW(&o) : GetOpenFileNameW(&o);
    DWORD e = CommDlgExtendedError();
    printf("  -> %d error %#lx\n", r, e);
    if (flags & OFN_ALLOWMULTISELECT) {
        if (r || e)
            dump(&o);
        SetCurrentDirectoryW(cwd);
        return;
    }
    dump(&o);
    if (r) {
        wchar_t cur[MAX_PATH];
        GetCurrentDirectoryW(MAX_PATH, cur);
        printf("    current directory '");
        pr(cur);
        printf("'\n");
    }
    SetCurrentDirectoryW(cwd);
}

#define S(...) (const wchar_t *[]){__VA_ARGS__, NULL}

int main(void)
{
    GetCurrentDirectoryW(MAX_PATH, cwd);
    cwdlen = wcslen(cwd);
    fileok = RegisterWindowMessageW(FILEOKSTRINGW);
    CreateDirectoryW(L"cd", NULL);
    CreateDirectoryW(L"cd\\sub", NULL);
    const wchar_t *files[] = {L"cd\\a.txt", L"cd\\b.log", L"cd\\noext", L"cd\\sub\\c.txt", L"cd\\two.dots.txt", L"cd\\ro.txt"};
    for (int i = 0; i < 6; i++) {
        SetFileAttributesW(files[i], FILE_ATTRIBUTE_NORMAL);
        HANDLE f = CreateFileW(files[i], GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
        CloseHandle(f);
    }
    SetFileAttributesW(L"cd\\ro.txt", FILE_ATTRIBUTE_READONLY);
    wchar_t dir[MAX_PATH];
    swprintf(dir, MAX_PATH, L"%ls\\cd", cwd);
    SetTimer(NULL, 0, 30, tick);
    const wchar_t *flt = L"Text (*.txt)\0*.txt\0Logs\0*.log;*.txt\0All files\0*.*\0";

    run("open: a, the default extension added, must exist", 0, OFN_FILEMUSTEXIST | OFN_HIDEREADONLY, flt, 1, L"txt", NULL, dir, 0, S(L"a"));
    run("open: a.txt", 0, OFN_FILEMUSTEXIST | OFN_HIDEREADONLY, flt, 1, L"txt", NULL, dir, 0, S(L"a.txt"));
    run("open: noext with a default extension, must exist", 0, OFN_FILEMUSTEXIST, flt, 3, L"txt", NULL, dir, 0, S(L"noext"));
    run("open: noext without a default extension", 0, OFN_FILEMUSTEXIST, flt, 3, NULL, NULL, dir, 0, S(L"noext"));
    run("open: noext, filter 1, default extension", 0, 0, flt, 1, L"txt", NULL, dir, 0, S(L"noext"));
    run("save: noext, default extension", 1, 0, flt, 1, L"txt", NULL, dir, 0, S(L"noext"));
    run("open: missing.txt (not found), then b.log", 0, OFN_FILEMUSTEXIST, flt, 1, L"txt", NULL, dir, 0, S(L"missing.txt", L"!1", L"b.log"));
    run("open: zzz (not found with its extension), then a", 0, OFN_FILEMUSTEXIST, flt, 1, L"txt", NULL, dir, 0, S(L"zzz", L"!1", L"a"));
    run("open: sub (a folder), then c.txt", 0, OFN_FILEMUSTEXIST, flt, 1, NULL, NULL, dir, 0, S(L"sub", L"c.txt"));
    run("open: sub\\c.txt", 0, 0, flt, 1, NULL, NULL, dir, 0, S(L"sub\\c.txt"));
    run("open: sub/c.txt", 0, 0, flt, 1, NULL, NULL, dir, 0, S(L"sub/c.txt"));
    run("open: ..\\cd\\a.txt", 0, 0, flt, 1, NULL, NULL, dir, 0, S(L"..\\cd\\a.txt"));
    run("open: sub\\ then .. then a.txt", 0, 0, flt, 1, NULL, NULL, dir, 0, S(L"sub\\", L"..", L"a.txt"));
    run("open: *.log (a pattern), then b.log", 0, 0, flt, 1, NULL, NULL, dir, 0, S(L"*.log", L"b.log"));
    run("open: a. with a default extension", 0, 0, flt, 1, L"txt", NULL, dir, 0, S(L"a."));
    run("open: a. without a default extension", 0, 0, flt, 1, NULL, NULL, dir, 0, S(L"a."));
    run("open: two.dots", 0, 0, flt, 1, L"txt", NULL, dir, 0, S(L"two.dots"));
    run("open: new.txt (need not exist)", 0, 0, flt, 1, NULL, NULL, dir, 0, S(L"new.txt"));
    run("open: spaces around a.txt", 0, 0, flt, 1, L"txt", NULL, dir, 0, S(L"  a.txt  "));
    run("open: a default extension of four letters", 0, 0, flt, 1, L"text", NULL, dir, 0, S(L"q"));
    run("open: a default extension with its dot", 0, 0, flt, 1, L".txt", NULL, dir, 0, S(L"q"));
    run("open: nodir\\x.txt, the path must exist", 0, OFN_PATHMUSTEXIST, flt, 1, NULL, NULL, dir, 0, S(L"nodir\\x.txt", L"!1"));
    run("open: new2.txt, create? no, then yes", 0, OFN_CREATEPROMPT, flt, 1, NULL, NULL, dir, 0, S(L"new2.txt", L"!7", L"new2.txt", L"!6"));
    run("open: a<b (not valid)", 0, 0, flt, 1, NULL, NULL, dir, 0, S(L"a<b", L"!1"));
    run("open: \"a.txt\" (not valid)", 0, 0, flt, 1, L"txt", NULL, dir, 0, S(L"\"a.txt\"", L"!1"));
    run("save: a.txt, replace? no, then yes", 1, OFN_OVERWRITEPROMPT, flt, 1, L"txt", NULL, dir, 0, S(L"a.txt", L"!7", L"a.txt", L"!6"));
    run("save: a.txt, refused by the hook, then taken", 1, OFN_OVERWRITEPROMPT, flt, 1, L"txt", NULL, dir, 0, S(L"^", L"a.txt", L"!6", L"a.txt", L"!6"));
    run("save: newfile, the default extension added", 1, OFN_OVERWRITEPROMPT, flt, 1, L"txt", NULL, dir, 0, S(L"newfile"));
    run("save: x.log with the default extension txt", 1, 0, flt, 1, L"txt", NULL, dir, 0, S(L"x.log"));
    run("save: x.TXT with the default extension txt", 1, 0, flt, 1, L"txt", NULL, dir, 0, S(L"x.TXT"));
    run("save: ro.txt (read-only), replace? yes", 1, OFN_OVERWRITEPROMPT, flt, 1, L"txt", NULL, dir, 0, S(L"ro.txt", L"!6"));
    run("save: ro.txt with OFN_NOREADONLYRETURN", 1, OFN_NOREADONLYRETURN, flt, 1, L"txt", NULL, dir, 0, S(L"ro.txt", L"!1"));
    run("open: lpstrFile of 10 characters", 0, 0, flt, 1, NULL, NULL, dir, 10, S(L"a.txt"));
    run("open: read-only checked", 0, 0, flt, 1, NULL, NULL, dir, 0, S(L"#", L"a.txt"));
    titlemax = 3;
    run("open: lpstrFileTitle of 3 characters", 0, 0, flt, 1, NULL, NULL, dir, 0, S(L"two.dots.txt"));
    titlemax = 0;
    run("open: lpstrFile starts as sub\\c.txt", 0, 0, flt, 1, NULL, L"sub\\c.txt", dir, 0, S(L"c.txt"));
    run("open: lpstrFile starts as a<b", 0, 0, flt, 1, NULL, L"a<b", dir, 0, S(L"a.txt"));
    run("open: cancelled", 0, 0, flt, 1, NULL, NULL, dir, 0, (const wchar_t *[]){NULL});
    run("open: nFilterIndex 0", 0, 0, flt, 0, NULL, NULL, dir, 0, S(L"a.txt"));
    run("open: nFilterIndex 9", 0, 0, flt, 9, NULL, NULL, dir, 0, S(L"a.txt"));
    run("open: no filter", 0, 0, NULL, 0, NULL, NULL, dir, 0, S(L"a.txt"));
    run("open: OFN_NOCHANGEDIR", 0, OFN_NOCHANGEDIR, flt, 1, NULL, NULL, dir, 0, S(L"sub\\c.txt"));
    run("save: OFN_NOCHANGEDIR", 1, OFN_NOCHANGEDIR, flt, 1, NULL, NULL, dir, 0, S(L"sub\\c.txt"));

    /* Several files (the old style). */
    {
        HANDLE f = CreateFileW(L"cd\\c.txt", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
        CloseHandle(f);
    }
    DWORD M = OFN_ALLOWMULTISELECT;
    run("several: typed a.txt b.log", 0, M, flt, 3, NULL, NULL, dir, 0, S(L"a.txt b.log"));
    run("several: typed a.txt alone", 0, M, flt, 3, NULL, NULL, dir, 0, S(L"a.txt"));
    run("several: typed in quotes (not valid in the old style)", 0, M, flt, 3, NULL, NULL, dir, 0, S(L"\"a.txt\" \"b.log\"", L"!1"));
    run("several: a.txt and c.txt chosen in the list", 0, M, flt, 3, NULL, NULL, dir, 0, S(L"La.txt\0c.txt\0", L"O"));
    run("several: a.txt alone chosen in the list", 0, M, flt, 3, NULL, NULL, dir, 0, S(L"La.txt\0", L"O"));
    run("several: zz.txt not there, must exist", 0, M | OFN_FILEMUSTEXIST, flt, 3, NULL, NULL, dir, 0, S(L"a.txt zz.txt", L"!1"));
    run("several: sub\\c.txt a.txt, kept as typed", 0, M, flt, 3, NULL, NULL, dir, 0, S(L"sub\\c.txt a.txt"));
    run("several: lpstrFile of the current directory's length and 10", 0, M, flt, 3, NULL, NULL, dir, (int)cwdlen + 10, S(L"a.txt b.log"));
    run("several: a.txt twice", 0, M, flt, 3, NULL, NULL, dir, 0, S(L"a.txt a.txt"));
    run("several: *.txt, then two chosen in the list", 0, M, flt, 3, NULL, NULL, dir, 0, S(L"*.txt", L"La.txt\0c.txt\0", L"O"));
    run("several: save", 1, M, flt, 3, NULL, NULL, dir, 0, S(L"a.txt b.log"));
    run("several: read-only checked", 0, M, flt, 3, NULL, NULL, dir, 0, S(L"#", L"a.txt b.log"));
    run("several: new names, OFN_HIDEREADONLY", 0, M | OFN_HIDEREADONLY, flt, 3, NULL, NULL, dir, 0, S(L"new1.txt new2.txt"));

    /* The ANSI calls. */
    {
        static char af[MAX_PATH], at[MAX_PATH];
        char adir[MAX_PATH];
        WideCharToMultiByte(CP_ACP, 0, dir, -1, adir, MAX_PATH, NULL, NULL);
        OPENFILENAMEA a = {0};
        a.lStructSize = sizeof a;
        a.Flags = OFN_ENABLEHOOK | OFN_DONTADDTORECENT | OFN_FILEMUSTEXIST;
        a.lpfnHook = (LPOFNHOOKPROC)hook;
        a.lpstrFilter = "Text\0*.txt\0";
        a.nFilterIndex = 1;
        a.lpstrDefExt = "txt";
        a.lpstrFile = af;
        a.nMaxFile = MAX_PATH;
        a.lpstrFileTitle = at;
        a.nMaxFileTitle = MAX_PATH;
        a.lpstrInitialDir = adir;
        ansi_case = 1;
        printf("GetOpenFileNameA: a\n");
        steps = S(L"a");
        stepi = 0;
        BOOL r = GetOpenFileNameA(&a);
        DWORD e = CommDlgExtendedError();
        printf("  -> %d error %#lx\n", r, e);
        char *p = strstr(af, "\\cd\\");
        printf("    file '...%s' name at end-%d ext at end-%d title '%s' flags %08lx\n", p ? p : af, (int)(strlen(af) - a.nFileOffset),
               (int)(strlen(af) - a.nFileExtension), at, a.Flags);
        SetCurrentDirectoryW(cwd);
        printf("GetSaveFileNameA: lpstrFile of 8\n");
        a.Flags = OFN_ENABLEHOOK | OFN_DONTADDTORECENT;
        a.nMaxFile = 8;
        af[0] = 0;
        steps = S(L"b.log");
        stepi = 0;
        r = GetSaveFileNameA(&a);
        e = CommDlgExtendedError();
        printf("  -> %d error %#lx first word end+%d\n", r, e, (int)(*(WORD *)af - (cwdlen + 9)));
        ansi_case = 0;
        SetCurrentDirectoryW(cwd);
    }

    /* Errors before a dialog shows. */
    {
        OPENFILENAMEW o = {0};
        int r;
        o.lStructSize = 10;
        o.lpstrFile = file;
        o.nMaxFile = MAX_PATH;
        r = GetOpenFileNameW(&o);
        printf("lStructSize 10 -> %d error %#lx\n", r, CommDlgExtendedError());
        o.lStructSize = sizeof o;
        o.Flags = OFN_ENABLEHOOK;
        r = GetSaveFileNameW(&o);
        printf("OFN_ENABLEHOOK without a hook -> %d error %#lx\n", r, CommDlgExtendedError());
        o.Flags = OFN_ENABLETEMPLATE;
        r = GetOpenFileNameW(&o);
        printf("OFN_ENABLETEMPLATE without a template -> %d error %#lx\n", r, CommDlgExtendedError());
        o.Flags = OFN_ENABLEHOOK | OFN_DONTADDTORECENT;
        o.lpfnHook = hook;
        o.nMaxFile = 0;
        r = GetOpenFileNameW(&o);
        printf("nMaxFile 0 -> %d error %#lx\n", r, CommDlgExtendedError());
        /* The order of the checks: nMaxFile before the hook and the
           template; the hook before the template. */
        o.lpstrFile = NULL;
        o.nMaxFile = 0;
        r = GetOpenFileNameW(&o);
        printf("lpstrFile NULL and nMaxFile 0 -> %d error %#lx\n", r, CommDlgExtendedError());
        o.lpstrFile = file;
        o.Flags = OFN_ENABLEHOOK;
        o.lpfnHook = NULL;
        r = GetOpenFileNameW(&o);
        printf("nMaxFile 0 and OFN_ENABLEHOOK without a hook -> %d error %#lx\n", r, CommDlgExtendedError());
        o.Flags = OFN_ENABLETEMPLATE;
        r = GetOpenFileNameW(&o);
        printf("nMaxFile 0 and OFN_ENABLETEMPLATE without a template -> %d error %#lx\n", r, CommDlgExtendedError());
        o.nMaxFile = MAX_PATH;
        o.Flags = OFN_ENABLETEMPLATEHANDLE | OFN_ENABLEHOOK;
        o.lpfnHook = hook;
        o.hInstance = NULL;
        r = GetOpenFileNameW(&o);
        printf("OFN_ENABLETEMPLATEHANDLE with hInstance NULL -> %d error %#lx\n", r, CommDlgExtendedError());
        o.Flags = OFN_ENABLETEMPLATEHANDLE | OFN_ENABLEHOOK;
        o.lpfnHook = NULL;
        r = GetOpenFileNameW(&o);
        printf("OFN_ENABLETEMPLATEHANDLE with hInstance NULL and no hook -> %d error %#lx\n", r, CommDlgExtendedError());
        o.Flags = OFN_ENABLEHOOK | OFN_DONTADDTORECENT;
        o.lpfnHook = hook;
        o.lStructSize = OPENFILENAME_SIZE_VERSION_400W;
        o.nMaxFile = MAX_PATH;
        o.lpstrInitialDir = dir;
        file[0] = 0;
        steps = S(L"a.txt");
        stepi = 0;
        r = GetOpenFileNameW(&o);
        printf("OPENFILENAME_SIZE_VERSION_400 -> %d error %#lx\n", r, CommDlgExtendedError());
        dump(&o);
        SetCurrentDirectoryW(cwd);
    }
    {
        wchar_t t[64];
        short r;
        r = GetFileTitleW(L"C:\\x\\abc.txt", t, 64);
        printf("GetFileTitle: %d '%ls'", r, t);
        r = GetFileTitleW(L"C:\\x\\abc.txt", t, 3);
        printf(", too small %d", r);
        r = GetFileTitleW(L"abc", t, 64);
        printf(", %d '%ls'\n", r, t);
        const wchar_t *names[] = {L"C:\\nosuchdir\\", L"C:\\nosuchdir\\a*b", L"a/b", L"C:\\nosuchdir\\a<b.txt", L"nosuchdir\\.", L"nosuchdir\\x\\\\", L""};
        for (int i = 0; i < 7; i++) {
            wmemset(t, L'#', 63);
            t[63] = 0;
            r = GetFileTitleW(names[i], t, 64);
            printf("GetFileTitle('%ls'): %d '%.12ls'\n", names[i], r, t);
        }
        r = GetFileTitleW(L"C:\\x\\abc.txt", NULL, 0);
        printf("GetFileTitle into NULL: %d\n", r);
        char ta[64];
        r = GetFileTitleA("x\\y.z", ta, 64);
        printf("GetFileTitleA: %d '%s'\n", r, ta);
    }
    return 0;
}
