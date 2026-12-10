/* Shared by the control tests (ctl*.c): a parent window that prints what
   its controls tell it (WM_COMMAND with each class's notification names,
   WM_NOTIFY, WM_CTLCOLOR*, WM_DRAWITEM, WM_MEASUREITEM, WM_COMPAREITEM,
   WM_DELETEITEM, WM_VKEYTOITEM, WM_CHARTOITEM, WM_HSCROLL, WM_VSCROLL,
   WM_PARENTNOTIFY), and controls subclassed to print the messages they
   get (so what a control sends itself shows too).

   The parent prints nothing about its own activation, painting or
   position: the tests are about the controls, and those messages depend
   on the host's foreground. Controls are named with wl_add (wndlog.h), so
   no handle is printed. */
#include "wndlog.h"
#include <string.h>

static HWND cl_parent;
/* What the parent answers for WM_CTLCOLOR* (0: DefWindowProc's), and
   whether it prints them, with the colours DefWindowProc set in the DC
   (each message from each control once: how often a control paints is
   Windows's business; cl_colors_again forgets which were printed). */
static HBRUSH cl_ctlcolor;
static int cl_print_colors;
static HWND cl_colors_seen[256];
static UINT cl_colors_seen_msg[256];
static int cl_colors_seen_count;

static void cl_colors_again(void)
{
    cl_colors_seen_count = 0;
}

static int cl_colors_first(HWND h, UINT m)
{
    for (int i = 0; i < cl_colors_seen_count; i++)
        if (cl_colors_seen[i] == h && cl_colors_seen_msg[i] == m)
            return 0;
    if (cl_colors_seen_count < 256) {
        cl_colors_seen[cl_colors_seen_count] = h;
        cl_colors_seen_msg[cl_colors_seen_count++] = m;
    }
    return 1;
}
/* What the parent answers for WM_MEASUREITEM's height (0: leave it),
   WM_COMPAREITEM (by item data when set), WM_VKEYTOITEM and
   WM_CHARTOITEM. */
static int cl_measure_height;
static int cl_compare_by_data;
static LRESULT cl_vkey_result = -1, cl_char_result = -1;

static const char *cl_class(HWND h)
{
    static char name[64];
    name[0] = 0;
    GetClassNameA(h, name, sizeof name);
    return name;
}

static int cl_is(HWND h, const char *cls)
{
    return lstrcmpiA(cl_class(h), cls) == 0;
}

static const char *cl_code(HWND from, UINT code, char *buf)
{
    static const char *bn[] = {"BN_CLICKED", "BN_PAINT", "BN_HILITE", "BN_UNHILITE", "BN_DISABLE", "BN_DBLCLK", "BN_SETFOCUS", "BN_KILLFOCUS"};
    static const char *stn[] = {"STN_CLICKED", "STN_DBLCLK", "STN_ENABLE", "STN_DISABLE"};
    static const char *lbn[] = {"0", "LBN_SELCHANGE", "LBN_DBLCLK", "LBN_SELCANCEL", "LBN_SETFOCUS", "LBN_KILLFOCUS"};
    static const char *cbn[] = {"0", "CBN_SELCHANGE", "CBN_DBLCLK", "CBN_SETFOCUS", "CBN_KILLFOCUS", "CBN_EDITCHANGE", "CBN_EDITUPDATE",
                                "CBN_DROPDOWN", "CBN_CLOSEUP", "CBN_SELENDOK", "CBN_SELENDCANCEL"};
    if (from && cl_is(from, "Button") && code <= 7)
        return bn[code];
    if (from && cl_is(from, "Static") && code <= 3)
        return stn[code];
    if (from && (cl_is(from, "ListBox") || cl_is(from, "ComboLBox"))) {
        if (code == 0xFFFE)
            return "LBN_ERRSPACE";
        if (code <= 5)
            return lbn[code];
    }
    if (from && cl_is(from, "ComboBox")) {
        if (code == 0xFFFF)
            return "CBN_ERRSPACE";
        if (code <= 10)
            return cbn[code];
    }
    if (from && cl_is(from, "Edit")) {
        switch (code) {
        case EN_SETFOCUS: return "EN_SETFOCUS";
        case EN_KILLFOCUS: return "EN_KILLFOCUS";
        case EN_CHANGE: return "EN_CHANGE";
        case EN_UPDATE: return "EN_UPDATE";
        case EN_ERRSPACE: return "EN_ERRSPACE";
        case EN_MAXTEXT: return "EN_MAXTEXT";
        case EN_HSCROLL: return "EN_HSCROLL";
        case EN_VSCROLL: return "EN_VSCROLL";
        case EN_ALIGN_LTR_EC: return "EN_ALIGN_LTR_EC";
        case EN_ALIGN_RTL_EC: return "EN_ALIGN_RTL_EC";
        }
    }
    sprintf(buf, "%u", code);
    return buf;
}

