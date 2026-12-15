/* OPOS-METRIC winsock_loopback: a C program's MB a second over a TCP
   connection on 127.0.0.1 (one thread sending in 64 KiB pieces, another
   receiving), and its round trips of one byte over TCP (TCP_NODELAY) and
   UDP. The harness takes the OPOS-METRIC lines out before comparing, and
   reports Windows's figures beside OpOS's (for scale, not compared). */
// libs: ws2_32
#include "helpers/sock.h"

#define TOTAL (32LL << 20)

static SOCKET rx;
static long long received;

static DWORD WINAPI receiver(void *arg)
{
    (void)arg;
    static char buf[65536];
    int n;
    while ((n = recv(rx, buf, sizeof buf, 0)) > 0)
        received += n;
    return 0;
}

static double seconds(LARGE_INTEGER a, LARGE_INTEGER b)
{
    LARGE_INTEGER f;
    QueryPerformanceFrequency(&f);
    return (double)(b.QuadPart - a.QuadPart) / (double)f.QuadPart;
}

int main(void)
{
    start();
    SOCKET l = listener(1), c, d;
    d = connect_pair(l, &c);

    /* Throughput. */
    static char buf[65536];
    memset(buf, 'w', sizeof buf);
    rx = d;
    LARGE_INTEGER t0, t1;
    QueryPerformanceCounter(&t0);
    HANDLE th = CreateThread(NULL, 0, receiver, NULL, 0, NULL);
    long long sent = 0;
    while (sent < TOTAL) {
        int n = send(c, buf, sizeof buf, 0);
        if (n <= 0)
            break;
        sent += n;
    }
    shutdown(c, SD_SEND);
    WaitForSingleObject(th, INFINITE);
    QueryPerformanceCounter(&t1);
    CloseHandle(th);
    double s = seconds(t0, t1);
    printf("TCP: sent and received all: %d\n", sent == TOTAL && received == TOTAL);
    fprintf(stdout, "OPOS-METRIC winsock_loopback tcp_mb_s=%.1f bytes=%lld seconds=%.3f\n", (double)received / s / 1e6, received, s);
    closesocket(c);
    closesocket(d);

    /* TCP round trips. */
    d = connect_pair(l, &c);
    BOOL yes = TRUE;
    setsockopt(c, IPPROTO_TCP, TCP_NODELAY, (char *)&yes, sizeof yes);
    setsockopt(d, IPPROTO_TCP, TCP_NODELAY, (char *)&yes, sizeof yes);
    const int rounds = 2000;
    int ok = 1;
    QueryPerformanceCounter(&t0);
    for (int i = 0; i < rounds && ok; i++) {
        char b = (char)i, e;
        ok = send(c, &b, 1, 0) == 1 && recv(d, &e, 1, 0) == 1 && send(d, &e, 1, 0) == 1 && recv(c, &b, 1, 0) == 1 && b == (char)i;
    }
    QueryPerformanceCounter(&t1);
    printf("TCP round trips: all came back: %d\n", ok);
    fprintf(stdout, "OPOS-METRIC winsock_loopback tcp_rtt_us=%.1f rounds=%d\n", seconds(t0, t1) * 1e6 / rounds, rounds);
    closesocket(c);
    closesocket(d);

    /* UDP round trips. */
    SOCKET u1 = socket(AF_INET, SOCK_DGRAM, 0), u2 = socket(AF_INET, SOCK_DGRAM, 0);
    struct sockaddr_in a = loop_addr(0);
    bind(u1, (struct sockaddr *)&a, sizeof a);
    bind(u2, (struct sockaddr *)&a, sizeof a);
    struct sockaddr_in to1 = loop_addr(port_of(u1)), to2 = loop_addr(port_of(u2));
    connect(u1, (struct sockaddr *)&to2, sizeof to2);
    connect(u2, (struct sockaddr *)&to1, sizeof to1);
    ok = 1;
    QueryPerformanceCounter(&t0);
    for (int i = 0; i < rounds && ok; i++) {
        char b[32] = {(char)i}, e[32];
        ok = send(u1, b, sizeof b, 0) == 32 && recv(u2, e, sizeof e, 0) == 32 && send(u2, e, sizeof e, 0) == 32 && recv(u1, b, sizeof b, 0) == 32 && b[0] == (char)i;
    }
    QueryPerformanceCounter(&t1);
    printf("UDP round trips: all came back: %d\n", ok);
    fprintf(stdout, "OPOS-METRIC winsock_loopback udp_rtt_us=%.1f rounds=%d\n", seconds(t0, t1) * 1e6 / rounds, rounds);
    closesocket(u1);
    closesocket(u2);
    closesocket(l);
    WSACleanup();
    return 0;
}
