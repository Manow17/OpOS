/* Messages sent between threads: when the receiver handles them (in
   GetMessage and PeekMessage with any filter, not in WaitForSingleObject),
   InSendMessage(Ex), ReplyMessage, a send back to the sender while it
   waits, SendMessageTimeout (success, timeout), SendNotifyMessage and
   SendMessageCallback and their order against posted messages,
   MsgWaitForMultipleObjects with QS_SENDMESSAGE, and sends to windows that
   do not exist. The threads take turns, so the output has one order. */
// libs: user32
#include "helpers/wndlog.h"

static HWND w1, w2;
static HANDLE blocked, release, done, main_back;
static DWORD t2_id;

static const char *ismex(DWORD v)
{
    static char buf[64];
    if (v == 0)
        return "0";
    buf[0] = 0;
    if (v & ISMEX_SEND)
        strcat(buf, "SEND|");
    if (v & ISMEX_NOTIFY)
        strcat(buf, "NOTIFY|");
    if (v & ISMEX_CALLBACK)
        strcat(buf, "CALLBACK|");
    if (v & ISMEX_REPLIED)
        strcat(buf, "REPLIED|");
    buf[strlen(buf) - 1] = 0;
    return buf;
}

static LRESULT CALLBACK proc1(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m >= WM_USER) {
        QPRINTF("  main got %u, InSendMessageEx %s\n", m - WM_USER, ismex(InSendMessageEx(NULL)));
        return 303;
    }
    return DefWindowProcA(h, m, wp, lp);
}

static LRESULT CALLBACK proc2(HWND h, UINT m, WPARAM wp, LPARAM lp)
{
    if (m < WM_USER)
        return DefWindowProcA(h, m, wp, lp);
    UINT n = m - WM_USER;
    QPRINTF("  t2 got %u, InSendMessage %d InSendMessageEx %s\n", n, InSendMessage(), ismex(InSendMessageEx(NULL)));
    switch (n) {
    case 1:
        return 101;
    case 2: {
        BOOL r1 = ReplyMessage(202);
        BOOL r2 = ReplyMessage(0);
        QPRINTF("  t2 ReplyMessage %d then %d, InSendMessageEx %s\n", r1, r2, ismex(InSendMessageEx(NULL)));
        SetEvent(done);
        WaitForSingleObject(main_back, INFINITE);
        QPRINTF("  t2 still in the handler after the sender went on\n");
        SetEvent(done);
        return 999;
    }
    case 3: {
        LRESULT r = SendMessageA(w1, WM_USER + 30, 0, 0);
        QPRINTF("  t2 sent back to main: %lld\n", (long long)r);
        return 333;
    }
    case 5:
        return 505;
    case 60:
        SetEvent(done);
        return 0;
    }
    return n;
}

static DWORD WINAPI thread2(void *a)
{
    (void)a;
    w2 = CreateWindowExA(0, "Recv", "w2", WS_POPUP, 0, 0, 1, 1, NULL, NULL, NULL, NULL);
    MSG m;
    PeekMessageA(&m, NULL, 0, 0, PM_NOREMOVE);
    SetEvent(done);
    while (GetMessageA(&m, NULL, 0, 0) > 0) {
        if (m.hwnd) {
            DispatchMessageA(&m);
            continue;
        }
        switch (m.message) {
        case WM_APP + 1: {
            /* Blocked in WaitForSingleObject: sent messages wait. */
            SetEvent(blocked);
            WaitForSingleObject(release, INFINITE);
            QPRINTF("  t2 back from the wait; peeking:");
            MSG x;
            while (PeekMessageA(&x, NULL, 0, 0, PM_REMOVE))
                QPRINTF(" %u", x.message - WM_USER);
            QPRINTF("\n");
            SetEvent(done);
            break;
        }
        case WM_APP + 2: {
            SetEvent(blocked);
            DWORD w = MsgWaitForMultipleObjects(0, NULL, FALSE, 5000, QS_SENDMESSAGE);
            QPRINTF("  t2 MsgWait(QS_SENDMESSAGE) = %lu\n", (unsigned long)w);
            MSG x;
            BOOL r = PeekMessageA(&x, w2, WM_USER + 999, WM_USER + 999, PM_NOREMOVE);
            QPRINTF("  t2 PeekMessage (filter matching nothing) = %d\n", r);
            /* The sender wakes when the reply is given, before this line
               is printed: it waits for it. */
            SetEvent(done);
            break;
        }
        case WM_APP + 3:
            SetEvent(blocked);
            WaitForSingleObject(release, INFINITE);
            break;
        }
    }
    DestroyWindow(w2);
    return 0;
}

