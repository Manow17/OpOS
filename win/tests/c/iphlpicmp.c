/* iphlpapi's echo and change notification, for what does not depend on
   the host's adapters: IcmpSendEcho, IcmpSendEcho2 (waiting, with an
   event, with an APC) and Icmp6SendEcho2 to 127.0.0.1, 127.1.2.3 and
   ::1, the replies (address, status, data, TTL), the reply-buffer rules
   and the errors, IcmpParseReplies and Icmp6ParseReplies; and
   NotifyIpInterfaceChange's initial notification, its errors and
   CancelMibChangeNotify2. Round trips to loopback take under 10 ms. */
// libs: iphlpapi ws2_32
#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>
#include <icmpapi.h>
#include <stdio.h>
#include <string.h>

static char data[1500];
static unsigned char reply[2048];

static void show4(const char *what, DWORD r, DWORD e, int size)
{
    printf("%s: %lu", what, r);
    if (r == 0)
        printf(", error %lu", e);
    ICMP_ECHO_REPLY *p = (ICMP_ECHO_REPLY *)reply;
    if (r) {
        char a[32];
        inet_ntop(AF_INET, &p->Address, a, sizeof a);
        printf(", from %s status %lu rtt under 10 ms: %s size %u reserved %u data %s ttl %u tos %u flags %u options %u",
               a, p->Status, p->RoundTripTime < 10 ? "yes" : "no", p->DataSize, p->Reserved,
               p->Data == reply + sizeof *p ? "after the reply" : p->Data ? "elsewhere" : "NULL", p->Options.Ttl, p->Options.Tos, p->Options.Flags,
               p->Options.OptionsSize);
        if (p->Data && p->DataSize == size)
            printf(", same data: %s", !memcmp(p->Data, data, size) ? "yes" : "no");
    }
    printf("\n");
}

static void echo(const char *what, HANDLE h, const char *to, int size, IP_OPTION_INFORMATION *o, int reply_size, DWORD timeout)
{
    IN_ADDR a;
    inet_pton(AF_INET, to, &a);
    memset(reply, 0xCC, sizeof reply);
    SetLastError(0);
    DWORD r = IcmpSendEcho(h, a.S_un.S_addr, data, (WORD)size, o, reply_size ? reply : NULL, reply_size, timeout);
    DWORD e = GetLastError();
    show4(what, r, e, size);
    if (r == 0 && reply_size >= (int)sizeof(ICMP_ECHO_REPLY))
        printf("  status written: %lu\n", ((ICMP_ECHO_REPLY *)reply)->Status);
}

static void show6(const char *what, DWORD r, DWORD e, int size)
{
    printf("%s: %lu", what, r);
    if (r == 0)
        printf(", error %lu", e);
    ICMPV6_ECHO_REPLY *p = (ICMPV6_ECHO_REPLY *)reply;
    if (r) {
        char a[64];
        inet_ntop(AF_INET6, p->Address.sin6_addr, a, sizeof a);
        printf(", from %s scope %lu port %u flow %lu status %lu rtt under 10 ms: %s", a, p->Address.sin6_scope_id, p->Address.sin6_port,
               p->Address.sin6_flowinfo, p->Status, p->RoundTripTime < 10 ? "yes" : "no");
        printf(", same data after the reply: %s", !memcmp(reply + sizeof *p, data, size) ? "yes" : "no");
    }
    printf("\n");
}

static void echo6(const char *what, HANDLE h, const char *from, const char *to, int size, int reply_size)
{
    struct sockaddr_in6 s, d;
    memset(&s, 0, sizeof s);
    memset(&d, 0, sizeof d);
    s.sin6_family = d.sin6_family = AF_INET6;
    if (from)
        inet_pton(AF_INET6, from, &s.sin6_addr);
    inet_pton(AF_INET6, to, &d.sin6_addr);
    memset(reply, 0xCC, sizeof reply);
    SetLastError(0);
    DWORD r = Icmp6SendEcho2(h, NULL, NULL, NULL, &s, &d, data, (WORD)size, NULL, reply, reply_size, 1000);
    DWORD e = GetLastError();
    show6(what, r, e, size);
}

static int apc_calls;
static void WINAPI on_reply(void *ctx, void *iosb, ULONG reserved)
{
    (void)iosb;
    (void)reserved;
    apc_calls++;
    printf("  APC: context %s\n", ctx == (void *)0x1234 ? "ours" : "another");
}

