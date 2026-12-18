/* Winsock edge cases found in the Phase 6 review: calls done at once
   (getsockopt, ioctlsocket, getsockname, WSAIoctl) leave the socket's
   handle unsignaled while a request without an event is pending;
   WSAGetOverlappedResult on such a request (not done yet, then waited
   for); flags of send and recv that Winsock does not know; WSAIoctl
   done at once with an event and a completion routine; WSARecvMsg of a
   datagram cut short, overlapped; TransmitFile with TF_DISCONNECT on a
   non-blocking socket. Compared with Windows. */
// libs: ws2_32 mswsock
#include "helpers/sock.h"
#include <mswsock.h>
#include <stdlib.h>

static void *ext(SOCKET s, GUID g)
{
    void *fn = NULL;
    DWORD n;
    if (WSAIoctl(s, SIO_GET_EXTENSION_FUNCTION_POINTER, &g, sizeof g, &fn, sizeof fn, &n, NULL, NULL) != 0)
        printf("extension function: error %d\n", WSAGetLastError());
    return fn;
}

static const char *signaled(HANDLE h, DWORD ms)
{
    DWORD r = WaitForSingleObject(h, ms);
    return r == WAIT_OBJECT_0 ? "signaled" : r == WAIT_TIMEOUT ? "not signaled" : "wait failed";
}

/* The quick calls, each of which Winsock may do as a control code. */
static void quick_calls(SOCKET c)
{
    int v = 0, len = sizeof v;
    u_long nr = 0;
    struct sockaddr_in a;
    int al = sizeof a;
    DWORD n = 0;
    getsockopt(c, SOL_SOCKET, SO_RCVBUF, (char *)&v, &len);
    ioctlsocket(c, FIONREAD, &nr);
    getsockname(c, (struct sockaddr *)&a, &al);
    WSAIoctl(c, FIONREAD, NULL, 0, &nr, sizeof nr, &n, NULL, NULL);
    printf("quick calls: FIONREAD %lu\n", nr);
}

struct later {
    SOCKET s;
    const char *data;
};

/* Sends its data after 200 ms. */
static DWORD WINAPI send_later(void *p)
{
    struct later *l = (struct later *)p;
    Sleep(200);
    send(l->s, l->data, (int)strlen(l->data), 0);
    return 0;
}

static void pending_without_event(void)
{
    printf("-- a request without an event, and calls done at once\n");
    SOCKET l = listener(1), c, s = connect_pair(l, &c);
    char buf[16];
    memset(buf, 0, sizeof buf);
    OVERLAPPED ov;
    memset(&ov, 0, sizeof ov);
    DWORD n = 0;
    BOOL ok = ReadFile((HANDLE)c, buf, sizeof buf, &n, &ov);
    DWORD e = GetLastError();
    printf("ReadFile: %s, error %lu\n", ok ? "TRUE" : "FALSE", ok ? 0 : e);
    quick_calls(c);
    printf("socket handle: %s\n", signaled((HANDLE)c, 100));
    send(s, "hello", 5, 0);
    ok = GetOverlappedResult((HANDLE)c, &ov, &n, TRUE);
    printf("GetOverlappedResult: %s, %lu bytes '%.*s'\n", ok ? "TRUE" : "FALSE", n, (int)n, buf);

    /* WSARecv, pending; WSAGetOverlappedResult without and with waiting. */
    WSAOVERLAPPED wov;
    memset(&wov, 0, sizeof wov);
    memset(buf, 0, sizeof buf);
    WSABUF b = {sizeof buf, buf};
    DWORD flags = 0;
    WSASetLastError(0);
    int r = WSARecv(c, &b, 1, &n, &flags, &wov, NULL);
    int we = WSAGetLastError();
    printf("WSARecv: %d, error %d\n", r, r ? we : 0);
    quick_calls(c);
    flags = 99;
    WSASetLastError(0);
    ok = WSAGetOverlappedResult(c, &wov, &n, FALSE, &flags);
    we = WSAGetLastError();
    printf("WSAGetOverlappedResult, not waiting: %s, error %d\n", ok ? "TRUE" : "FALSE", ok ? 0 : we);
    struct later later = {s, "world"};
    HANDLE t = CreateThread(NULL, 0, send_later, &later, 0, NULL);
    n = 0;
    WSASetLastError(0);
    ok = WSAGetOverlappedResult(c, &wov, &n, TRUE, &flags);
    we = WSAGetLastError();
    printf("WSAGetOverlappedResult, waiting: %s, error %d, %lu bytes '%.*s', flags %lu\n", ok ? "TRUE" : "FALSE", ok ? 0 : we, n, (int)n, buf, flags);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    closesocket(c);
    closesocket(s);
    closesocket(l);
}

