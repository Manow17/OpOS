/* Windows drawn into a memory DC: WM_PRINT with the messages, origins and
   clips DefWindowProc gives them for its flags, and PrintWindow of a shown
   window, of its client area, of a child inside its parent and of a hidden
   one, and its errors. Frames look different, so only client areas are compared. */
// libs: user32 gdi32
#include <windows.h>
#include <stdio.h>

#define W 150
#define H 90
#define NOTHING 0x123456

static HDC mem;
static DWORD *px;
static int logging;

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (logging && (m == WM_PRINT || m == WM_PRINTCLIENT || m == WM_ERASEBKGND)) {
        char name[16];
        RECT c;
        POINT o;
        GetWindowTextA(h, name, sizeof name);
        printf("  %s %x", name, m);
        /* PrintWindow's DC is the window's: its clip depends on what shows. */
        if ((HDC)w == mem) {
            GetClipBox(mem, &c);
            GetWindowOrgEx(mem, &o);
            printf(" flags %llx clip %ld %ld %ld %ld origin %ld %ld", (unsigned long long)l, c.left, c.top, c.right, c.bottom, o.x, o.y);
        }
        printf("\n");
    }
    if (m == WM_PAINT) {
        PAINTSTRUCT p;
        RECT r = {3, 3, 8, 8};
        HDC dc = BeginPaint(h, &p);
        FillRect(dc, &r, GetStockObject(BLACK_BRUSH));
        EndPaint(h, &p);
        return 0;
    }
    if (m == WM_PRINTCLIENT) {
        SetPixel((HDC)w, 2, 2, RGB(0, 255, 0));
        return 0;
    }
    return DefWindowProcA(h, m, w, l);
}

static void clear(void)
{
    GdiFlush();
    for (int i = 0; i < W * H; i++)
        px[i] = NOTHING;
}

static void at(int x, int y)
{
    printf(" %06lx", px[y * W + x] & 0xFFFFFF);
}

static void print(const char *what, HWND h, LPARAM flags)
{
    LRESULT r;
    clear();
    printf("print %s %x\n", what, (unsigned)flags);
    logging = 1;
    r = SendMessageA(h, WM_PRINT, (WPARAM)mem, flags);
    logging = 0;
    GdiFlush();
    printf(" %lld:", (long long)r);
    at(3, 3), at(20, 40), at(54, 24), at(65, 35), at(140, 80);
    printf(" frame %d\n", px[0] != NOTHING);
}

static void window(const char *what, HWND h, UINT flags)
{
    BOOL r;
    clear();
    SetLastError(0);
    r = PrintWindow(h, mem, flags);
    printf("window %s %u: %d error %lu:", what, flags, r, GetLastError());
    GdiFlush();
    at(1, 1), at(3, 3), at(4, 4), at(8, 8), at(20, 40), at(56, 26), at(117, 57), at(130, 80);
    printf("\n");
}

static void messages(void)
{
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
        DispatchMessageA(&m);
}

int main(void)
{
    WNDCLASSA c = {0};
    BITMAPINFO info = {0};
    HWND top, first, second, hidden, inner, owned;
    info.bmiHeader.biSize = sizeof info.bmiHeader;
    info.bmiHeader.biWidth = W;
    info.bmiHeader.biHeight = -H;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    mem = CreateCompatibleDC(NULL);
    SelectObject(mem, CreateDIBSection(mem, &info, DIB_RGB_COLORS, (void **)&px, NULL, 0));
    c.lpfnWndProc = proc;
    c.hInstance = GetModuleHandleA(NULL);
    c.lpszClassName = "top";
    c.hbrBackground = CreateSolidBrush(RGB(0, 0, 128));
    RegisterClassA(&c);
    c.lpszClassName = "child";
    c.hbrBackground = GetStockObject(WHITE_BRUSH);
    RegisterClassA(&c);
    top = CreateWindowA("top", "top", WS_POPUP | WS_BORDER, 100, 100, 120, 60, NULL, NULL, c.hInstance, NULL);
    first = CreateWindowA("child", "first", WS_CHILD | WS_VISIBLE | WS_BORDER, 50, 20, 40, 20, top, NULL, c.hInstance, NULL);
    second = CreateWindowA("child", "second", WS_CHILD | WS_VISIBLE, 60, 5, 40, 50, top, NULL, c.hInstance, NULL);
    hidden = CreateWindowA("child", "hidden", WS_CHILD, 10, 30, 10, 10, top, NULL, c.hInstance, NULL);
    inner = CreateWindowA("child", "inner", WS_CHILD | WS_VISIBLE, 5, 5, 10, 10, first, NULL, c.hInstance, NULL);
    owned = CreateWindowA("top", "owned", WS_POPUP, 130, 130, 50, 50, top, NULL, c.hInstance, NULL);
    printf("windows %d\n", top && first && second && hidden && inner && owned);

    print("if shown", top, PRF_CHECKVISIBLE | PRF_CLIENT);
    print("all", top, PRF_NONCLIENT | PRF_CLIENT | PRF_ERASEBKGND | PRF_CHILDREN);
    print("client", top, PRF_CLIENT);
    print("client, erased", top, PRF_CLIENT | PRF_ERASEBKGND);
    print("client, children", top, PRF_CLIENT | PRF_CHILDREN);
    print("frame", top, PRF_NONCLIENT);
    print("frame, children", top, PRF_NONCLIENT | PRF_CHILDREN);
    print("erase alone", top, PRF_ERASEBKGND);
    print("nothing", top, 0);
    SetViewportOrgEx(mem, 7, 5, NULL);
    SetWindowOrgEx(mem, 2, 1, NULL);
    print("moved", first, PRF_NONCLIENT | PRF_CLIENT | PRF_ERASEBKGND | PRF_CHILDREN);
    SetViewportOrgEx(mem, 0, 0, NULL);
    SetWindowOrgEx(mem, 0, 0, NULL);

    window("hidden", top, 0);
    window("hidden, client", top, PW_CLIENTONLY);
    ShowWindow(top, SW_SHOWNOACTIVATE);
    ShowWindow(owned, SW_SHOWNOACTIVATE);
    messages();
    print("owned", top, PRF_CLIENT | PRF_NONCLIENT | PRF_OWNED);
    ShowWindow(owned, SW_HIDE);
    window("shown", top, 0);
    window("client", top, PW_CLIENTONLY);
    window("child", second, 0);
    window("child, client", second, PW_CLIENTONLY);
    SetViewportOrgEx(mem, 20, 10, NULL);
    window("moved", second, 0);
    SetViewportOrgEx(mem, 0, 0, NULL);
    window("no window", NULL, 0);
    window("no window, bad flag", (HWND)(size_t)0x1234567, 8);
    window("bad flag", top, 8);
    SetLastError(0);
    printf("no DC %d", PrintWindow(top, NULL, 0));
    printf(" error %lu\n", GetLastError());
    printf("desktop %d\n", PrintWindow(GetDesktopWindow(), mem, 0));
    DestroyWindow(top);
    return 0;
}
