/* A thread's message queue: posted messages and their order, the filters
   of PeekMessage and GetMessage (window, its children, thread messages,
   ranges), GetQueueStatus's current and new bits, WM_QUIT and when it is
   returned, posting errors, messages of destroyed windows, timers (ids,
   order, KillTimer, TIMERPROC through DispatchMessage), and
   MsgWaitForMultipleObjects(Ex) and WaitMessage with the queue's "new"
   state. */
// libs: user32
#include "helpers/wndlog.h"

static void drain(const char *what, HWND h, UINT lo, UINT hi)
{
    MSG m;
    printf("  %s:", what);
    while (PeekMessageA(&m, h, lo, hi, PM_REMOVE)) {
        if (m.message == WM_TIMER)
            printf(" %s:WM_TIMER(%llu)", wl(m.hwnd), (unsigned long long)m.wParam);
        else if (m.message >= WM_USER)
            printf(" %s:%u", wl(m.hwnd), m.message - WM_USER);
        else
            printf(" %s:%s(%lld)", wl(m.hwnd), wl_msg(m.message) ? wl_msg(m.message) : "?", (long long)m.wParam);
    }
    printf("\n");
}

static void status(const char *what, UINT flags)
{
    DWORD s = GetQueueStatus(flags);
    printf("  %s: current %04lx new %04lx\n", what, (unsigned long)HIWORD(s), (unsigned long)LOWORD(s));
}

static int fired[4];
static VOID CALLBACK timer_proc(HWND h, UINT m, UINT_PTR id, DWORD t)
{
    (void)t;
    QPRINTF("  timer_proc %s %s id-is-generated %d\n", wl(h), wl_msg(m), id != 0);
    fired[0]++;
}

