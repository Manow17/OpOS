/* Smaller things of user32 that games and their engines import: layered
   windows, FlashWindow, GetWindowInfo, window regions, display affinity,
   device and power notifications, touch and pointer questions on a PC
   without either, AllowSetForegroundWindow and more. The windows stay
   hidden. */
// libs: user32 gdi32
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <dbt.h>
#include <stdio.h>
#include <string.h>

#define SAY(what, call) do { long long v_; DWORD e_; SetLastError(77); v_ = (long long)(call); e_ = GetLastError(); printf("%s: %lld (error %lu)\n", what, v_, e_); } while (0)

static HWND make(DWORD ex, DWORD style)
{
    return CreateWindowExA(ex, "misc", "a title", style, 10, 20, 300, 200, NULL, NULL, NULL, NULL);
}

static void layered(void)
{
    HWND h = make(0, WS_OVERLAPPEDWINDOW), l = make(WS_EX_LAYERED, WS_POPUP);
    COLORREF key = 1;
    BYTE alpha = 2;
    DWORD flags = 3;
    printf("-- layered\n");
    SAY("not layered", SetLayeredWindowAttributes(h, 0, 128, LWA_ALPHA));
    SAY("before it is set", GetLayeredWindowAttributes(l, &key, &alpha, &flags));
    SAY("set", SetLayeredWindowAttributes(l, RGB(1, 2, 3), 128, LWA_ALPHA));
    SAY("get", GetLayeredWindowAttributes(l, &key, &alpha, &flags));
    printf("  %06lx %d %lx\n", key, alpha, flags);
    SAY("a colour key", SetLayeredWindowAttributes(l, RGB(1, 2, 3), 40, LWA_COLORKEY));
    SAY("get", GetLayeredWindowAttributes(l, &key, &alpha, &flags));
    printf("  %06lx %d %lx\n", key, alpha, flags);
    SAY("wrong flags", SetLayeredWindowAttributes(l, 0, 128, 0x80));
    SAY("get, nothing asked", GetLayeredWindowAttributes(l, NULL, NULL, NULL));
    SetWindowLongPtrA(h, GWL_EXSTYLE, GetWindowLongPtrA(h, GWL_EXSTYLE) | WS_EX_LAYERED);
    SAY("by its style", SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA));
    SetWindowLongPtrA(h, GWL_EXSTYLE, GetWindowLongPtrA(h, GWL_EXSTYLE) & ~WS_EX_LAYERED);
    SAY("no more", GetLayeredWindowAttributes(h, &key, &alpha, &flags));
    SAY("no window", SetLayeredWindowAttributes(NULL, 0, 255, LWA_ALPHA));
    DestroyWindow(h);
    DestroyWindow(l);
}

static void about(void)
{
    HWND h = make(0, WS_OVERLAPPEDWINDOW);
    WINDOWINFO i;
    HRGN r = CreateRectRgn(1, 2, 30, 40), q = CreateRectRgn(0, 0, 0, 0);
    RECT b;
    DWORD a = 9;
    memset(&i, 0x55, sizeof i);
    i.cbSize = sizeof i;
    printf("-- a window\n");
    SAY("GetWindowInfo", GetWindowInfo(h, &i));
    printf("  window %ld %ld %ld %ld client %ld %ld %ld %ld style %08lx %08lx status %lu borders %u %u version %x\n", i.rcWindow.left, i.rcWindow.top, i.rcWindow.right, i.rcWindow.bottom, i.rcClient.left, i.rcClient.top, i.rcClient.right, i.rcClient.bottom,
           (unsigned long)i.dwStyle, (unsigned long)i.dwExStyle, i.dwWindowStatus, i.cxWindowBorders, i.cyWindowBorders, i.wCreatorVersion);
    i.cbSize = 0;
    SAY("size 0", GetWindowInfo(h, &i));
    SAY("no window", GetWindowInfo(NULL, &i));
    SAY("no region", GetWindowRgn(h, q));
    SAY("set", SetWindowRgn(h, r, FALSE));
    SAY("the region", GetWindowRgn(h, q));
    GetRgnBox(q, &b);
    printf("  %ld %ld %ld %ld\n", b.left, b.top, b.right, b.bottom);
    SAY("its box", GetWindowRgnBox(h, &b));
    printf("  %ld %ld %ld %ld\n", b.left, b.top, b.right, b.bottom);
    printf("taken away: %d\n", SetWindowRgn(h, NULL, FALSE));
    SAY("no region", GetWindowRgn(h, q));
    SAY("no window's", SetWindowRgn(NULL, NULL, FALSE));
    DeleteObject(q);
    SAY("affinity", GetWindowDisplayAffinity(h, &a));
    printf("  %lu\n", a);
    SAY("to monitors only", SetWindowDisplayAffinity(h, WDA_MONITOR));
    SAY("affinity", GetWindowDisplayAffinity(h, &a));
    printf("  %lu\n", a);
    SAY("wrong", SetWindowDisplayAffinity(h, 0x99));
    SAY("none", SetWindowDisplayAffinity(h, WDA_NONE));
    SAY("the last popup", GetLastActivePopup(h) == h);
    SAY("of none", GetLastActivePopup(NULL) != NULL);
    SAY("touch", IsTouchWindow(h, &a));
    SAY("  asked for", RegisterTouchWindow(h, 0));
    SAY("  now", IsTouchWindow(h, &a));
    SAY("  no more", UnregisterTouchWindow(h));
    SAY("ShowOwnedPopups", ShowOwnedPopups(h, FALSE));
    SAY("LockWindowUpdate, none", LockWindowUpdate(NULL));
    DestroyWindow(h);
}