static int calls[4];
static DWORD caller;
static void WINAPI on_change(void *ctx, MIB_IPINTERFACE_ROW *row, MIB_NOTIFICATION_TYPE type)
{
    int k = (int)(INT_PTR)ctx;
    calls[k]++;
    printf("  callback %d: row %s type %d, on the calling thread: %s\n", k, row ? "given" : "NULL", type, GetCurrentThreadId() == caller ? "yes" : "no");
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    WSADATA wsa;
    WSAStartup(MAKEWORD(2, 2), &wsa);
    for (int i = 0; i < (int)sizeof data; i++)
        data[i] = (char)('a' + i % 23);

    printf("== IcmpSendEcho\n");
    HANDLE h = IcmpCreateFile();
    printf("IcmpCreateFile: %s\n", h == INVALID_HANDLE_VALUE ? "INVALID_HANDLE_VALUE" : "a handle");
    echo("127.0.0.1, 32 bytes", h, "127.0.0.1", 32, NULL, sizeof reply, 1000);
    echo("127.1.2.3, 32 bytes", h, "127.1.2.3", 32, NULL, sizeof reply, 1000);
    echo("127.0.0.1, no data", h, "127.0.0.1", 0, NULL, sizeof reply, 1000);
    echo("127.0.0.1, 1472 bytes", h, "127.0.0.1", 1472, NULL, sizeof reply, 1000);
    IP_OPTION_INFORMATION o;
    memset(&o, 0, sizeof o);
    o.Ttl = 5;
    o.Flags = IP_FLAG_DF;
    echo("127.0.0.1, TTL 5 and DF", h, "127.0.0.1", 32, &o, sizeof reply, 1000);
    echo("reply buffer 39 bytes", h, "127.0.0.1", 32, NULL, 39, 1000);
    echo("reply buffer 40 bytes", h, "127.0.0.1", 32, NULL, 40, 1000);
    echo("reply buffer 71 bytes", h, "127.0.0.1", 32, NULL, 71, 1000);
    echo("reply buffer 72 bytes", h, "127.0.0.1", 32, NULL, 72, 1000);
    echo("1500 bytes, reply buffer 100", h, "127.0.0.1", 1500, NULL, 100, 1000);
    echo("no reply buffer", h, "127.0.0.1", 32, NULL, 0, 1000);
    echo("timeout 0", h, "127.0.0.1", 32, NULL, sizeof reply, 0);
    echo("to 0.0.0.0", h, "0.0.0.0", 32, NULL, sizeof reply, 1000);
    {
        memset(reply, 0, sizeof reply);
        SetLastError(0);
        DWORD r = IcmpSendEcho(h, htonl(INADDR_LOOPBACK), NULL, 0, NULL, reply, sizeof reply, 1000);
        DWORD e = GetLastError();
        show4("no data pointer, size 0", r, e, 0);
        SetLastError(0);
        r = IcmpSendEcho(h, htonl(INADDR_LOOPBACK), NULL, 5, NULL, reply, sizeof reply, 1000);
        e = GetLastError();
        show4("no data pointer, size 5", r, e, 0);
        SetLastError(0);
        r = IcmpSendEcho(INVALID_HANDLE_VALUE, htonl(INADDR_LOOPBACK), data, 32, NULL, reply, sizeof reply, 1000);
        e = GetLastError();
        show4("an invalid handle", r, e, 32);
        SetLastError(0);
        r = IcmpSendEcho(NULL, htonl(INADDR_LOOPBACK), data, 32, NULL, reply, sizeof reply, 1000);
        e = GetLastError();
        show4("a null handle", r, e, 32);
    }

    printf("== IcmpSendEcho2\n");
    HANDLE ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    memset(reply, 0xCC, sizeof reply);
    SetLastError(0);
    DWORD r = IcmpSendEcho2(h, ev, NULL, NULL, htonl(INADDR_LOOPBACK), data, 32, NULL, reply, sizeof reply, 1000);
    DWORD e = GetLastError();
    printf("with an event: %lu, error %lu\n", r, e);
    DWORD w = WaitForSingleObject(ev, 2000);
    printf("the event: %s\n", w == WAIT_OBJECT_0 ? "set" : "not set");
    r = IcmpParseReplies(reply, sizeof reply);
    show4("IcmpParseReplies", r, GetLastError(), 32);
    ResetEvent(ev);
    SetLastError(0);
    r = IcmpSendEcho2(h, ev, NULL, NULL, htonl(INADDR_LOOPBACK), data, 32, NULL, reply, 10, 1000);
    e = GetLastError();
    printf("with an event, reply buffer 10: %lu, error %lu\n", r, e);
    memset(reply, 0xCC, sizeof reply);
    SetLastError(0);
    r = IcmpSendEcho2(h, NULL, (FARPROC)on_reply, (void *)0x1234, htonl(INADDR_LOOPBACK), data, 32, NULL, reply, sizeof reply, 1000);
    e = GetLastError();
    printf("with an APC: %lu, error %lu\n", r, e);
    for (int i = 0; i < 20 && !apc_calls; i++)
        SleepEx(100, TRUE);
    printf("APC calls: %d\n", apc_calls);
    r = IcmpParseReplies(reply, sizeof reply);
    show4("IcmpParseReplies", r, GetLastError(), 32);
    SetLastError(0);
    r = IcmpParseReplies(NULL, 0);
    e = GetLastError();
    printf("IcmpParseReplies(NULL): %lu, error %lu\n", r, e);
    memset(reply, 0, sizeof reply);
    SetLastError(0);
    r = IcmpParseReplies(reply, sizeof reply);
    e = GetLastError();
    printf("IcmpParseReplies(zeroes): %lu, error %lu\n", r, e);
    SetLastError(0);
    r = IcmpSendEcho2(h, NULL, NULL, NULL, htonl(INADDR_LOOPBACK), data, 32, NULL, reply, sizeof reply, 1000);
    e = GetLastError();
    show4("waiting", r, e, 32);
    printf("IcmpCloseHandle: %d\n", IcmpCloseHandle(h));

    printf("== Icmp6SendEcho2\n");
    HANDLE h6 = Icmp6CreateFile();
    printf("Icmp6CreateFile: %s\n", h6 == INVALID_HANDLE_VALUE ? "INVALID_HANDLE_VALUE" : "a handle");
    echo6("::1, 32 bytes", h6, NULL, "::1", 32, sizeof reply);
    echo6("::1 from ::1", h6, "::1", "::1", 32, sizeof reply);
    echo6("::1 from ::2", h6, "::2", "::1", 32, sizeof reply);
    echo6("::1, no data", h6, NULL, "::1", 0, sizeof reply);
    echo6("reply buffer 35", h6, NULL, "::1", 32, 35);
    echo6("reply buffer 36", h6, NULL, "::1", 32, 36);
    echo6("reply buffer 67", h6, NULL, "::1", 32, 67);
    echo6("reply buffer 68", h6, NULL, "::1", 32, 68);
    {
        struct sockaddr_in6 s, d;
        memset(&s, 0, sizeof s);
        memset(&d, 0, sizeof d);
        s.sin6_family = AF_INET;
        d.sin6_family = AF_INET6;
        d.sin6_addr = in6addr_loopback;
        SetLastError(0);
        r = Icmp6SendEcho2(h6, NULL, NULL, NULL, &s, &d, data, 32, NULL, reply, sizeof reply, 1000);
        e = GetLastError();
        show6("a source of family AF_INET", r, e, 32);
        ResetEvent(ev);
        SetLastError(0);
        r = Icmp6SendEcho2(h6, ev, NULL, NULL, &s, &d, data, 32, NULL, reply, sizeof reply, 1000);
        e = GetLastError();
        printf("with an event: %lu, error %lu\n", r, e);
        w = WaitForSingleObject(ev, 2000);
        printf("the event: %s\n", w == WAIT_OBJECT_0 ? "set" : "not set");
        r = Icmp6ParseReplies(reply, sizeof reply);
        printf("Icmp6ParseReplies: %lu\n", r);
        HANDLE h4 = IcmpCreateFile();
        SetLastError(0);
        r = Icmp6SendEcho2(h4, NULL, NULL, NULL, &s, &d, data, 32, NULL, reply, sizeof reply, 1000);
        e = GetLastError();
        printf("an IPv4 handle: %lu, error %lu\n", r, e);
        SetLastError(0);
        r = IcmpSendEcho2(h6, NULL, NULL, NULL, htonl(INADDR_LOOPBACK), data, 32, NULL, reply, sizeof reply, 1000);
        e = GetLastError();
        printf("IcmpSendEcho2 on an IPv6 handle: %lu, error %lu\n", r, e);
        IcmpCloseHandle(h4);
    }
    IcmpCloseHandle(h6);
    CloseHandle(ev);

    printf("== NotifyIpInterfaceChange\n");
    caller = GetCurrentThreadId();
    HANDLE n0 = NULL, n1 = NULL, n2 = NULL, n3 = (HANDLE)0x55;
    e = NotifyIpInterfaceChange(AF_UNSPEC, on_change, (void *)0, TRUE, &n0);
    printf("AF_UNSPEC, initial: %lu, handle %s, calls %d\n", e, n0 ? "given" : "NULL", calls[0]);
    e = NotifyIpInterfaceChange(AF_INET, on_change, (void *)1, TRUE, &n1);
    printf("AF_INET, initial: %lu, calls %d\n", e, calls[1]);
    e = NotifyIpInterfaceChange(AF_INET6, on_change, (void *)2, FALSE, &n2);
    printf("AF_INET6, no initial: %lu, calls %d\n", e, calls[2]);
    e = NotifyIpInterfaceChange(99, on_change, (void *)3, TRUE, &n3);
    printf("family 99: %lu, calls %d, handle %s\n", e, calls[3], n3 == (HANDLE)0x55 ? "untouched" : n3 ? "set" : "NULL");
    printf("CancelMibChangeNotify2: %lu %lu %lu\n", CancelMibChangeNotify2(n0), CancelMibChangeNotify2(n1), CancelMibChangeNotify2(n2));
    printf("CancelMibChangeNotify2(NULL): %lu\n", CancelMibChangeNotify2(NULL));
    return 0;
}
