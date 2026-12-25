/* Window attributes of the desktop's composition: what is seen of a frame,
   which attributes there are, and the errors. The windows are never shown.
   MinGW makes programs of before Windows Vista (subsystem 4.0), whose
   captions have a frame of their own that OpOS draws one pixel wide less. */
// libs: dwmapi user32
// toolchains: mt md
#include <windows.h>
#include <dwmapi.h>
#include <stdio.h>
#include <string.h>

static HWND make(DWORD style, DWORD ex, HWND parent)
{
    return CreateWindowExW(ex, L"dwmattr", L"", style, 100, 100, 300, 200, parent, NULL, NULL, NULL);
}

/* How much of each side of a window is not seen, and whether the
   composition draws its frame. */
static void frame(const char *what, DWORD style, DWORD ex)
{
    HWND w = make(style, ex, NULL);
    RECT r, seen;
    DWORD drawn = 7;
    HRESULT a, b;
    GetWindowRect(w, &r);
    memset(&seen, 0, sizeof seen);
    a = DwmGetWindowAttribute(w, DWMWA_NCRENDERING_ENABLED, &drawn, sizeof drawn);
    b = DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &seen, sizeof seen);
    printf("%s: drawn %lx %lu, hidden %lx %ld %ld %ld %ld\n", what, a, drawn, b, seen.left - r.left, seen.top - r.top, r.right - seen.right, r.bottom - seen.bottom);
    DestroyWindow(w);
}

static void reading(HWND w)
{
    DWORD v[4];
    int i, size;
    for (i = 0; i <= 18; i++) {
        printf("get %d:", i);
        for (size = 4; size <= 16; size *= 2) {
            HRESULT h;
            memset(v, 0x55, sizeof v);
            h = DwmGetWindowAttribute(w, i, v, size);
            printf(" %lx", h);
            if (!h && i > DWMWA_NCRENDERING_ENABLED && i != DWMWA_CAPTION_BUTTON_BOUNDS && i != DWMWA_EXTENDED_FRAME_BOUNDS)
                printf(" %lx %d", v[0], v[1] == 0x55555555);
        }
        printf("\n");
    }
}

static void writing(HWND w)
{
    /* Those every Windows since 10 answers alike. */
    static const int KNOWN[] = {0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 21, 100};
    DWORD v[4] = {0};
    int i;
    for (i = 0; i < 20; i++)
        printf("set %d: %lx %lx\n", KNOWN[i], DwmSetWindowAttribute(w, KNOWN[i], v, 2), DwmSetWindowAttribute(w, KNOWN[i], v, 4));
    v[0] = TRUE;
    printf("no transitions: %lx", DwmSetWindowAttribute(w, DWMWA_TRANSITIONS_FORCEDISABLED, v, 4));
    printf(", no peek: %lx %lx\n", DwmSetWindowAttribute(w, DWMWA_DISALLOW_PEEK, v, 4), DwmSetWindowAttribute(w, DWMWA_EXCLUDED_FROM_PEEK, v, 4));
    v[0] = FALSE;
    printf("transitions: %lx\n", DwmSetWindowAttribute(w, DWMWA_TRANSITIONS_FORCEDISABLED, v, 4));
}

int main(void)
{
    WNDCLASSW c = {0};
    HWND w, child;
    DWORD v = 0;
    c.lpfnWndProc = DefWindowProcW;
    c.lpszClassName = L"dwmattr";
    RegisterClassW(&c);
    frame("overlapped window", WS_OVERLAPPEDWINDOW, 0);
    frame("popup", WS_POPUP, 0);
    frame("popup with a border", WS_POPUP | WS_BORDER, 0);
    frame("popup with a caption", WS_POPUP | WS_CAPTION | WS_SYSMENU, 0);
    frame("popup to size", WS_POPUP | WS_THICKFRAME, 0);
    frame("tool window", WS_OVERLAPPEDWINDOW, WS_EX_TOOLWINDOW);
    frame("maximized", WS_OVERLAPPEDWINDOW | WS_MAXIMIZE, 0);
    frame("dialog frame", WS_POPUP, WS_EX_DLGMODALFRAME);
    w = make(WS_OVERLAPPEDWINDOW, 0, NULL);
    child = make(WS_CHILD, 0, w);
    reading(w);
    writing(w);
    printf("get of none: %lx, bad: %lx, child: %lx, desktop: %lx, no pointer: %lx\n", DwmGetWindowAttribute(NULL, 1, &v, 4), DwmGetWindowAttribute((HWND)(ULONG_PTR)0x1234, 1, &v, 4), DwmGetWindowAttribute(child, 1, &v, 4), DwmGetWindowAttribute(GetDesktopWindow(), 1, &v, 4), DwmGetWindowAttribute(w, 1, NULL, 4));
    printf("set of none: %lx, bad: %lx, child: %lx, no pointer: %lx\n", DwmSetWindowAttribute(NULL, 3, &v, 4), DwmSetWindowAttribute((HWND)(ULONG_PTR)0x1234, 3, &v, 4), DwmSetWindowAttribute(child, 3, &v, 4), DwmSetWindowAttribute(w, 3, NULL, 4));
    return 0;
}
