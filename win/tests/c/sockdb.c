/* Winsock's small tables and texts: services and protocols by name and
   number, addresses to and from text, the calls that answer with a window
   message, WSASendDisconnect, GetAddrInfoExCancel, GetHostNameW. */
// libs: ws2_32 user32
#define _WINSOCK_DEPRECATED_NO_WARNINGS
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <stdio.h>
#include <string.h>

__declspec(dllimport) INT WSAAPI GetAddrInfoExCancel(LPHANDLE);
__declspec(dllimport) int WSAAPI GetHostNameW(PWSTR, int);

static void service(const char *what, struct servent *s)
{
    int e = WSAGetLastError();
    if (!s) {
        printf("%s: none, error %d\n", what, e);
        return;
    }
    printf("%s: %s port %d proto %s aliases", what, s->s_name, ntohs((u_short)s->s_port), s->s_proto);
    for (e = 0; s->s_aliases[e]; e++)
        printf(" %s", s->s_aliases[e]);
    printf("\n");
}

static void protocol(const char *what, struct protoent *p)
{
    int e = WSAGetLastError();
    if (!p) {
        printf("%s: none, error %d\n", what, e);
        return;
    }
    printf("%s: %s number %d aliases", what, p->p_name, p->p_proto);
    for (e = 0; p->p_aliases[e]; e++)
        printf(" %s", p->p_aliases[e]);
    printf("\n");
}

static void parse(int family, WCHAR *s, int room)
{
    union { SOCKADDR_IN a; SOCKADDR_IN6 b; BYTE all[64]; } u;
    int r, n = room, i, k;
    memset(&u, 0xAA, sizeof u);
    WSASetLastError(77);
    r = WSAStringToAddressW(s, family, NULL, (SOCKADDR *)&u, &n);
    printf("%ls (%d, %d): %d error %d size %d:", s, family, room, r, WSAGetLastError(), n);
    k = r ? 0 : family == AF_INET ? 16 : 28;
    for (i = 0; i < k; i++)
        printf(" %02x", u.all[i]);
    printf("\n");
}

static void text(SOCKADDR *a, int len, DWORD room)
{
    WCHAR w[80];
    char b[80];
    DWORD n = room;
    int r, e;
    WSASetLastError(77);
    r = WSAAddressToStringW(a, len, NULL, w, &n);
    e = WSAGetLastError();
    printf("room %lu: %d error %d size %lu %ls", room, r, e, n, r ? L"-" : w);
    n = room;
    r = WSAAddressToStringA(a, len, NULL, b, &n);
    printf(" | %d %s\n", r, r ? "-" : b);
}

static LRESULT CALLBACK proc(HWND h, UINT m, WPARAM w, LPARAM l)
{
    return DefWindowProcA(h, m, w, l);
}

static void answer(const char *what, HANDLE task, char *buf)
{
    MSG m;
    int e = WSAGetLastError();
    if (!task) {
        printf("%s: no task, error %d\n", what, e);
        return;
    }
    SetTimer(NULL, 0, 2000, NULL);
    do
        GetMessageA(&m, NULL, 0, 0);
    while (m.message != WM_APP + 1 && m.message != WM_TIMER);
    if (m.message == WM_TIMER) {
        printf("%s: no message\n", what);
        return;
    }
    printf("%s: its task %d, error %d", what, (HANDLE)m.wParam == task, WSAGETASYNCERROR(m.lParam));
    if (!WSAGETASYNCERROR(m.lParam))
        printf(", %s", ((struct hostent *)buf)->h_name);
    printf("\n");
}

