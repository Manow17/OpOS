/* chatcli: a client of chatsrv.

   chatcli host port name

   Connects (getaddrinfo: any of the host's addresses), says "NICK name",
   then sends each line typed on its standard input and prints each line
   the server sends. When its input ends it says /quit; when the server
   closes the connection it says so and ends. A thread reads the input
   (a console or a pipe cannot be given to select); the main thread waits
   in select for the server. An ordinary Winsock program. */
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// libs: ws2_32

static SOCKET s = INVALID_SOCKET;

static int send_line(const char *line)
{
    size_t n = strlen(line);
    char *buf = malloc(n + 1);
    memcpy(buf, line, n);
    buf[n] = '\n';
    size_t at = 0;
    while (at < n + 1) {
        int k = send(s, buf + at, (int)(n + 1 - at), 0);
        if (k <= 0) {
            free(buf);
            return -1;
        }
        at += (size_t)k;
    }
    free(buf);
    return 0;
}

/* Sends what is typed, a line at a time, then /quit at the end of the
   input. It reads the handle itself, not through the C library's stdin:
   a thread blocked in fgets holds the stream's lock, and the old MSVCRT's
   exit waits for that lock while flushing the streams. */
static DWORD WINAPI typist(void *arg)
{
    HANDLE in = GetStdHandle(STD_INPUT_HANDLE);
    char line[2048], buf[512];
    int len = 0;
    DWORD got;
    (void)arg;
    while (ReadFile(in, buf, sizeof buf, &got, NULL) && got > 0) {
        for (DWORD i = 0; i < got; i++) {
            if (buf[i] == '\n') {
                line[len] = 0;
                if (len > 0 && line[len - 1] == '\r')
                    line[len - 1] = 0;
                len = 0;
                if (send_line(line) != 0)
                    return 0;
            } else if (len < (int)sizeof line - 1) {
                line[len++] = buf[i];
            }
        }
    }
    send_line("/quit");
    return 0;
}

int main(int argc, char **argv)
{
    WSADATA wsa;
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc != 4) {
        printf("usage: chatcli host port name\n");
        return 2;
    }
    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0)
        return 1;
    struct addrinfo hints, *res, *a;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    int e = getaddrinfo(argv[1], argv[2], &hints, &res);
    if (e != 0) {
        printf("chatcli: cannot find %s: error %d\n", argv[1], e);
        return 1;
    }
    for (a = res; a; a = a->ai_next) {
        s = socket(a->ai_family, a->ai_socktype, a->ai_protocol);
        if (s != INVALID_SOCKET && connect(s, a->ai_addr, (int)a->ai_addrlen) == 0)
            break;
        if (s != INVALID_SOCKET)
            closesocket(s);
        s = INVALID_SOCKET;
    }
    freeaddrinfo(res);
    if (s == INVALID_SOCKET) {
        printf("chatcli: cannot connect: error %d\n", WSAGetLastError());
        return 1;
    }
    char nick[64];
    snprintf(nick, sizeof nick, "NICK %s", argv[3]);
    if (send_line(nick) != 0)
        return 1;
    CloseHandle(CreateThread(NULL, 0, typist, NULL, 0, NULL));

    char buf[4096], line[4096];
    int len = 0;
    for (;;) {
        fd_set rd;
        FD_ZERO(&rd);
        FD_SET(s, &rd);
        struct timeval tv = {30, 0};
        int r = select(0, &rd, NULL, NULL, &tv);
        if (r == SOCKET_ERROR) {
            printf("chatcli: select failed: error %d\n", WSAGetLastError());
            return 1;
        }
        if (r == 0)
            continue;
        int n = recv(s, buf, sizeof buf, 0);
        if (n == 0) {
            printf("chatcli: the server closed the connection\n");
            break;
        }
        if (n < 0) {
            printf("chatcli: the connection failed: error %d\n", WSAGetLastError());
            return 1;
        }
        for (int i = 0; i < n; i++) {
            if (buf[i] == '\n') {
                line[len] = 0;
                printf("%s\n", line);
                len = 0;
            } else if (len < (int)sizeof line - 1) {
                line[len++] = buf[i];
            }
        }
    }
    closesocket(s);
    WSACleanup();
    return 0;
}
