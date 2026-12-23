/* WSAAsyncSelect: the messages a window gets, in order (FD_ACCEPT,
   FD_CONNECT, FD_WRITE, FD_READ, FD_CLOSE and their errors), what
   re-enables them, the message changed, cancelled, switched to
   WSAEventSelect, an accepted socket's inherited selection, and the
   errors of the call. The window is message-only, so nothing on the
   desktop changes its messages. Compared with Windows. */
// libs: ws2_32 user32
#include "helpers/sock.h"

#define WM_SOCK (WM_USER + 1)
#define WM_SOCK2 (WM_USER + 2)

static const char *names[] = {"FD_READ", "FD_WRITE", "FD_OOB", "FD_ACCEPT", "FD_CONNECT", "FD_CLOSE"};

/* Sockets by name, so no handle is printed. */
static SOCKET known[16];
static const char *known_names[16];
static int nknown;

static void name(SOCKET s, const char *n)
{
    known[nknown] = s;
    known_names[nknown++] = n;
}

static const char *name_of(SOCKET s)
{
    for (int k = nknown - 1; k >= 0; k--)
        if (known[k] == s)
            return known_names[k];
    return "?";
}

static int logged;

static LRESULT CALLBACK proc(HWND w, UINT m, WPARAM wp, LPARAM lp)
{
    if (m == WM_SOCK || m == WM_SOCK2) {
        int ev = WSAGETSELECTEVENT(lp), err = WSAGETSELECTERROR(lp);
        const char *n = "?";
        for (int b = 0; b < 6; b++)
            if (ev == (1 << b))
                n = names[b];
        printf("  %s: %s %s", m == WM_SOCK ? "WM_SOCK" : "WM_SOCK2", name_of((SOCKET)wp), n);
        if (err)
            printf(" error %d", err);
        if (HIWORD(lp) != err || (ev & (ev - 1)))
            printf(" (lParam 0x%lx)", (unsigned long)lp);
        printf("\n");
        logged++;
        return 0;
    }
    return DefWindowProcA(w, m, wp, lp);
}

/* Runs the message loop until `want` more messages came (or 5 s), then
   100 ms more for any that follow. */
static void pump(const char *what, int want)
{
    printf("%s:\n", what);
    int start = logged;
    DWORD t0 = GetTickCount();
    int extra = 0;
    for (;;) {
        MSG m;
        while (PeekMessageA(&m, NULL, 0, 0, PM_REMOVE))
            DispatchMessageA(&m);
        DWORD now = GetTickCount();
        if (logged - start >= want && !extra) {
            extra = 1;
            t0 = now;
        }
        if (now - t0 > (extra ? 100u : 5000u))
            break;
        MsgWaitForMultipleObjects(0, NULL, FALSE, 10, QS_ALLINPUT);
    }
    if (logged == start)
        printf("  (none)\n");
}

