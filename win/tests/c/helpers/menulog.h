/* Shared by the menu tests (menudata.c, menutrack.c, accel.c): names for
   menus (so no handle is printed) and dumps of a menu's items and of the
   menu messages a window gets.

   Windows sends a few undocumented messages while it lays out and draws
   themed menus (0x0091-0x0095 and 0x00AE); they are not printed, nor are
   WM_SETCURSOR, WM_NCHITTEST and the mouse messages (they depend on where
   the host's cursor is). */
#define _CRT_SECURE_NO_WARNINGS
#include "wndlog.h"
#include <string.h>

#define MAXM 64
static HMENU ml_menu[MAXM];
static const char *ml_name[MAXM];
static int ml_count;

static void ml_add(HMENU m, const char *name)
{
    for (int i = 0; i < ml_count; i++)
        if (ml_menu[i] == m) {
            ml_name[i] = name;
            return;
        }
    if (ml_count < MAXM) {
        ml_menu[ml_count] = m;
        ml_name[ml_count++] = name;
    }
}

static const char *ml(HMENU m)
{
    static char other[8][24];
    static int next;
    if (m == NULL)
        return "null";
    for (int i = ml_count - 1; i >= 0; i--)
        if (ml_menu[i] == m)
            return ml_name[i];
    char *b = other[next++ & 7];
    sprintf(b, IsMenu(m) ? "menu?" : "notmenu?");
    return b;
}

/* A bitmap handle as the test knows it: the HBMMENU_* values by name. */
static const char *ml_bmp(HBITMAP b)
{
    static char buf[4][24];
    static int next;
    char *s = buf[next++ & 3];
    UINT_PTR v = (UINT_PTR)b;
    if (v == 0)
        return "0";
    if (v == (UINT_PTR)-1)
        return "CALLBACK";
    if (v <= 11) {
        static const char *n[] = {"0", "SYSTEM", "MBAR_RESTORE", "MBAR_MINIMIZE", "4", "MBAR_CLOSE", "MBAR_CLOSE_D", "MBAR_MINIMIZE_D", "POPUP_CLOSE",
                                  "POPUP_RESTORE", "POPUP_MAXIMIZE", "POPUP_MINIMIZE"};
        return n[v];
    }
    sprintf(s, "bitmap");
    return s;
}

/* One item, by position: what GetMenuItemInfoW gives with every mask. */
static void ml_item(HMENU m, UINT pos)
{
    WCHAR text[128];
    MENUITEMINFOW mi;
    memset(&mi, 0, sizeof mi);
    mi.cbSize = sizeof mi;
    mi.fMask = MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_CHECKMARKS | MIIM_DATA | MIIM_STRING | MIIM_BITMAP;
    mi.dwTypeData = text;
    mi.cch = 128;
    text[0] = 0;
    SetLastError(0);
    BOOL ok = GetMenuItemInfoW(m, pos, TRUE, &mi);
    DWORD e = GetLastError();
    if (!ok) {
        printf("    %u: fails (error %lu)\n", pos, e);
        return;
    }
    char id[16];
    if (mi.hSubMenu && mi.wID == (UINT)(UINT_PTR)mi.hSubMenu)
        strcpy(id, "=sub");
    else
        sprintf(id, "%u", mi.wID);
    printf("    %u: type %x state %x id %s sub %s data %llu cch %u bmp %s chk %s/%s text \"%ls\"\n", pos, mi.fType, mi.fState, id,
           ml(mi.hSubMenu), (unsigned long long)mi.dwItemData, mi.cch, ml_bmp(mi.hbmpItem), ml_bmp(mi.hbmpChecked), ml_bmp(mi.hbmpUnchecked),
           mi.dwTypeData ? mi.dwTypeData : L"(null)");
}

/* The whole menu, and its submenus (to `depth` levels). */
static void ml_dump(HMENU m, int depth)
{
    SetLastError(0);
    int n = GetMenuItemCount(m);
    DWORD e = GetLastError();
    printf("  menu %s: %d items (error %lu)\n", ml(m), n, e);
    for (int i = 0; i < n; i++) {
        ml_item(m, (UINT)i);
        HMENU s = GetSubMenu(m, i);
        if (s && depth > 0) {
            ml_dump(s, depth - 1);
        }
    }
}

/* Names a menu's submenus "<name>.<position>", recursively. */
static void ml_name_tree(HMENU m, const char *name)
{
    static char names[64][32];
    static int used;
    ml_add(m, name);
    int n = GetMenuItemCount(m);
    for (int i = 0; i < n; i++) {
        HMENU s = GetSubMenu(m, i);
        if (s && used < 64) {
            char *b = names[used++];
            sprintf(b, "%s.%d", name, i);
            ml_name_tree(s, b);
        }
    }
}

