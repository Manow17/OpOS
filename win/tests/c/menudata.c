/* Menus as data: building them (CreateMenu, AppendMenu, InsertMenu,
   InsertMenuItem, ModifyMenu), asking about them (GetMenuItemCount,
   GetMenuItemID, GetMenuState, GetMenuString, GetMenuItemInfo, GetSubMenu,
   GetMenuDefaultItem), changing them (CheckMenuItem, EnableMenuItem,
   CheckMenuRadioItem, SetMenuItemInfo, SetMenuInfo, DeleteMenu,
   RemoveMenu, DestroyMenu) with their return values and errors; menus
   from resources (MENU and MENUEX) and from memory (LoadMenuIndirect);
   a window's menu bar: SetMenu and what it sends, the client area and the
   bar's rectangles (owner-drawn items, so the text's font does not
   matter), wrapping onto more rows, AdjustWindowRect with a menu and the
   menu metrics; and the system menu of windows of several styles and
   states. Nothing here needs input or the foreground. */
// libs: user32 gdi32
#include "helpers/menulog.h"

#define CHECK_E(what, expr)                                                   \
    do {                                                                      \
        SetLastError(0xDEAD);                                                 \
        long long v_ = (long long)(expr);                                     \
        DWORD e_ = GetLastError();                                            \
        printf("%s: %lld (error %lu)\n", what, v_, e_ == 0xDEAD ? 0UL : e_); \
    } while (0)

static void state(HMENU m, UINT item, UINT flags)
{
    SetLastError(0xDEAD);
    UINT s = GetMenuState(m, item, flags);
    DWORD e = GetLastError();
    printf("  GetMenuState(%s, %u, %s) = %x (error %lu)\n", ml(m), item, flags & MF_BYPOSITION ? "pos" : "cmd", s, e == 0xDEAD ? 0UL : e);
}

static void strings(HMENU m, UINT item, UINT flags)
{
    char a[8];
    WCHAR w[8];
    memset(a, '#', sizeof a);
    memset(w, '#', sizeof w);
    SetLastError(0xDEAD);
    int n0 = GetMenuStringA(m, item, NULL, 0, flags);
    int na = GetMenuStringA(m, item, a, 4, flags);
    int nw = GetMenuStringW(m, item, w, 4, flags);
    int nw0 = GetMenuStringW(m, item, w + 5, 0, flags);
    DWORD e = GetLastError();
    printf("  GetMenuString(%s, %u): len %d, A[4] %d \"%.4s\", W[4] %d \"%.4ls\", W[0] %d (error %lu)\n", ml(m), item, n0, na, a, nw, w, nw0,
           e == 0xDEAD ? 0UL : e);
}

static void info_masks(HMENU m, UINT item, BOOL bypos)
{
    /* Each mask alone, into a structure filled with a pattern. */
    static const UINT masks[] = {MIIM_STATE, MIIM_ID, MIIM_SUBMENU, MIIM_CHECKMARKS, MIIM_TYPE, MIIM_DATA, MIIM_STRING, MIIM_BITMAP, MIIM_FTYPE};
    static const char *names[] = {"STATE", "ID", "SUBMENU", "CHECKMARKS", "TYPE", "DATA", "STRING", "BITMAP", "FTYPE"};
    for (int i = 0; i < 9; i++) {
        MENUITEMINFOA mi;
        char text[16];
        memset(&mi, 0x5A, sizeof mi);
        memset(text, '#', sizeof text);
        mi.cbSize = sizeof mi;
        mi.fMask = masks[i];
        mi.dwTypeData = text;
        mi.cch = sizeof text;
        SetLastError(0xDEAD);
        BOOL ok = GetMenuItemInfoA(m, item, bypos, &mi);
        DWORD e = GetLastError();
        HMENU sm = bypos ? GetSubMenu(m, item) : NULL;
        if (sm && mi.wID == (UINT)(UINT_PTR)sm)
            mi.wID = 0xEEEE;
        printf("  %-10s %d (error %lu): type %x state %x id %x sub %s chk %s/%s data %llx cch %u text %s \"%.15s\" bmp %s\n", names[i], ok,
               e == 0xDEAD ? 0UL : e, mi.fType, mi.fState, mi.wID, mi.hSubMenu == (HMENU)0x5A5A5A5A5A5A5A5Aull ? "pattern" : ml(mi.hSubMenu),
               mi.hbmpChecked == (HBITMAP)0x5A5A5A5A5A5A5A5Aull ? "pattern" : ml_bmp(mi.hbmpChecked),
               mi.hbmpUnchecked == (HBITMAP)0x5A5A5A5A5A5A5A5Aull ? "pattern" : ml_bmp(mi.hbmpUnchecked), (unsigned long long)mi.dwItemData,
               mi.cch, mi.dwTypeData == text ? "buf" : mi.dwTypeData == (LPSTR)0x5A5A5A5A5A5A5A5Aull ? "pattern" : mi.dwTypeData ? "other" : "null",
               mi.dwTypeData == text ? text : "", mi.hbmpItem == (HBITMAP)0x5A5A5A5A5A5A5A5Aull ? "pattern" : ml_bmp(mi.hbmpItem));
    }
}

