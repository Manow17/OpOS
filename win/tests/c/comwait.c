/* CoWaitForMultipleHandles and CoWaitForMultipleObjects: outside COM, in
   the MTA, and in an STA whose windows get messages meanwhile. */
// libs: ole32 uuid user32
#include "helpers/comtest.h"

#define MANY 65

static HANDLE events[MANY];
static HWND window;
static DWORD main_thread;

static void waits(const char *what, DWORD flags, DWORD ms, ULONG count, HANDLE *handles)
{
    DWORD index = 77;
    HRESULT hr = CoWaitForMultipleHandles(flags, ms, count, handles, &index);
    printf("%s: %08lX, index %ld\n", what, (unsigned long)hr, (long)index);
}

static void waits_for_objects(const char *what, DWORD flags, ULONG count, HANDLE *handles)
{
    DWORD index = 77;
    HRESULT hr = CoWaitForMultipleObjects(flags, 0, count, handles, &index);
    printf("objects, %s: %08lX, index %ld\n", what, (unsigned long)hr, (long)index);
}

static VOID CALLBACK apc(ULONG_PTR arg)
{
    printf("  the APC runs: %lu\n", (unsigned long)arg);
}

static DWORD WINAPI set_later(void *event)
{
    Sleep(40);
    SetEvent((HANDLE)event);
    return 0;
}

static HANDLE later(HANDLE event)
{
    return CreateThread(NULL, 0, set_later, event, 0, NULL);
}

static void join(HANDLE t)
{
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
}

static void everywhere(void)
{
    HANDLE two[2], t, bad = (HANDLE)0x123454;
    int i;
    for (i = 0; i < MANY; i++)
        ResetEvent(events[i]);
    TRY(CoWaitForMultipleHandles(0, 0, 1, events, NULL));
    waits("no handles", 0, 0, 1, NULL);
    waits("count 0", 0, 0, 0, events);
    waits("a wrong flag", 0x20, 0, 1, events);
    waits("window messages without calls", COWAIT_DISPATCH_WINDOW_MESSAGES, 0, 1, events);
    waits("not signalled", 0, 0, 1, events);
    waits("20 ms", 0, 20, 1, events);
    waits("20 ms, 63 handles", 0, 20, 63, events);
    waits("65 handles", 0, 20, 65, events);
    SetLastError(5);
    waits("a bad handle", 0, 20, 1, &bad);
    t = later(events[2]);
    waits("the third, later", 0, INFINITE, 4, events);
    join(t);
    SetEvent(events[1]);
    waits("the second and the third", 0, INFINITE, 4, events);
    waits("all of four", COWAIT_WAITALL, 0, 4, events);
    waits("both", COWAIT_WAITALL, INFINITE, 2, events + 1);
    two[0] = two[1] = events[1];
    waits("one twice", 0, 20, 2, two);
    SetEvent(events[63]);
    waits("64 handles", 0, 20, 64, events + 0);
    SetLastError(0);
    QueueUserAPC(apc, GetCurrentThread(), 1);
    waits("not alertable", 0, 20, 1, events);
    waits("alertable", COWAIT_ALERTABLE, 20, 1, events);
    waits("alertable again", COWAIT_ALERTABLE, 20, 1, events);
    waits_for_objects("not signalled", 0, 1, events);
    waits_for_objects("the second", CWMO_DISPATCH_CALLS, 4, events);
    waits_for_objects("window messages without calls", CWMO_DISPATCH_WINDOW_MESSAGES, 1, events);
    waits_for_objects("a wrong flag", 4, 1, events);
    waits_for_objects("56", 0, 56, events + 3);
    waits_for_objects("57", 0, 57, events + 3);
    waits_for_objects("none", 0, 0, events);
    waits_for_objects("no handles", 0, 1, NULL);
}

static DWORD WINAPI in_mta(void *arg)
{
    (void)arg;
    CoInitializeEx(NULL, COINIT_MULTITHREADED);
    printf("== in the MTA\n");
    everywhere();
    CoUninitialize();
    return 0;
}

static LRESULT CALLBACK procedure(HWND w, UINT m, WPARAM a, LPARAM b)
{
    if (m >= WM_USER && m < WM_USER + 100) {
        printf("  the window gets %u%s\n", m - WM_USER, InSendMessage() ? ", sent" : "");
        return 42;
    }
    if (m == WM_TIMER) {
        printf("  the timer\n");
        KillTimer(w, 1);
        return 0;
    }
    return DefWindowProcA(w, m, a, b);
}

static DWORD WINAPI send_and_set(void *event)
{
    LRESULT r = SendMessageA(window, WM_USER + 1, 0, 0);
    printf("  the sender hears %ld\n", (long)r);
    PostMessageA(window, WM_USER + 2, 0, 0);
    r = SendMessageA(window, WM_USER + 3, 0, 0);
    printf("  the sender hears %ld\n", (long)r);
    SetEvent((HANDLE)event);
    return 0;
}

static DWORD WINAPI quit_and_set(void *event)
{
    PostMessageA(window, WM_USER + 4, 0, 0);
    PostThreadMessageA(main_thread, WM_QUIT, 7, 0);
    PostMessageA(window, WM_USER + 5, 0, 0);
    Sleep(60);
    SetEvent((HANDLE)event);
    return 0;
}

static void drain(void)
{
    MSG m;
    while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE)) {
        if (m.message == WM_QUIT)
            printf("left: WM_QUIT %d\n", (int)m.wParam);
        else
            DispatchMessageA(&m);
    }
    printf("nothing left\n");
}

static void with_window(void)
{
    const DWORD all = COWAIT_DISPATCH_CALLS | COWAIT_DISPATCH_WINDOW_MESSAGES;
    WNDCLASSA c;
    HANDLE done = CreateEventA(NULL, FALSE, FALSE, NULL), t;
    ZeroMemory(&c, sizeof c);
    c.lpfnWndProc = procedure;
    c.hInstance = GetModuleHandleA(NULL);
    c.lpszClassName = "comwait";
    RegisterClassA(&c);
    window = CreateWindowExA(0, "comwait", "", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, c.hInstance, NULL);
    main_thread = GetCurrentThreadId();
    printf("== an STA with a window\n");
    t = CreateThread(NULL, 0, send_and_set, done, 0, NULL);
    waits("messages sent", 0, INFINITE, 1, &done);
    join(t);
    drain();
    t = CreateThread(NULL, 0, quit_and_set, done, 0, NULL);
    waits("messages posted, dispatched", all, INFINITE, 1, &done);
    join(t);
    drain();
    t = CreateThread(NULL, 0, quit_and_set, done, 0, NULL);
    waits("messages posted, not dispatched", COWAIT_DISPATCH_CALLS, INFINITE, 1, &done);
    join(t);
    drain();
    PostMessageA(window, WM_USER + 6, 0, 0);
    waits("no time", all, 0, 1, &done);
    SetEvent(done);
    waits("signalled already", all, 50, 1, &done);
    drain();
    SetTimer(window, 1, 10, NULL);
    waits("a timer", all, 100, 1, &done);
    drain();
    DestroyWindow(window);
}

int main(void)
{
    int i;
    setvbuf(stdout, NULL, _IONBF, 0);
    for (i = 0; i < MANY; i++)
        events[i] = CreateEventA(NULL, TRUE, FALSE, NULL);
    printf("== outside COM\n");
    everywhere();
    on_thread(in_mta, NULL);
    CoInitialize(NULL);
    printf("== in an STA\n");
    everywhere();
    with_window();
    CoUninitialize();
    return 0;
}
