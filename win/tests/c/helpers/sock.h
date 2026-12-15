/* Shared by the sock*.c programs. MSVC evaluates a call's arguments from
   right to left, so a call and WSAGetLastError() are never arguments of
   one printf: SHOW calls first, then reads the error, then prints. The
   error is printed only when the call failed (what a successful call
   leaves in it is not part of its contract). */
#ifndef OPOS_TEST_SOCK_H
#define OPOS_TEST_SOCK_H

#include <winsock2.h>
#include <ws2tcpip.h>
#include <stdio.h>
#include <string.h>

#define SHOW(what, expr)                                                     \
    do {                                                                     \
        WSASetLastError(0);                                                  \
        int r_ = (int)(expr);                                                \
        int e_ = WSAGetLastError();                                          \
        if (r_ == SOCKET_ERROR)                                              \
            printf("%s: -1, error %d\n", what, e_);                          \
        else                                                                 \
            printf("%s: %d\n", what, r_);                                    \
    } while (0)

/* An address on 127.0.0.1 (port in host order). */
static struct sockaddr_in loop_addr(unsigned short port)
{
    struct sockaddr_in a;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_port = htons(port);
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    return a;
}

/* A socket's own port (host order), 0 when it has none. */
static unsigned short port_of(SOCKET s)
{
    struct sockaddr_in a;
    int len = sizeof a;
    memset(&a, 0, sizeof a);
    if (getsockname(s, (struct sockaddr *)&a, &len) != 0)
        return 0;
    return ntohs(a.sin_port);
}

/* A TCP listener on 127.0.0.1 at a port the system chose. */
static SOCKET listener(int backlog)
{
    SOCKET l = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    struct sockaddr_in a = loop_addr(0);
    if (l == INVALID_SOCKET || bind(l, (struct sockaddr *)&a, sizeof a) != 0 || listen(l, backlog) != 0) {
        printf("listener: error %d\n", WSAGetLastError());
        return INVALID_SOCKET;
    }
    return l;
}

/* A connected pair through listener `l`: *c the client, returns the
   accepted end. */
static SOCKET connect_pair(SOCKET l, SOCKET *c)
{
    *c = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    struct sockaddr_in a = loop_addr(port_of(l));
    if (connect(*c, (struct sockaddr *)&a, sizeof a) != 0) {
        printf("connect_pair: connect error %d\n", WSAGetLastError());
        return INVALID_SOCKET;
    }
    SOCKET s = accept(l, NULL, NULL);
    if (s == INVALID_SOCKET)
        printf("connect_pair: accept error %d\n", WSAGetLastError());
    return s;
}

/* The address `a` as text, with the port when `with_port`. */
static const char *addr_text(const struct sockaddr_in *a, int with_port)
{
    static char buf[64];
    const unsigned char *b = (const unsigned char *)&a->sin_addr;
    if (with_port)
        snprintf(buf, sizeof buf, "family %d %u.%u.%u.%u:%u", a->sin_family, b[0], b[1], b[2], b[3], ntohs(a->sin_port));
    else
        snprintf(buf, sizeof buf, "family %d %u.%u.%u.%u", a->sin_family, b[0], b[1], b[2], b[3]);
    return buf;
}

static void start(void)
{
    /* Unbuffered, so a run that stops shows how far it got. */
    setvbuf(stdout, NULL, _IONBF, 0);
    WSADATA d;
    int r = WSAStartup(MAKEWORD(2, 2), &d);
    if (r != 0)
        printf("WSAStartup: %d\n", r);
}

#endif
