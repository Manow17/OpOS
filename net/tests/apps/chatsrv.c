/* chatsrv: a line-based chat server on select.

   chatsrv [-a address] [-p port] [-o]

   Listens on `address` (default 127.0.0.1) at `port` (default 0: the
   system chooses; the port is printed). One thread, non-blocking
   sockets, select for reading and, while a client has output waiting,
   for writing. The protocol is lines of text ending in "\n" ("\r\n" is
   taken too):

     NICK name     the first line: the client's name (letters, digits,
                   '-' and '_', at most 16; another client's name is
                   refused)
     /who          the names of everyone here, in the order they came
     /quit         "* bye", then the server closes the connection
     anything else is said to everyone, the sender included, as
                   "<name> text"

   Everyone else hears "* name joined", "* name left" (after /quit) or
   "* name dropped" (the connection ended without /quit). A line longer
   than 512 bytes is refused with "* line too long" and thrown away.
   With -o the server stops when its last client leaves, after at least
   one came. It logs what happens on its standard output. An ordinary
   Winsock program. */
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// libs: ws2_32

#define MAX_CLIENTS 32
#define MAX_LINE 512
#define MAX_NAME 16

typedef struct {
    SOCKET s;
    char name[MAX_NAME + 1];   /* empty until NICK */
    char in[MAX_LINE + 2];
    int in_len;
    int skipping;              /* throwing away the rest of a long line */
    char *out;
    size_t out_len, out_cap;
    int closing;               /* close once the output is sent */
    unsigned order;            /* when it came */
} Client;

static Client clients[MAX_CLIENTS];
static unsigned arrivals;
static unsigned long relayed, served;

static void put(Client *c, const char *text)
{
    size_t n = strlen(text);
    if (c->out_len + n + 1 > c->out_cap) {
        c->out_cap = (c->out_len + n + 1) * 2;
        c->out = realloc(c->out, c->out_cap);
    }
    memcpy(c->out + c->out_len, text, n);
    c->out[c->out_len + n] = '\n';
    c->out_len += n + 1;
}

static int here(void)
{
    int n = 0;
    for (int i = 0; i < MAX_CLIENTS; i++)
        n += clients[i].s != INVALID_SOCKET && clients[i].name[0];
    return n;
}

/* To everyone named, except `but` (NULL: no one). */
static void tell_all(const Client *but, const char *text)
{
    for (int i = 0; i < MAX_CLIENTS; i++)
        if (&clients[i] != but && clients[i].s != INVALID_SOCKET && clients[i].name[0] && !clients[i].closing)
            put(&clients[i], text);
}

static void drop(Client *c, int quit)
{
    char line[64];
    closesocket(c->s);
    c->s = INVALID_SOCKET;
    if (c->name[0]) {
        sprintf(line, "* %s %s", c->name, quit ? "left" : "dropped");
        tell_all(c, line);
        printf("chatsrv: %s %s (%d here)\n", c->name, quit ? "left" : "dropped", here());
    } else {
        printf("chatsrv: a client without a name went\n");
    }
    free(c->out);
    memset(c, 0, sizeof *c);
    c->s = INVALID_SOCKET;
    served++;
}

static int good_name(const char *n)
{
    size_t len = strlen(n);
    if (len == 0 || len > MAX_NAME)
        return 0;
    for (size_t i = 0; i < len; i++)
        if (!(n[i] == '-' || n[i] == '_' || (n[i] >= '0' && n[i] <= '9') || ((n[i] | 32) >= 'a' && (n[i] | 32) <= 'z')))
            return 0;
    for (int i = 0; i < MAX_CLIENTS; i++)
        if (clients[i].s != INVALID_SOCKET && !strcmp(clients[i].name, n))
            return 0;
    return 1;
}

static void line_from(Client *c, char *line)
{
    char text[MAX_LINE + 64];
    if (!c->name[0]) {
        if (strncmp(line, "NICK ", 5) != 0 || !good_name(line + 5)) {
            put(c, "* say NICK and a free name first");
            return;
        }
        strcpy(c->name, line + 5);
        c->order = arrivals++;
        sprintf(text, "* welcome %s, %d here", c->name, here());
        put(c, text);
        sprintf(text, "* %s joined", c->name);
        tell_all(c, text);
        printf("chatsrv: %s joined (%d here)\n", c->name, here());
        return;
    }
    if (!strcmp(line, "/quit")) {
        put(c, "* bye");
        c->closing = 1;
        return;
    }
    if (!strcmp(line, "/who")) {
        /* In the order they came. */
        strcpy(text, "* here:");
        for (unsigned k = 0; k < arrivals; k++)
            for (int i = 0; i < MAX_CLIENTS; i++)
                if (clients[i].s != INVALID_SOCKET && clients[i].name[0] && clients[i].order == k) {
                    strcat(text, " ");
                    strcat(text, clients[i].name);
                }
        put(c, text);
        return;
    }
    sprintf(text, "<%s> %s", c->name, line);
    tell_all(NULL, text);
    relayed++;
}

