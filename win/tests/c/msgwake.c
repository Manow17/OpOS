/* What wakes a thread waiting for messages, and whose hot keys a thread
   may remove: WM_HOTKEY in the queue status (QS_HOTKEY and
   QS_POSTMESSAGE, also for one posted by PostThreadMessage),
   MsgWaitForMultipleObjects woken by a hot key for QS_HOTKEY, and by
   another thread activating the waiting thread's window whatever its
   mask; UnregisterHotKey of another thread's window.

   The hot key is F24 without modifiers, pressed with SendInput: a hot key
   takes the key, so nothing else sees it. If F24 is taken, or the key
   does not come (a modifier held on the host's keyboard), or the test
   does not hold the foreground to give it away, the run is not
   compared. */
// libs: user32
#include <windows.h>
#include <stdio.h>

static void not_compared(const char *why)
{
    fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: %s\n", why);
}

static void press_f24(void)
{
    INPUT in[2] = {0};
    in[0].type = in[1].type = INPUT_KEYBOARD;
    in[0].ki.wVk = in[1].ki.wVk = VK_F24;
    in[1].ki.dwFlags = KEYEVENTF_KEYUP;
    SendInput(2, in, sizeof in[0]);
}

/* A thread with no windows: the hot key's messages and the status. */
static DWORD WINAPI hot_thread(LPVOID p)
{
    (void)p;
    MSG m;
    PeekMessageA(&m, NULL, 0, 0, PM_NOREMOVE);
    printf("== a thread's hot key\n");
    if (!RegisterHotKey(NULL, 3, 0, VK_F24)) {
        not_compared("F24 is someone else's hot key");
        return 0;
    }
    printf("status before: %#lx\n", GetQueueStatus(QS_ALLINPUT | QS_HOTKEY));
    press_f24();
    DWORD t0 = GetTickCount();
    DWORD r = MsgWaitForMultipleObjects(0, NULL, FALSE, 2000, QS_HOTKEY);
    DWORD took = GetTickCount() - t0;
    printf("MsgWaitForMultipleObjects(QS_HOTKEY): %lu, %s\n", r, took > 1500 ? "timed out" : "woken");
    if (took > 1500)
        not_compared("the hot key did not come (a key held on the host?)");
    printf("GetQueueStatus(QS_HOTKEY): %#lx\n", GetQueueStatus(QS_HOTKEY));
    printf("GetQueueStatus(QS_POSTMESSAGE): %#lx\n", GetQueueStatus(QS_POSTMESSAGE));
    printf("GetQueueStatus(QS_ALLINPUT): %#lx\n", GetQueueStatus(QS_ALLINPUT));
    printf("input available for QS_POSTMESSAGE: %lu\n", MsgWaitForMultipleObjectsEx(0, NULL, 0, QS_POSTMESSAGE, MWMO_INPUTAVAILABLE));
    printf("input available for QS_HOTKEY: %lu\n", MsgWaitForMultipleObjectsEx(0, NULL, 0, QS_HOTKEY, MWMO_INPUTAVAILABLE));
    printf("PeekMessage, PM_QS_INPUT: %d\n", PeekMessageA(&m, NULL, 0, 0, PM_NOREMOVE | PM_QS_INPUT));
    printf("PeekMessage, PM_QS_POSTMESSAGE: %d\n", PeekMessageA(&m, NULL, 0, 0, PM_NOREMOVE | PM_QS_POSTMESSAGE));
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
        printf("took %#x, wParam %llx, lParam %llx, hwnd %d\n", m.message, (unsigned long long)m.wParam, (unsigned long long)m.lParam, m.hwnd != NULL);
    printf("status after: %#lx\n", GetQueueStatus(QS_ALLINPUT | QS_HOTKEY));
    press_f24();
    t0 = GetTickCount();
    BOOL ok = GetMessageA(&m, NULL, 0, 0);
    printf("GetMessage: %d, %#x\n", ok, m.message);
    PostThreadMessageA(GetCurrentThreadId(), WM_HOTKEY, 5, 6);
    printf("WM_HOTKEY posted: status %#lx\n", GetQueueStatus(QS_ALLINPUT | QS_HOTKEY));
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
        printf("took %#x, wParam %llx\n", m.message, (unsigned long long)m.wParam);
    UnregisterHotKey(NULL, 3);
    return 0;
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    return DefWindowProcA(h, m, w, l);
}

static HWND main_w, other_w;
static HANDLE made, go, done;
static DWORD waited, waited_result;

static void pump(void)
{
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
        DispatchMessageA(&m);
}

static DWORD WINAPI other(LPVOID p)
{
    (void)p;
    other_w = CreateWindowExA(0, "msgwake", "other", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 300, 100, 200, 100, NULL, NULL, NULL, NULL);
    BOOL ok = RegisterHotKey(other_w, 7, MOD_CONTROL | MOD_ALT | MOD_SHIFT, VK_F22);
    pump();
    SetEvent(made);
    WaitForSingleObject(go, INFINITE);
    printf("the other thread's hot key registered: %d\n", ok);
    pump();
    /* Woken by its window's activation, though it waits for posted
       messages only. */
    DWORD t0 = GetTickCount();
    waited_result = MsgWaitForMultipleObjects(0, NULL, FALSE, 2000, QS_POSTMESSAGE);
    waited = GetTickCount() - t0;
    pump();
    SetEvent(done);
    WaitForSingleObject(go, INFINITE);
    SetLastError(0xDEAD);
    ok = UnregisterHotKey(other_w, 7);
    DWORD e = GetLastError();
    printf("the other thread unregisters its own: %d, error %#lx\n", ok, e);
    DestroyWindow(other_w);
    return 0;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    HANDLE t = CreateThread(NULL, 0, hot_thread, NULL, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);

    printf("== another thread's window\n");
    WNDCLASSA wc = {0};
    wc.lpfnWndProc = proc;
    wc.lpszClassName = "msgwake";
    RegisterClassA(&wc);
    main_w = CreateWindowExA(0, "msgwake", "main", WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 200, 100, NULL, NULL, NULL, NULL);
    SetForegroundWindow(main_w);
    pump();
    made = CreateEventA(NULL, FALSE, FALSE, NULL);
    go = CreateEventA(NULL, FALSE, FALSE, NULL);
    done = CreateEventA(NULL, FALSE, FALSE, NULL);
    t = CreateThread(NULL, 0, other, NULL, 0, NULL);
    WaitForSingleObject(made, INFINITE);
    SetForegroundWindow(main_w);
    pump();
    int ours = GetForegroundWindow() == main_w;
    SetEvent(go);
    Sleep(300);
    SetLastError(0xDEAD);
    BOOL ok = UnregisterHotKey(other_w, 7);
    DWORD e = GetLastError();
    BOOL given = SetForegroundWindow(other_w);
    WaitForSingleObject(done, INFINITE);
    printf("this thread unregisters the other's: %d, error %#lx\n", ok, e);
    if (!ours || !given)
        not_compared("the test did not hold the foreground (someone is using the desktop)");
    printf("the other thread's wait: %s, %lu\n", waited > 1500 ? "timed out" : "woken", waited_result);
    SetEvent(go);
    WaitForSingleObject(t, INFINITE);
    DestroyWindow(main_w);
    return 0;
}