static DWORD WINAPI poster(void *a)
{
    Sleep(100);
    PostThreadMessageA((DWORD)(ULONG_PTR)a, WM_USER + 50, 0, 0);
    return 0;
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    wl_register();
    wl_on = 0;
    HWND a = wl_make("a", 0, WS_POPUP, 0, 0, 10, 10, NULL, 0);
    HWND ac = wl_make("ac", 0, WS_CHILD, 0, 0, 5, 5, a, 1);
    HWND b = wl_make("b", 0, WS_POPUP, 0, 0, 10, 10, NULL, 0);
    DWORD me = GetCurrentThreadId();
    MSG m;

    printf("-- posting and order\n");
    status("empty", QS_ALLINPUT);
    PostMessageA(a, WM_USER + 1, 0, 0);
    PostMessageA(b, WM_USER + 2, 0, 0);
    PostThreadMessageA(me, WM_USER + 3, 0, 0);
    PostMessageA(ac, WM_USER + 4, 0, 0);
    PostMessageA(NULL, WM_USER + 5, 0, 0);
    PostMessageA(a, WM_USER + 6, 0, 0);
    status("posted", QS_ALLINPUT);
    status("again", QS_ALLINPUT);
    PostMessageA(a, WM_USER + 7, 0, 0);
    status("one more, asking for QS_TIMER only", QS_TIMER);
    status("then QS_POSTMESSAGE", QS_POSTMESSAGE);
    printf("  peek nothing in range: %d\n", PeekMessageA(&m, NULL, WM_USER + 100, WM_USER + 200, PM_REMOVE));
    BOOL r = PeekMessageA(&m, NULL, 0, 0, PM_NOREMOVE);
    printf("  peek no remove: %d %u\n", r, m.message - WM_USER);
    drain("window a (and its child)", a, 0, 0);
    drain("thread messages", (HWND)-1, 0, 0);
    drain("range 2..2", NULL, WM_USER + 2, WM_USER + 2);
    drain("the rest", NULL, 0, 0);
    status("drained", QS_ALLINPUT);

    printf("-- WM_QUIT\n");
    PostMessageA(a, WM_USER + 10, 0, 0);
    PostQuitMessage(42);
    PostQuitMessage(43);
    status("after PostQuitMessage", QS_ALLINPUT);
    printf("  peek for b: %d\n", PeekMessageA(&m, b, 0, 0, PM_NOREMOVE));
    printf("  peek WM_QUIT..WM_QUIT: %d\n", PeekMessageA(&m, NULL, WM_QUIT, WM_QUIT, PM_NOREMOVE));
    r = PeekMessageA(&m, NULL, 0, 0, PM_REMOVE);
    printf("  peek: %d %u\n", r, m.message - WM_USER);
    m.message = 0;
    r = PeekMessageA(&m, b, 0, 0, PM_NOREMOVE);
    printf("  peek for b: %d %s %lld\n", r, wl_msg(m.message), (long long)m.wParam);
    m.message = 0;
    r = PeekMessageA(&m, NULL, WM_USER, WM_USER + 5, PM_NOREMOVE);
    printf("  peek range: %d %s\n", r, wl_msg(m.message));
    m.message = 0;
    r = PeekMessageA(&m, (HWND)-1, 0, 0, PM_NOREMOVE);
    printf("  thread only: %d %s\n", r, wl_msg(m.message));
    r = GetMessageA(&m, NULL, 0, 0);
    printf("  GetMessage: %d %s %lld\n", r, wl_msg(m.message), (long long)m.wParam);
    printf("  again: %d\n", PeekMessageA(&m, NULL, 0, 0, PM_REMOVE));
    PostMessageA(a, WM_QUIT, 5, 0);
    PostMessageA(a, WM_USER + 11, 0, 0);
    r = GetMessageA(&m, NULL, 0, 0);
    printf("  posted WM_QUIT: GetMessage %d %s %lld\n", r, wl_msg(m.message), (long long)m.wParam);
    drain("then", NULL, 0, 0);

    printf("-- errors\n");
    CHECK("PostMessage WM_SETTEXT", PostMessageA(a, WM_SETTEXT, 0, (LPARAM) "x"));
    CHECK("PostMessage WM_GETTEXT", PostMessageA(a, WM_GETTEXT, 0, 0));
    CHECK("PostMessage WM_COPYDATA", PostMessageA(a, WM_COPYDATA, 0, 0));
    CHECK("PostMessage WM_CREATE", PostMessageA(a, WM_CREATE, 0, 0));
    CHECK("PostMessage bad window", PostMessageA((HWND)(ULONG_PTR)0x1234567, WM_USER, 0, 0));
    CHECK("PostThreadMessage bad thread", PostThreadMessageA(0x7FFFFFF0, WM_USER, 0, 0));
    CHECK("PostThreadMessage WM_SETTEXT", PostThreadMessageA(me, WM_SETTEXT, 0, 0));
    CHECK("PostMessage WM_TIMER", PostMessageA(a, WM_TIMER, 9, 0));
    drain("posted WM_TIMER", NULL, 0, 0);

    printf("-- a destroyed window's messages\n");
    HWND d = wl_make("d", 0, WS_POPUP, 0, 0, 1, 1, NULL, 0);
    PostMessageA(d, WM_USER + 20, 0, 0);
    PostMessageA(a, WM_USER + 21, 0, 0);
    PostMessageA(d, WM_USER + 22, 0, 0);
    DestroyWindow(d);
    drain("left", NULL, 0, 0);

    printf("-- timers\n");
    CHECK("SetTimer(a, 7)", SetTimer(a, 7, 10, NULL));
    CHECK("SetTimer(a, 8)", SetTimer(a, 8, 10, NULL));
    CHECK("SetTimer(b, 7)", SetTimer(b, 7, 0, NULL));
    CHECK("SetTimer(bad window)", SetTimer((HWND)(ULONG_PTR)0x1234567, 7, 10, NULL));
    UINT_PTR tt = SetTimer(NULL, 0, 10, timer_proc);
    printf("  thread timer id given: %d\n", tt != 0);
    UINT_PTR tt2 = SetTimer(NULL, 99, 10, timer_proc);
    printf("  thread timer, id 99 asked: %s\n", tt2 == 99 ? "99" : tt2 ? "another" : "0");
    KillTimer(NULL, tt2);
    Sleep(100);
    status("due", QS_TIMER | QS_POSTMESSAGE);
    PostMessageA(a, WM_USER + 30, 0, 0);
    /* The messages are taken first and printed after: a 10 ms timer that
       comes round again while a busy host is slow (printing included) is
       left out, as is its second dispatch. */
    {
        MSG got[5];
        int n = 0, taken = 0;
        while (n < 5 && taken < 20 && PeekMessageA(&got[n], NULL, 0, 0, PM_REMOVE)) {
            taken++;
            int again = 0;
            for (int j = 0; j < n; j++)
                again |= got[j].message == WM_TIMER && got[n].message == WM_TIMER && got[j].hwnd == got[n].hwnd && got[j].wParam == got[n].wParam;
            if (again)
                continue;
            if (got[n].message == WM_TIMER && got[n].hwnd == NULL)
                DispatchMessageA(&got[n]);
            n++;
        }
        /* The newest timer comes first: the thread's. A host too busy to
           expire it with the others gives it last (seen once in a full
           run, never on its own: 12 of 12 had it first). */
        if (n == 5 && got[1].message == WM_TIMER && got[1].hwnd != NULL && got[4].hwnd == NULL)
            fprintf(stderr, "OPOS-CTEST-NOT-COMPARED: the host expired the thread timer after the window timers\n");
        printf("  posted first, then timers:");
        for (int i = 0; i < n; i++) {
            m = got[i];
            if (m.message == WM_TIMER) {
                printf(" %s:WM_TIMER(%s)", wl(m.hwnd), m.hwnd ? (m.wParam == 7 ? "7" : "8") : "thread");
                if (m.hwnd == NULL)
                    printf(" lParam-is-proc %d", m.lParam == (LPARAM)timer_proc);
            } else
                printf(" %s:%u", wl(m.hwnd), m.message - WM_USER);
        }
    }
    printf("\n");
    CHECK("KillTimer(a, 8)", KillTimer(a, 8));
    CHECK("KillTimer(a, 8) again", KillTimer(a, 8));
    CHECK("KillTimer(bad window)", KillTimer((HWND)(ULONG_PTR)0x1234567, 8));
    KillTimer(a, 7);
    KillTimer(b, 7);
    KillTimer(NULL, tt);
    SetTimer(a, 1, 10, NULL);
    Sleep(40);
    KillTimer(a, 1);
    drain("after KillTimer", NULL, 0, 0);
    CHECK("SetTimer replaces", SetTimer(a, 2, 100000, NULL));
    CHECK("SetTimer again", SetTimer(a, 2, 10, NULL));
    Sleep(40);
    /* The first WM_TIMER only (another may come round while printing). */
    printf("  replaced timer:");
    if (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
        printf(" %s:%s(%lld)", wl(m.hwnd), wl_msg(m.message) ? wl_msg(m.message) : "?", (long long)m.wParam);
    printf("\n");
    KillTimer(a, 2);
    drain("after KillTimer", NULL, 0, 0);
    printf("  timer procs run: %d\n", fired[0]);

    printf("-- waits\n");
    HANDLE ev = CreateEventA(NULL, TRUE, FALSE, NULL);
    CHECK("MsgWait, empty", MsgWaitForMultipleObjects(1, &ev, FALSE, 0, QS_ALLINPUT));
    PostMessageA(a, WM_USER + 40, 0, 0);
    CHECK("MsgWait, posted", MsgWaitForMultipleObjects(1, &ev, FALSE, 0, QS_POSTMESSAGE));
    CHECK("MsgWait, again", MsgWaitForMultipleObjects(1, &ev, FALSE, 0, QS_POSTMESSAGE));
    CHECK("MsgWait, other mask", MsgWaitForMultipleObjects(1, &ev, FALSE, 0, QS_TIMER));
    PeekMessageA(&m, NULL, WM_USER + 100, WM_USER + 100, PM_NOREMOVE);
    CHECK("MsgWait, after a Peek", MsgWaitForMultipleObjects(1, &ev, FALSE, 0, QS_POSTMESSAGE));
    CHECK("MsgWaitEx, input available", MsgWaitForMultipleObjectsEx(1, &ev, 0, QS_POSTMESSAGE, MWMO_INPUTAVAILABLE));
    SetEvent(ev);
    CHECK("MsgWait, event set", MsgWaitForMultipleObjects(1, &ev, FALSE, 0, QS_POSTMESSAGE));
    CHECK("MsgWaitEx, event set, input available", MsgWaitForMultipleObjectsEx(1, &ev, 0, QS_POSTMESSAGE, MWMO_INPUTAVAILABLE));
    ResetEvent(ev);
    CHECK("MsgWait, no handles", MsgWaitForMultipleObjects(0, NULL, FALSE, 0, QS_ALLINPUT));
    CHECK("MsgWait, 64 handles", MsgWaitForMultipleObjects(64, &ev, FALSE, 0, QS_ALLINPUT));
    CHECK("MsgWaitEx, bad flags", MsgWaitForMultipleObjectsEx(1, &ev, 0, QS_ALLINPUT, 0x100));
    drain("left", NULL, 0, 0);
    PostMessageA(a, WM_USER + 41, 0, 0);
    status("posted, asking for QS_TIMER only", QS_TIMER);
    CHECK("MsgWait, after it", MsgWaitForMultipleObjects(1, &ev, FALSE, 0, QS_POSTMESSAGE));
    status("asking for QS_POSTMESSAGE", QS_POSTMESSAGE);
    CHECK("MsgWait, after it", MsgWaitForMultipleObjects(1, &ev, FALSE, 0, QS_POSTMESSAGE));
    CHECK("MsgWaitEx, input available", MsgWaitForMultipleObjectsEx(1, &ev, 0, QS_POSTMESSAGE, MWMO_INPUTAVAILABLE));
    drain("left", NULL, 0, 0);
    HANDLE th = CreateThread(NULL, 0, poster, (void *)(ULONG_PTR)me, 0, NULL);
    CHECK("MsgWait for a post from another thread", MsgWaitForMultipleObjects(1, &ev, FALSE, 5000, QS_POSTMESSAGE));
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);
    th = CreateThread(NULL, 0, poster, (void *)(ULONG_PTR)me, 0, NULL);
    CHECK("WaitMessage (message already there)", WaitMessage());
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);
    drain("posted by the other thread", NULL, 0, 0);
    th = CreateThread(NULL, 0, poster, (void *)(ULONG_PTR)me, 0, NULL);
    CHECK("WaitMessage", WaitMessage());
    WaitForSingleObject(th, INFINITE);
    CloseHandle(th);
    drain("posted by the other thread", NULL, 0, 0);
    printf("  InSendMessage %d InSendMessageEx %lu\n", InSendMessage(), (unsigned long)InSendMessageEx(NULL));
    CHECK("ReplyMessage outside a send", ReplyMessage(5));
    CHECK("GetMessage with a bad window", GetMessageA(&m, (HWND)(ULONG_PTR)0x1234567, 0, 0));

    printf("-- thread timers until there are no more\n");
    {
        static UINT_PTR ids[12000];
        int n = 0;
        DWORD e;
        for (; n < 12000; n++) {
            ids[n] = SetTimer(NULL, 0, 100000, timer_proc);
            if (!ids[n])
                break;
        }
        e = GetLastError();
        /* Windows stops at its quota of 10000 USER objects a process (9995
           timers measured, with a few windows). */
        printf("  made between 9900 and 10000: %d, then error %lu\n", n >= 9900 && n <= 10000, e);
        int killed = 0;
        for (int i = 0; i < n; i++)
            killed += KillTimer(NULL, ids[i]) != 0;
        printf("  all killed: %d\n", killed == n);
        CHECK("SetTimer after", SetTimer(NULL, 0, 100000, timer_proc) != 0);
    }
    DestroyWindow(a);
    DestroyWindow(b);
    printf("done\n");
    return 0;
}
