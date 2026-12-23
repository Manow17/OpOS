/* DirectInput's keyboard and mouse and the program's threads. Both take
   their input from a thread of DirectInput's own, which there is only while
   one of them is acquired: here it comes and goes as fast as it can while
   other threads keep the processors busy, and every Acquire must succeed.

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

/* Acquires and gives up the only device for `ms`: the first Acquire that
   does not succeed, or DI_OK. */
static HRESULT come_and_go(IDirectInputDevice8A *d, DWORD ms)
{
    DWORD start = GetTickCount();
    while (GetTickCount() - start < ms) {
        HRESULT hr = IDirectInputDevice8_Acquire(d);
        if (hr != DI_OK)
            return hr;
        IDirectInputDevice8_Unacquire(d);
    }
    return DI_OK;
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

    IDirectInputDevice8_Release(k);
    IDirectInput8_Release(di);
    return 0;
}