/* Reads what came; returns -1 when the connection ended. */
static int read_from(Client *c)
{
    char buf[1024];
    int n = recv(c->s, buf, sizeof buf, 0);
    if (n == 0)
        return -1;
    if (n < 0)
        return WSAGetLastError() == WSAEWOULDBLOCK ? 0 : -1;
    for (int i = 0; i < n && !c->closing; i++) {
        char ch = buf[i];
        if (ch == '\n') {
            if (c->skipping) {
                c->skipping = 0;
                continue;
            }
            if (c->in_len > 0 && c->in[c->in_len - 1] == '\r')
                c->in_len--;
            c->in[c->in_len] = 0;
            c->in_len = 0;
            line_from(c, c->in);
        } else if (c->skipping) {
            continue;
        } else if (c->in_len == MAX_LINE) {
            put(c, "* line too long");
            c->in_len = 0;
            c->skipping = 1;
        } else {
            c->in[c->in_len++] = ch;
        }
    }
    return 0;
}

/* Sends what is waiting; returns -1 when the connection failed. */
static int write_to(Client *c)
{
    while (c->out_len > 0) {
        int n = send(c->s, c->out, (int)(c->out_len > 65536 ? 65536 : c->out_len), 0);
        if (n < 0)
            return WSAGetLastError() == WSAEWOULDBLOCK ? 0 : -1;
        memmove(c->out, c->out + n, c->out_len - n);
        c->out_len -= n;
    }
    return 0;
}

int main(int argc, char **argv)
{
    const char *addr = "127.0.0.1";
    int want_port = 0, once = 0, had = 0;
    WSADATA wsa;
    setvbuf(stdout, NULL, _IONBF, 0);
    for (int i = 1; i < argc; i++) {
        if (!strcmp(argv[i], "-a") && i + 1 < argc)
            addr = argv[++i];
        else if (!strcmp(argv[i], "-p") && i + 1 < argc)
            want_port = atoi(argv[++i]);
        else if (!strcmp(argv[i], "-o"))
            once = 1;
        else {
            printf("usage: chatsrv [-a address] [-p port] [-o]\n");
            return 2;
        }
    }
    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0)
        return 1;
    for (int i = 0; i < MAX_CLIENTS; i++)
        clients[i].s = INVALID_SOCKET;

    struct addrinfo hints, *res;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = AI_NUMERICHOST | AI_PASSIVE;
    char service[16];
    sprintf(service, "%d", want_port);
    if (getaddrinfo(addr, service, &hints, &res) != 0) {
        printf("chatsrv: bad address %s\n", addr);
        return 1;
    }
    SOCKET l = socket(res->ai_family, SOCK_STREAM, IPPROTO_TCP);
    u_long on = 1;
    if (l == INVALID_SOCKET || bind(l, res->ai_addr, (int)res->ai_addrlen) != 0 || listen(l, 16) != 0 || ioctlsocket(l, FIONBIO, &on) != 0) {
        printf("chatsrv: cannot listen: error %d\n", WSAGetLastError());
        return 1;
    }
    struct sockaddr_storage me;
    int len = sizeof me;
    getsockname(l, (struct sockaddr *)&me, &len);
    printf("chatsrv: listening on port %u\n", ntohs(res->ai_family == AF_INET6 ? ((struct sockaddr_in6 *)&me)->sin6_port : ((struct sockaddr_in *)&me)->sin_port));
    freeaddrinfo(res);

    for (;;) {
        fd_set rd, wr;
        FD_ZERO(&rd);
        FD_ZERO(&wr);
        FD_SET(l, &rd);
        int count = 0;
        for (int i = 0; i < MAX_CLIENTS; i++) {
            Client *c = &clients[i];
            if (c->s == INVALID_SOCKET)
                continue;
            count++;
            if (!c->closing)
                FD_SET(c->s, &rd);
            if (c->out_len)
                FD_SET(c->s, &wr);
        }
        if (once && had && count == 0)
            break;
        if (select(0, &rd, &wr, NULL, NULL) == SOCKET_ERROR) {
            printf("chatsrv: select failed: error %d\n", WSAGetLastError());
            return 1;
        }
        if (FD_ISSET(l, &rd)) {
            SOCKET s = accept(l, NULL, NULL);
            if (s != INVALID_SOCKET) {
                int slot = -1;
                for (int i = 0; i < MAX_CLIENTS && slot < 0; i++)
                    if (clients[i].s == INVALID_SOCKET)
                        slot = i;
                if (slot < 0) {
                    send(s, "* server full\n", 14, 0);
                    closesocket(s);
                } else {
                    ioctlsocket(s, FIONBIO, &on);
                    clients[slot].s = s;
                    had = 1;
                }
            }
        }
        for (int i = 0; i < MAX_CLIENTS; i++) {
            Client *c = &clients[i];
            if (c->s == INVALID_SOCKET)
                continue;
            int gone = 0;
            if (FD_ISSET(c->s, &rd) && read_from(c) < 0)
                gone = 1;
            if (!gone && c->out_len && write_to(c) < 0)
                gone = 1;
            if (gone)
                drop(c, 0);
            else if (c->closing && c->out_len == 0) {
                shutdown(c->s, SD_SEND);
                drop(c, 1);
            }
        }
    }
    closesocket(l);
    printf("chatsrv: %lu clients served, %lu lines relayed\n", served, relayed);
    WSACleanup();
    return 0;
}
