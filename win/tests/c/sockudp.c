/* UDP on 127.0.0.1: sendto and recvfrom with the sender's address, the
   boundaries of datagrams, a datagram larger than the buffer
   (WSAEMSGSIZE, the part that fits, the rest dropped), empty datagrams,
   MSG_PEEK, FIONREAD, connected UDP (send, recv, getpeername, others'
   datagrams), a datagram to a port nobody has (WSAECONNRESET on the next
   receive), broadcasts without SO_BROADCAST, the largest datagram, and
   the errors of each call. Compared with Windows. */
// libs: ws2_32
#include "helpers/sock.h"

int main(void)
{
    start();
    SOCKET a = socket(AF_INET, SOCK_DGRAM, 0), b = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in la = loop_addr(0), from, to;
    char buf[2048];
    int len;
    SHOW("recvfrom on an unbound socket", recvfrom(a, buf, sizeof buf, 0, NULL, NULL));
    bind(a, (struct sockaddr *)&la, sizeof la);
    to = loop_addr(port_of(a));
    SHOW("sendto from an unbound socket", sendto(b, "first", 5, 0, (struct sockaddr *)&to, sizeof to));
    printf("  it got a port: %d\n", port_of(b) != 0);
    SHOW("sendto 0 bytes", sendto(b, "", 0, 0, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto 6", sendto(b, "second", 6, 0, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto 26", sendto(b, "abcdefghijklmnopqrstuvwxyz", 26, 0, (struct sockaddr *)&to, sizeof to));
    Sleep(100);
    u_long n = 0;
    ioctlsocket(a, FIONREAD, &n);
    printf("FIONREAD with four datagrams: %lu\n", n);
    len = sizeof from;
    memset(buf, 0, sizeof buf);
    SHOW("recvfrom", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&from, &len));
    printf("  [%s] from the sender's port %d, %s, length %d\n", buf, ntohs(from.sin_port) == port_of(b), addr_text(&from, 0), len);
    SHOW("recvfrom the empty datagram", recvfrom(a, buf, sizeof buf, 0, NULL, NULL));
    memset(buf, 0, sizeof buf);
    SHOW("recv peek 3", recv(a, buf, 3, MSG_PEEK));
    printf("  [%s]\n", buf);
    memset(buf, 0, sizeof buf);
    SHOW("recv peek", recv(a, buf, sizeof buf, MSG_PEEK));
    printf("  [%s]\n", buf);
    memset(buf, 0, sizeof buf);
    SHOW("recv", recv(a, buf, sizeof buf, 0));
    printf("  [%s]\n", buf);
    memset(buf, 0, sizeof buf);
    len = sizeof from;
    memset(&from, 0, sizeof from);
    SHOW("recvfrom 10 of 26", recvfrom(a, buf, 10, 0, (struct sockaddr *)&from, &len));
    printf("  [%s], address filled %d, length %d\n", buf, from.sin_family == AF_INET && ntohs(from.sin_port) == port_of(b), len);
    ioctlsocket(a, FIONREAD, &n);
    printf("FIONREAD after: %lu\n", n);

    /* recvfrom's address arguments. */
    sendto(b, "x", 1, 0, (struct sockaddr *)&to, sizeof to);
    sendto(b, "y", 1, 0, (struct sockaddr *)&to, sizeof to);
    sendto(b, "z", 1, 0, (struct sockaddr *)&to, sizeof to);
    Sleep(100);
    len = 8;
    SHOW("recvfrom with an address length of 8", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&from, &len));
    len = sizeof from;
    SHOW("recvfrom with a length but no address", recvfrom(a, buf, sizeof buf, 0, NULL, &len));
    SHOW("recvfrom with an address but no length", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&from, NULL));
    len = 64;
    struct sockaddr_storage ss;
    SHOW("recvfrom with a long address buffer", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&ss, &len));
    printf("  length %d\n", len);

    /* sendto's errors. */
    SHOW("sendto with a short address", sendto(b, "x", 1, 0, (struct sockaddr *)&to, 8));
    SHOW("sendto with no address", sendto(b, "x", 1, 0, NULL, sizeof to));
    SHOW("send with no address on an unconnected socket", send(b, "x", 1, 0));
    struct sockaddr_in zero = loop_addr(0);
    SHOW("sendto port 0", sendto(b, "x", 1, 0, (struct sockaddr *)&zero, sizeof zero));
    zero = loop_addr(port_of(a));
    zero.sin_addr.s_addr = 0;
    SHOW("sendto 0.0.0.0", sendto(b, "x", 1, 0, (struct sockaddr *)&zero, sizeof zero));
    struct sockaddr_in bc = loop_addr(9);
    bc.sin_addr.s_addr = INADDR_BROADCAST;
    SHOW("sendto 255.255.255.255 without SO_BROADCAST", sendto(b, "x", 1, 0, (struct sockaddr *)&bc, sizeof bc));
    bc.sin_family = AF_INET6;
    SHOW("sendto with family AF_INET6", sendto(b, "x", 1, 0, (struct sockaddr *)&bc, sizeof bc));
    static char huge[70000];
    SHOW("sendto 65507", sendto(b, huge, 65507, 0, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto 65508", sendto(b, huge, 65508, 0, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto 70000", sendto(b, huge, 70000, 0, (struct sockaddr *)&to, sizeof to));
    Sleep(100);
    len = sizeof from;
    SHOW("recvfrom the largest", recvfrom(a, huge, sizeof huge, 0, (struct sockaddr *)&from, &len));
    SHOW("sendto with a bad flag", sendto(b, "x", 1, 0x4000, (struct sockaddr *)&to, sizeof to));
    SHOW("sendto with MSG_OOB", sendto(b, "x", 1, MSG_OOB, (struct sockaddr *)&to, sizeof to));
    SHOW("recvfrom with MSG_OOB", recvfrom(a, buf, sizeof buf, MSG_OOB, NULL, NULL));
    SHOW("recvfrom with MSG_WAITALL", recvfrom(a, buf, sizeof buf, MSG_WAITALL, NULL, NULL));

    /* A port nobody has: Windows reports the ICMP error on the next
       receive. */
    SOCKET gone = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in g = loop_addr(0);
    bind(gone, (struct sockaddr *)&g, sizeof g);
    g = loop_addr(port_of(gone));
    closesocket(gone);
    SOCKET c = socket(AF_INET, SOCK_DGRAM, 0);
    SHOW("sendto a closed port", sendto(c, "lost", 4, 0, (struct sockaddr *)&g, sizeof g));
    Sleep(200);
    u_long nb = 1;
    ioctlsocket(c, FIONBIO, &nb);
    len = sizeof from;
    memset(&from, 0, sizeof from);
    SHOW("recvfrom after it", recvfrom(c, buf, sizeof buf, 0, (struct sockaddr *)&from, &len));
    printf("  address filled: %d\n", from.sin_family == AF_INET);
    SHOW("recvfrom again", recvfrom(c, buf, sizeof buf, 0, NULL, NULL));
    SHOW("sendto the closed port again", sendto(c, "lost", 4, 0, (struct sockaddr *)&g, sizeof g));
    SHOW("sendto the closed port a third time", sendto(c, "lost", 4, 0, (struct sockaddr *)&g, sizeof g));
    Sleep(200);
    SHOW("recvfrom after two", recvfrom(c, buf, sizeof buf, 0, NULL, NULL));
    SHOW("recvfrom again", recvfrom(c, buf, sizeof buf, 0, NULL, NULL));
    closesocket(c);

    /* Connected UDP. */
    c = socket(AF_INET, SOCK_DGRAM, 0);
    len = sizeof from;
    SHOW("getpeername before connect", getpeername(c, (struct sockaddr *)&from, &len));
    SHOW("connect", connect(c, (struct sockaddr *)&to, sizeof to));
    len = sizeof from;
    SHOW("getpeername", getpeername(c, (struct sockaddr *)&from, &len));
    printf("  %s, the port given %d\n", addr_text(&from, 0), ntohs(from.sin_port) == port_of(a));
    SHOW("send", send(c, "connected", 9, 0));
    struct sockaddr_in back = loop_addr(port_of(c));
    sendto(a, "reply", 5, 0, (struct sockaddr *)&back, sizeof back);
    sendto(b, "stranger", 8, 0, (struct sockaddr *)&back, sizeof back);
    Sleep(100);
    memset(buf, 0, sizeof buf);
    SHOW("recv on the connected socket", recv(c, buf, sizeof buf, 0));
    printf("  [%s]\n", buf);
    ioctlsocket(c, FIONBIO, &nb);
    SHOW("recv again (the stranger's is not delivered)", recv(c, buf, sizeof buf, 0));
    memset(buf, 0, sizeof buf);
    len = sizeof from;
    SHOW("recvfrom at the other end", recvfrom(a, buf, sizeof buf, 0, (struct sockaddr *)&from, &len));
    printf("  [%s]\n", buf);
    SHOW("sendto on a connected socket, another address", sendto(c, "x", 1, 0, (struct sockaddr *)&back, sizeof back));
    SHOW("connect to another address", connect(c, (struct sockaddr *)&back, sizeof back));
    struct sockaddr_in unspec;
    memset(&unspec, 0, sizeof unspec);
    SHOW("connect to AF_UNSPEC", connect(c, (struct sockaddr *)&unspec, sizeof unspec));
    len = sizeof from;
    SHOW("getpeername after", getpeername(c, (struct sockaddr *)&from, &len));
    SHOW("shutdown send", shutdown(c, SD_SEND));
    SHOW("sendto after shutdown", sendto(c, "x", 1, 0, (struct sockaddr *)&to, sizeof to));
    closesocket(c);

    /* Datagrams queued then the socket closed with them unread. */
    sendto(b, "unread", 6, 0, (struct sockaddr *)&to, sizeof to);
    SHOW("closesocket with a datagram unread", closesocket(a));
    SHOW("sendto to it after", sendto(b, "x", 1, 0, (struct sockaddr *)&to, sizeof to));
    closesocket(b);
    WSACleanup();
    return 0;
}