static void build_and_ask(void)
{
    printf("-- building a menu\n");
    HMENU m = CreatePopupMenu();
    HMENU sub = CreatePopupMenu();
    HMENU sub2 = CreatePopupMenu();
    ml_add(m, "m");
    ml_add(sub, "sub");
    ml_add(sub2, "sub2");
    CHECK_E("IsMenu(m)", IsMenu(m));
    CHECK_E("count of an empty menu", GetMenuItemCount(m));
    CHECK_E("append string", AppendMenuA(m, MF_STRING, 101, "&Open\tCtrl+O"));
    CHECK_E("append checked", AppendMenuA(m, MF_STRING | MF_CHECKED, 102, "Checked"));
    CHECK_E("append grayed", AppendMenuA(m, MF_STRING | MF_GRAYED, 103, "Grayed"));
    CHECK_E("append disabled", AppendMenuA(m, MF_STRING | MF_DISABLED, 104, "Disabled"));
    CHECK_E("append separator", AppendMenuA(m, MF_SEPARATOR, 0, NULL));
    CHECK_E("append popup", AppendMenuA(m, MF_POPUP, (UINT_PTR)sub, "&Sub"));
    CHECK_E("append ownerdraw", AppendMenuA(m, MF_OWNERDRAW, 105, (LPCSTR)ML_OD(40, 12)));
    CHECK_E("append break", AppendMenuA(m, MF_STRING | MF_MENUBREAK, 106, "Break"));
    CHECK_E("append barbreak", AppendMenuA(m, MF_STRING | MF_MENUBARBREAK, 107, "BarBreak"));
    CHECK_E("append default", AppendMenuA(m, MF_STRING | MF_DEFAULT, 108, "Default"));
    CHECK_E("append rightjustify", AppendMenuA(m, MF_STRING | MF_RIGHTJUSTIFY, 109, "Right"));
    CHECK_E("append null text", AppendMenuA(m, MF_STRING, 110, NULL));
    CHECK_E("append empty text", AppendMenuA(m, MF_STRING, 111, ""));
    CHECK_E("append hilite", AppendMenuA(m, MF_STRING | MF_HILITE, 112, "Hilite"));
    CHECK_E("append usecheckbitmaps", AppendMenuA(m, MF_STRING | MF_USECHECKBITMAPS, 113, "Radio"));
    CHECK_E("append bitmap HBMMENU_POPUP_CLOSE", AppendMenuA(m, MF_BITMAP, 114, (LPCSTR)HBMMENU_POPUP_CLOSE));
    CHECK_E("append W", AppendMenuW(m, MF_STRING, 115, L"Wide \x00e9"));
    CHECK_E("append popup sub2", AppendMenuA(m, MF_POPUP | MF_GRAYED, (UINT_PTR)sub2, "Sub&2"));
    CHECK_E("append to sub", AppendMenuA(sub, MF_STRING, 201, "In sub"));
    CHECK_E("append to sub, same id as outside", AppendMenuA(sub, MF_STRING, 103, "Same id"));
    CHECK_E("append to sub2", AppendMenuA(sub2, MF_STRING, 301, "In sub2"));
    CHECK_E("append popup not a menu", AppendMenuA(sub2, MF_POPUP, 12345, "Bad"));
    CHECK_E("append to not a menu", AppendMenuA((HMENU)12345, MF_STRING, 1, "x"));
    CHECK_E("append to NULL", AppendMenuA(NULL, MF_STRING, 1, "x"));
    ml_dump(m, 2);
    CHECK_E("count", GetMenuItemCount(m));
    CHECK_E("count of not a menu", GetMenuItemCount((HMENU)12345));
    CHECK_E("count of NULL", GetMenuItemCount(NULL));
    for (int i = -1; i <= 20; i++) {
        SetLastError(0xDEAD);
        UINT id = GetMenuItemID(m, i);
        HMENU s = GetSubMenu(m, i);
        DWORD e = GetLastError();
        printf("  pos %d: id %d sub %s (error %lu)\n", i, (int)id, ml(s), e == 0xDEAD ? 0UL : e);
    }
    for (UINT i = 0; i < 20; i++)
        state(m, i, MF_BYPOSITION);
    state(m, 101, MF_BYCOMMAND);
    state(m, 103, MF_BYCOMMAND);
    state(m, 201, MF_BYCOMMAND);
    state(m, 301, MF_BYCOMMAND);
    state(m, 999, MF_BYCOMMAND);
    {
        UINT st = GetMenuState(m, (UINT)(UINT_PTR)sub, MF_BYCOMMAND);
        printf("  GetMenuState(m, the handle of sub, cmd) = %x\n", st);
    }
    state((HMENU)12345, 0, MF_BYPOSITION);
    strings(m, 0, MF_BYPOSITION);
    strings(m, 101, MF_BYCOMMAND);
    strings(m, 4, MF_BYPOSITION);
    strings(m, 5, MF_BYPOSITION);
    strings(m, 6, MF_BYPOSITION);
    strings(m, 11, MF_BYPOSITION);
    strings(m, 12, MF_BYPOSITION);
    strings(m, 15, MF_BYPOSITION);
    strings(m, 16, MF_BYPOSITION);
    strings(m, 201, MF_BYCOMMAND);
    strings(m, 999, MF_BYCOMMAND);
    printf("-- GetMenuItemInfoA mask by mask\n");
    printf(" string item\n");
    info_masks(m, 0, TRUE);
    printf(" separator\n");
    info_masks(m, 4, TRUE);
    printf(" popup\n");
    info_masks(m, 5, TRUE);
    printf(" ownerdraw\n");
    info_masks(m, 6, TRUE);
    printf(" bitmap\n");
    info_masks(m, 15, TRUE);
    printf(" by command in sub\n");
    info_masks(m, 201, FALSE);
    printf(" missing\n");
    info_masks(m, 40, TRUE);
    {
        MENUITEMINFOA mi = {0};
        mi.cbSize = sizeof mi;
        mi.fMask = MIIM_STRING;
        char t[4];
        mi.dwTypeData = t;
        mi.cch = 4;
        BOOL ok = GetMenuItemInfoA(m, 0, TRUE, &mi);
        printf("  short buffer: %d cch %u \"%s\"\n", ok, mi.cch, t);
        mi.dwTypeData = NULL;
        mi.cch = 0;
        ok = GetMenuItemInfoA(m, 0, TRUE, &mi);
        printf("  null buffer: %d cch %u\n", ok, mi.cch);
        mi.dwTypeData = t;
        mi.cch = 0;
        ok = GetMenuItemInfoA(m, 0, TRUE, &mi);
        printf("  zero cch: %d cch %u\n", ok, mi.cch);
        MENUITEMINFOW wi = {0};
        WCHAR wt[32];
        wi.cbSize = sizeof wi;
        wi.fMask = MIIM_STRING;
        wi.dwTypeData = wt;
        wi.cch = 32;
        ok = GetMenuItemInfoW(m, 17, TRUE, &wi);
        printf("  W text: %d cch %u \"%ls\"\n", ok, wi.cch, wt);
        mi.cbSize = 7;
        mi.fMask = MIIM_ID;
        SetLastError(0);
        ok = GetMenuItemInfoA(m, 0, TRUE, &mi);
        DWORD e = GetLastError();
        printf("  cbSize 7: %d (error %lu)\n", ok, e);
        mi.cbSize = (UINT)offsetof(MENUITEMINFOA, hbmpItem);
        mi.fMask = MIIM_ID | MIIM_BITMAP;
        mi.wID = 0;
        SetLastError(0);
        ok = GetMenuItemInfoA(m, 0, TRUE, &mi);
        e = GetLastError();
        printf("  old cbSize with MIIM_BITMAP: %d id %u (error %lu)\n", ok, mi.wID, e);
        mi.fMask = MIIM_ID;
        SetLastError(0);
        ok = GetMenuItemInfoA(m, 0, TRUE, &mi);
        e = GetLastError();
        printf("  old cbSize: %d id %u (error %lu)\n", ok, mi.wID, e);
        mi.cbSize = sizeof mi + 8;
        SetLastError(0);
        ok = GetMenuItemInfoA(m, 0, TRUE, &mi);
        e = GetLastError();
        printf("  larger cbSize: %d (error %lu)\n", ok, e);
    }
    CHECK_E("DestroyMenu(m)", DestroyMenu(m));
    CHECK_E("IsMenu(m) after", IsMenu(m));
    CHECK_E("IsMenu(sub) after", IsMenu(sub));
    CHECK_E("IsMenu(sub2) after", IsMenu(sub2));
    CHECK_E("DestroyMenu again", DestroyMenu(m));
    CHECK_E("DestroyMenu(NULL)", DestroyMenu(NULL));
    CHECK_E("count of destroyed", GetMenuItemCount(m));
}