static const char *cl_sb_code(UINT c)
{
    static const char *n[] = {"SB_LINEUP", "SB_LINEDOWN", "SB_PAGEUP", "SB_PAGEDOWN", "SB_THUMBPOSITION", "SB_THUMBTRACK", "SB_TOP", "SB_BOTTOM", "SB_ENDSCROLL"};
    return c <= 8 ? n[c] : "?";
}

static const char *cl_ctlcolor_name(UINT m)
{
    switch (m) {
    case WM_CTLCOLORMSGBOX: return "WM_CTLCOLORMSGBOX";
    case WM_CTLCOLOREDIT: return "WM_CTLCOLOREDIT";
    case WM_CTLCOLORLISTBOX: return "WM_CTLCOLORLISTBOX";
    case WM_CTLCOLORBTN: return "WM_CTLCOLORBTN";
    case WM_CTLCOLORDLG: return "WM_CTLCOLORDLG";
    case WM_CTLCOLORSCROLLBAR: return "WM_CTLCOLORSCROLLBAR";
    case WM_CTLCOLORSTATIC: return "WM_CTLCOLORSTATIC";
    }
    return NULL;
}

/* A system brush's colour index, or -1. */
static int cl_sys_brush(HBRUSH b)
{
    for (int i = 0; i < 31; i++)
        if (b && GetSysColorBrush(i) == b)
            return i;
    return -1;
}

static void cl_rect(const RECT *r)
{
    wl_printf(" rect %ld %ld %ld %ld", r->left, r->top, r->right, r->bottom);
}

static const char *cl_odt(UINT t)
{
    switch (t) {
    case ODT_MENU: return "menu";
    case ODT_LISTBOX: return "listbox";
    case ODT_COMBOBOX: return "combobox";
    case ODT_BUTTON: return "button";
    case ODT_STATIC: return "static";
    }
    return "?";
}

/* Prints a message the parent got from a control; returns 1 if it was
   one (with what to answer in *r), else 0. */