int main(void)
{
    WSADATA d;
    WNDCLASSA c = {0};
    HWND h;
    char buf[MAXGETHOSTSTRUCT];
    u_long lo = htonl(INADDR_LOOPBACK);
    SOCKADDR_IN a = {AF_INET};
    SOCKADDR_IN6 b = {AF_INET6};
    SOCKET s, t, l;
    int n = sizeof a, r;
    HANDLE none = NULL;
    WCHAR name[300];
    char name8[300];

    service("before WSAStartup", getservbyname("http", "tcp"));
    protocol("before WSAStartup", getprotobyname("tcp"));
    r = WSAStringToAddressW((WCHAR *)L"1.2.3.4", AF_INET, NULL, (SOCKADDR *)&a, &n);
    printf("text before WSAStartup: %d error %d\n", r, WSAGetLastError());
    WSAStartup(0x202, &d);

    printf("-- services\n");
    service("http tcp", getservbyname("http", "tcp"));
    service("http any", getservbyname("http", NULL));
    service("HTTP tcp", getservbyname("HTTP", "tcp"));
    service("www tcp", getservbyname("www", "tcp"));
    service("https udp", getservbyname("https", "udp"));
    service("domain udp", getservbyname("domain", "udp"));
    service("nosuch", getservbyname("nosuch", "tcp"));
    service("http sctp", getservbyname("http", "sctp"));
    service("no name", getservbyname(NULL, "tcp"));
    service("80 tcp", getservbyport(htons(80), "tcp"));
    service("53 any", getservbyport(htons(53), NULL));
    service("21 udp", getservbyport(htons(21), "udp"));
    service("1 tcp", getservbyport(htons(1), "tcp"));
    printf("-- protocols\n");
    protocol("tcp", getprotobyname("tcp"));
    protocol("UDP", getprotobyname("UDP"));
    protocol("icmp", getprotobyname("icmp"));
    protocol("ip", getprotobyname("ip"));
    protocol("ipv6", getprotobyname("ipv6"));
    protocol("nosuch", getprotobyname("nosuch"));
    protocol("6", getprotobynumber(6));
    protocol("17", getprotobynumber(17));
    protocol("1", getprotobynumber(1));
    protocol("0", getprotobynumber(0));
    protocol("58", getprotobynumber(58));
    protocol("200", getprotobynumber(200));

    printf("-- text to address\n");
    parse(AF_INET, L"1.2.3.4", 64);
    parse(AF_INET, L"1.2.3.4:80", 64);
    parse(AF_INET, L"1.2.3.4:", 64);
    parse(AF_INET, L"1.2.3.4:0", 64);
    parse(AF_INET, L"1.2.3.4:65536", 64);
    parse(AF_INET, L"1.2.3", 64);
    parse(AF_INET, L"0x7f.1", 64);
    parse(AF_INET, L" 1.2.3.4", 64);
    parse(AF_INET, L"1.2.3.4 ", 64);
    parse(AF_INET, L"", 64);
    parse(AF_INET, L"host", 64);
    parse(AF_INET, L"1.2.3.4", 15);
    parse(AF_INET, L"1.2.3.4", 16);
    parse(AF_INET6, L"::1", 64);
    parse(AF_INET6, L"[::1]:80", 64);
    parse(AF_INET6, L"[::1]", 64);
    parse(AF_INET6, L"::1:80", 64);
    parse(AF_INET6, L"fe80::1%5", 64);
    parse(AF_INET6, L"[fe80::1%5]:443", 64);
    parse(AF_INET6, L"[::1", 64);
    parse(AF_INET6, L"1.2.3.4", 64);
    parse(AF_INET6, L"::1", 27);
    parse(99, L"1.2.3.4", 64);

    printf("-- address to text\n");
    a.sin_family = AF_INET;
    a.sin_port = 0;
    a.sin_addr.s_addr = htonl(0x01020304);
    text((SOCKADDR *)&a, sizeof a, 80);
    a.sin_port = htons(8080);
    text((SOCKADDR *)&a, sizeof a, 80);
    text((SOCKADDR *)&a, sizeof a, 13);
    text((SOCKADDR *)&a, sizeof a, 12);
    text((SOCKADDR *)&a, sizeof a, 0);
    text((SOCKADDR *)&a, 15, 80);
    b.sin6_addr.s6_addr[15] = 1;
    text((SOCKADDR *)&b, sizeof b, 80);
    b.sin6_port = htons(443);
    text((SOCKADDR *)&b, sizeof b, 80);
    b.sin6_addr.s6_addr[0] = 0xfe;
    b.sin6_addr.s6_addr[1] = 0x80;
    b.sin6_scope_id = 7;
    text((SOCKADDR *)&b, sizeof b, 80);
    b.sin6_port = 0;
    text((SOCKADDR *)&b, sizeof b, 80);
    a.sin_family = 99;
    text((SOCKADDR *)&a, sizeof a, 80);

    printf("-- by message\n");
    c.lpfnWndProc = proc;
    c.lpszClassName = "sockdb";
    RegisterClassA(&c);
    h = CreateWindowExA(0, "sockdb", "", 0, 0, 0, 0, 0, HWND_MESSAGE, NULL, NULL, NULL);
    answer("host by name", WSAAsyncGetHostByName(h, WM_APP + 1, "127.0.0.1", buf, sizeof buf), buf);
    answer("too small", WSAAsyncGetHostByName(h, WM_APP + 1, "127.0.0.1", buf, 8), buf);
    answer("service", WSAAsyncGetServByName(h, WM_APP + 1, "ftp", "tcp", buf, sizeof buf), buf);
    answer("service by port", WSAAsyncGetServByPort(h, WM_APP + 1, htons(25), "tcp", buf, sizeof buf), buf);
    answer("protocol", WSAAsyncGetProtoByName(h, WM_APP + 1, "udp", buf, sizeof buf), buf);
    answer("protocol by number", WSAAsyncGetProtoByNumber(h, WM_APP + 1, 6, buf, sizeof buf), buf);
    answer("no such service", WSAAsyncGetServByName(h, WM_APP + 1, "nosuch", "tcp", buf, sizeof buf), buf);
    answer("no window", WSAAsyncGetHostByAddr(NULL, WM_APP + 1, (char *)&lo, 4, AF_INET, buf, sizeof buf), buf);
    printf("cancel none: %d", WSACancelAsyncRequest((HANDLE)(ULONG_PTR)0x7777));
    printf(" error %d\n", WSAGetLastError());

    printf("-- sending ends\n");
    l = socket(AF_INET, SOCK_STREAM, 0);
    a.sin_family = AF_INET;
    a.sin_port = 0;
    a.sin_addr.s_addr = lo;
    bind(l, (SOCKADDR *)&a, sizeof a);
    n = sizeof a;
    getsockname(l, (SOCKADDR *)&a, &n);
    listen(l, 1);
    s = socket(AF_INET, SOCK_STREAM, 0);
    r = WSASendDisconnect(s, NULL);
    printf("not connected: %d error %d\n", r, WSAGetLastError());
    connect(s, (SOCKADDR *)&a, sizeof a);
    t = accept(l, NULL, NULL);
    r = WSASendDisconnect(s, NULL);
    printf("connected: %d\n", r);
    printf("the other end reads %d\n", recv(t, buf, 10, 0));
    r = WSARecvDisconnect(t, NULL);
    printf("receiving ends: %d\n", r);
    r = send(s, "x", 1, 0);
    printf("send: %d error %d\n", r, WSAGetLastError());
    closesocket(s);
    closesocket(t);
    closesocket(l);
    r = WSASendDisconnect(s, NULL);
    printf("closed: %d error %d\n", r, WSAGetLastError());

    printf("-- names\n");
    r = GetAddrInfoExCancel(&none);
    printf("cancel nothing: %d\n", r);
    r = GetAddrInfoExCancel(NULL);
    printf("cancel no pointer: %d\n", r);
    gethostname(name8, sizeof name8);
    r = GetHostNameW(name, 300);
    sprintf(buf, "%ls", name);
    printf("host name: %d the same %d\n", r, !strcmp(buf, name8));
    r = GetHostNameW(name, 1);
    printf("too short: %d error %d\n", r, WSAGetLastError());
    WSACleanup();
    return 0;
}
