/* Drives echoserv (net/tests/apps/echoserv.c), the echo server on a
   completion port, from outside: 16 clients at once, each sending 30
   messages of 1 to 16,000 bytes and checking every echo; one client
   streaming 2 MiB while it reads the echo back; one that resets its
   connection; then the same server on ::1 with two clients. Each client
   half-closes at the end and must see the server's close after the last
   echoed byte. The same client also talks to the harness's TCP echo
   service on the host (netsvc.txt). Prints each client's result in
   order, and what the server says. */
// app: echoserv
// libs: ws2_32
#include "helpers/netdrive.h"

#define CLIENTS 16
#define MESSAGES 30

typedef struct {
    struct sockaddr_storage at;
    int at_len;
    int index;
    const char *greeting; /* a first line the service does not echo */
    unsigned long long bytes;
    char result[160];
} Client;

static unsigned char pattern(size_t k, int seed)
{
    return (unsigned char)((k * 131 + seed * 7) ^ (k >> 8));
}

static int send_all(SOCKET s, const char *p, int n)
{
    while (n > 0) {
        int k = send(s, p, n, 0);
        if (k <= 0)
            return -1;
        p += k;
        n -= k;
    }
    return 0;
}

static int recv_all(SOCKET s, char *p, int n)
{
    while (n > 0) {
        int k = recv(s, p, n, 0);
        if (k <= 0)
            return -1;
        p += k;
        n -= k;
    }
    return 0;
}

static SOCKET dial(Client *c)
{
    SOCKET s = socket(c->at.ss_family, SOCK_STREAM, IPPROTO_TCP);
    if (s == INVALID_SOCKET || connect(s, (struct sockaddr *)&c->at, c->at_len) != 0) {
        snprintf(c->result, sizeof c->result, "connect failed: error %d", WSAGetLastError());
        if (s != INVALID_SOCKET)
            closesocket(s);
        return INVALID_SOCKET;
    }
    if (c->greeting && send_all(s, c->greeting, (int)strlen(c->greeting)) != 0) {
        snprintf(c->result, sizeof c->result, "greeting failed: error %d", WSAGetLastError());
        closesocket(s);
        return INVALID_SOCKET;
    }
    return s;
}

/* After its half close, the client must see the server's: nothing more. */
static void end(Client *c, SOCKET s, const char *what)
{
    char b[16];
    shutdown(s, SD_SEND);
    int k = recv(s, b, sizeof b, 0);
    if (k == 0)
        snprintf(c->result, sizeof c->result, "%s, %llu bytes, then the server's close", what, c->bytes);
    else
        snprintf(c->result, sizeof c->result, "%s, then recv gave %d (error %d) instead of the close", what, k, WSAGetLastError());
    closesocket(s);
}

static DWORD WINAPI messages(void *arg)
{
    Client *c = arg;
    SOCKET s = dial(c);
    if (s == INVALID_SOCKET)
        return 0;
    char *out = malloc(16000), *in = malloc(16000);
    for (int m = 0; m < MESSAGES; m++) {
        int n = 1 + (int)(((unsigned)(m * 7919 + c->index * 104729)) % 16000u);
        for (int i = 0; i < n; i++)
            out[i] = (char)pattern(i, m + c->index);
        if (send_all(s, out, n) != 0 || recv_all(s, in, n) != 0) {
            snprintf(c->result, sizeof c->result, "message %d failed: error %d", m, WSAGetLastError());
            closesocket(s);
            free(out);
            free(in);
            return 0;
        }
        if (memcmp(in, out, n) != 0) {
            snprintf(c->result, sizeof c->result, "message %d came back changed", m);
            closesocket(s);
            free(out);
            free(in);
            return 0;
        }
        c->bytes += n;
    }
    free(out);
    free(in);
    end(c, s, "30 messages echoed");
    return 0;
}

typedef struct {
    SOCKET s;
    int total;
} Stream;

static DWORD WINAPI streamer(void *arg)
{
    Stream *st = arg;
    char *buf = malloc(65536);
    for (int at = 0; at < st->total; at += 65536) {
        for (int i = 0; i < 65536; i++)
            buf[i] = (char)pattern(at + i, 99);
        if (send_all(st->s, buf, 65536) != 0)
            break;
    }
    free(buf);
    return 0;
}