static int cl_parent_msg(HWND h, UINT m, WPARAM wp, LPARAM lp, LRESULT *r)
{
    char buf[16];
    switch (m) {
    case WM_COMMAND:
        if (lp)
            wl_printf("  %s WM_COMMAND id %u %s from %s\n", wl(h), LOWORD(wp), cl_code((HWND)lp, HIWORD(wp), buf), wl((HWND)lp));
        else
            wl_printf("  %s WM_COMMAND id %u code %u\n", wl(h), LOWORD(wp), HIWORD(wp));
        *r = 0;
        return 1;
    case WM_NOTIFY: {
        NMHDR *n = (NMHDR *)lp;
        wl_printf("  %s WM_NOTIFY id %llu code %d from %s\n", wl(h), (unsigned long long)wp, (int)n->code, wl(n->hwndFrom));
        *r = 0;
        return 1;
    }
    case WM_CTLCOLORMSGBOX:
    case WM_CTLCOLOREDIT:
    case WM_CTLCOLORLISTBOX:
    case WM_CTLCOLORBTN:
    case WM_CTLCOLORDLG:
    case WM_CTLCOLORSCROLLBAR:
    case WM_CTLCOLORSTATIC: {
        int print = cl_print_colors && cl_colors_first((HWND)lp, m);
        if (print)
            wl_printf("  %s %s from %s", wl(h), cl_ctlcolor_name(m), wl((HWND)lp));
        if (cl_ctlcolor) {
            SetTextColor((HDC)wp, RGB(1, 2, 3));
            SetBkColor((HDC)wp, RGB(4, 5, 6));
            *r = (LRESULT)cl_ctlcolor;
        } else {
            *r = DefWindowProcA(h, m, wp, lp);
            if (print)
                wl_printf(" = brush %d text %06lx bk %06lx mode %d", cl_sys_brush((HBRUSH)*r), (unsigned long)GetTextColor((HDC)wp),
                          (unsigned long)GetBkColor((HDC)wp), GetBkMode((HDC)wp));
        }
        if (print)
            wl_printf("\n");
        return 1;
    }
    case WM_DRAWITEM: {
        DRAWITEMSTRUCT *d = (DRAWITEMSTRUCT *)lp;
        wl_printf("  %s WM_DRAWITEM %llu type %s id %u item %d action %x state %x from %s", wl(h), (unsigned long long)wp, cl_odt(d->CtlType),
                  d->CtlID, (int)d->itemID, d->itemAction, d->itemState, wl(d->hwndItem));
        cl_rect(&d->rcItem);
        wl_printf(" data %llx\n", (unsigned long long)d->itemData);
        *r = 1;
        return 1;
    }
    case WM_MEASUREITEM: {
        MEASUREITEMSTRUCT *d = (MEASUREITEMSTRUCT *)lp;
        wl_printf("  %s WM_MEASUREITEM %llu type %s id %u item %d width %u height %u data %llx\n", wl(h), (unsigned long long)wp, cl_odt(d->CtlType),
                  d->CtlID, (int)d->itemID, d->itemWidth, d->itemHeight, (unsigned long long)d->itemData);
        if (cl_measure_height)
            d->itemHeight = cl_measure_height + (d->itemID == (UINT)-1 ? 0 : (int)d->itemID % 3);
        *r = 1;
        return 1;
    }
    case WM_COMPAREITEM: {
        COMPAREITEMSTRUCT *c = (COMPAREITEMSTRUCT *)lp;
        wl_printf("  %s WM_COMPAREITEM %llu type %s id %u from %s item1 %d data1 %llx item2 %d data2 %llx\n", wl(h), (unsigned long long)wp,
                  cl_odt(c->CtlType), c->CtlID, wl(c->hwndItem), (int)c->itemID1, (unsigned long long)c->itemData1, (int)c->itemID2,
                  (unsigned long long)c->itemData2);
        *r = c->itemData1 < c->itemData2 ? -1 : c->itemData1 > c->itemData2 ? 1 : 0;
        return 1;
    }
    case WM_DELETEITEM: {
        DELETEITEMSTRUCT *d = (DELETEITEMSTRUCT *)lp;
        wl_printf("  %s WM_DELETEITEM %llu type %s id %u item %d from %s data %llx\n", wl(h), (unsigned long long)wp, cl_odt(d->CtlType), d->CtlID,
                  (int)d->itemID, wl(d->hwndItem), (unsigned long long)d->itemData);
        *r = 1;
        return 1;
    }
    case WM_VKEYTOITEM:
    case WM_CHARTOITEM:
        wl_printf("  %s %s key %u caret %d from %s\n", wl(h), m == WM_VKEYTOITEM ? "WM_VKEYTOITEM" : "WM_CHARTOITEM", LOWORD(wp), (short)HIWORD(wp),
                  wl((HWND)lp));
        *r = m == WM_VKEYTOITEM ? cl_vkey_result : cl_char_result;
        return 1;
    case WM_HSCROLL:
    case WM_VSCROLL:
        wl_printf("  %s %s %s pos %d from %s\n", wl(h), m == WM_HSCROLL ? "WM_HSCROLL" : "WM_VSCROLL", cl_sb_code(LOWORD(wp)), (short)HIWORD(wp),
                  wl((HWND)lp));
        *r = 0;
        return 1;
    case WM_PARENTNOTIFY:
        wl_print(h, m, wp, lp, 0);
        *r = 0;
        return 1;
    }
    return 0;
}

static LRESULT CALLBACK cl_parent_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    LRESULT r;
    if (wl_on) {
        DWORD e = GetLastError();
        int done = cl_parent_msg(h, m, wp, lp, &r);
        SetLastError(e);
        if (done)
            return r;
    }
    return DefWindowProcA(h, m, wp, lp);
}

/* ----------------------------------------------- subclassed controls ---- */

#define CL_MAX 32
static HWND cl_sub_hwnd[CL_MAX];
static WNDPROC cl_sub_old[CL_MAX];
static int cl_sub_count;
/* Controls' own messages are printed only while this is set; painting
   and input messages too while these are. */
static int cl_sub_on, cl_sub_paint, cl_sub_input;

