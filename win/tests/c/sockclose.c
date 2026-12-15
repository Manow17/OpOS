/* How TCP connections end: a graceful close (the data, then the end of
   the stream), an abortive one (SO_LINGER {1, 0}: a reset), a close with
   data unread (also a reset), linger with a timeout and data in flight,
   SO_DONTLINGER, closesocket while another thread waits in recv, select
   and accept, and what the other end sees after each. Compared with
   Windows. */
// libs: ws2_32
#include "helpers/sock.h"

static SOCKET waiting;
static int wait_kind;

static DWORD WINAPI waiter(void *arg)
{
    (void)arg;
    char buf[16];
    int r;
    WSASetLastError(0);
    if (wait_kind == 0) {
        r = recv(waiting, buf, sizeof buf, 0);
    } else if (wait_kind == 1) {
        fd_set s;
        FD_ZERO(&s);
        FD_SET(waiting, &s);
        r = select(0, &s, NULL, NULL, NULL);
        if (r == 1)
            r = 100 + (int)s.fd_count;
    } else {
        r = (int)accept(waiting, NULL, NULL);
    }
    int e = WSAGetLastError();
    return r == SOCKET_ERROR ? (DWORD)e : (DWORD)r;
}

/* The other end, read in another thread while a close lingers. */
static long long read_total;
static int read_last, read_error;

static DWORD WINAPI reader(void *arg)
{
    SOCKET s = (SOCKET)arg;
    char buf[4096];
    int r;
    while ((r = recv(s, buf, sizeof buf, 0)) > 0)
        read_total += r;
    read_last = r;
    read_error = r == SOCKET_ERROR ? WSAGetLastError() : 0;
    return 0;
}

static void read_all(const char *what, SOCKET s)
{
    char buf[4096];
    long long total = 0;
    int r;
    while ((r = recv(s, buf, sizeof buf, 0)) > 0)
        total += r;
    int e = WSAGetLastError();
    printf("%s: read %lld, then %d", what, total, r);
    if (r == SOCKET_ERROR)
        printf(", error %d", e);
    printf("\n");
}

int main(void)
{
    start();
    SOCKET l = listener(5), c, d;
    char buf[64];

    /* Graceful. */
    d = connect_pair(l, &c);
    send(c, "bye", 3, 0);
    SHOW("closesocket (graceful)", closesocket(c));
    read_all("the other end", d);
    SHOW("send to the closed end", send(d, "x", 1, 0));
    Sleep(200);
    SHOW("send again", send(d, "x", 1, 0));
    closesocket(d);

    /* Abortive. */
    d = connect_pair(l, &c);
    send(c, "data before the reset", 21, 0);
    Sleep(100);
    struct linger lg = {1, 0};
    setsockopt(c, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    SHOW("closesocket (linger 0)", closesocket(c));
    Sleep(100);
    read_all("the other end", d);
    SHOW("send to the reset end", send(d, "x", 1, 0));
    closesocket(d);

    /* Data unread when closed. */
    d = connect_pair(l, &c);
    send(d, "unread", 6, 0);
    Sleep(100);
    SHOW("closesocket with data unread", closesocket(c));
    Sleep(100);
    SHOW("the other end's recv", recv(d, buf, sizeof buf, 0));
    closesocket(d);

    /* Linger with a timeout: the data still gets there. */
    d = connect_pair(l, &c);
    static char big[200000];
    for (int i = 0; i < (int)sizeof big; i++)
        big[i] = (char)i;
    lg.l_onoff = 1;
    lg.l_linger = 5;
    setsockopt(c, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    u_long nb = 1;
    ioctlsocket(c, FIONBIO, &nb);
    int sent = 0, r;
    while (sent < (int)sizeof big && (r = send(c, big + sent, (int)sizeof big - sent, 0)) > 0)
        sent += r;
    nb = 0;
    ioctlsocket(c, FIONBIO, &nb);
    if (sent < (int)sizeof big)
        sent += send(c, big + sent, (int)sizeof big - sent, 0) > 0 ? (int)sizeof big - sent : 0;
    printf("queued all: %d\n", sent == (int)sizeof big);
    /* A thread reads while the close lingers (how much a sender holds
       with nobody reading differs between the two systems). */
    HANDLE rt = CreateThread(NULL, 0, reader, (void *)d, 0, NULL);
    SHOW("closesocket (linger 5, data in flight)", closesocket(c));
    WaitForSingleObject(rt, 10000);
    CloseHandle(rt);
    printf("the other end: read %lld, then %d", read_total, read_last);
    if (read_last == SOCKET_ERROR)
        printf(", error %d", read_error);
    printf("\n");
    closesocket(d);

    /* SO_DONTLINGER after linger 0: graceful again. */
    d = connect_pair(l, &c);
    lg.l_onoff = 1;
    lg.l_linger = 0;
    setsockopt(c, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    BOOL yes = TRUE;
    setsockopt(c, SOL_SOCKET, SO_DONTLINGER, (char *)&yes, sizeof yes);
    send(c, "graceful", 8, 0);
    closesocket(c);
    read_all("after SO_DONTLINGER", d);
    closesocket(d);

    /* shutdown, then close: the peer still gets the end, then the reset of
       its data. */
    d = connect_pair(l, &c);
    shutdown(c, SD_BOTH);
    Sleep(100);
    SHOW("the other end's recv after shutdown both", recv(d, buf, sizeof buf, 0));
    SHOW("the other end's send", send(d, "late", 4, 0));
    Sleep(100);
    SHOW("recv on the shut socket", recv(c, buf, sizeof buf, 0));
    closesocket(c);
    closesocket(d);

    /* closesocket while another thread waits. */
    const char *kinds[] = {"recv", "select", "accept"};
    for (wait_kind = 0; wait_kind < 3; wait_kind++) {
        SOCKET other = INVALID_SOCKET;
        if (wait_kind == 2) {
            waiting = listener(1);
        } else {
            waiting = connect_pair(l, &other);
        }
        HANDLE th = CreateThread(NULL, 0, waiter, NULL, 0, NULL);
        Sleep(300);
        SHOW("closesocket while another thread waits", closesocket(waiting));
        DWORD w = WaitForSingleObject(th, 5000);
        DWORD code = 0;
        GetExitCodeThread(th, &code);
        printf("  the %s in the other thread %s: %lu\n", kinds[wait_kind], w == WAIT_OBJECT_0 ? "returned" : "is still waiting", w == WAIT_OBJECT_0 ? code : 0);
        if (w != WAIT_OBJECT_0)
            TerminateThread(th, 0);
        CloseHandle(th);
        if (other != INVALID_SOCKET) {
            Sleep(100);
            SHOW("  the peer's recv", recv(other, buf, sizeof buf, 0));
            closesocket(other);
        }
    }

    /* A listener closed with connections not accepted: they are reset. */
    SOCKET l2 = listener(5);
    struct sockaddr_in a = loop_addr(port_of(l2));
    c = socket(AF_INET, SOCK_STREAM, 0);
    connect(c, (struct sockaddr *)&a, sizeof a);
    Sleep(100);
    SHOW("closesocket a listener with a connection waiting", closesocket(l2));
    Sleep(100);
    SHOW("the client's recv", recv(c, buf, sizeof buf, 0));
    closesocket(c);

    closesocket(l);
    WSACleanup();
    return 0;
}