static void change(void)
{
    printf("-- changing items\n");
    HMENU m = CreateMenu();
    HMENU p1 = CreatePopupMenu(), p2 = CreatePopupMenu(), p3 = CreatePopupMenu();
    ml_add(m, "bar");
    ml_add(p1, "p1");
    ml_add(p2, "p2");
    ml_add(p3, "p3");
    AppendMenuA(m, MF_STRING, 1, "One");
    AppendMenuA(m, MF_STRING, 2, "Two");
    AppendMenuA(m, MF_POPUP, (UINT_PTR)p1, "P1");
    AppendMenuA(p1, MF_STRING, 11, "Eleven");
    AppendMenuA(p1, MF_STRING, 2, "Two in p1");
    AppendMenuA(p1, MF_POPUP, (UINT_PTR)p2, "P2");
    AppendMenuA(p2, MF_STRING, 21, "TwentyOne");
    CHECK_E("insert by position 0", InsertMenuA(m, 0, MF_BYPOSITION | MF_STRING, 3, "Three"));
    CHECK_E("insert by position 99", InsertMenuA(m, 99, MF_BYPOSITION | MF_STRING, 4, "Four"));
    CHECK_E("insert by position -1", InsertMenuA(m, (UINT)-1, MF_BYPOSITION | MF_STRING, 5, "Five"));
    CHECK_E("insert before command 2", InsertMenuA(m, 2, MF_BYCOMMAND | MF_STRING, 6, "Six"));
    CHECK_E("insert before command 21 (in p2)", InsertMenuA(m, 21, MF_BYCOMMAND | MF_STRING, 7, "Seven"));
    CHECK_E("insert before missing command", InsertMenuA(m, 999, MF_BYCOMMAND | MF_STRING, 8, "Eight"));
    ml_dump(m, 2);
    MENUITEMINFOA mi = {0};
    mi.cbSize = sizeof mi;
    mi.fMask = MIIM_STRING | MIIM_ID | MIIM_STATE | MIIM_DATA;
    mi.dwTypeData = "Item";
    mi.wID = 40;
    mi.fState = MFS_CHECKED | MFS_DEFAULT;
    mi.dwItemData = 0x1234;
    CHECK_E("InsertMenuItem by position 1", InsertMenuItemA(m, 1, TRUE, &mi));
    mi.wID = 41;
    CHECK_E("InsertMenuItem by command 21", InsertMenuItemA(m, 21, FALSE, &mi));
    mi.wID = 42;
    CHECK_E("InsertMenuItem by missing command", InsertMenuItemA(m, 999, FALSE, &mi));
    mi.wID = 43;
    CHECK_E("InsertMenuItem by position 99", InsertMenuItemA(m, 99, TRUE, &mi));
    mi.fMask = MIIM_FTYPE | MIIM_ID;
    mi.fType = MFT_SEPARATOR;
    mi.wID = 44;
    CHECK_E("InsertMenuItem separator", InsertMenuItemA(m, 2, TRUE, &mi));
    mi.fMask = MIIM_SUBMENU | MIIM_STRING;
    mi.hSubMenu = p3;
    mi.dwTypeData = "P3";
    CHECK_E("InsertMenuItem popup", InsertMenuItemA(m, 3, TRUE, &mi));
    mi.fMask = MIIM_TYPE;
    mi.fType = MFT_STRING | MFT_RADIOCHECK;
    mi.dwTypeData = "Typed";
    CHECK_E("InsertMenuItem MIIM_TYPE", InsertMenuItemA(m, 4, TRUE, &mi));
    mi.fMask = MIIM_TYPE | MIIM_BITMAP;
    CHECK_E("InsertMenuItem MIIM_TYPE|MIIM_BITMAP", InsertMenuItemA(m, 4, TRUE, &mi));
    mi.cbSize = 0;
    mi.fMask = MIIM_ID;
    CHECK_E("InsertMenuItem cbSize 0", InsertMenuItemA(m, 4, TRUE, &mi));
    ml_dump(m, 2);

    printf("-- check, enable, hilite\n");
    CHECK_E("CheckMenuItem(1, CHECKED)", CheckMenuItem(m, 1, MF_BYCOMMAND | MF_CHECKED));
    CHECK_E("CheckMenuItem(1, CHECKED) again", CheckMenuItem(m, 1, MF_BYCOMMAND | MF_CHECKED));
    CHECK_E("CheckMenuItem(1, UNCHECKED)", CheckMenuItem(m, 1, MF_BYCOMMAND | MF_UNCHECKED));
    CHECK_E("CheckMenuItem(21 in p2)", CheckMenuItem(m, 21, MF_BYCOMMAND | MF_CHECKED));
    CHECK_E("CheckMenuItem(2) finds the bar's first", CheckMenuItem(m, 2, MF_BYCOMMAND | MF_CHECKED));
    CHECK_E("CheckMenuItem(missing)", CheckMenuItem(m, 999, MF_BYCOMMAND | MF_CHECKED));
    CHECK_E("CheckMenuItem(pos 0)", CheckMenuItem(m, 0, MF_BYPOSITION | MF_CHECKED));
    CHECK_E("CheckMenuItem(popup pos)", CheckMenuItem(m, 3, MF_BYPOSITION | MF_CHECKED));
    CHECK_E("CheckMenuItem(other bits)", CheckMenuItem(m, 1, MF_BYCOMMAND | MF_CHECKED | MF_GRAYED | MF_POPUP));
    CHECK_E("CheckMenuItem(not a menu)", CheckMenuItem((HMENU)12345, 1, MF_CHECKED));
    CHECK_E("EnableMenuItem(1, GRAYED)", EnableMenuItem(m, 1, MF_BYCOMMAND | MF_GRAYED));
    CHECK_E("EnableMenuItem(1, DISABLED)", EnableMenuItem(m, 1, MF_BYCOMMAND | MF_DISABLED));
    CHECK_E("EnableMenuItem(1, GRAYED|DISABLED)", EnableMenuItem(m, 1, MF_BYCOMMAND | MF_GRAYED | MF_DISABLED));
    CHECK_E("EnableMenuItem(1, ENABLED)", EnableMenuItem(m, 1, MF_BYCOMMAND | MF_ENABLED));
    CHECK_E("EnableMenuItem(1, ENABLED) again", EnableMenuItem(m, 1, MF_BYCOMMAND | MF_ENABLED));
    CHECK_E("EnableMenuItem(missing)", EnableMenuItem(m, 999, MF_BYCOMMAND | MF_GRAYED));
    CHECK_E("EnableMenuItem(pos 99)", EnableMenuItem(m, 99, MF_BYPOSITION | MF_GRAYED));
    CHECK_E("EnableMenuItem(popup by pos)", EnableMenuItem(m, 3, MF_BYPOSITION | MF_GRAYED));
    CHECK_E("EnableMenuItem(other bits)", EnableMenuItem(m, 1, MF_BYCOMMAND | MF_CHECKED | MF_GRAYED));
    {
        HMENU r = CreatePopupMenu();
        ml_add(r, "radio");
        AppendMenuA(r, MF_STRING, 1, "A");
        AppendMenuA(r, MF_STRING | MF_CHECKED, 2, "B");
        AppendMenuA(r, MF_STRING, 3, "C");
        AppendMenuA(r, MF_STRING | MF_CHECKED, 4, "D");
        AppendMenuA(r, MF_STRING, 5, "E");
        CHECK_E("CheckMenuRadioItem(pos 0..2, 1)", CheckMenuRadioItem(r, 0, 2, 1, MF_BYPOSITION));
        ml_dump(r, 0);
        CHECK_E("CheckMenuRadioItem(cmd 2..5, 5)", CheckMenuRadioItem(r, 2, 5, 5, MF_BYCOMMAND));
        ml_dump(r, 0);
        CHECK_E("CheckMenuRadioItem(pos 4..1, 2)", CheckMenuRadioItem(r, 4, 1, 2, MF_BYPOSITION));
        ml_dump(r, 0);
        CHECK_E("CheckMenuRadioItem(check outside)", CheckMenuRadioItem(r, 0, 1, 3, MF_BYPOSITION));
        CHECK_E("CheckMenuRadioItem(missing)", CheckMenuRadioItem(r, 990, 995, 991, MF_BYCOMMAND));
        CHECK_E("CheckMenuRadioItem(pos 3..9)", CheckMenuRadioItem(r, 3, 9, 3, MF_BYPOSITION));
        ml_dump(r, 0);
        DestroyMenu(r);
    }
    ml_dump(m, 0);
    printf("-- default item\n");
    CHECK_E("GetMenuDefaultItem(cmd)", GetMenuDefaultItem(m, FALSE, 0));
    CHECK_E("GetMenuDefaultItem(pos)", GetMenuDefaultItem(m, TRUE, 0));
    CHECK_E("SetMenuDefaultItem(cmd 6)", SetMenuDefaultItem(m, 6, FALSE));
    CHECK_E("GetMenuDefaultItem(cmd)", GetMenuDefaultItem(m, FALSE, 0));
    CHECK_E("GetMenuDefaultItem(pos)", GetMenuDefaultItem(m, TRUE, 0));
    CHECK_E("SetMenuDefaultItem(pos 0)", SetMenuDefaultItem(m, 0, TRUE));
    CHECK_E("GetMenuDefaultItem(cmd)", GetMenuDefaultItem(m, FALSE, 0));
    EnableMenuItem(m, 0, MF_BYPOSITION | MF_GRAYED);
    CHECK_E("GetMenuDefaultItem of a grayed default", GetMenuDefaultItem(m, FALSE, 0));
    CHECK_E("... GMDI_USEDISABLED", GetMenuDefaultItem(m, FALSE, GMDI_USEDISABLED));
    CHECK_E("SetMenuDefaultItem(missing)", SetMenuDefaultItem(m, 999, FALSE));
    CHECK_E("SetMenuDefaultItem(-1)", SetMenuDefaultItem(m, (UINT)-1, FALSE));
    CHECK_E("GetMenuDefaultItem after -1", GetMenuDefaultItem(m, FALSE, GMDI_USEDISABLED));
    SetMenuDefaultItem(p1, 1, TRUE);
    SetMenuDefaultItem(m, 9, TRUE);
    CHECK_E("GetMenuDefaultItem of the popup default", GetMenuDefaultItem(m, FALSE, 0));
    CHECK_E("... GMDI_GOINTOPOPUPS", GetMenuDefaultItem(m, FALSE, GMDI_GOINTOPOPUPS));
    CHECK_E("GetMenuDefaultItem(not a menu)", GetMenuDefaultItem((HMENU)12345, FALSE, 0));

    printf("-- SetMenuItemInfo\n");
    mi.cbSize = sizeof mi;
    mi.fMask = MIIM_STRING;
    mi.dwTypeData = "Renamed";
    CHECK_E("SetMenuItemInfo text", SetMenuItemInfoA(m, 1, FALSE, &mi));
    mi.fMask = MIIM_FTYPE;
    mi.fType = MFT_RADIOCHECK | MFT_RIGHTJUSTIFY;
    CHECK_E("SetMenuItemInfo ftype", SetMenuItemInfoA(m, 1, FALSE, &mi));
    mi.fMask = MIIM_STATE;
    mi.fState = MFS_GRAYED | MFS_CHECKED | MFS_HILITE;
    CHECK_E("SetMenuItemInfo state", SetMenuItemInfoA(m, 1, FALSE, &mi));
    mi.fMask = MIIM_ID;
    mi.wID = 77;
    CHECK_E("SetMenuItemInfo id", SetMenuItemInfoA(m, 1, FALSE, &mi));
    mi.fMask = MIIM_DATA | MIIM_BITMAP;
    mi.dwItemData = 99;
    mi.hbmpItem = HBMMENU_POPUP_MINIMIZE;
    CHECK_E("SetMenuItemInfo data+bitmap", SetMenuItemInfoA(m, 77, FALSE, &mi));
    mi.fMask = MIIM_SUBMENU;
    mi.hSubMenu = NULL;
    state(m, 77, MF_BYCOMMAND);
    CHECK_E("SetMenuItemInfo submenu NULL on the popup", SetMenuItemInfoA(m, 3, TRUE, &mi));
    CHECK_E("IsMenu(p3) after", IsMenu(p3));
    mi.fMask = MIIM_TYPE;
    mi.fType = MFT_SEPARATOR;
    CHECK_E("SetMenuItemInfo MIIM_TYPE separator", SetMenuItemInfoA(m, 77, FALSE, &mi));
    mi.fMask = MIIM_STRING;
    mi.dwTypeData = NULL;
    CHECK_E("SetMenuItemInfo NULL string", SetMenuItemInfoA(m, 1, TRUE, &mi));
    mi.fMask = MIIM_ID;
    CHECK_E("SetMenuItemInfo missing", SetMenuItemInfoA(m, 999, FALSE, &mi));
    ml_dump(m, 0);

    printf("-- modify, delete, remove\n");
    CHECK_E("ModifyMenu string", ModifyMenuA(m, 0, MF_BYPOSITION | MF_STRING | MF_CHECKED, 50, "Modified"));
    CHECK_E("ModifyMenu popup to string", ModifyMenuA(m, 6, MF_BYCOMMAND | MF_STRING, 51, "No longer popup"));
    {
        /* Find p1's position. */
        int n = GetMenuItemCount(m), at = -1;
        for (int i = 0; i < n; i++)
            if (GetSubMenu(m, i) == p1)
                at = i;
        printf("  p1 at %d\n", at);
        CHECK_E("ModifyMenu p1 to separator", ModifyMenuA(m, at, MF_BYPOSITION | MF_SEPARATOR, 0, NULL));
    }
    CHECK_E("IsMenu(p1) after", IsMenu(p1));
    CHECK_E("IsMenu(p2) after", IsMenu(p2));
    CHECK_E("ModifyMenu missing", ModifyMenuA(m, 999, MF_BYCOMMAND | MF_STRING, 1, "x"));
    ml_dump(m, 1);
    HMENU q1 = CreatePopupMenu(), q2 = CreatePopupMenu();
    ml_add(q1, "q1");
    ml_add(q2, "q2");
    AppendMenuA(q1, MF_STRING, 61, "SixtyOne");
    AppendMenuA(m, MF_POPUP, (UINT_PTR)q1, "Q1");
    AppendMenuA(m, MF_POPUP, (UINT_PTR)q2, "Q2");
    int n = GetMenuItemCount(m);
    CHECK_E("RemoveMenu q1 by position", RemoveMenu(m, n - 2, MF_BYPOSITION));
    CHECK_E("IsMenu(q1) after", IsMenu(q1));
    CHECK_E("DeleteMenu q2 by position", DeleteMenu(m, n - 2, MF_BYPOSITION));
    CHECK_E("IsMenu(q2) after", IsMenu(q2));
    CHECK_E("DeleteMenu by command 51", DeleteMenu(m, 51, MF_BYCOMMAND));
    CHECK_E("DeleteMenu missing", DeleteMenu(m, 999, MF_BYCOMMAND));
    CHECK_E("RemoveMenu pos 99", RemoveMenu(m, 99, MF_BYPOSITION));
    CHECK_E("DeleteMenu(not a menu)", DeleteMenu((HMENU)12345, 0, MF_BYPOSITION));
    AppendMenuA(q1, MF_POPUP, (UINT_PTR)CreatePopupMenu(), "inner");
    CHECK_E("DeleteMenu by command 61 inside q1 (removed)", DeleteMenu(q1, 61, MF_BYCOMMAND));
    ml_dump(m, 1);
    ml_dump(q1, 1);
    DestroyMenu(q1);
    DestroyMenu(m);
}