static const char *cl_ctl_msg(UINT m)
{
    switch (m) {
    case BM_GETCHECK: return "BM_GETCHECK";
    case BM_SETCHECK: return "BM_SETCHECK";
    case BM_GETSTATE: return "BM_GETSTATE";
    case BM_SETSTATE: return "BM_SETSTATE";
    case BM_SETSTYLE: return "BM_SETSTYLE";
    case BM_CLICK: return "BM_CLICK";
    case BM_GETIMAGE: return "BM_GETIMAGE";
    case BM_SETIMAGE: return "BM_SETIMAGE";
    case BM_SETDONTCLICK: return "BM_SETDONTCLICK";
    case WM_GETDLGCODE: return "WM_GETDLGCODE";
    case WM_SETFONT: return "WM_SETFONT";
    case WM_GETFONT: return "WM_GETFONT";
    case WM_CTLCOLORBTN: return "WM_CTLCOLORBTN";
    case WM_CTLCOLOREDIT: return "WM_CTLCOLOREDIT";
    case WM_CTLCOLORLISTBOX: return "WM_CTLCOLORLISTBOX";
    case WM_CTLCOLORSTATIC: return "WM_CTLCOLORSTATIC";
    case WM_COMMAND: return "WM_COMMAND";
    case WM_PRINTCLIENT: return "WM_PRINTCLIENT";
    case WM_UPDATEUISTATE: return "WM_UPDATEUISTATE";
    case WM_CHANGEUISTATE: return "WM_CHANGEUISTATE";
    case WM_QUERYUISTATE: return "WM_QUERYUISTATE";
    case WM_HSCROLL: return "WM_HSCROLL";
    case WM_VSCROLL: return "WM_VSCROLL";
    case EM_GETSEL: return "EM_GETSEL";
    case EM_GETRECT: return "EM_GETRECT";
    case EM_SETRECT: return "EM_SETRECT";
    case EM_SETRECTNP: return "EM_SETRECTNP";
    case EM_SCROLL: return "EM_SCROLL";
    case EM_GETLINECOUNT: return "EM_GETLINECOUNT";
    case EM_GETHANDLE: return "EM_GETHANDLE";
    case EM_GETTHUMB: return "EM_GETTHUMB";
    case EM_LINEINDEX: return "EM_LINEINDEX";
    case EM_LINELENGTH: return "EM_LINELENGTH";
    case EM_GETLINE: return "EM_GETLINE";
    case EM_CANUNDO: return "EM_CANUNDO";
    case EM_FMTLINES: return "EM_FMTLINES";
    case EM_LINEFROMCHAR: return "EM_LINEFROMCHAR";
    case EM_SETTABSTOPS: return "EM_SETTABSTOPS";
    case EM_SETPASSWORDCHAR: return "EM_SETPASSWORDCHAR";
    case EM_EMPTYUNDOBUFFER: return "EM_EMPTYUNDOBUFFER";
    case EM_GETFIRSTVISIBLELINE: return "EM_GETFIRSTVISIBLELINE";
    case EM_GETPASSWORDCHAR: return "EM_GETPASSWORDCHAR";
    case EM_SETMARGINS: return "EM_SETMARGINS";
    case EM_GETMARGINS: return "EM_GETMARGINS";
    case EM_GETLIMITTEXT: return "EM_GETLIMITTEXT";
    case EM_POSFROMCHAR: return "EM_POSFROMCHAR";
    case EM_CHARFROMPOS: return "EM_CHARFROMPOS";
    case WM_UNDO: return "WM_UNDO";
    case WM_CUT: return "WM_CUT";
    case WM_COPY: return "WM_COPY";
    case WM_PASTE: return "WM_PASTE";
    case WM_CLEAR: return "WM_CLEAR";
    case LB_GETSEL: return "LB_GETSEL";
    case LB_GETSELCOUNT: return "LB_GETSELCOUNT";
    case LB_GETSELITEMS: return "LB_GETSELITEMS";
    case LB_GETCARETINDEX: return "LB_GETCARETINDEX";
    case LB_SETITEMDATA: return "LB_SETITEMDATA";
    case LB_SETITEMHEIGHT: return "LB_SETITEMHEIGHT";
    case LB_GETITEMRECT: return "LB_GETITEMRECT";
    case LB_ITEMFROMPOINT: return "LB_ITEMFROMPOINT";
    case LB_SELITEMRANGE: return "LB_SELITEMRANGE";
    case LB_SELITEMRANGEEX: return "LB_SELITEMRANGEEX";
    case LB_SETANCHORINDEX: return "LB_SETANCHORINDEX";
    case LB_GETANCHORINDEX: return "LB_GETANCHORINDEX";
    case LB_SETCOLUMNWIDTH: return "LB_SETCOLUMNWIDTH";
    case LB_SETHORIZONTALEXTENT: return "LB_SETHORIZONTALEXTENT";
    case LB_GETHORIZONTALEXTENT: return "LB_GETHORIZONTALEXTENT";
    case LB_SETCOUNT: return "LB_SETCOUNT";
    case LB_INITSTORAGE: return "LB_INITSTORAGE";
    case LB_DIR: return "LB_DIR";
    case CB_ADDSTRING: return "CB_ADDSTRING";
    case CB_INSERTSTRING: return "CB_INSERTSTRING";
    case CB_DELETESTRING: return "CB_DELETESTRING";
    case CB_RESETCONTENT: return "CB_RESETCONTENT";
    case CB_GETCOUNT: return "CB_GETCOUNT";
    case CB_GETLBTEXT: return "CB_GETLBTEXT";
    case CB_GETLBTEXTLEN: return "CB_GETLBTEXTLEN";
    case CB_FINDSTRING: return "CB_FINDSTRING";
    case CB_FINDSTRINGEXACT: return "CB_FINDSTRINGEXACT";
    case CB_SELECTSTRING: return "CB_SELECTSTRING";
    case CB_GETITEMDATA: return "CB_GETITEMDATA";
    case CB_SETITEMDATA: return "CB_SETITEMDATA";
    case CB_LIMITTEXT: return "CB_LIMITTEXT";
    case CB_GETITEMHEIGHT: return "CB_GETITEMHEIGHT";
    case CB_SETITEMHEIGHT: return "CB_SETITEMHEIGHT";
    case CB_GETDROPPEDCONTROLRECT: return "CB_GETDROPPEDCONTROLRECT";
    case CB_SETEXTENDEDUI: return "CB_SETEXTENDEDUI";
    case CB_GETEXTENDEDUI: return "CB_GETEXTENDEDUI";
    case CB_GETTOPINDEX: return "CB_GETTOPINDEX";
    case CB_SETTOPINDEX: return "CB_SETTOPINDEX";
    case CB_GETDROPPEDWIDTH: return "CB_GETDROPPEDWIDTH";
    case CB_SETDROPPEDWIDTH: return "CB_SETDROPPEDWIDTH";
    case CB_GETCOMBOBOXINFO: return "CB_GETCOMBOBOXINFO";
    case EM_SETSEL: return "EM_SETSEL";
    case EM_REPLACESEL: return "EM_REPLACESEL";
    case EM_SCROLLCARET: return "EM_SCROLLCARET";
    case EM_LINESCROLL: return "EM_LINESCROLL";
    case EM_SETMODIFY: return "EM_SETMODIFY";
    case EM_GETMODIFY: return "EM_GETMODIFY";
    case EM_UNDO: return "EM_UNDO";
    case EM_SETLIMITTEXT: return "EM_SETLIMITTEXT";
    case EM_SETREADONLY: return "EM_SETREADONLY";
    case LB_SETCURSEL: return "LB_SETCURSEL";
    case LB_GETCURSEL: return "LB_GETCURSEL";
    case LB_SETSEL: return "LB_SETSEL";
    case LB_SETTOPINDEX: return "LB_SETTOPINDEX";
    case LB_SETCARETINDEX: return "LB_SETCARETINDEX";
    case LB_GETCOUNT: return "LB_GETCOUNT";
    case LB_GETTEXT: return "LB_GETTEXT";
    case LB_GETTEXTLEN: return "LB_GETTEXTLEN";
    case LB_GETITEMDATA: return "LB_GETITEMDATA";
    case LB_GETITEMHEIGHT: return "LB_GETITEMHEIGHT";
    case LB_FINDSTRING: return "LB_FINDSTRING";
    case LB_FINDSTRINGEXACT: return "LB_FINDSTRINGEXACT";
    case LB_ADDSTRING: return "LB_ADDSTRING";
    case LB_INSERTSTRING: return "LB_INSERTSTRING";
    case LB_DELETESTRING: return "LB_DELETESTRING";
    case LB_RESETCONTENT: return "LB_RESETCONTENT";
    case LB_SELECTSTRING: return "LB_SELECTSTRING";
    case LB_GETTOPINDEX: return "LB_GETTOPINDEX";
    case CB_SHOWDROPDOWN: return "CB_SHOWDROPDOWN";
    case CB_SETCURSEL: return "CB_SETCURSEL";
    case CB_GETCURSEL: return "CB_GETCURSEL";
    case CB_GETDROPPEDSTATE: return "CB_GETDROPPEDSTATE";
    case CB_SETEDITSEL: return "CB_SETEDITSEL";
    case CB_GETEDITSEL: return "CB_GETEDITSEL";
    case SBM_SETPOS: return "SBM_SETPOS";
    case SBM_GETPOS: return "SBM_GETPOS";
    case SBM_SETRANGE: return "SBM_SETRANGE";
    case SBM_SETRANGEREDRAW: return "SBM_SETRANGEREDRAW";
    case SBM_GETRANGE: return "SBM_GETRANGE";
    case SBM_ENABLE_ARROWS: return "SBM_ENABLE_ARROWS";
    case SBM_SETSCROLLINFO: return "SBM_SETSCROLLINFO";
    case SBM_GETSCROLLINFO: return "SBM_GETSCROLLINFO";
    case SBM_GETSCROLLBARINFO: return "SBM_GETSCROLLBARINFO";
    }
    return wl_msg(m);
}

