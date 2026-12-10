/* CS_PARENTDC: the DC a child of such a class gets (GetDC, GetDCEx with
   and without DCX_USESTYLE, DCX_PARENTCLIP) clips to its parent's client
   area, children included, also when the parent has WS_CLIPCHILDREN or
   a DC of its own; the child's own WS_CLIPSIBLINGS or WS_CLIPCHILDREN
   turns that off. The standard controls' classes all have CS_PARENTDC.
   Not printed, where OpOS differs: BeginPaint's clip for such a child
   (Windows gives it the whole parent area, OpOS only the update region)
   and GetDCEx without DCX_USESTYLE on a child with WS_CLIPSIBLINGS
   (Windows leaves the siblings in, OpOS takes them out). */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>
#ifndef DCX_USESTYLE
#define DCX_USESTYLE 0x00010000L
#endif

static LRESULT CALLBACK parent_proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m == WM_PAINT) {
        PAINTSTRUCT ps;
        HDC d = BeginPaint(h, &ps);
        RECT r;
        int t = GetClipBox(d, &r);
        printf("  WM_PAINT parent clip %d %ld %ld %ld %ld\n", t, r.left, r.top, r.right, r.bottom);
        EndPaint(h, &ps);
        return 0;
    }
    return DefWindowProcA(h, m, w, l);
}

static void clip(const char *what, HDC dc)
{
    RECT r;
    int t = GetClipBox(dc, &r);
    printf("  %s clip %d %ld %ld %ld %ld\n", what, t, r.left, r.top, r.right, r.bottom);
}

static void pump(void)
{
    MSG msg;
    while (PeekMessageA(&msg, NULL, 0, 0, PM_REMOVE))
        DispatchMessageA(&msg);
}

static void one(const char *what, const char *parent_class, DWORD parent_style, DWORD kid_style, int cache)
{
    printf("-- %s\n", what);
    HWND w = CreateWindowExA(0, parent_class, "parent", WS_POPUP | WS_VISIBLE | parent_style, 200, 200, 300, 200, NULL, NULL, NULL, NULL);
    HWND sib = CreateWindowExA(0, "Kid", "sibling", WS_CHILD | WS_VISIBLE, 40, 30, 40, 30, w, (HMENU)2, NULL, NULL);
    HWND kid = CreateWindowExA(0, "Kid", "kid", WS_CHILD | WS_VISIBLE | kid_style, 20, 20, 40, 30, w, (HMENU)1, NULL, NULL);
    pump();
    HDC d = GetDC(kid);
    clip("GetDC(kid)", d);
    ReleaseDC(kid, d);
    d = GetDCEx(kid, NULL, DCX_CACHE | DCX_USESTYLE);
    clip("GetDCEx(kid, DCX_CACHE | DCX_USESTYLE)", d);
    ReleaseDC(kid, d);
    if (cache) {
        d = GetDCEx(kid, NULL, DCX_CACHE);
        clip("GetDCEx(kid, DCX_CACHE)", d);
        ReleaseDC(kid, d);
    }
    d = GetDCEx(kid, NULL, DCX_CACHE | DCX_PARENTCLIP);
    clip("GetDCEx(kid, DCX_CACHE | DCX_PARENTCLIP)", d);
    ReleaseDC(kid, d);
    d = GetDC(sib);
    clip("GetDC(sibling)", d);
    ReleaseDC(sib, d);
    DestroyWindow(w);
    pump();
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSA c = {0};
    c.lpfnWndProc = parent_proc;
    c.hbrBackground = GetStockObject(WHITE_BRUSH);
    c.lpszClassName = "Parent";
    RegisterClassA(&c);
    c.lpszClassName = "OwnParent";
    c.style = CS_OWNDC;
    RegisterClassA(&c);
    c.lpfnWndProc = DefWindowProcA;
    c.lpszClassName = "Kid";
    c.style = CS_PARENTDC;
    RegisterClassA(&c);
    const char *classes[] = {"Button", "Static", "ListBox", "Edit", "ComboBox", "ScrollBar"};
    for (int i = 0; i < 6; i++) {
        WNDCLASSA k;
        GetClassInfoA(NULL, classes[i], &k);
        printf("%s class CS_PARENTDC %d\n", classes[i], (k.style & CS_PARENTDC) != 0);
    }
    one("plain parent", "Parent", 0, 0, 1);
    one("parent WS_CLIPCHILDREN", "Parent", WS_CLIPCHILDREN, 0, 1);
    one("parent WS_CLIPCHILDREN, CS_OWNDC", "OwnParent", WS_CLIPCHILDREN, 0, 1);
    one("kid WS_CLIPSIBLINGS", "Parent", 0, WS_CLIPSIBLINGS, 0);
    one("kid WS_CLIPCHILDREN", "Parent", WS_CLIPCHILDREN, WS_CLIPCHILDREN, 1);
    printf("done\n");
    return 0;
}