static void menu_info(void)
{
    printf("-- GetMenuInfo and SetMenuInfo\n");
    HMENU m = CreatePopupMenu(), s = CreatePopupMenu();
    ml_add(m, "m");
    ml_add(s, "s");
    AppendMenuA(m, MF_POPUP, (UINT_PTR)s, "S");
    MENUINFO mi;
    memset(&mi, 0x5A, sizeof mi);
    mi.cbSize = sizeof mi;
    mi.fMask = MIM_STYLE | MIM_MAXHEIGHT | MIM_BACKGROUND | MIM_HELPID | MIM_MENUDATA;
    BOOL ok = GetMenuInfo(m, &mi);
    printf("  defaults: %d style %lx max %u bg %p help %lu data %llu\n", ok, mi.dwStyle, mi.cyMax, mi.hbrBack, mi.dwContextHelpID,
           (unsigned long long)mi.dwMenuData);
    mi.fMask = MIM_STYLE | MIM_MAXHEIGHT | MIM_HELPID | MIM_MENUDATA | MIM_APPLYTOSUBMENUS;
    mi.dwStyle = MNS_NOCHECK | MNS_NOTIFYBYPOS;
    mi.cyMax = 200;
    mi.dwContextHelpID = 77;
    mi.dwMenuData = 88;
    CHECK_E("SetMenuInfo apply to submenus", SetMenuInfo(m, &mi));
    memset(&mi, 0, sizeof mi);
    mi.cbSize = sizeof mi;
    mi.fMask = MIM_STYLE | MIM_MAXHEIGHT | MIM_HELPID | MIM_MENUDATA;
    GetMenuInfo(s, &mi);
    printf("  submenu: style %lx max %u help %lu data %llu\n", mi.dwStyle, mi.cyMax, mi.dwContextHelpID, (unsigned long long)mi.dwMenuData);
    CHECK_E("GetMenuContextHelpId", GetMenuContextHelpId(m));
    CHECK_E("SetMenuContextHelpId", SetMenuContextHelpId(m, 55));
    CHECK_E("GetMenuContextHelpId after", GetMenuContextHelpId(m));
    mi.cbSize = 4;
    CHECK_E("GetMenuInfo cbSize 4", GetMenuInfo(m, &mi));
    mi.cbSize = sizeof mi;
    mi.fMask = 0x10000;
    CHECK_E("SetMenuInfo bad mask", SetMenuInfo(m, &mi));
    CHECK_E("GetMenuInfo not a menu", GetMenuInfo((HMENU)12345, &mi));
    DestroyMenu(m);
}

