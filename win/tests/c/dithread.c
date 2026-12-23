/* DirectInput's keyboard and mouse and the program's threads. Both take
   their input from a thread of DirectInput's own, which there is only while
   one of them is acquired: here it comes and goes as fast as it can while
   other threads keep the processors busy, and every Acquire must succeed.
   Then one device is acquired by a window's procedure, for a message that
   another thread sends while this one acquires the other device.

   Nothing is read and no window is shown: the test may run while the PC is
   in use. */
// libs: dinput8 user32
#include "helpers/dinp.h"

static volatile LONG over;

static DWORD WINAPI busy(void *p)
{
    (void)p;
    while (!over)
        ;
    return 0;
}

/* Ends a program that hangs. */
static DWORD WINAPI watchdog(void *p)
{
    (void)p;
    Sleep(40000);
    puts("it hangs");
    fflush(stdout);
    ExitProcess(1);
}

static IDirectInputDevice8A *ready(IDirectInput8A *di, const GUID *g, const DIDATAFORMAT *f)
{
    IDirectInputDevice8A *d = dp_dev(di, g);
    IDirectInputDevice8_SetDataFormat(d, f);
    IDirectInputDevice8_SetCooperativeLevel(d, NULL, DISCL_NONEXCLUSIVE | DISCL_BACKGROUND);
    return d;
}

/* Acquires and gives up a device for `ms`, once at least: the first Acquire
   that does not succeed, or DI_OK. */
static HRESULT come_and_go(IDirectInputDevice8A *d, DWORD ms)
{
    DWORD start = GetTickCount();
    HRESULT hr;
    do {
        hr = IDirectInputDevice8_Acquire(d);
        IDirectInputDevice8_Unacquire(d);
    } while (hr == DI_OK && GetTickCount() - start < ms);
    return hr;
}

static IDirectInputDevice8A *mouse;
static int nested;

static LRESULT CALLBACK procedure(HWND h, UINT m, WPARAM w, LPARAM l)
{
    if (m != WM_APP)
        return DefWindowProcA(h, m, w, l);
    if (IDirectInputDevice8_Acquire(mouse) == DI_OK && IDirectInputDevice8_Unacquire(mouse) == DI_OK)
        nested++;
    return 0;
}

static DWORD WINAPI sender(void *window)
{
    while (!over)
        SendMessageA(window, WM_APP, 0, 0);
    return 0;
}

int main(void)
{
    HANDLE threads[6];
    IDirectInput8A *di = dp_a();
    IDirectInputDevice8A *k = ready(di, &GUID_SysKeyboard, &c_dfDIKeyboard);
    CloseHandle(CreateThread(NULL, 0, watchdog, NULL, 0, NULL));

    puts("-- one device, the processors busy");
    for (int i = 0; i < 6; i++)
        threads[i] = CreateThread(NULL, 0, busy, NULL, 0, NULL);
    HR("Acquire each time", come_and_go(k, 3000));
    over = 1;
    WaitForMultipleObjects(6, threads, TRUE, INFINITE);

    puts("-- one device while a message asks for the other");
    HWND w = dp_window("dithread");
    SetWindowLongPtrA(w, GWLP_WNDPROC, (LONG_PTR)procedure);
    mouse = ready(di, &GUID_SysMouse, &c_dfDIMouse);
    over = 0;
    threads[0] = CreateThread(NULL, 0, sender, w, 0, NULL);
    DWORD start = GetTickCount();
    HRESULT hr = DI_OK;
    while (hr == DI_OK && GetTickCount() - start < 1000) {
        hr = come_and_go(k, 0);
        dp_pump();
    }
    over = 1;
    while (MsgWaitForMultipleObjects(1, threads, FALSE, INFINITE, QS_ALLINPUT) != WAIT_OBJECT_0)
        dp_pump();
    HR("Acquire each time", hr);
    printf("and in the procedure: %d\n", nested != 0);
    IDirectInputDevice8_Release(mouse);
    DestroyWindow(w);

    IDirectInputDevice8_Release(k);
    IDirectInput8_Release(di);
    return 0;
}
