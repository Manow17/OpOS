/* Against the harness's services on the host (xtask/src/netsvc.rs): its
   TCP service (echo, a source of N bytes of its pattern, a sink that
   checks them) and its UDP echo. `netsvc.txt` beside the program says
   where they are: 127.0.0.1 on Windows, the host through QEMU's user-mode
   network (10.0.2.2) in OpOS. Nothing printed depends on the address. */
// libs: ws2_32
#include "helpers/sock.h"

static struct sockaddr_in tcp_at, udp_at;

static unsigned char pattern(size_t k)
{
    return (unsigned char)((k * 31) ^ (k >> 9));
}

/* A connection to the TCP service; OpOS's interface may still be getting
   its address when the program starts, so a few seconds of retries. */
static SOCKET open_service(const char *line)
{
    for (int tries = 0; tries < 50; tries++) {
        SOCKET s = socket(AF_INET, SOCK_STREAM, 0);
        if (connect(s, (struct sockaddr *)&tcp_at, sizeof tcp_at) == 0) {
            send(s, line, (int)strlen(line), 0);
            return s;
        }
        closesocket(s);
        Sleep(200);
    }
    printf("could not reach the TCP service: %d\n", WSAGetLastError());
    return INVALID_SOCKET;
}

int main(void)
{
    start();
    char host[64];
    unsigned tport = 0, uport = 0;
    FILE *f = fopen("netsvc.txt", "r");
    if (!f || fscanf(f, "%63s %u %u", host, &tport, &uport) != 3) {
        printf("no netsvc.txt\n");
        return 1;
    }
    fclose(f);
    tcp_at = loop_addr((unsigned short)tport);
    tcp_at.sin_addr.s_addr = inet_addr(host);
    udp_at = tcp_at;
    udp_at.sin_port = htons((unsigned short)uport);

    /* Echo. */
    SOCKET s = open_service("echo\n");
    if (s == INVALID_SOCKET)
        return 1;
    SHOW("send", send(s, "hello, service", 14, 0));
    SHOW("shutdown", shutdown(s, SD_SEND));
    char buf[256];
    int got = 0, r;
    while ((r = recv(s, buf + got, (int)sizeof buf - got, 0)) > 0)
        got += r;
    printf("echo: %d bytes [%.*s], then %d\n", got, got, buf, r);
    closesocket(s);

    /* A source of 3 MB: read it all and check it. */
    s = open_service("source 3000000\n");
    static char big[65536];
    long long total = 0, wrong = -1;
    while ((r = recv(s, big, sizeof big, 0)) > 0) {
        for (int i = 0; i < r && wrong < 0; i++)
            if ((unsigned char)big[i] != pattern((size_t)total + i))
                wrong = total + i;
        total += r;
    }
    printf("source: %lld bytes, first wrong byte %lld, then %d\n", total, wrong, r);
    closesocket(s);

    /* A sink of 2 MB in sends of every size up to 64 KiB. */
    s = open_service("sink 2000000\n");
    long long sent = 0;
    int size = 1;
    while (sent < 2000000) {
        int n = size;
        if (n > 2000000 - sent)
            n = (int)(2000000 - sent);
        for (int i = 0; i < n; i++)
            big[i] = (char)pattern((size_t)sent + i);
        int w = send(s, big, n, 0);
        if (w != n) {
            printf("sink: send failed, error %d\n", WSAGetLastError());
            break;
        }
        sent += n;
        size = size * 3 + 1;
        if (size > (int)sizeof big)
            size = 7;
    }
    shutdown(s, SD_SEND);
    got = 0;
    while ((r = recv(s, buf + got, (int)sizeof buf - 1 - got, 0)) > 0)
        got += r;
    buf[got] = 0;
    printf("sink: sent %lld, the service answered [%s]\n", sent, got > 0 && buf[got - 1] == '\n' ? (buf[got - 1] = 0, buf) : buf);
    closesocket(s);

    /* UDP echo: datagrams of several sizes come back whole. */
    SOCKET u = socket(AF_INET, SOCK_DGRAM, 0);
    int ms = 3000;
    setsockopt(u, SOL_SOCKET, SO_RCVTIMEO, (char *)&ms, sizeof ms);
    int sizes[] = {0, 1, 100, 1472, 1473, 4000, 8000};
    for (size_t k = 0; k < sizeof sizes / sizeof sizes[0]; k++) {
        int n = sizes[k], ok = 0;
        for (int i = 0; i < n; i++)
            big[i] = (char)pattern((size_t)i + k);
        /* A datagram may be lost on its way: three tries. */
        for (int t = 0; t < 3 && !ok; t++) {
            sendto(u, big, n, 0, (struct sockaddr *)&udp_at, sizeof udp_at);
            struct sockaddr_in from;
            int len = sizeof from;
            static char back[65536];
            r = recvfrom(u, back, sizeof back, 0, (struct sockaddr *)&from, &len);
            if (r == n && memcmp(back, big, n) == 0 && from.sin_port == udp_at.sin_port && from.sin_addr.s_addr == udp_at.sin_addr.s_addr)
                ok = 1;
        }
        printf("UDP echo of %d bytes: %s\n", n, ok ? "came back" : "lost");
    }
    closesocket(u);
    WSACleanup();
    return 0;
}