static void resources(void)
{
    printf("-- menus from resources and memory\n");
    HMENU a = LoadMenuA(GetModuleHandleA(NULL), "MAINMENU");
    ml_name_tree(a, "MAINMENU");
    ml_dump(a, 3);
    HMENU b = LoadMenuW(GetModuleHandleA(NULL), MAKEINTRESOURCEW(200));
    ml_name_tree(b, "200");
    ml_dump(b, 3);
    HMENU c = LoadMenuA(GetModuleHandleA(NULL), "EXMENU");
    ml_name_tree(c, "EXMENU");
    ml_dump(c, 3);
    if (c) {
        MENUINFO mi = {sizeof mi};
        mi.fMask = MIM_HELPID;
        GetMenuInfo(c, &mi);
        HMENU s = GetSubMenu(c, 0);
        MENUINFO si = {sizeof si};
        si.fMask = MIM_HELPID;
        GetMenuInfo(s, &si);
        printf("  EXMENU help ids %lu %lu\n", mi.dwContextHelpID, si.dwContextHelpID);
    }
    CHECK_E("LoadMenu missing", LoadMenuA(GetModuleHandleA(NULL), "NOSUCH"));
    CHECK_E("LoadMenu ordinal missing", LoadMenuA(GetModuleHandleA(NULL), MAKEINTRESOURCEA(999)));
    CHECK_E("LoadMenu module NULL", LoadMenuA(NULL, "MAINMENU") != NULL);

    /* A MENU template in memory: two items and a popup. */
    static WORD t1[64];
    WORD *p = t1;
    *p++ = 0; /* version */
    *p++ = 0; /* header size */
    *p++ = MF_STRING;
    *p++ = 1;
    for (const char *s = "&One"; ; s++) { *p++ = (WORD)*s; if (!*s) break; }
    *p++ = MF_POPUP | MF_END;
    for (const char *s = "&Pop"; ; s++) { *p++ = (WORD)*s; if (!*s) break; }
    *p++ = MF_STRING | MF_CHECKED;
    *p++ = 2;
    for (const char *s = "Two"; ; s++) { *p++ = (WORD)*s; if (!*s) break; }
    *p++ = MF_SEPARATOR | MF_END;
    *p++ = 0;
    *p++ = 0;
    HMENU d = LoadMenuIndirectA(t1);
    ml_name_tree(d, "indirect");
    ml_dump(d, 2);
    /* A MENUEX template in memory. */
    static DWORD t2[64];
    BYTE *q = (BYTE *)t2;
    *(WORD *)q = 1; q += 2;   /* version */
    *(WORD *)q = 4; q += 2;   /* offset to the items */
    *(DWORD *)q = 1234; q += 4; /* help id */
    /* item: type, state, id, resinfo, text, padding to 4 */
    *(DWORD *)q = MFT_STRING; q += 4;
    *(DWORD *)q = MFS_DEFAULT; q += 4;
    *(DWORD *)q = 10; q += 4;
    *(WORD *)q = 0; q += 2;
    for (const char *s = "Ten"; ; s++) { *(WORD *)q = (WORD)*s; q += 2; if (!*s) break; }
    while ((q - (BYTE *)t2) & 3) q++;
    *(DWORD *)q = MFT_STRING; q += 4;
    *(DWORD *)q = 0; q += 4;
    *(DWORD *)q = 20; q += 4;
    *(WORD *)q = 0x81; q += 2; /* popup, last */
    for (const char *s = "Pop"; ; s++) { *(WORD *)q = (WORD)*s; q += 2; if (!*s) break; }
    while ((q - (BYTE *)t2) & 3) q++;
    *(DWORD *)q = 4321; q += 4; /* the popup's help id */
    *(DWORD *)q = MFT_SEPARATOR; q += 4;
    *(DWORD *)q = 0; q += 4;
    *(DWORD *)q = 0; q += 4;
    *(WORD *)q = 0; q += 2;
    *(WORD *)q = 0; q += 2; /* empty text */
    while ((q - (BYTE *)t2) & 3) q++;
    *(DWORD *)q = MFT_STRING | MFT_RADIOCHECK; q += 4;
    *(DWORD *)q = MFS_CHECKED; q += 4;
    *(DWORD *)q = 30; q += 4;
    *(WORD *)q = 0x80; q += 2;
    for (const char *s = "Thirty"; ; s++) { *(WORD *)q = (WORD)*s; q += 2; if (!*s) break; }
    HMENU e = LoadMenuIndirectW(t2);
    ml_name_tree(e, "indirectex");
    ml_dump(e, 2);
    if (e) {
        MENUINFO mi = {sizeof mi};
        mi.fMask = MIM_HELPID;
        GetMenuInfo(e, &mi);
        printf("  indirectex help id %lu\n", mi.dwContextHelpID);
    }
    static WORD bad[2] = {7, 0};
    CHECK_E("LoadMenuIndirect bad version", LoadMenuIndirectA(bad));
    DestroyMenu(a);
    DestroyMenu(b);
    DestroyMenu(c);
    DestroyMenu(d);
    DestroyMenu(e);
}

