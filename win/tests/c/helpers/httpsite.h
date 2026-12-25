/* A web site inside the test program, on 127.0.0.1 only: it answers the
 * paths below and keeps what it was asked, for tests of HTTP clients. */
#ifndef HTTPSITE_H
#define HTTPSITE_H

#define _CRT_SECURE_NO_WARNINGS
#include <winsock2.h>
#include <windows.h>
#include <stdio.h>
#include <string.h>

static SOCKET site_listener;
static unsigned short site_port;
/* A second site, another server to clients: site_start opens it. */
static unsigned short site_other_port;
static volatile LONG site_connections;
static CRITICAL_SECTION site_lock;
static char site_heard[16384];

static void site_say(SOCKET s, const char *text, int len)
{
    int n = len < 0 ? (int)strlen(text) : len;
    while (n > 0) {
        int sent = send(s, text, n, 0);
        if (sent <= 0)
            return;
        text += sent;
        n -= sent;
    }
}

/* Keeps a request, the ports taken out: they are others each time. */
static void site_note(const char *text, int len)
{
    static const char *const names[2] = {":PORT", ":OTHER"};
    char ports[2][8];
    size_t at;
    int i = 0, k, n;
    sprintf(ports[0], ":%u", site_port);
    sprintf(ports[1], ":%u", site_other_port);
    EnterCriticalSection(&site_lock);
    at = strlen(site_heard);
    while (i < len && at + 7 < sizeof site_heard) {
        for (k = 0; k < 2; k++) {
            n = (int)strlen(ports[k]);
            if (i + n <= len && !memcmp(text + i, ports[k], (size_t)n))
                break;
        }
        if (k < 2) {
            strcpy(site_heard + at, names[k]);
            at += strlen(names[k]);
            i += (int)strlen(ports[k]);
        } else {
            site_heard[at++] = text[i++];
        }
    }
    site_heard[at] = 0;
    LeaveCriticalSection(&site_lock);
}

/* Prints what was asked since the last time; a CR that ends no line as ^M. */
static void site_asked(void)
{
    char *line, *end;
    EnterCriticalSection(&site_lock);
    for (line = site_heard; *line; line = end) {
        end = strchr(line, '\n');
        end = end ? end + 1 : line + strlen(line);
        printf("  > ");
        for (; line < end && strncmp(line, "\r\n", 2) && *line != '\n'; line++)
            printf(*line == '\r' ? "^M" : "%c", *line);
        printf("\n");
    }
    site_heard[0] = 0;
    LeaveCriticalSection(&site_lock);
}

static int site_number(const char *head, const char *name)
{
    size_t n = strlen(name);
    const char *p;
    for (p = head; (p = strchr(p, '\n')) != NULL;)
        if (!_strnicmp(++p, name, n) && p[n] == ':')
            return atoi(p + n + 1);
    return -1;
}

