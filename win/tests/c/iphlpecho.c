/* Echo requests that fail after IcmpSendEcho2 and Icmp6SendEcho2 have
   returned (with an event): what the call says, whether the event comes,
   and what IcmpParseReplies and Icmp6ParseReplies then find in the reply
   buffer. The request is from a source address the computer does not
   have, to loopback. */
// libs: iphlpapi ws2_32
#include <winsock2.h>
#include <ws2tcpip.h>
#include <iphlpapi.h>
#include <icmpapi.h>
#include <stdio.h>
#include <string.h>

static char data[32];
static unsigned char reply[1024];

int main(void)
{
    WSADATA wd;
    WSAStartup(MAKEWORD(2, 2), &wd);
    memset(data, 'e', sizeof data);
    HANDLE ev = CreateEventW(NULL, FALSE, FALSE, NULL);

    HANDLE h = IcmpCreateFile();
    IN_ADDR src, dst;
    inet_pton(AF_INET, "10.99.99.99", &src);
    inet_pton(AF_INET, "127.0.0.1", &dst);
    memset(reply, 0xCC, sizeof reply);
    SetLastError(0);
    DWORD r = IcmpSendEcho2Ex(h, ev, NULL, NULL, src.S_un.S_addr, dst.S_un.S_addr, data, sizeof data, NULL, reply, sizeof reply, 1000);
    DWORD e = GetLastError();
    printf("IcmpSendEcho2Ex from a source not ours: %lu, error %lu\n", r, e);
    if (r == 0 && e == ERROR_IO_PENDING) {
        printf("  the event: %s\n", WaitForSingleObject(ev, 5000) == WAIT_OBJECT_0 ? "set" : "not set");
        SetLastError(0);
        r = IcmpParseReplies(reply, sizeof reply);
        e = GetLastError();
        printf("  IcmpParseReplies: %lu, error %lu, status %lu\n", r, e, ((ICMP_ECHO_REPLY *)reply)->Status);
    }
    IcmpCloseHandle(h);

    h = Icmp6CreateFile();
    struct sockaddr_in6 s6, d6;
    memset(&s6, 0, sizeof s6);
    memset(&d6, 0, sizeof d6);
    s6.sin6_family = d6.sin6_family = AF_INET6;
    inet_pton(AF_INET6, "fd00:99::99", &s6.sin6_addr);
    inet_pton(AF_INET6, "::1", &d6.sin6_addr);
    memset(reply, 0xCC, sizeof reply);
    SetLastError(0);
    r = Icmp6SendEcho2(h, ev, NULL, NULL, &s6, &d6, data, sizeof data, NULL, reply, sizeof reply, 1000);
    e = GetLastError();
    printf("Icmp6SendEcho2 from a source not ours: %lu, error %lu\n", r, e);
    if (r == 0 && e == ERROR_IO_PENDING) {
        printf("  the event: %s\n", WaitForSingleObject(ev, 5000) == WAIT_OBJECT_0 ? "set" : "not set");
        SetLastError(0);
        r = Icmp6ParseReplies(reply, sizeof reply);
        e = GetLastError();
        printf("  Icmp6ParseReplies: %lu, error %lu, status %lu\n", r, e, ((ICMPV6_ECHO_REPLY *)reply)->Status);
    }
    IcmpCloseHandle(h);
    CloseHandle(ev);
    WSACleanup();
    return 0;
}