static void rect(const char *what, RECT r)
{
    printf("  %s: %ld %ld %ld %ld\n", what, r.left, r.top, r.right, r.bottom);
}

static void bar_rects(HWND w, HMENU m, int n)
{
    RECT wr, c;
    GetWindowRect(w, &wr);
    GetClientRect(w, &c);
    POINT o = {0, 0};
    ClientToScreen(w, &o);
    printf("  client %ld x %ld at %ld %ld\n", c.right, c.bottom, o.x - wr.left, o.y - wr.top);
    MENUBARINFO mbi;
    memset(&mbi, 0, sizeof mbi);
    mbi.cbSize = sizeof mbi;
    SetLastError(0);
    BOOL ok = GetMenuBarInfo(w, OBJID_MENU, 0, &mbi);
    DWORD e = GetLastError();
    printf("  GetMenuBarInfo: %d (error %lu) bar %ld %ld %ld %ld menu %s focused %d\n", ok, e, mbi.rcBar.left - wr.left, mbi.rcBar.top - wr.top,
           mbi.rcBar.right - wr.left, mbi.rcBar.bottom - wr.top, ml(mbi.hMenu), mbi.fBarFocused);
    for (int i = 0; i < n; i++) {
        RECT r;
        SetLastError(0);
        ok = GetMenuItemRect(w, m, i, &r);
        e = GetLastError();
        printf("    item %d: %d %ld %ld %ld %ld (error %lu)", i, ok, r.left - wr.left, r.top - wr.top, r.right - wr.left, r.bottom - wr.top, e);
        memset(&mbi, 0, sizeof mbi);
        mbi.cbSize = sizeof mbi;
        ok = GetMenuBarInfo(w, OBJID_MENU, i + 1, &mbi);
        printf(" / %d %ld %ld %ld %ld\n", ok, mbi.rcBar.left - wr.left, mbi.rcBar.top - wr.top, mbi.rcBar.right - wr.left, mbi.rcBar.bottom - wr.top);
    }
}