static int called;
static VOID CALLBACK on_reply(HWND h, UINT m, ULONG_PTR data, LRESULT r)
{
    QPRINTF("  callback: window %s, message %u, data %llu, result %lld, InSendMessageEx %s\n", h == w2 ? "w2" : "?", m - WM_USER,
            (unsigned long long)data, (long long)r, ismex(InSendMessageEx(NULL)));
    called++;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WNDCLASSA c = {0};
    c.lpfnWndProc = proc1;
    c.lpszClassName = "Main";
    RegisterClassA(&c);
    c.lpfnWndProc = proc2;
    c.lpszClassName = "Recv";
    RegisterClassA(&c);
    w1 = CreateWindowExA(0, "Main", "w1", WS_POPUP, 0, 0, 1, 1, NULL, NULL, NULL, NULL);
    blocked = CreateEventA(NULL, FALSE, FALSE, NULL);
    release = CreateEventA(NULL, FALSE, FALSE, NULL);
    done = CreateEventA(NULL, FALSE, FALSE, NULL);
    main_back = CreateEventA(NULL, FALSE, FALSE, NULL);
    HANDLE th = CreateThread(NULL, 0, thread2, NULL, 0, &t2_id);
    WaitForSingleObject(done, INFINITE);

    printf("-- in-thread send\n");
    printf("  SendMessage = %lld\n", (long long)SendMessageA(w1, WM_USER + 10, 0, 0));
    printf("-- a send to another thread\n");
    LRESULT r = SendMessageA(w2, WM_USER + 1, 0, 0);
    printf("  SendMessage = %lld\n", (long long)r);
    printf("-- ReplyMessage\n");
    r = SendMessageA(w2, WM_USER + 2, 0, 0);
    WaitForSingleObject(done, INFINITE);
    printf("  SendMessage = %lld (the sender goes on)\n", (long long)r);
    SetEvent(main_back);
    WaitForSingleObject(done, INFINITE);
    printf("-- a send back while waiting\n");
    r = SendMessageA(w2, WM_USER + 3, 0, 0);
    printf("  SendMessage = %lld\n", (long long)r);

    printf("-- SendMessageTimeout\n");
    DWORD_PTR res = 12345;
    SetLastError(0);
    r = SendMessageTimeoutA(w2, WM_USER + 1, 0, 0, SMTO_NORMAL, 5000, &res);
    DWORD e = GetLastError();
    printf("  success: %d result %llu (error %lu)\n", r != 0, (unsigned long long)res, e);
    PostThreadMessageA(t2_id, WM_APP + 1, 0, 0);
    WaitForSingleObject(blocked, INFINITE);
    res = 12345;
    SetLastError(0);
    r = SendMessageTimeoutA(w2, WM_USER + 7, 0, 0, SMTO_NORMAL, 200, &res);
    e = GetLastError();
    printf("  while t2 waits: %lld result %llu (error %lu)\n", (long long)r, (unsigned long long)res, e);
    SetEvent(release);
    WaitForSingleObject(done, INFINITE);

    printf("-- MsgWaitForMultipleObjects and PeekMessage with a filter\n");
    PostThreadMessageA(t2_id, WM_APP + 2, 0, 0);
    WaitForSingleObject(blocked, INFINITE);
    Sleep(50);
    r = SendMessageA(w2, WM_USER + 1, 0, 0);
    WaitForSingleObject(done, INFINITE);
    printf("  SendMessage = %lld\n", (long long)r);

    printf("-- notify and callback before posted\n");
    PostThreadMessageA(t2_id, WM_APP + 3, 0, 0);
    WaitForSingleObject(blocked, INFINITE);
    PostMessageA(w2, WM_USER + 60, 0, 0);
    printf("  SendNotifyMessage = %d\n", SendNotifyMessageA(w2, WM_USER + 4, 0, 0));
    printf("  SendMessageCallback = %d\n", SendMessageCallbackA(w2, WM_USER + 5, 0, 0, on_reply, 77));
    SetEvent(release);
    WaitForSingleObject(done, INFINITE);
    printf("  callback before a PeekMessage: %d\n", called);
    MSG m;
    for (int i = 0; i < 200 && !called; i++) {
        PeekMessageA(&m, NULL, 0, 0, PM_NOREMOVE);
        if (!called)
            Sleep(10);
    }
    printf("  callbacks: %d\n", called);
    printf("-- a callback for the sender's own window\n");
    printf("  SendMessageCallback = %d\n", SendMessageCallbackA(w1, WM_USER + 11, 0, 0, on_reply, 78));
    printf("  callbacks: %d\n", called);

    printf("-- windows that do not exist\n");
    CHECK("SendMessage bad window", SendMessageA((HWND)(ULONG_PTR)0x1234567, WM_USER, 0, 0));
    CHECK("SendMessageTimeout bad window", SendMessageTimeoutA((HWND)(ULONG_PTR)0x1234567, WM_USER, 0, 0, 0, 100, &res));
    CHECK("SendNotifyMessage bad window", SendNotifyMessageA((HWND)(ULONG_PTR)0x1234567, WM_USER, 0, 0));

    PostThreadMessageA(t2_id, WM_QUIT, 0, 0);
    WaitForSingleObject(th, INFINITE);
    CHECK("SendMessage to a destroyed window", SendMessageA(w2, WM_USER, 0, 0));
    DestroyWindow(w1);
    printf("done\n");
    return 0;
}
