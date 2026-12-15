/* WSAStartup and WSACleanup (the versions asked for and given, the
   counting, calls before and after), socket()'s arguments and their
   errors, what a SOCKET is (a file handle: its type, its inheritance,
   closing it with CloseHandle), and WSAGetLastError, compared with
   Windows. */
// libs: ws2_32
#include "helpers/sock.h"

static void startup(WORD v)
{
    WSADATA d;
    memset(&d, 0xCC, sizeof d);
    int r = WSAStartup(v, &d);
    printf("WSAStartup(%d.%d) = %d", LOBYTE(v), HIBYTE(v), r);
    if (r == 0 || r == WSAVERNOTSUPPORTED)
        printf(", version %d.%d, high %d.%d, \"%s\", \"%s\", max sockets %u, max datagram %u",
               LOBYTE(d.wVersion), HIBYTE(d.wVersion), LOBYTE(d.wHighVersion), HIBYTE(d.wHighVersion), d.szDescription, d.szSystemStatus,
               d.iMaxSockets, d.iMaxUdpDg);
    printf("\n");
}

static void sock(const char *what, int af, int type, int proto)
{
    WSASetLastError(0);
    SOCKET s = socket(af, type, proto);
    int e = WSAGetLastError();
    if (s == INVALID_SOCKET) {
        printf("socket(%s) failed, error %d\n", what, e);
        return;
    }
    int t = -1, len = sizeof t;
    getsockopt(s, SOL_SOCKET, SO_TYPE, (char *)&t, &len);
    WSAPROTOCOL_INFOA pi;
    len = sizeof pi;
    memset(&pi, 0, sizeof pi);
    int r = getsockopt(s, SOL_SOCKET, SO_PROTOCOL_INFOA, (char *)&pi, &len);
    printf("socket(%s) ok, type %d", what, t);
    if (r == 0)
        printf(", family %d, protocol %d", pi.iAddressFamily, pi.iProtocol);
    printf("\n");
    closesocket(s);
}