/* Messages a subclassed control prints: those of the controls, the
   window's and input's, not painting or the IME's. */
static int cl_sub_skip(UINT m)
{
    return wl_skip(m) || m == WM_PAINT || m == WM_NCPAINT || m == WM_ERASEBKGND || m == WM_GETTEXTLENGTH || m == WM_GETTEXT ||
           m == WM_QUERYUISTATE || m == WM_CTLCOLORBTN || m == WM_CTLCOLOREDIT || m == WM_CTLCOLORLISTBOX || m == WM_CTLCOLORSTATIC ||
           m == WM_CTLCOLORSCROLLBAR || m == WM_PRINTCLIENT || m == 0x00AE || m == 0x00AF || m == 0x0118 || m == 0x0093 || m == 0x0094 ||
           /* The system asks the focus window whether it hides its text
              (for the input method), and a list box how many items it has
              when it tells accessibility clients of a focus or selection
              change (which clients run depends on the host). */
           m == EM_GETPASSWORDCHAR || m == LB_GETCOUNT;
}

static LRESULT CALLBACK cl_sub_proc(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    int i = 0;
    while (i < cl_sub_count && cl_sub_hwnd[i] != h)
        i++;
    if (i == cl_sub_count)
        return 0;
    if (cl_sub_on && (!cl_sub_skip(m) || (cl_sub_paint && (m == WM_PAINT || m == WM_ERASEBKGND || m == WM_NCPAINT)) ||
                      (cl_sub_input && wl_is_input(m) && m != WM_SETCURSOR && m != WM_NCHITTEST))) {
        DWORD e = GetLastError();
        const char *n = cl_ctl_msg(m);
        char num[16];
        if (!n) {
            sprintf(num, "msg %04x", m);
            n = num;
        }
        switch (m) {
        case WM_SETFOCUS:
        case WM_KILLFOCUS:
            wl_printf("    %s> %s %s\n", wl(h), n, wl((HWND)wp));
            break;
        case WM_CAPTURECHANGED:
            wl_printf("    %s> %s %s\n", wl(h), n, wl((HWND)lp));
            break;
        case WM_CONTEXTMENU:
            wl_printf("    %s> %s %s\n", wl(h), n, wl((HWND)wp));
            break;
        case WM_GETDLGCODE:
            wl_printf("    %s> %s %lld %s\n", wl(h), n, (long long)wp, lp ? "msg" : "0");
            break;
        case WM_SETTEXT:
            wl_printf("    %s> %s \"%s\"\n", wl(h), n, lp ? (const char *)lp : "(null)");
            break;
        case WM_SETFONT:
            wl_printf("    %s> %s %s %lld\n", wl(h), n, wp ? "font" : "null", (long long)lp);
            break;
        case WM_ERASEBKGND:
        case WM_PRINTCLIENT:
            wl_printf("    %s> %s %s\n", wl(h), n, wp ? "hdc" : "null");
            break;
        case WM_NCPAINT:
            wl_printf("    %s> %s %s\n", wl(h), n, wp == 1 ? "1" : wp ? "region" : "0");
            break;
        case WM_COMMAND:
            wl_printf("    %s> %s %u %u %s\n", wl(h), n, LOWORD(wp), HIWORD(wp), wl((HWND)lp));
            break;
        case WM_KEYDOWN:
        case WM_KEYUP:
        case WM_CHAR:
        case WM_SYSKEYDOWN:
        case WM_SYSKEYUP:
        case WM_SYSCHAR:
            wl_printf("    %s> %s %llx %llx\n", wl(h), n, (unsigned long long)wp, (unsigned long long)(ULONG)lp);
            break;
        case EM_GETSEL:
        case CB_GETEDITSEL:
        case SBM_GETRANGE:
            wl_printf("    %s> %s %s %s\n", wl(h), n, wp ? "ptr" : "0", lp ? "ptr" : "0");
            break;
        case EM_REPLACESEL:
            wl_printf("    %s> %s %lld \"%s\"\n", wl(h), n, (long long)wp, lp ? (const char *)lp : "(null)");
            break;
        case WM_DELETEITEM:
        case WM_DRAWITEM:
        case WM_MEASUREITEM:
        case WM_COMPAREITEM:
            /* (A combo box gets these from its list.) */
            wl_printf("    %s> %s %llu ptr\n", wl(h), n, (unsigned long long)wp);
            break;
        case SBM_SETSCROLLINFO:
        case SBM_GETSCROLLINFO:
        case SBM_GETSCROLLBARINFO:
        case LB_GETSELITEMS:
        case LB_GETITEMRECT:
        case EM_GETRECT:
        case EM_SETRECT:
        case EM_SETRECTNP:
        case EM_SETTABSTOPS:
        case CB_GETDROPPEDCONTROLRECT:
        case CB_GETCOMBOBOXINFO:
            wl_printf("    %s> %s %lld ptr\n", wl(h), n, (long long)wp);
            break;
        case LB_ADDSTRING:
        case LB_INSERTSTRING:
        case LB_FINDSTRING:
        case LB_FINDSTRINGEXACT:
        case LB_SELECTSTRING:
        case LB_DIR:
        case CB_ADDSTRING:
        case CB_INSERTSTRING:
        case CB_FINDSTRING:
        case CB_FINDSTRINGEXACT:
        case CB_SELECTSTRING:
            if ((ULONG_PTR)lp >= 0x10000)
                wl_printf("    %s> %s %lld \"%s\"\n", wl(h), n, (long long)wp, (const char *)lp);
            else
                wl_printf("    %s> %s %lld %lld\n", wl(h), n, (long long)wp, (long long)lp);
            break;
        case LB_GETTEXT:
        case CB_GETLBTEXT:
        case EM_GETLINE:
            wl_printf("    %s> %s %lld ptr\n", wl(h), n, (long long)wp);
            break;
        case WM_WINDOWPOSCHANGING:
        case WM_WINDOWPOSCHANGED:
        case WM_NCCALCSIZE:
        case WM_STYLECHANGING:
        case WM_STYLECHANGED:
        case WM_SIZE:
        case WM_MOVE:
        case WM_SHOWWINDOW:
        case WM_ACTIVATE:
        case WM_NCACTIVATE:
        case WM_MOUSEACTIVATE:
        case WM_GETMINMAXINFO:
        case WM_NCCREATE:
        case WM_CREATE:
            wl_printf("  >");
            wl_print(h, m, wp, lp, 0);
            break;
        default:
            wl_printf("    %s> %s %lld %lld\n", wl(h), n, (long long)wp, (long long)lp);
        }
        SetLastError(e);
    }
    return CallWindowProcA(cl_sub_old[i], h, m, wp, lp);
}