static void window_menus(void)
{
    printf("-- metrics\n");
    static const int sm[] = {SM_CYMENU, SM_CXMENUSIZE, SM_CYMENUSIZE, SM_CXMENUCHECK, SM_CYMENUCHECK};
    static const char *smn[] = {"SM_CYMENU", "SM_CXMENUSIZE", "SM_CYMENUSIZE", "SM_CXMENUCHECK", "SM_CYMENUCHECK"};
    for (int i = 0; i < 5; i++)
        printf("  %s %d\n", smn[i], GetSystemMetrics(sm[i]));
    printf("  GetMenuCheckMarkDimensions %lx\n", (unsigned long)GetMenuCheckMarkDimensions());
    NONCLIENTMETRICSW ncm = {sizeof ncm};
    SystemParametersInfoW(SPI_GETNONCLIENTMETRICS, sizeof ncm, &ncm, 0);
    printf("  iMenuWidth %d iMenuHeight %d\n", ncm.iMenuWidth, ncm.iMenuHeight);
    static const DWORD styles[] = {WS_OVERLAPPEDWINDOW, WS_POPUP | WS_BORDER, WS_POPUP | WS_CAPTION | WS_SYSMENU, WS_CHILD, WS_POPUP};
    for (int i = 0; i < 5; i++) {
        RECT r = {0, 0, 300, 200};
        AdjustWindowRect(&r, styles[i], TRUE);
        RECT r2 = {0, 0, 300, 200};
        AdjustWindowRectEx(&r2, styles[i], FALSE, WS_EX_CLIENTEDGE);
        printf("  AdjustWindowRect(%08lx, menu): %ld %ld %ld %ld, no menu with client edge: %ld %ld %ld %ld\n", styles[i], r.left, r.top, r.right,
               r.bottom, r2.left, r2.top, r2.right, r2.bottom);
    }

    printf("-- a window's menu\n");
    HMENU bar = CreateMenu();
    ml_add(bar, "bar");
    AppendMenuA(bar, MF_OWNERDRAW, 1, (LPCSTR)ML_OD(30, 7));
    AppendMenuA(bar, MF_OWNERDRAW, 2, (LPCSTR)ML_OD(50, 25));
    AppendMenuA(bar, MF_OWNERDRAW | MF_RIGHTJUSTIFY, 3, (LPCSTR)ML_OD(40, 12));
    wl_on = 0;
    HWND w = CreateWindowExA(0, "MenuTest", "w", WS_OVERLAPPEDWINDOW, 100, 100, 400, 300, NULL, bar, NULL, "w");
    wl_on = 1;
    CHECK_E("GetMenu", GetMenu(w) == bar);
    CHECK_E("GetWindowLongPtr(GWLP_ID) is the menu", GetWindowLongPtrA(w, GWLP_ID) == (LONG_PTR)bar);
    printf(" hidden\n");
    bar_rects(w, bar, 3);
    wl_on = 0;
    ShowWindow(w, SW_SHOWNA);
    UpdateWindow(w);
    /* Windows sends no WM_ERASEBKGND from SetMenu for a window shown a
       moment before (about half the time within 15 ms, measured); 20 ms
       later it always does, as OpOS does. */
    {
        DWORD t0 = GetTickCount();
        MSG pm;
        while (GetTickCount() - t0 < 250) {
            while (PeekMessageA(&pm, NULL, 0, 0, PM_REMOVE))
                DispatchMessageA(&pm);
            Sleep(10);
        }
    }
    wl_on = 1;
    printf(" shown\n");
    bar_rects(w, bar, 3);
    printf(" SetMenu to a bar of three 100-wide items\n");
    HMENU bar2 = CreateMenu();
    ml_add(bar2, "bar2");
    AppendMenuA(bar2, MF_OWNERDRAW, 11, (LPCSTR)ML_OD(100, 5));
    AppendMenuA(bar2, MF_OWNERDRAW, 12, (LPCSTR)ML_OD(100, 5));
    AppendMenuA(bar2, MF_OWNERDRAW, 13, (LPCSTR)ML_OD(100, 5));
    CHECK_E("SetMenu", SetMenu(w, bar2));
    CHECK_E("IsMenu(bar) after SetMenu", IsMenu(bar));
    bar_rects(w, bar2, 3);
    static const int widths[] = {348, 349};
    for (int k = 0; k < 2; k++) {
        printf(" client width %d\n", widths[k]);
        wl_on = 0;
        SetWindowPos(w, 0, 0, 0, widths[k] + 16, 300, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        wl_on = 1;
        bar_rects(w, bar2, 3);
    }
    wl_on = 0;
    SetWindowPos(w, 0, 0, 0, 400, 300, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    wl_on = 1;
    printf(" an item wider than the bar\n");
    HMENU bar3 = CreateMenu();
    ml_add(bar3, "bar3");
    AppendMenuA(bar3, MF_OWNERDRAW, 21, (LPCSTR)ML_OD(30, 5));
    AppendMenuA(bar3, MF_OWNERDRAW, 22, (LPCSTR)ML_OD(500, 5));
    AppendMenuA(bar3, MF_OWNERDRAW, 23, (LPCSTR)ML_OD(30, 5));
    SetMenu(w, bar3);
    bar_rects(w, bar3, 3);
    CHECK_E("DrawMenuBar", DrawMenuBar(w));
    bar_rects(w, bar3, 3);
    printf(" an empty bar\n");
    HMENU empty = CreateMenu();
    ml_add(empty, "empty");
    SetMenu(w, empty);
    bar_rects(w, empty, 0);
    printf(" no menu\n");
    CHECK_E("SetMenu(NULL)", SetMenu(w, NULL));
    bar_rects(w, NULL, 0);
    CHECK_E("IsMenu(empty) after SetMenu(NULL)", IsMenu(empty));
    CHECK_E("SetMenu(not a menu)", SetMenu(w, (HMENU)12345));
    CHECK_E("DrawMenuBar without a menu", DrawMenuBar(w));
    CHECK_E("SetMenu(w, bar2) again", SetMenu(w, bar2));
    HWND child = CreateWindowExA(0, "MenuTest", "child", WS_CHILD, 0, 0, 10, 10, w, (HMENU)5, NULL, "child");
    CHECK_E("GetMenu(child)", GetMenu(child));
    CHECK_E("SetMenu(child)", SetMenu(child, bar));
    CHECK_E("GetMenuBarInfo(child)", GetMenuBarInfo(child, OBJID_MENU, 0, &(MENUBARINFO){sizeof(MENUBARINFO)}));
    CHECK_E("GetMenuItemRect(w, bar2, 5)", GetMenuItemRect(w, bar2, 5, &(RECT){0}));
    CHECK_E("DrawMenuBar(not a window)", DrawMenuBar((HWND)12345));
    CHECK_E("GetMenu(not a window)", GetMenu((HWND)12345));
    wl_on = 0;
    DestroyWindow(w);
    wl_on = 1;
    CHECK_E("IsMenu(bar2) after DestroyWindow", IsMenu(bar2));
    CHECK_E("IsMenu(bar) (not the window's)", IsMenu(bar));
    DestroyMenu(bar);
    DestroyMenu(bar3);

    printf(" a bar of text items (heights only)\n");
    HMENU tb = CreateMenu();
    AppendMenuA(tb, MF_STRING, 1, "&File");
    AppendMenuA(tb, MF_STRING, 2, "&Edit");
    wl_on = 0;
    w = CreateWindowExA(0, "MenuTest", "w", WS_OVERLAPPEDWINDOW, 100, 100, 400, 300, NULL, tb, NULL, "w");
    RECT r0, r1, c;
    GetMenuItemRect(w, tb, 0, &r0);
    GetMenuItemRect(w, tb, 1, &r1);
    GetClientRect(w, &c);
    printf("  heights %ld %ld, next to each other %d, client height %ld\n", r0.bottom - r0.top, r1.bottom - r1.top, r0.right == r1.left, c.bottom);
    DestroyWindow(w);
    wl_on = 1;
}

static void sysmenu(const char *what, DWORD style, DWORD ex, const char *cls, int show)
{
    printf("-- system menu: %s\n", what);
    wl_on = 0;
    static HWND parent;
    if (!parent)
        parent = CreateWindowExA(0, "MenuTest", "parent", WS_OVERLAPPEDWINDOW, 0, 0, 400, 300, NULL, NULL, NULL, "parent");
    HWND w = CreateWindowExA(ex, cls, "s", style, 100, 100, 300, 200, style & WS_CHILD ? parent : NULL, NULL, NULL, "s");
    if (show)
        ShowWindow(w, show);
    wl_on = 1;
    SetLastError(0);
    HMENU s = GetSystemMenu(w, FALSE);
    DWORD e = GetLastError();
    printf("  GetSystemMenu: %s (error %lu)\n", s ? "menu" : "null", e);
    if (s) {
        ml_add(s, "sys");
        ml_dump(s, 1);
        CHECK_E("same menu again", GetSystemMenu(w, FALSE) == s);
        CHECK_E("GetMenuDefaultItem", (int)GetMenuDefaultItem(s, FALSE, GMDI_USEDISABLED));
    }
    wl_on = 0;
    DestroyWindow(w);
    wl_on = 1;
}

static void sysmenus(void)
{
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = ml_proc_a;
    wc.style = CS_NOCLOSE;
    wc.lpszClassName = "NoClose";
    RegisterClassA(&wc);
    sysmenu("overlapped", WS_OVERLAPPEDWINDOW, 0, "MenuTest", 0);
    sysmenu("overlapped, maximized", WS_OVERLAPPEDWINDOW, 0, "MenuTest", SW_SHOWMAXIMIZED);
    sysmenu("overlapped, minimized", WS_OVERLAPPEDWINDOW, 0, "MenuTest", SW_SHOWMINNOACTIVE);
    sysmenu("caption and sysmenu only", WS_POPUP | WS_CAPTION | WS_SYSMENU, 0, "MenuTest", 0);
    sysmenu("caption, sysmenu, thickframe", WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME, 0, "MenuTest", 0);
    sysmenu("caption, sysmenu, minimize box", WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX, 0, "MenuTest", 0);
    sysmenu("dialog modal frame", WS_POPUP | WS_CAPTION | WS_SYSMENU, WS_EX_DLGMODALFRAME, "MenuTest", 0);
    sysmenu("tool window", WS_OVERLAPPEDWINDOW, WS_EX_TOOLWINDOW, "MenuTest", 0);
    sysmenu("no sysmenu", WS_OVERLAPPED | WS_CAPTION, 0, "MenuTest", 0);
    sysmenu("child", WS_CHILD | WS_CAPTION | WS_SYSMENU, 0, "MenuTest", 0);
    sysmenu("CS_NOCLOSE", WS_OVERLAPPEDWINDOW, 0, "NoClose", 0);

    printf("-- changing the system menu\n");
    wl_on = 0;
    HWND w = CreateWindowExA(0, "MenuTest", "s", WS_OVERLAPPEDWINDOW, 100, 100, 300, 200, NULL, NULL, NULL, "s");
    wl_on = 1;
    HMENU s = GetSystemMenu(w, FALSE);
    ml_add(s, "sys");
    CHECK_E("append to the system menu", AppendMenuA(s, MF_STRING, 0x100, "&Custom"));
    CHECK_E("count", GetMenuItemCount(s));
    CHECK_E("EnableMenuItem(SC_CLOSE, GRAYED)", EnableMenuItem(s, SC_CLOSE, MF_BYCOMMAND | MF_GRAYED));
    CHECK_E("GetSystemMenu(TRUE)", GetSystemMenu(w, TRUE));
    CHECK_E("old one is a menu", IsMenu(s));
    HMENU s2 = GetSystemMenu(w, FALSE);
    ml_add(s2, "sys2");
    CHECK_E("count after revert", GetMenuItemCount(s2));
    CHECK_E("GetSystemMenu(TRUE) again", GetSystemMenu(w, TRUE));
    CHECK_E("GetSystemMenu(not a window)", GetSystemMenu((HWND)12345, FALSE));
    wl_on = 0;
    DestroyWindow(w);
    wl_on = 1;
    CHECK_E("IsMenu(sys2) after DestroyWindow", IsMenu(s2));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    ml_register();
    build_and_ask();
    change();
    menu_info();
    resources();
    window_menus();
    sysmenus();
    printf("done\n");
    return 0;
}