int main(void)
{
    /* Before WSAStartup. */
    SOCKET s;
    SHOW("socket before WSAStartup", s = socket(AF_INET, SOCK_STREAM, 0));
    SHOW("WSACleanup before WSAStartup", WSACleanup());
    SHOW("closesocket before WSAStartup", closesocket((SOCKET)4));
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    SHOW("bind before WSAStartup", bind((SOCKET)4, (struct sockaddr *)&a, sizeof a));
    fd_set set;
    FD_ZERO(&set);
    struct timeval tv = {0, 0};
    SHOW("select before WSAStartup", select(0, &set, NULL, NULL, &tv));

    printf("WSAStartup(2.2, NULL) = %d\n", WSAStartup(MAKEWORD(2, 2), NULL));
    startup(MAKEWORD(0, 0));
    startup(MAKEWORD(0, 1));
    startup(MAKEWORD(1, 0));
    printf("WSACleanup: %d\n", WSACleanup());
    startup(MAKEWORD(1, 1));
    printf("WSACleanup: %d\n", WSACleanup());
    startup(MAKEWORD(2, 0));
    printf("WSACleanup: %d\n", WSACleanup());
    startup(MAKEWORD(2, 1));
    printf("WSACleanup: %d\n", WSACleanup());
    startup(MAKEWORD(3, 0));
    printf("WSACleanup: %d\n", WSACleanup());
    startup(MAKEWORD(2, 3));
    printf("WSACleanup: %d\n", WSACleanup());
    startup(MAKEWORD(1, 9));
    printf("WSACleanup: %d\n", WSACleanup());
    startup(MAKEWORD(255, 255));
    printf("WSACleanup: %d\n", WSACleanup());
    SHOW("WSACleanup once more", WSACleanup());

    /* Two starts need two cleanups. */
    startup(MAKEWORD(2, 2));
    startup(MAKEWORD(1, 1));
    printf("WSACleanup: %d\n", WSACleanup());
    s = socket(AF_INET, SOCK_STREAM, 0);
    printf("socket after one of two cleanups: %s\n", s == INVALID_SOCKET ? "INVALID_SOCKET" : "a socket");
    printf("WSACleanup: %d\n", WSACleanup());
    SHOW("closesocket after the last cleanup", closesocket(s));
    startup(MAKEWORD(2, 2));

    sock("AF_INET, SOCK_STREAM, 0", AF_INET, SOCK_STREAM, 0);
    sock("AF_INET, SOCK_STREAM, IPPROTO_TCP", AF_INET, SOCK_STREAM, IPPROTO_TCP);
    sock("AF_INET, SOCK_DGRAM, 0", AF_INET, SOCK_DGRAM, 0);
    sock("AF_INET, SOCK_DGRAM, IPPROTO_UDP", AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    sock("AF_INET, SOCK_STREAM, IPPROTO_UDP", AF_INET, SOCK_STREAM, IPPROTO_UDP);
    sock("AF_INET, SOCK_DGRAM, IPPROTO_TCP", AF_INET, SOCK_DGRAM, IPPROTO_TCP);
    sock("AF_INET, SOCK_STREAM, 99", AF_INET, SOCK_STREAM, 99);
    sock("AF_INET, SOCK_STREAM, -1", AF_INET, SOCK_STREAM, -1);
    sock("AF_INET, 99, 0", AF_INET, 99, 0);
    sock("AF_INET, 0, 0", AF_INET, 0, 0);
    sock("AF_INET, 0, IPPROTO_TCP", AF_INET, 0, IPPROTO_TCP);
    sock("AF_INET, 0, IPPROTO_UDP", AF_INET, 0, IPPROTO_UDP);
    sock("AF_INET, SOCK_SEQPACKET, 0", AF_INET, SOCK_SEQPACKET, 0);
    sock("AF_INET, SOCK_RDM, 0", AF_INET, SOCK_RDM, 0);
    sock("AF_UNSPEC, SOCK_DGRAM, 0", AF_UNSPEC, SOCK_DGRAM, 0);
    sock("99, SOCK_STREAM, 0", 99, SOCK_STREAM, 0);
    sock("-1, SOCK_STREAM, 0", -1, SOCK_STREAM, 0);
    sock("AF_IPX, SOCK_DGRAM, 0", 6, SOCK_DGRAM, 0);

    /* A SOCKET is a file handle. */
    s = socket(AF_INET, SOCK_STREAM, 0);
    DWORD flags = 0;
    BOOL got = GetHandleInformation((HANDLE)s, &flags);
    printf("handle: multiple of 4 %d, file type %lu, information %d flags %lu\n", (s & 3) == 0, GetFileType((HANDLE)s), got, flags);
    printf("CloseHandle on a socket: %d\n", CloseHandle((HANDLE)s));
    s = socket(AF_INET, SOCK_STREAM, 0);
    SHOW("closesocket", closesocket(s));
    SHOW("closesocket again", closesocket(s));
    SHOW("closesocket(INVALID_SOCKET)", closesocket(INVALID_SOCKET));
    SHOW("closesocket(0)", closesocket(0));
    HANDLE ev = CreateEventA(NULL, TRUE, FALSE, NULL);
    SHOW("closesocket(an event)", closesocket((SOCKET)ev));
    printf("the event is still open: %d\n", CloseHandle(ev));
    char buf[4];
    SHOW("send(the process)", send((SOCKET)GetCurrentProcess(), buf, 1, 0));
    SHOW("recv(0)", recv(0, buf, 1, 0));
    /* A socket through DuplicateHandle works, and lives on after the
       first handle is closed. */
    SOCKET l = listener(1);
    HANDLE dup = NULL;
    printf("DuplicateHandle: %d\n", DuplicateHandle(GetCurrentProcess(), (HANDLE)l, GetCurrentProcess(), &dup, 0, FALSE, DUPLICATE_SAME_ACCESS));
    unsigned short port = port_of(l);
    SHOW("closesocket(the original)", closesocket(l));
    printf("the copy has the port: %d\n", port != 0 && port_of((SOCKET)dup) == port);
    SOCKET c = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in to = loop_addr(port);
    SHOW("connect to the copy", connect(c, (struct sockaddr *)&to, sizeof to));
    SOCKET acc;
    SHOW("accept on the copy", (acc = accept((SOCKET)dup, NULL, NULL)) == INVALID_SOCKET ? SOCKET_ERROR : 0);
    closesocket(acc);
    closesocket(c);
    SHOW("closesocket(the copy)", closesocket((SOCKET)dup));

    WSASetLastError(12345);
    printf("WSAGetLastError %d, GetLastError %lu\n", WSAGetLastError(), GetLastError());
    SetLastError(54321);
    printf("WSAGetLastError %d after SetLastError\n", WSAGetLastError());
    printf("WSACleanup: %d\n", WSACleanup());
    return 0;
}