static void unknown_flags(void)
{
    printf("-- flags Winsock does not know\n");
    SOCKET l = listener(1), c, s = connect_pair(l, &c);
    static const int bad[] = {0x10000000, 0x20000000, 0x30000000, 0x40000000};
    char buf[16];
    for (int k = 0; k < 4; k++) {
        char what[64];
        send(s, "abcd", 4, 0);
        Sleep(50);
        sprintf(what, "send, flags 0x%08x", bad[k]);
        SHOW(what, send(c, "x", 1, bad[k]));
        sprintf(what, "recv, flags 0x%08x", bad[k]);
        SHOW(what, recv(c, buf, sizeof buf, bad[k]));
        WSABUF wb = {sizeof buf, buf};
        DWORD n = 0, f = (DWORD)bad[k];
        sprintf(what, "WSASend, flags 0x%08x", bad[k]);
        SHOW(what, WSASend(c, &wb, 1, &n, (DWORD)bad[k], NULL, NULL));
        sprintf(what, "WSARecv, flags 0x%08x", bad[k]);
        SHOW(what, WSARecv(c, &wb, 1, &n, &f, NULL, NULL));
        /* Whatever is left, so that the next round starts empty. */
        u_long left = 0;
        ioctlsocket(c, FIONREAD, &left);
        if (left)
            recv(c, buf, sizeof buf, 0);
        ioctlsocket(s, FIONREAD, &left);
        if (left)
            recv(s, buf, sizeof buf, 0);
    }
    SOCKET u = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    struct sockaddr_in a = loop_addr(0);
    bind(u, (struct sockaddr *)&a, sizeof a);
    a = loop_addr(port_of(u));
    SHOW("sendto, flags 0x10000000", sendto(u, "u", 1, 0x10000000, (struct sockaddr *)&a, sizeof a));
    SHOW("sendto, flags 0x20000000", sendto(u, "u", 1, 0x20000000, (struct sockaddr *)&a, sizeof a));
    closesocket(u);
    closesocket(c);
    closesocket(s);
    closesocket(l);
}

static int routine_calls;

static void CALLBACK routine(DWORD error, DWORD n, LPWSAOVERLAPPED ov, DWORD flags)
{
    (void)ov;
    routine_calls++;
    printf("  routine: error %lu, %lu bytes, flags %lu\n", error, n, flags);
}

static void ioctl_routine(void)
{
    printf("-- WSAIoctl done at once, with an event and a routine\n");
    SOCKET s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    GUID g = WSAID_CONNECTEX;
    void *fn = NULL;
    u_long v = 0;
    for (int k = 0; k < 3; k++) {
        WSAOVERLAPPED ov;
        memset(&ov, 0, sizeof ov);
        ov.hEvent = WSACreateEvent();
        DWORD n = 0;
        const char *what = k == 0 ? "FIONBIO" : k == 1 ? "FIONREAD" : "SIO_GET_EXTENSION_FUNCTION_POINTER";
        routine_calls = 0;
        WSASetLastError(0);
        int r = k == 0   ? WSAIoctl(s, FIONBIO, &v, sizeof v, NULL, 0, &n, &ov, routine)
                : k == 1 ? WSAIoctl(s, FIONREAD, NULL, 0, &v, sizeof v, &n, &ov, routine)
                         : WSAIoctl(s, SIO_GET_EXTENSION_FUNCTION_POINTER, &g, sizeof g, &fn, sizeof fn, &n, &ov, routine);
        int e = WSAGetLastError();
        printf("%s: %d, error %d, %lu bytes\n", what, r, r ? e : 0, n);
        printf("  event: %s, Internal 0x%llx, InternalHigh %llu\n", signaled(ov.hEvent, 0), (unsigned long long)ov.Internal, (unsigned long long)ov.InternalHigh);
        printf("  routine before an alertable wait: %d\n", routine_calls);
        SleepEx(0, TRUE);
        printf("  routine after: %d\n", routine_calls);
        WSACloseEvent(ov.hEvent);
    }
    closesocket(s);
}