static void stream(Client *c)
{
    Stream st;
    char *buf = malloc(65536);
    st.s = dial(c);
    st.total = 2 << 20;
    if (st.s == INVALID_SOCKET)
        return;
    HANDLE t = CreateThread(NULL, 0, streamer, &st, 0, NULL);
    int got = 0, bad = -1;
    while (got < st.total) {
        int k = recv(st.s, buf, 65536, 0);
        if (k <= 0)
            break;
        for (int i = 0; i < k && bad < 0; i++)
            if ((unsigned char)buf[i] != pattern(got + i, 99))
                bad = got + i;
        got += k;
    }
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    free(buf);
    c->bytes = (unsigned long long)got;
    if (got != st.total || bad >= 0) {
        snprintf(c->result, sizeof c->result, "stream: %d of %d bytes back, first wrong byte %d", got, st.total, bad);
        closesocket(st.s);
        return;
    }
    end(c, st.s, "2 MiB streamed and echoed");
}

static void reset(Client *c)
{
    char out[100], in[100];
    SOCKET s = dial(c);
    if (s == INVALID_SOCKET)
        return;
    memset(out, 'r', sizeof out);
    if (send_all(s, out, sizeof out) != 0 || recv_all(s, in, sizeof in) != 0 || memcmp(in, out, sizeof in)) {
        snprintf(c->result, sizeof c->result, "reset: the echo failed: error %d", WSAGetLastError());
        closesocket(s);
        return;
    }
    struct linger lg = {1, 0};
    setsockopt(s, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    closesocket(s);
    c->bytes = sizeof out;
    snprintf(c->result, sizeof c->result, "100 bytes echoed, then reset");
}

static void at_port(Client *c, int family, unsigned short port)
{
    memset(&c->at, 0, sizeof c->at);
    if (family == AF_INET) {
        struct sockaddr_in *a = (struct sockaddr_in *)&c->at;
        a->sin_family = AF_INET;
        a->sin_port = htons(port);
        a->sin_addr.s_addr = htonl(INADDR_LOOPBACK);
        c->at_len = sizeof *a;
    } else {
        struct sockaddr_in6 *a = (struct sockaddr_in6 *)&c->at;
        a->sin6_family = AF_INET6;
        a->sin6_port = htons(port);
        a->sin6_addr.s6_addr[15] = 1;
        c->at_len = sizeof *a;
    }
}

int main(void)
{
    WSADATA wsa;
    Prog server;
    static Client clients[CLIENTS + 2];
    HANDLE threads[CLIENTS];
    setvbuf(stdout, NULL, _IONBF, 0);
    WSAStartup(MAKEWORD(2, 2), &wsa);

    /* IPv4: 16 clients at once, the stream, the reset. */
    nd_start(&server, "server", "echoserv", "-n 18 -w 4", 0);
    unsigned short port = nd_port(&server);
    for (int i = 0; i < CLIENTS + 2; i++) {
        at_port(&clients[i], AF_INET, port);
        clients[i].index = i;
    }
    for (int i = 0; i < CLIENTS; i++)
        threads[i] = CreateThread(NULL, 0, messages, &clients[i], 0, NULL);
    stream(&clients[CLIENTS]);
    WaitForMultipleObjects(CLIENTS, threads, TRUE, INFINITE);
    reset(&clients[CLIENTS + 1]);
    unsigned long long total = 0;
    for (int i = 0; i < CLIENTS + 2; i++) {
        printf("client %d: %s\n", i, clients[i].result);
        total += clients[i].bytes;
        if (i < CLIENTS)
            CloseHandle(threads[i]);
    }
    printf("clients sent %llu bytes\n", total);
    nd_finish(&server);

    /* IPv6: the same server on ::1. */
    nd_start(&server, "server6", "echoserv", "-a ::1 -n 2 -w 2", 0);
    port = nd_port(&server);
    for (int i = 0; i < 2; i++) {
        memset(&clients[i], 0, sizeof clients[i]);
        at_port(&clients[i], AF_INET6, port);
        clients[i].index = 50 + i;
        threads[i] = CreateThread(NULL, 0, messages, &clients[i], 0, NULL);
    }
    WaitForMultipleObjects(2, threads, TRUE, INFINITE);
    for (int i = 0; i < 2; i++) {
        printf("client6 %d: %s\n", i, clients[i].result);
        CloseHandle(threads[i]);
    }
    nd_finish(&server);

    /* The harness's echo service, with the same client. */
    char addr[64], name[256];
    unsigned tport, uport, hport;
    nd_services(addr, &tport, &uport, &hport, name);
    memset(&clients[0], 0, sizeof clients[0]);
    at_port(&clients[0], AF_INET, (unsigned short)tport);
    ((struct sockaddr_in *)&clients[0].at)->sin_addr.s_addr = inet_addr(addr);
    clients[0].index = 77;
    clients[0].greeting = "echo\n";
    messages(&clients[0]);
    printf("host's echo service: %s\n", clients[0].result);
    WSACleanup();
    return 0;
}
