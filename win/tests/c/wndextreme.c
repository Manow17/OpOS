/* Windows at the ends of the number line: how far a place and a size go, for a
   top-level window and a child; and what DefWindowProc says to the messages of
   list boxes that belong to nobody. All windows stay hidden. */
// libs: user32
#include <windows.h>
#include <limits.h>
#include <stdio.h>

static BOOL talk, asked;

static void show(const char *what, HWND w)
{
    RECT r, c;
    POINT p = {0, 0};
    GetWindowRect(w, &r);
    GetClientRect(w, &c);
    ClientToScreen(w, &p);
    printf("  %s: %ld %ld %ld %ld, inside %ld x %ld at %ld %ld\n", what, r.left, r.top, r.right, r.bottom, c.right, c.bottom, p.x, p.y);
}

static LRESULT CALLBACK proc(HWND w, UINT m, WPARAM a, LPARAM b)
{
    const WINDOWPOS *pos = (const WINDOWPOS *)b;
    const CREATESTRUCTA *made = (const CREATESTRUCTA *)b;
    /* Any size may be. */
    if (m == WM_GETMINMAXINFO)
        return 0;
    if (talk && (m == WM_WINDOWPOSCHANGING || m == WM_WINDOWPOSCHANGED))
        printf("    %s: %d %d, %d x %d\n", m == WM_WINDOWPOSCHANGING ? "changing" : "changed", pos->x, pos->y, pos->cx, pos->cy);
    if (talk && (m == WM_NCCREATE || m == WM_CREATE))
        printf("    %s: %d %d, %d x %d\n", m == WM_CREATE ? "create" : "nccreate", made->x, made->y, made->cx, made->cy);
    if (talk && m == WM_WINDOWPOSCHANGING && asked) {
        ((WINDOWPOS *)b)->x = 1 << 20;
        ((WINDOWPOS *)b)->cy = 1 << 20;
    }
    return DefWindowProcA(w, m, a, b);
}

int main(void)
{
    static const int places[] = {0, 32767, 32768, 1 << 20, INT_MAX, INT_MIN, INT_MIN + 50, -40000, -32768};
    static const int sizes[] = {0, 32768, 65535, 65536, INT_MAX, -1, INT_MIN};
    WNDCLASSA c = {0};
    HWND top, child, deep;
    char line[60];
    int i;
    c.lpfnWndProc = proc;
    c.lpszClassName = "extreme";
    c.hInstance = GetModuleHandleA(NULL);
    RegisterClassA(&c);
    top = CreateWindowExA(0, "extreme", "", WS_POPUP, 10, 20, 300, 200, NULL, NULL, c.hInstance, NULL);
    child = CreateWindowExA(0, "extreme", "", WS_CHILD, 1, 2, 30, 40, top, NULL, c.hInstance, NULL);
    deep = CreateWindowExA(0, "extreme", "", WS_CHILD, 3, 4, 5, 6, child, NULL, c.hInstance, NULL);
    for (i = 0; i < (int)(sizeof places / sizeof *places); i++) {
        BOOL a = SetWindowPos(top, NULL, places[i], 5, 100, 100, SWP_NOZORDER | SWP_NOACTIVATE), b;
        sprintf(line, "top at %d, %d", places[i], a);
        show(line, top);
        SetWindowPos(top, NULL, 10, 20, 300, 200, SWP_NOZORDER | SWP_NOACTIVATE);
        b = SetWindowPos(child, NULL, places[i], 5, 100, 100, SWP_NOZORDER | SWP_NOACTIVATE);
        sprintf(line, "child at %d, %d", places[i], b);
        show(line, child);
        SetWindowPos(deep, NULL, places[i], 5, 100, 100, SWP_NOZORDER | SWP_NOACTIVATE);
        show("in it", deep);
        SetWindowPos(deep, NULL, 3, 4, 5, 6, SWP_NOZORDER | SWP_NOACTIVATE);
        SetWindowPos(child, NULL, 1, 2, 30, 40, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    for (i = 0; i < (int)(sizeof sizes / sizeof *sizes); i++) {
        BOOL a = SetWindowPos(top, NULL, 10, 20, sizes[i], 50, SWP_NOZORDER | SWP_NOACTIVATE), b;
        sprintf(line, "top of %d, %d", sizes[i], a);
        show(line, top);
        SetWindowPos(top, NULL, 10, 20, 300, 200, SWP_NOZORDER | SWP_NOACTIVATE);
        b = SetWindowPos(child, NULL, 1, 2, sizes[i], 50, SWP_NOZORDER | SWP_NOACTIVATE);
        sprintf(line, "child of %d, %d", sizes[i], b);
        show(line, child);
        SetWindowPos(child, NULL, 1, 2, 30, 40, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    DestroyWindow(top);
    talk = TRUE;
    top = CreateWindowExA(0, "extreme", "", WS_POPUP, INT_MIN + 50, INT_MAX - 5, 100, INT_MAX, NULL, NULL, c.hInstance, NULL);
    show("made there", top);
    MoveWindow(top, INT_MAX, INT_MIN, 100, 100, FALSE);
    show("moved", top);
    asked = TRUE;
    MoveWindow(top, 5, 6, 7, 8, FALSE);
    show("moved by its own wish", top);
    asked = FALSE;
    printf("WM_VKEYTOITEM %d, WM_CHARTOITEM %d, WM_COMPAREITEM %d\n", (int)DefWindowProcA(top, WM_VKEYTOITEM, 65, 0), (int)DefWindowProcA(top, WM_CHARTOITEM, 65, 0),
           (int)DefWindowProcA(top, WM_COMPAREITEM, 0, 0));
    DestroyWindow(top);
    return 0;
}