/* Whether someone used the mouse or keyboard since ml_watch: the time of
   the last input changed, or the cursor moved (SetCursorPos leaves that
   time alone). Posted keys and menus that open or close change neither,
   and a cursor at rest where a menu opens selects nothing. */
static DWORD ml_input_time;
static POINT ml_cursor;

static DWORD ml_last_input(void)
{
    LASTINPUTINFO li = {sizeof li};
    GetLastInputInfo(&li);
    return li.dwTime;
}

static void ml_watch(void)
{
    ml_input_time = ml_last_input();
    GetCursorPos(&ml_cursor);
}

static int ml_disturbed(void)
{
    POINT p = ml_cursor;
    GetCursorPos(&p);
    return ml_last_input() != ml_input_time || p.x != ml_cursor.x || p.y != ml_cursor.y;
}

static const char *ml_msg(UINT m)
{
    switch (m) {
    case WM_INITMENU: return "WM_INITMENU";
    case WM_INITMENUPOPUP: return "WM_INITMENUPOPUP";
    case WM_UNINITMENUPOPUP: return "WM_UNINITMENUPOPUP";
    case WM_MENUSELECT: return "WM_MENUSELECT";
    case WM_ENTERMENULOOP: return "WM_ENTERMENULOOP";
    case WM_EXITMENULOOP: return "WM_EXITMENULOOP";
    case WM_COMMAND: return "WM_COMMAND";
    case WM_ENTERIDLE: return "WM_ENTERIDLE";
    case WM_MENUCHAR: return "WM_MENUCHAR";
    case WM_MENURBUTTONUP: return "WM_MENURBUTTONUP";
    case WM_MENUCOMMAND: return "WM_MENUCOMMAND";
    case WM_NEXTMENU: return "WM_NEXTMENU";
    case WM_MEASUREITEM: return "WM_MEASUREITEM";
    case WM_DRAWITEM: return "WM_DRAWITEM";
    case WM_MENUDRAG: return "WM_MENUDRAG";
    case WM_MENUGETOBJECT: return "WM_MENUGETOBJECT";
    case WM_HELP: return "WM_HELP";
    }
    return NULL;
}

/* What the window answers for WM_MENUCHAR (-1: DefWindowProc's). */
static LRESULT ml_menuchar = -1;
/* Set to print only the menu messages, WM_COMMAND, WM_SYSCOMMAND,
   WM_SYSCHAR and WM_CAPTURECHANGED (not what a maximized window's size
   on this screen sends, for example). */
static int ml_only_menus;
/* Set to leave ODS_NOACCEL out of menu items' WM_DRAWITEM states: in a
   popup menu Windows sets it or not by the host's keyboard cues (two runs
   of menutrack.c on the same host differed). */
static int ml_mask_noaccel;
static UINT ml_last_msg;

/* Prints a menu message (or any other through wndlog's printer) and
   passes it on. WM_MEASUREITEM gives the item the size in its item data
   (width in the low word, height in the high one); WM_ENTERIDLE is printed
   once for a run of them (how often it comes depends on timing). */