static void cl_subclass(HWND h)
{
    if (cl_sub_count < CL_MAX) {
        cl_sub_hwnd[cl_sub_count] = h;
        cl_sub_old[cl_sub_count++] = (WNDPROC)SetWindowLongPtrA(h, GWLP_WNDPROC, (LONG_PTR)cl_sub_proc);
    }
}

/* Makes the parent ("parent", hidden until cl_show, 400x300 at 100,100). */
static HWND cl_setup(void)
{
    WNDCLASSA c = {0};
    c.lpfnWndProc = cl_parent_proc;
    c.lpszClassName = "CtlParent";
    c.hbrBackground = (HBRUSH)(COLOR_BTNFACE + 1);
    RegisterClassA(&c);
    wl_register();
    cl_parent = CreateWindowExA(0, "CtlParent", "parent", WS_POPUP | WS_CLIPCHILDREN, 100, 100, 400, 300, NULL, NULL, NULL, NULL);
    wl_add(cl_parent, "parent");
    return cl_parent;
}

/* Shows the parent (without activating it) and paints it. */
static void cl_show(void)
{
    ShowWindow(cl_parent, SW_SHOWNOACTIVATE);
    UpdateWindow(cl_parent);
}

/* Makes a control named `name` (an ANSI window) on the parent. */
static HWND cl_make(const char *cls, const char *text, DWORD style, int x, int y, int cx, int cy, UINT id, const char *name)
{
    HWND h = CreateWindowExA(0, cls, text, style, x, y, cx, cy, cl_parent, (HMENU)(UINT_PTR)id, GetModuleHandleA(NULL), NULL);
    if (h)
        wl_add(h, name);
    else
        printf("  creating %s failed: %lu\n", name, GetLastError());
    return h;
}