int main(void)
{
    start();
    WNDCLASSA wc;
    memset(&wc, 0, sizeof wc);
    wc.lpfnWndProc = proc;
    wc.lpszClassName = "sockasync";
    wc.hInstance = GetModuleHandleA(NULL);
    RegisterClassA(&wc);
    HWND w = CreateWindowA("sockasync", "", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, wc.hInstance, NULL);
    char buf[256];

    SOCKET l = listener(8);
    name(l, "listener");
    struct sockaddr_in a = loop_addr(port_of(l));
    SHOW("WSAAsyncSelect(FD_ACCEPT | FD_READ | FD_CLOSE)", WSAAsyncSelect(l, w, WM_SOCK, FD_ACCEPT | FD_READ | FD_CLOSE));
    pump("nothing yet", 0);
    SOCKET c = socket(AF_INET, SOCK_STREAM, 0);
    name(c, "client");
    SHOW("WSAAsyncSelect(FD_CONNECT | FD_WRITE | FD_READ | FD_CLOSE)", WSAAsyncSelect(c, w, WM_SOCK2, FD_CONNECT | FD_WRITE | FD_READ | FD_CLOSE));
    SHOW("connect", connect(c, (struct sockaddr *)&a, sizeof a));
    pump("the connection", 3);
    SOCKET c2 = socket(AF_INET, SOCK_STREAM, 0);
    name(c2, "second client");
    SHOW("connect (blocking)", connect(c2, (struct sockaddr *)&a, sizeof a));
    pump("a second connection", 1);
    SOCKET d = accept(l, NULL, NULL);
    name(d, "accepted");
    pump("after accept, one waits", 1);
    SOCKET d2 = accept(l, NULL, NULL);
    name(d2, "second accepted");
    pump("after the second accept", 0);

    SHOW("send 10 from the client", send(c, "0123456789", 10, 0));
    pump("data", 1);
    SHOW("send 10 more", send(c, "abcdefghij", 10, 0));
    pump("more data", 1);
    memset(buf, 0, sizeof buf);
    SHOW("recv 4", recv(d, buf, 4, 0));
    pump("after a recv that left some", 1);
    SHOW("recv the rest", recv(d, buf, sizeof buf, 0));
    pump("after the last recv", 0);

    SHOW("send 5 to the client", send(d, "hello", 5, 0));
    pump("data for the client", 1);
    SHOW("recv", recv(c, buf, sizeof buf, 0));
    pump("after recv", 0);

    SHOW("WSAAsyncSelect with another message", WSAAsyncSelect(c, w, WM_SOCK, FD_READ | FD_CLOSE));
    SHOW("send 3 to the client", send(d, "abc", 3, 0));
    pump("data", 1);
    SHOW("recv", recv(c, buf, sizeof buf, 0));
    pump("after recv", 0);

    SHOW("send 2 to the client", send(d, "zz", 2, 0));
    SHOW("shutdown(SD_SEND) of the accepted end", shutdown(d, SD_SEND));
    pump("data and the end", 2);
    SHOW("recv", recv(c, buf, sizeof buf, 0));
    pump("after recv", 0);
    SHOW("recv at the end", recv(c, buf, sizeof buf, 0));
    pump("after recv", 0);

    u_long zero = 0;
    struct linger lg = {1, 0};
    setsockopt(d2, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    SHOW("WSAAsyncSelect(FD_READ | FD_CLOSE) on the second client", WSAAsyncSelect(c2, w, WM_SOCK2, FD_READ | FD_CLOSE));
    SHOW("FIONBIO 0 while selected", ioctlsocket(c2, FIONBIO, &zero));
    pump("selected", 0);
    SHOW("abortive close of its peer", closesocket(d2));
    pump("the reset", 1);

    printf("-- cancelling and switching\n");
    SOCKET c3 = socket(AF_INET, SOCK_STREAM, 0);
    name(c3, "third client");
    SHOW("connect (blocking)", connect(c3, (struct sockaddr *)&a, sizeof a));
    pump("the connection", 1);
    SOCKET d3 = accept(l, NULL, NULL);
    name(d3, "third accepted");
    pump("accepted (inherits the listener's selection)", 0);
    SHOW("send to it", send(c3, "x", 1, 0));
    pump("data", 1);
    SHOW("WSAAsyncSelect(0)", WSAAsyncSelect(d3, w, 0, 0));
    SHOW("recv", recv(d3, buf, sizeof buf, 0));
    SHOW("send to it", send(c3, "y", 1, 0));
    pump("data after the cancel", 0);
    SHOW("recv", recv(d3, buf, sizeof buf, 0));
    SHOW("recv, still non-blocking", recv(d3, buf, sizeof buf, 0));
    HANDLE ev = WSACreateEvent();
    SHOW("WSAAsyncSelect(FD_READ)", WSAAsyncSelect(d3, w, WM_SOCK, FD_READ));
    SHOW("WSAEventSelect(FD_READ)", WSAEventSelect(d3, ev, FD_READ));
    SHOW("send to it", send(c3, "z", 1, 0));
    WaitForSingleObject(ev, 5000);
    pump("data after switching to WSAEventSelect", 0);
    WSANETWORKEVENTS ne;
    SHOW("WSAEnumNetworkEvents", WSAEnumNetworkEvents(d3, ev, &ne));
    printf("  events 0x%lx\n", ne.lNetworkEvents);
    SHOW("WSAAsyncSelect(FD_READ) again", WSAAsyncSelect(d3, w, WM_SOCK, FD_READ));
    pump("back to messages (the data is unread)", 0);
    SHOW("recv", recv(d3, buf, sizeof buf, 0));
    SHOW("send to it", send(c3, "w", 1, 0));
    pump("data", 1);

    printf("-- errors\n");
    SHOW("WSAAsyncSelect with no window", WSAAsyncSelect(d3, NULL, WM_SOCK, FD_READ));
    SHOW("WSAAsyncSelect with a window that is not one", WSAAsyncSelect(d3, (HWND)(ULONG_PTR)0x1234560, WM_SOCK, FD_READ));
    SHOW("WSAAsyncSelect with unknown events", WSAAsyncSelect(d3, w, WM_SOCK, 0x40000000));
    SHOW("WSAAsyncSelect on a handle that is not a socket", WSAAsyncSelect((SOCKET)ev, w, WM_SOCK, FD_READ));
    SHOW("send to it", send(c3, "v", 1, 0));
    pump("after the errors", 0);
    SHOW("closesocket while selected", closesocket(d3));
    pump("after closesocket", 0);
    /* Unread data made that a reset, which has arrived by now. */
    SHOW("send to it", send(c3, "u", 1, 0));
    pump("after the send", 0);

    closesocket(c);
    closesocket(c2);
    closesocket(c3);
    closesocket(d);
    closesocket(l);
    WSACloseEvent(ev);
    DestroyWindow(w);
    WSACleanup();
    return 0;
}
