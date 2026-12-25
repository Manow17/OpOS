/* The names in a WM_DROPFILES drop (DragQueryFile, DragQueryPoint), wide and
   ANSI, whole and cut short, and DragAcceptFiles's window style. */
// libs: shell32 user32
#include <windows.h>
#include <shellapi.h>
#include <shlobj.h>
#include <stdio.h>
#include <string.h>

static HDROP make(BOOL wide, const void *names, size_t bytes, BOOL outside)
{
    HGLOBAL g = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, sizeof(DROPFILES) + bytes);
    DROPFILES *d = (DROPFILES *)GlobalLock(g);
    d->pFiles = sizeof *d;
    d->pt.x = -5;
    d->pt.y = 6;
    d->fNC = outside;
    d->fWide = wide;
    memcpy(d + 1, names, bytes);
    GlobalUnlock(g);
    return (HDROP)g;
}

static void show(const char *what, HDROP drop)
{
    static const UINT sizes[] = {40, 4, 1, 0};
    POINT p = {1, 2};
    UINT i, s, n = DragQueryFileW(drop, 0xFFFFFFFF, NULL, 0), a = DragQueryFileA(drop, 0xFFFFFFFF, NULL, 0);
    BOOL inside;
    printf("== %s: %u %u files\n", what, n, a);
    for (i = 0; i <= n; i++) {
        n = DragQueryFileW(drop, 0xFFFFFFFF, NULL, 0);
        printf("%u: length %u", i, DragQueryFileW(drop, i, NULL, 0));
        printf(" %u\n", DragQueryFileA(drop, i, NULL, 0));
        for (s = 0; s < 4; s++) {
            wchar_t w[40] = L"kept";
            char c[40] = "kept";
            UINT rw = DragQueryFileW(drop, i, w, sizes[s]), ra = DragQueryFileA(drop, i, c, sizes[s]);
            printf("   in %u: %u [%ls] %u [%s]\n", sizes[s], rw, w, ra, c);
        }
    }
    inside = DragQueryPoint(drop, &p);
    printf("point %ld %ld, inside: %d\n", p.x, p.y, inside);
}

int main(void)
{
    HWND window;
    HDROP drop = make(TRUE, L"C:\\one\0C:\\folder\\two.txt\0", sizeof L"C:\\one\0C:\\folder\\two.txt\0", FALSE);
    show("wide", drop);
    DragFinish(drop);
    drop = make(FALSE, "C:\\one\0C:\\folder\\two.txt\0", sizeof "C:\\one\0C:\\folder\\two.txt\0", TRUE);
    show("ANSI", drop);
    DragFinish(drop);
    drop = make(TRUE, L"\0", sizeof L"\0", FALSE);
    show("none", drop);
    DragFinish(drop);
    printf("no drop: %u\n", DragQueryFileW(NULL, 0xFFFFFFFF, NULL, 0));

    window = CreateWindowA("STATIC", "", WS_POPUP, 0, 0, 10, 10, NULL, NULL, NULL, NULL);
    printf("style: %d", (GetWindowLongA(window, GWL_EXSTYLE) & WS_EX_ACCEPTFILES) != 0);
    DragAcceptFiles(window, TRUE);
    printf(" %d", (GetWindowLongA(window, GWL_EXSTYLE) & WS_EX_ACCEPTFILES) != 0);
    DragAcceptFiles(window, FALSE);
    printf(" %d\n", (GetWindowLongA(window, GWL_EXSTYLE) & WS_EX_ACCEPTFILES) != 0);
    DestroyWindow(window);
    return 0;
}
