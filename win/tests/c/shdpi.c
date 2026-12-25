/* shcore's DPI functions: the process's awareness, set once, and what the
   monitor functions refuse. The DPI themselves are the PC's business. */
// libs: shcore user32
#include <windows.h>
#include <stdio.h>

/* From shellscalingapi.h, which not every toolchain has. */
HRESULT WINAPI SetProcessDpiAwareness(int value);
HRESULT WINAPI GetProcessDpiAwareness(HANDLE process, int *value);
HRESULT WINAPI GetDpiForMonitor(HMONITOR monitor, int kind, UINT *x, UINT *y);
HRESULT WINAPI GetScaleFactorForMonitor(HMONITOR monitor, int *scale);

static void awareness(const char *what, HANDLE process)
{
    int value = 9;
    HRESULT h = GetProcessDpiAwareness(process, &value);
    printf("%s: %08lx %d\n", what, h, value);
}

static void dpi(const char *what, HMONITOR monitor, int kind)
{
    UINT x = 1, y = 2;
    HRESULT h = GetDpiForMonitor(monitor, kind, &x, &y);
    printf("%s: %08lx, written: %d, the same both ways: %d\n", what, h, x != 1, x == y);
}

int main(void)
{
    HMONITOR monitor = MonitorFromWindow(NULL, MONITOR_DEFAULTTOPRIMARY);
    int scale = 7;
    UINT x;
    HRESULT h;
    awareness("before", NULL);
    printf("set 3: %08lx\n", SetProcessDpiAwareness(3));
    printf("set -1: %08lx\n", SetProcessDpiAwareness(-1));
    printf("set 1: %08lx\n", SetProcessDpiAwareness(1));
    awareness("then", NULL);
    printf("set 2: %08lx\n", SetProcessDpiAwareness(2));
    printf("set 1: %08lx\n", SetProcessDpiAwareness(1));
    awareness("own handle", GetCurrentProcess());
    awareness("no process", (HANDLE)(ULONG_PTR)0x1234);

    dpi("effective", monitor, 0);
    dpi("angular", monitor, 1);
    dpi("a kind too low", monitor, -1);
    dpi("a kind too high", monitor, 3);
    dpi("no monitor", (HMONITOR)(ULONG_PTR)0x1234, 0);
    printf("no pointer: %08lx\n", GetDpiForMonitor(monitor, 0, NULL, &x));
    h = GetScaleFactorForMonitor(monitor, &scale);
    printf("scale: %08lx, 100 or more: %d\n", h, scale >= 100);
    h = GetScaleFactorForMonitor((HMONITOR)(ULONG_PTR)0x1234, &scale);
    printf("scale of none: %08lx %d\n", h, scale);
    return 0;
}