static HWND cl_make_ex(DWORD ex, const char *cls, const char *text, DWORD style, int x, int y, int cx, int cy, UINT id, const char *name)
{
    HWND h = CreateWindowExA(ex, cls, text, style, x, y, cx, cy, cl_parent, (HMENU)(UINT_PTR)id, GetModuleHandleA(NULL), NULL);
    if (h)
        wl_add(h, name);
    else
        printf("  creating %s failed: %lu\n", name, GetLastError());
    return h;
}

/* Sends a message and prints what it returned. */
static LRESULT cl_send(HWND h, const char *what, UINT m, WPARAM wp, LPARAM lp)
{
    LRESULT r = SendMessageA(h, m, wp, lp);
    printf("%s %s = %lld\n", wl(h), what, (long long)r);
    return r;
}

/* Turns the subclassed controls' printing off while a test asks them
   things (cl_quiet), and back to what it was (cl_loud). */
static int cl_quiet_depth, cl_quiet_saved;
static void cl_quiet(void)
{
    if (cl_quiet_depth++ == 0) {
        cl_quiet_saved = cl_sub_on;
        cl_sub_on = 0;
    }
}
static void cl_loud(void)
{
    if (--cl_quiet_depth == 0)
        cl_sub_on = cl_quiet_saved;
}