static void notifications(void)
{
    static const GUID kind = {0x4D1E55B2, 0xF16F, 0x11CF, {0x88, 0xCB, 0x00, 0x11, 0x11, 0x00, 0x00, 0x30}};
    static const GUID display = {0x6FE69556, 0x704A, 0x47A0, {0x8F, 0x24, 0xC2, 0x8D, 0x93, 0x6F, 0xDA, 0x47}};
    HWND h = make(0, WS_POPUP);
    DEV_BROADCAST_DEVICEINTERFACE_A d = {sizeof d, DBT_DEVTYP_DEVICEINTERFACE};
    HANDLE n;
    printf("-- notifications\n");
    d.dbcc_classguid = kind;
    SAY("devices", (n = RegisterDeviceNotificationA(h, &d, DEVICE_NOTIFY_WINDOW_HANDLE)) != NULL);
    SAY("no more", UnregisterDeviceNotification(n));
    SAY("twice", UnregisterDeviceNotification(n));
    SAY("all kinds", (n = RegisterDeviceNotificationA(h, &d, DEVICE_NOTIFY_WINDOW_HANDLE | DEVICE_NOTIFY_ALL_INTERFACE_CLASSES)) != NULL);
    UnregisterDeviceNotification(n);
    SAY("no window", RegisterDeviceNotificationA(NULL, &d, DEVICE_NOTIFY_WINDOW_HANDLE) != NULL);
    SAY("no filter", RegisterDeviceNotificationA(h, NULL, DEVICE_NOTIFY_WINDOW_HANDLE) != NULL);
    d.dbcc_devicetype = 99;
    SAY("no such type", RegisterDeviceNotificationA(h, &d, DEVICE_NOTIFY_WINDOW_HANDLE) != NULL);
    SAY("the display's power", (n = RegisterPowerSettingNotification(h, &display, DEVICE_NOTIFY_WINDOW_HANDLE)) != NULL);
    SAY("no more", UnregisterPowerSettingNotification(n));
    SAY("sleep", (n = RegisterSuspendResumeNotification(h, DEVICE_NOTIFY_WINDOW_HANDLE)) != NULL);
    SAY("no more", UnregisterSuspendResumeNotification(n));
    DestroyWindow(h);
}

static void pointers(void)
{
    POINTER_INFO p;
    POINTER_INPUT_TYPE t = 9;
    TOUCHINPUT ti;
    printf("-- pointers\n");
    memset(&p, 0, sizeof p);
    SAY("GetPointerInfo", GetPointerInfo(77, &p));
    SAY("GetPointerType", GetPointerType(77, &t));
    SAY("GetPointerPenInfo", GetPointerPenInfo(77, (POINTER_PEN_INFO *)&p));
    SAY("GetPointerTouchInfo", GetPointerTouchInfo(77, (POINTER_TOUCH_INFO *)&p));
    SAY("GetTouchInputInfo", GetTouchInputInfo((HTOUCHINPUT)0x1234, 1, &ti, sizeof ti));
    SAY("CloseTouchInputHandle", CloseTouchInputHandle((HTOUCHINPUT)0x1234));
    SAY("the mouse as a pointer", IsMouseInPointerEnabled());
}

static void rest(void)
{
    DWORD layout = 9;
    BYTE state[256];
    printf("-- the rest\n");
    SAY("AllowSetForegroundWindow, no such process", AllowSetForegroundWindow(3));
    SAY("FlashWindowEx, no window", FlashWindow(NULL, TRUE));
    SAY("DisableProcessWindowsGhosting", (DisableProcessWindowsGhosting(), 0));
    SAY("GetProcessDefaultLayout", GetProcessDefaultLayout(&layout));
    printf("  %lu\n", layout);
    SAY("AttachThreadInput, oneself", AttachThreadInput(GetCurrentThreadId(), GetCurrentThreadId(), TRUE));
    SAY("AttachThreadInput, none", AttachThreadInput(GetCurrentThreadId(), 3, TRUE));
    SAY("WaitForInputIdle, not a process", WaitForInputIdle(NULL, 0));
    SAY("GetGuiResources", GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) < 1000);
    SAY("ChangeWindowMessageFilter", ChangeWindowMessageFilter(WM_USER, MSGFLT_ADD));
    SAY("the keyboard", GetKeyboardState(state));
}

/* What a window answers that leaves a list's and a control's messages alone. */
static void answers(void)
{
    static const UINT messages[] = {WM_VKEYTOITEM, WM_CHARTOITEM, WM_COMPAREITEM, WM_MEASUREITEM, WM_DRAWITEM, WM_DELETEITEM, WM_QUERYOPEN, WM_QUERYENDSESSION};
    HWND w = CreateWindowA("misc", "", WS_OVERLAPPED, 0, 0, 50, 50, NULL, NULL, NULL, NULL);
    int i;
    for (i = 0; i < 8; i++)
        printf("%x: %d %d\n", messages[i], (int)DefWindowProcA(w, messages[i], 0, 0), (int)DefWindowProcW(w, messages[i], 0, 0));
    DestroyWindow(w);
}

int main(void)
{
    WNDCLASSA c = {0};
    setvbuf(stdout, NULL, _IONBF, 0);
    c.lpfnWndProc = DefWindowProcA;
    c.lpszClassName = "misc";
    RegisterClassA(&c);
    layered();
    about();
    notifications();
    pointers();
    rest();
    answers();
    return 0;
}