/* Answers one request; 0 closes the connection. */
static int site_answer(SOCKET s, const char *head, const char *body, int body_len)
{
    char path[256], out[1024];
    int i;
    int is_head = !strncmp(head, "HEAD ", 5);
    if (sscanf(head, "%*s %255s", path) != 1)
        return 0;
    if (!strcmp(path, "/hello")) {
        site_say(s, "HTTP/1.1 200 Fine\r\nContent-Type: text/plain\r\nContent-Length: 12\r\nX-Twice: one\r\nX-Twice: two\r\nLast-Modified: Sun, 06 Nov 1994 08:49:37 GMT\r\n\r\n", -1);
        if (!is_head)
            site_say(s, "Hello there\n", -1);
    } else if (!strcmp(path, "/chunked")) {
        site_say(s, "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nfirst\r\n8;x=y\r\n, second\r\n0\r\nX-Late: 1\r\n\r\n", -1);
    } else if (!strcmp(path, "/close")) {
        site_say(s, "HTTP/1.0 200 OK\r\n\r\nuntil the end", -1);
        return 0;
    } else if (!strcmp(path, "/moved")) {
        site_say(s, "HTTP/1.1 302 Found\r\nLocation: /hello\r\nContent-Length: 5\r\n\r\nmoved", -1);
    } else if (!strcmp(path, "/moved307")) {
        site_say(s, "HTTP/1.1 307 Temporary Redirect\r\nLocation: echo\r\nContent-Length: 0\r\n\r\n", -1);
    } else if (!strcmp(path, "/away307")) {
        sprintf(out, "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:%u/echo\r\nContent-Length: 0\r\n\r\n", site_other_port);
        site_say(s, out, -1);
    } else if (!strcmp(path, "/accent")) {
        site_say(s, "HTTP/1.1 302 Found\r\nLocation: /\xC3\xA9\r\nContent-Length: 0\r\n\r\n", -1);
    } else if (!strcmp(path, "/loop")) {
        site_say(s, "HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\n\r\n", -1);
    } else if (!strcmp(path, "/safe")) {
        site_say(s, "HTTP/1.1 302 Found\r\nLocation: https://127.0.0.1:1/\r\nContent-Length: 0\r\n\r\n", -1);
    } else if (!strcmp(path, "/echo")) {
        sprintf(out, "HTTP/1.1 200 OK\r\nContent-Length: %d\r\n\r\n", body_len);
        site_say(s, out, -1);
        site_say(s, body, body_len);
    } else if (!strcmp(path, "/none")) {
        site_say(s, "HTTP/1.1 204 No Content\r\n\r\n", -1);
    } else if (!strcmp(path, "/big")) {
        site_say(s, "HTTP/1.1 200 OK\r\nContent-Length: 100000\r\n\r\n", -1);
        for (i = 0; i < 100; i++) {
            memset(out, 'a' + i % 26, 1000);
            site_say(s, out, 1000);
        }
    } else if (!strcmp(path, "/cookie")) {
        site_say(s, "HTTP/1.1 200 OK\r\nSet-Cookie: taste=sweet; Path=/\r\nContent-Length: 0\r\n\r\n", -1);
    } else if (!strcmp(path, "/auth")) {
        site_say(s, "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"here\"\r\nContent-Length: 3\r\n\r\nno\n", -1);
    } else if (!strcmp(path, "/silent")) {
        recv(s, out, 1, 0); /* until the client gives up */
        return 0;
    } else if (!strcmp(path, "/drop")) {
        return 0;
    } else if (!strcmp(path, "/garbage")) {
        site_say(s, "what is this\r\n\r\n", -1);
        return 0;
    } else if (!strcmp(path, "/cut")) {
        site_say(s, "HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\ntoo short", -1);
        return 0;
    } else {
        site_say(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 8\r\n\r\nnot here", -1);
    }
    return 1;
}

static DWORD WINAPI site_talk(void *p)
{
    static const int room = 65536;
    SOCKET s = (SOCKET)p;
    char *buf = (char *)malloc((size_t)room + 1);
    int have = 0, open = 1;
    while (open) {
        char *end;
        int n, head, body;
        buf[have] = 0;
        end = strstr(buf, "\r\n\r\n");
        if (!end) {
            n = have < room ? recv(s, buf + have, room - have, 0) : 0;
            if (n <= 0)
                break;
            have += n;
            continue;
        }
        head = (int)(end - buf) + 4;
        body = site_number(buf, "Content-Length");
        body = body < 0 ? 0 : body;
        while (have < head + body && have < room) {
            n = recv(s, buf + have, room - have, 0);
            if (n <= 0)
                break;
            have += n;
        }
        if (have < head + body)
            break;
        site_note(buf, head - 2);
        open = site_answer(s, buf, buf + head, body);
        have -= head + body;
        memmove(buf, buf + head + body, (size_t)have);
    }
    shutdown(s, SD_SEND);
    while (recv(s, buf, room, 0) > 0)
        ;
    closesocket(s);
    free(buf);
    return 0;
}

static DWORD WINAPI site_listen(void *p)
{
    for (;;) {
        SOCKET s = accept((SOCKET)p, NULL, NULL);
        if (s == INVALID_SOCKET)
            return 0;
        InterlockedIncrement(&site_connections);
        CloseHandle(CreateThread(NULL, 0, site_talk, (void *)s, 0, NULL));
    }
}

static SOCKET site_start(unsigned short *port)
{
    struct sockaddr_in a;
    int len = sizeof a;
    SOCKET s = socket(AF_INET, SOCK_STREAM, 0);
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (bind(s, (struct sockaddr *)&a, sizeof a) || listen(s, 16) || getsockname(s, (struct sockaddr *)&a, &len))
        printf("no site: %d\n", WSAGetLastError());
    *port = ntohs(a.sin_port);
    CloseHandle(CreateThread(NULL, 0, site_listen, (void *)s, 0, NULL));
    return s;
}

/* Opens the site: its port. */
static unsigned short site_open(void)
{
    WSADATA data;
    InitializeCriticalSection(&site_lock);
    WSAStartup(MAKEWORD(2, 2), &data);
    site_listener = site_start(&site_port);
    return site_port;
}

#endif