/* Dispatches what is waiting (posted messages, painting). */
static void cl_pump(void)
{
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
        TranslateMessage(&m);
        DispatchMessageA(&m);
    }
}

static LPARAM cl_pt(int x, int y)
{
    return MAKELPARAM(x, y);
}

/* A click of the left button at (x, y) of the control's client area,
   as messages sent to it. */
static void cl_click(HWND h, int x, int y)
{
    SendMessageA(h, WM_LBUTTONDOWN, MK_LBUTTON, cl_pt(x, y));
    SendMessageA(h, WM_LBUTTONUP, 0, cl_pt(x, y));
}

/* A key pressed and released, as messages sent to the window (with the
   character TranslateMessage would make for it, if `ch`). */
static void cl_key(HWND h, UINT vk, WCHAR ch)
{
    UINT scan = MapVirtualKeyA(vk, MAPVK_VK_TO_VSC);
    SendMessageA(h, WM_KEYDOWN, vk, 1 | (scan << 16));
    if (ch)
        SendMessageW(h, WM_CHAR, ch, 1 | (scan << 16));
    SendMessageA(h, WM_KEYUP, vk, 1 | (scan << 16) | 0xC0000000);
}

/* Sets or clears a key in the thread's key state (for Shift and Ctrl). */
static void cl_hold(UINT vk, int down)
{
    BYTE k[256];
    GetKeyboardState(k);
    k[vk] = down ? 0x80 : 0;
    if (vk == VK_LSHIFT || vk == VK_RSHIFT)
        k[VK_SHIFT] = k[vk];
    if (vk == VK_SHIFT)
        k[VK_LSHIFT] = k[vk];
    if (vk == VK_CONTROL)
        k[VK_LCONTROL] = k[vk];
    SetKeyboardState(k);
}

/* Loads OpOS's fonts for this process only (the harness puts the files
   next to the program), so that both systems measure text with the same
   fonts; returns Op Mono or Op Sans at `height` pixels. */
static HFONT cl_font(const wchar_t *face, int height)
{
    static int loaded;
    if (!loaded) {
        wchar_t dir[MAX_PATH];
        GetModuleFileNameW(NULL, dir, MAX_PATH);
        wchar_t *slash = wcsrchr(dir, L'\\');
        if (slash)
            slash[1] = 0;
        const wchar_t *files[] = {L"OpSans-Regular.ttf", L"OpSans-Bold.ttf", L"OpMono-Regular.ttf"};
        for (int i = 0; i < 3; i++) {
            wchar_t p[MAX_PATH];
            lstrcpyW(p, dir);
            lstrcatW(p, files[i]);
            if (!AddFontResourceExW(p, FR_PRIVATE, 0))
                printf("cannot load %ls\n", files[i]);
        }
        loaded = 1;
    }
    LOGFONTW lf = {0};
    lf.lfHeight = height;
    lf.lfWeight = FW_NORMAL;
    lstrcpyW(lf.lfFaceName, face);
    return CreateFontIndirectW(&lf);
}

static void cl_text(HWND h)
{
    char t[512];
    int n = GetWindowTextA(h, t, sizeof t);
    int len = GetWindowTextLengthA(h);
    printf("%s text \"%s\" (%d, length %d)\n", wl(h), t, n, len);
}
