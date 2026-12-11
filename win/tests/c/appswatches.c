/* Drives Swatches (desktop/tests/apps/swatches.c), the real program with a
   menu, from outside (helpers/appdrive.h): its menu commands as the menu
   would send them (WM_COMMAND), the About box answered, the palette saved
   (and the file it wrote printed), then WM_CLOSE with unsaved changes:
   Cancel keeps the window, No closes it. Prints what the program says it
   did and its exit code. */
// app: swatches
// libs: user32
#include "helpers/appdrive.h"
#include "../../../desktop/tests/apps/swatches.h"

static void menu(HWND w, int id)
{
    PostMessageA(w, WM_COMMAND, MAKEWPARAM(id, 0), 0);
}

int main(void)
{
    App a;
    HWND w, box;
    char dir[MAX_PATH], suffix[32], path[MAX_PATH], text[512];
    DWORD n = 0;
    HANDLE f;
    ad_start(&a, "swatches");
    ad_expect(&a, "shown");
    w = ad_window(&a, "SwatchesWindow", "Swatches", NULL);

    printf("-- Edit: add, add, previous, remove\n");
    menu(w, IDM_ADD);
    ad_expect(&a, "added");
    menu(w, IDM_ADD);
    ad_expect(&a, "added");
    menu(w, IDM_PREV);
    ad_expect(&a, "chose");
    menu(w, IDM_REMOVE);
    ad_expect(&a, "removed");

    printf("-- View: large, small, the status bar off and on\n");
    menu(w, IDM_LARGE);
    ad_expect(&a, "view large");
    menu(w, IDM_SMALL);
    ad_expect(&a, "view small");
    menu(w, IDM_STATUS);
    ad_expect(&a, "status bar off");
    menu(w, IDM_STATUS);
    ad_expect(&a, "status bar on");
    GetWindowTextA(GetDlgItem(w, 50), text, sizeof text);
    printf("the status bar says \"%s\"\n", text);

    printf("-- File: save\n");
    menu(w, IDM_SAVE);
    ad_expect(&a, "saved");
    ad_where(dir, suffix);
    sprintf(path, "%sswatches.txt", dir);
    f = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (f == INVALID_HANDLE_VALUE || !ReadFile(f, text, sizeof text - 1, &n, NULL))
        ad_fail(&a, "swatches.txt cannot be read");
    CloseHandle(f);
    text[n] = 0;
    printf("swatches.txt (%lu bytes):\n%s", n, text);

    printf("-- Help: About, closed with OK\n");
    menu(w, IDM_ADD);
    ad_expect(&a, "added");
    menu(w, IDM_ABOUT);
    ad_expect(&a, "about");
    box = ad_window(&a, "#32770", "About Swatches", w);
    ad_answer(box, IDOK);
    ad_expect(&a, "about box closed");

    printf("-- WM_CLOSE with a change not saved: Cancel, then No\n");
    PostMessageA(w, WM_CLOSE, 0, 0);
    box = ad_window(&a, "#32770", "Swatches", w);
    GetDlgItemTextA(box, 0xFFFF, text, sizeof text);
    printf("the box asks \"%s\"\n", text);
    ad_answer(box, IDCANCEL);
    ad_expect(&a, "WM_CLOSE");
    ad_gone(&a, box);
    printf("the window is %s\n", IsWindowVisible(w) ? "still there" : "gone");
    PostMessageA(w, WM_CLOSE, 0, 0);
    box = ad_window(&a, "#32770", "Swatches", w);
    ad_answer(box, IDNO);
    ad_expect(&a, "WM_CLOSE");
    ad_finish(&a);
    return 0;
}