static LRESULT ml_common(HWND h, UINT m, WPARAM wp, LPARAM lp, int unicode)
{
    int print = wl_on && !(m >= 0x0091 && m <= 0x0095) && m != 0x00AE && m != 0x00AF;
    const char *n = ml_msg(m);
    if (print && n) {
        DWORD e = GetLastError();
        switch (m) {
        case WM_INITMENU:
            wl_printf("  %s %s %s\n", wl(h), n, ml((HMENU)wp));
            break;
        case WM_INITMENUPOPUP:
            wl_printf("  %s %s %s pos %u sys %u\n", wl(h), n, ml((HMENU)wp), LOWORD(lp), HIWORD(lp));
            break;
        case WM_UNINITMENUPOPUP:
            wl_printf("  %s %s %s flags %x\n", wl(h), n, ml((HMENU)wp), HIWORD(lp));
            break;
        case WM_MENUSELECT:
            wl_printf("  %s %s item %u flags %x menu %s\n", wl(h), n, LOWORD(wp), HIWORD(wp), ml((HMENU)lp));
            break;
        case WM_ENTERMENULOOP:
        case WM_EXITMENULOOP:
            wl_printf("  %s %s %d\n", wl(h), n, (int)wp);
            break;
        case WM_COMMAND:
            wl_printf("  %s %s id %u code %u %s\n", wl(h), n, LOWORD(wp), HIWORD(wp), lp ? wl((HWND)lp) : "0");
            break;
        case WM_ENTERIDLE:
            if (ml_last_msg != WM_ENTERIDLE)
                wl_printf("  %s %s %d %s\n", wl(h), n, (int)wp, lp ? "window" : "null");
            break;
        case WM_MENUCHAR:
            wl_printf("  %s %s '%c' flags %x menu %s\n", wl(h), n, LOWORD(wp), HIWORD(wp), ml((HMENU)lp));
            break;
        case WM_NEXTMENU: {
            MDINEXTMENU *nm = (MDINEXTMENU *)lp;
            wl_printf("  %s %s vk %llx menu %s\n", wl(h), n, (unsigned long long)wp, ml(nm->hmenuIn));
            break;
        }
        case WM_MENUCOMMAND:
        case WM_MENURBUTTONUP:
            wl_printf("  %s %s pos %llu menu %s\n", wl(h), n, (unsigned long long)wp, ml((HMENU)lp));
            break;
        case WM_MEASUREITEM: {
            MEASUREITEMSTRUCT *mi = (MEASUREITEMSTRUCT *)lp;
            wl_printf("  %s %s type %u id %u data %llx size %u %u\n", wl(h), n, mi->CtlType, mi->itemID, (unsigned long long)mi->itemData,
                      mi->itemWidth, mi->itemHeight);
            break;
        }
        case WM_DRAWITEM: {
            DRAWITEMSTRUCT *d = (DRAWITEMSTRUCT *)lp;
            UINT st = d->itemState & ~(ml_mask_noaccel && d->CtlType == ODT_MENU ? (UINT)ODS_NOACCEL : 0u);
            wl_printf("  %s %s type %u id %u action %x state %x rect %ld %ld %ld %ld data %llx\n", wl(h), n, d->CtlType, d->itemID, d->itemAction,
                      st, d->rcItem.left, d->rcItem.top, d->rcItem.right, d->rcItem.bottom, (unsigned long long)d->itemData);
            break;
        }
        default:
            wl_printf("  %s %s %llx %llx\n", wl(h), n, (unsigned long long)wp, (unsigned long long)lp);
        }
        SetLastError(e);
    } else if (print && !wl_skip(m) && m != WM_NCHITTEST && m != WM_SETCURSOR &&
               (!ml_only_menus || m == WM_SYSCOMMAND || m == WM_SYSCHAR || m == WM_CAPTURECHANGED)) {
        DWORD e = GetLastError();
        wl_print(h, m, wp, lp, unicode);
        SetLastError(e);
    }
    if (m == WM_NCCREATE) {
        CREATESTRUCTA *c = (CREATESTRUCTA *)lp;
        if (c->lpCreateParams)
            wl_add(h, (const char *)c->lpCreateParams);
    }
    if (!(m >= 0x0091 && m <= 0x0095) && m != 0x00AE && m != 0x00AF && m != WM_SETCURSOR && m != WM_NCHITTEST)
        ml_last_msg = m;
    if (m == WM_MEASUREITEM && ((MEASUREITEMSTRUCT *)lp)->CtlType == ODT_MENU) {
        MEASUREITEMSTRUCT *mi = (MEASUREITEMSTRUCT *)lp;
        mi->itemWidth = (UINT)(mi->itemData & 0xFFFF);
        mi->itemHeight = (UINT)((mi->itemData >> 16) & 0xFFFF);
        return TRUE;
    }
    if (m == WM_DRAWITEM && ((DRAWITEMSTRUCT *)lp)->CtlType == ODT_MENU)
        return TRUE;
    if (m == WM_MENUCHAR && ml_menuchar != -1)
        return ml_menuchar;
    if (m == WM_ENTERIDLE)
        return 0;
    return unicode ? DefWindowProcW(h, m, wp, lp) : DefWindowProcA(h, m, wp, lp);
}

static LRESULT CALLBACK ml_proc_a(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return ml_common(h, m, wp, lp, 0);
}

static LRESULT CALLBACK ml_proc_w(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    return ml_common(h, m, wp, lp, 1);
}

/* Registers the menu tests' window class "MenuTest" (ANSI procedure). */
static void ml_register(void)
{
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = ml_proc_a;
    wc.hInstance = GetModuleHandleA(NULL);
    wc.hCursor = LoadCursorA(NULL, (LPCSTR)IDC_ARROW);
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    wc.lpszClassName = "MenuTest";
    RegisterClassA(&wc);
}

/* An owner-drawn item's data: the size WM_MEASUREITEM gives it. */
#define ML_OD(w, h) ((ULONG_PTR)(((h) << 16) | (w)))