static void recvmsg_truncated(void)
{
    printf("-- WSARecvMsg of a datagram cut short, overlapped\n");
    SOCKET u = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    struct sockaddr_in a = loop_addr(0);
    bind(u, (struct sockaddr *)&a, sizeof a);
    a = loop_addr(port_of(u));
    LPFN_WSARECVMSG recv_msg = (LPFN_WSARECVMSG)ext(u, (GUID)WSAID_WSARECVMSG);
    char big[100], buf[10];
    memset(big, 'd', sizeof big);
    sendto(u, big, sizeof big, 0, (struct sockaddr *)&a, sizeof a);
    fd_set rs;
    FD_ZERO(&rs);
    FD_SET(u, &rs);
    struct timeval tv = {5, 0};
    select(0, &rs, NULL, NULL, &tv);
    WSABUF b = {sizeof buf, buf};
    struct sockaddr_in from;
    WSAMSG m;
    memset(&m, 0, sizeof m);
    m.name = (struct sockaddr *)&from;
    m.namelen = sizeof from;
    m.lpBuffers = &b;
    m.dwBufferCount = 1;
    WSAOVERLAPPED ov;
    memset(&ov, 0, sizeof ov);
    ov.hEvent = WSACreateEvent();
    DWORD n = 0;
    WSASetLastError(0);
    int r = recv_msg(u, &m, &n, &ov, NULL);
    int e = WSAGetLastError();
    printf("WSARecvMsg: %d, error %d\n", r, r ? e : 0);
    printf("  event: %s\n", signaled(ov.hEvent, 5000));
    DWORD flags = 0;
    WSASetLastError(0);
    BOOL ok = WSAGetOverlappedResult(u, &ov, &n, FALSE, &flags);
    e = WSAGetLastError();
    printf("  result: %s, error %d, %lu bytes, flags 0x%lx\n", ok ? "TRUE" : "FALSE", ok ? 0 : e, n, flags);
    printf("  message's flags: 0x%lx\n", m.dwFlags);
    WSACloseEvent(ov.hEvent);
    closesocket(u);
}

struct reader {
    SOCKET s;
    long long got;
    int ended;
};

static DWORD WINAPI read_all(void *p)
{
    struct reader *r = (struct reader *)p;
    static char buf[65536];
    for (;;) {
        int k = recv(r->s, buf, sizeof buf, 0);
        if (k <= 0) {
            r->ended = k == 0;
            break;
        }
        r->got += k;
    }
    return 0;
}

static void transmit_disconnect(void)
{
    printf("-- TransmitFile with TF_DISCONNECT, non-blocking, overlapped\n");
    SOCKET l = listener(1), c, s = connect_pair(l, &c);
    u_long on = 1;
    ioctlsocket(c, FIONBIO, &on);
    const DWORD size = 12 << 20;
    char *head = (char *)malloc(size);
    memset(head, 't', size);
    struct reader rd = {s, 0, 0};
    HANDLE t = CreateThread(NULL, 0, read_all, &rd, 0, NULL);
    TRANSMIT_FILE_BUFFERS tb = {head, size, NULL, 0};
    WSAOVERLAPPED ov;
    memset(&ov, 0, sizeof ov);
    ov.hEvent = WSACreateEvent();
    WSASetLastError(0);
    BOOL ok = TransmitFile(c, NULL, 0, 0, &ov, &tb, TF_DISCONNECT);
    int e = WSAGetLastError();
    printf("TransmitFile: %s, error %d\n", ok ? "TRUE" : "FALSE", ok ? 0 : e);
    printf("  event: %s\n", signaled(ov.hEvent, 20000));
    DWORD n = 0, flags = 0;
    ok = WSAGetOverlappedResult(c, &ov, &n, TRUE, &flags);
    printf("  result: %s, %lu bytes\n", ok ? "TRUE" : "FALSE", n);
    WaitForSingleObject(t, 20000);
    printf("  the peer got %lld bytes, %s\n", rd.got, rd.ended ? "then the end" : "no end");
    CloseHandle(t);
    WSACloseEvent(ov.hEvent);
    free(head);
    closesocket(c);
    closesocket(s);
    closesocket(l);
}

int main(void)
{
    start();
    pending_without_event();
    unknown_flags();
    ioctl_routine();
    recvmsg_truncated();
    transmit_disconnect();
    WSACleanup();
    return 0;
}
