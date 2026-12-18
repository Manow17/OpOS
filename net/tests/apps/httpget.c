/* httpget: an HTTP/1.1 downloader on getaddrinfo and WSAPoll.

   httpget [-o file] [-t seconds] url...

   Fetches each http:// URL in turn with GET, following redirects (301,
   302, 303, 307, 308; at most 5 for one URL), and prints for each its
   status, how its body was framed (Content-Length, chunked, or ended by
   the server's close), its length and CRC-32, and any trailer fields.
   Connections are kept between requests to the same host and port
   (persistent connections), unless the server says "Connection: close".
   With -o the last body is also written to `file`.

   The host is looked up with getaddrinfo (IPv4 and IPv6) and its
   addresses tried in order: each connect is non-blocking and waited for
   with WSAPoll (-t seconds, default 15), as are every send and receive.
   Nothing printed names the host or its address. An ordinary Winsock
   program. */
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <ws2tcpip.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <ctype.h>

// libs: ws2_32

#define MAX_HEAD 16384
#define MAX_REDIRECTS 5

static int timeout_ms = 15000;
static unsigned connections;

/* The open connection, and what was read past the last response. */
static struct {
    SOCKET s;
    char host[256], port[8];
    char buf[65536];
    int start, end;
} conn = {INVALID_SOCKET};

typedef struct {
    char host[256], port[8], path[2048];
} Url;

static unsigned long crc32_update(unsigned long crc, const unsigned char *p, size_t n)
{
    crc = ~crc & 0xFFFFFFFFul;
    while (n--) {
        crc ^= *p++;
        for (int k = 0; k < 8; k++)
            crc = (crc >> 1) ^ (0xEDB88320ul & (0ul - (crc & 1)));
    }
    return ~crc & 0xFFFFFFFFul;
}

/* http://host[:port][/path]; a [v6] host keeps no brackets. */
static int parse_url(const char *text, Url *u)
{
    const char *p = text, *h, *he;
    if (_strnicmp(p, "http://", 7) != 0)
        return -1;
    p += 7;
    if (*p == '[') {
        h = ++p;
        he = strchr(p, ']');
        if (!he)
            return -1;
        p = he + 1;
    } else {
        h = p;
        while (*p && *p != ':' && *p != '/')
            p++;
        he = p;
    }
    if (he == h || he - h >= (int)sizeof u->host)
        return -1;
    memcpy(u->host, h, he - h);
    u->host[he - h] = 0;
    strcpy(u->port, "80");
    if (*p == ':') {
        const char *ps = ++p;
        while (isdigit((unsigned char)*p))
            p++;
        if (p == ps || p - ps > 5)
            return -1;
        memcpy(u->port, ps, p - ps);
        u->port[p - ps] = 0;
    }
    if (*p && *p != '/')
        return -1;
    snprintf(u->path, sizeof u->path, "%s", *p ? p : "/");
    return 0;
}

static void disconnect(void)
{
    if (conn.s != INVALID_SOCKET)
        closesocket(conn.s);
    conn.s = INVALID_SOCKET;
    conn.start = conn.end = 0;
}

/* Waits for `events` on the connection; 1 when ready, 0 on timeout, -1
   on an error. A connection that failed shows POLLERR or POLLHUP (and on
   Windows POLLWRNORM with them), so those are looked at first; while
   reading, POLLHUP is the peer's close, which recv then returns. */
static int wait_for(SOCKET s, short events)
{
    WSAPOLLFD p;
    p.fd = s;
    p.events = events;
    p.revents = 0;
    int r = WSAPoll(&p, 1, timeout_ms);
    if (r < 0)
        return -1;
    if (r == 0)
        return 0;
    if (p.revents & POLLERR)
        return -1;
    if (p.revents & POLLHUP)
        return events & POLLRDNORM ? 1 : -1;
    if (p.revents & events)
        return 1;
    return -1;
}

static int open_connection(const Url *u)
{
    if (conn.s != INVALID_SOCKET && !strcmp(conn.host, u->host) && !strcmp(conn.port, u->port))
        return 0;
    disconnect();
    struct addrinfo hints, *res, *a;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_protocol = IPPROTO_TCP;
    int e = getaddrinfo(u->host, u->port, &hints, &res);
    if (e != 0) {
        printf("  cannot look up the host: error %d\n", e);
        return -1;
    }
    int last = 0;
    for (a = res; a; a = a->ai_next) {
        SOCKET s = socket(a->ai_family, a->ai_socktype, a->ai_protocol);
        u_long on = 1;
        if (s == INVALID_SOCKET || ioctlsocket(s, FIONBIO, &on) != 0) {
            last = WSAGetLastError();
            continue;
        }
        if (connect(s, a->ai_addr, (int)a->ai_addrlen) != 0 && WSAGetLastError() != WSAEWOULDBLOCK) {
            last = WSAGetLastError();
            closesocket(s);
            continue;
        }
        int r = wait_for(s, POLLWRNORM);
        if (r == 1) {
            conn.s = s;
            break;
        }
        int err = 0, len = sizeof err;
        getsockopt(s, SOL_SOCKET, SO_ERROR, (char *)&err, &len);
        last = r == 0 ? WSAETIMEDOUT : err;
        closesocket(s);
    }
    freeaddrinfo(res);
    if (conn.s == INVALID_SOCKET) {
        printf("  cannot connect: error %d\n", last);
        return -1;
    }
    strcpy(conn.host, u->host);
    strcpy(conn.port, u->port);
    connections++;
    return 0;
}

static int send_all(const char *p, int n)
{
    while (n > 0) {
        int k = send(conn.s, p, n, 0);
        if (k > 0) {
            p += k;
            n -= k;
        } else if (WSAGetLastError() != WSAEWOULDBLOCK || wait_for(conn.s, POLLWRNORM) != 1) {
            return -1;
        }
    }
    return 0;
}

/* More bytes into the buffer: the count, 0 at the server's close, -1 on
   an error or a timeout. */
static int fill(void)
{
    if (conn.start > 0) {
        memmove(conn.buf, conn.buf + conn.start, conn.end - conn.start);
        conn.end -= conn.start;
        conn.start = 0;
    }
    if (conn.end == (int)sizeof conn.buf)
        return -1;
    for (;;) {
        int k = recv(conn.s, conn.buf + conn.end, (int)sizeof conn.buf - conn.end, 0);
        if (k >= 0) {
            conn.end += k;
            return k;
        }
        if (WSAGetLastError() != WSAEWOULDBLOCK || wait_for(conn.s, POLLRDNORM) != 1)
            return -1;
    }
}

/* The next line (without CRLF) into `out`; -1 if there is none. */
static int read_line(char *out, int cap)
{
    for (;;) {
        char *nl = memchr(conn.buf + conn.start, '\n', conn.end - conn.start);
        if (nl) {
            int n = (int)(nl - (conn.buf + conn.start));
            int keep = n > 0 && nl[-1] == '\r' ? n - 1 : n;
            if (keep >= cap)
                return -1;
            memcpy(out, conn.buf + conn.start, keep);
            out[keep] = 0;
            conn.start += n + 1;
            return 0;
        }
        if (conn.end - conn.start > MAX_HEAD || fill() <= 0)
            return -1;
    }
}

typedef struct {
    unsigned long long bytes;
    unsigned long crc;
    FILE *out;
} Body;

static void take(Body *b, const char *p, size_t n)
{
    b->bytes += n;
    b->crc = crc32_update(b->crc, (const unsigned char *)p, n);
    if (b->out)
        fwrite(p, 1, n, b->out);
}

/* `n` bytes of body (or to the close when n < 0). */
static int read_body(Body *b, long long n)
{
    while (n != 0) {
        if (conn.end == conn.start) {
            int k = fill();
            if (k < 0)
                return -1;
            if (k == 0)
                return n < 0 ? 0 : -1;
        }
        int have = conn.end - conn.start;
        int use = n < 0 || n > have ? have : (int)n;
        take(b, conn.buf + conn.start, use);
        conn.start += use;
        if (n > 0)
            n -= use;
    }
    return 0;
}

static int read_chunked(Body *b)
{
    char line[1024];
    for (;;) {
        if (read_line(line, sizeof line) != 0)
            return -1;
        char *end;
        unsigned long long size = _strtoui64(line, &end, 16);
        if (end == line || (*end && *end != ';' && *end != ' '))
            return -1;
        if (size == 0)
            break;
        if (read_body(b, (long long)size) != 0 || read_line(line, sizeof line) != 0 || line[0])
            return -1;
    }
    /* Trailer fields, then the empty line. */
    for (;;) {
        if (read_line(line, sizeof line) != 0)
            return -1;
        if (!line[0])
            return 0;
        printf("  trailer %s\n", line);
    }
}

/* One request; on a redirect fills `to` and returns 1. */
static int fetch(const Url *u, Url *to, FILE *out)
{
    char req[4096], line[MAX_HEAD];
    int reused = conn.s != INVALID_SOCKET && !strcmp(conn.host, u->host) && !strcmp(conn.port, u->port);
    if (open_connection(u) != 0)
        return -1;
    const char *colon = strchr(u->host, ':');
    int n = snprintf(req, sizeof req, "GET %s HTTP/1.1\r\nHost: %s%s%s%s%s\r\nUser-Agent: httpget/1.0\r\nAccept: */*\r\n\r\n", u->path, colon ? "[" : "", u->host, colon ? "]" : "",
                     strcmp(u->port, "80") ? ":" : "", strcmp(u->port, "80") ? u->port : "");
    if (send_all(req, n) != 0 || read_line(line, sizeof line) != 0) {
        /* A kept connection the server closed meanwhile: once more on a
           new one. */
        disconnect();
        if (!reused)
            return printf("  no response\n"), -1;
        return fetch(u, to, out);
    }
    int major, minor, status;
    char reason[128] = "";
    if (sscanf(line, "HTTP/%d.%d %d %127[^\r\n]", &major, &minor, &status, reason) < 3) {
        printf("  not an HTTP response\n");
        disconnect();
        return -1;
    }
    long long length = -1;
    int chunked = 0, close_after = major == 1 && minor == 0;
    char location[2048] = "", type[128] = "";
    for (;;) {
        if (read_line(line, sizeof line) != 0) {
            printf("  the header ended early\n");
            disconnect();
            return -1;
        }
        if (!line[0])
            break;
        char *v = strchr(line, ':');
        if (!v)
            continue;
        *v++ = 0;
        while (*v == ' ' || *v == '\t')
            v++;
        if (!_stricmp(line, "Content-Length"))
            length = _strtoi64(v, NULL, 10);
        else if (!_stricmp(line, "Transfer-Encoding"))
            chunked = _stricmp(v, "chunked") == 0;
        else if (!_stricmp(line, "Connection"))
            close_after |= _stricmp(v, "close") == 0;
        else if (!_stricmp(line, "Location"))
            snprintf(location, sizeof location, "%s", v);
        else if (!_stricmp(line, "Content-Type"))
            snprintf(type, sizeof type, "%s", v);
    }
    Body b = {0, 0, NULL};
    int redirect = (status == 301 || status == 302 || status == 303 || status == 307 || status == 308) && location[0];
    if (!redirect)
        b.out = out;
    int r;
    const char *framing;
    if (chunked) {
        framing = "chunked";
        r = read_chunked(&b);
    } else if (length >= 0) {
        framing = "Content-Length";
        r = read_body(&b, length);
    } else {
        framing = "to the close";
        close_after = 1;
        r = read_body(&b, -1);
    }
    if (r != 0) {
        printf("  %d %s: the body was cut short after %llu bytes\n", status, reason, b.bytes);
        disconnect();
        return -1;
    }
    if (close_after)
        disconnect();
    if (redirect) {
        /* Absolute, or a path on the same server (from the root, or
           beside the current one). */
        *to = *u;
        if (!_strnicmp(location, "http://", 7)) {
            if (parse_url(location, to) != 0)
                return printf("  %d %s: a bad Location\n", status, reason), -1;
        } else if (location[0] == '/') {
            snprintf(to->path, sizeof to->path, "%s", location);
        } else {
            char *slash = strrchr(to->path, '/');
            slash[1] = 0;
            strncat(to->path, location, sizeof to->path - strlen(to->path) - 1);
        }
        printf("  %d %s -> %s%s\n", status, reason, to->path, strcmp(to->host, u->host) || strcmp(to->port, u->port) ? " on another server" : "");
        return 1;
    }
    printf("  %d %s, %s, %s: %llu bytes, CRC-32 %08lx\n", status, reason, type[0] ? type : "no type", framing, b.bytes, b.crc);
    return 0;
}

int main(int argc, char **argv)
{
    const char *save = NULL;
    int first = 1, failed = 0, done = 0;
    WSADATA wsa;
    setvbuf(stdout, NULL, _IONBF, 0);
    while (first < argc && argv[first][0] == '-') {
        if (!strcmp(argv[first], "-o") && first + 1 < argc)
            save = argv[first + 1];
        else if (!strcmp(argv[first], "-t") && first + 1 < argc)
            timeout_ms = atoi(argv[first + 1]) * 1000;
        else
            break;
        first += 2;
    }
    if (first >= argc) {
        printf("usage: httpget [-o file] [-t seconds] url...\n");
        return 2;
    }
    if (WSAStartup(MAKEWORD(2, 2), &wsa) != 0)
        return 1;
    for (int i = first; i < argc; i++) {
        Url u, to;
        if (parse_url(argv[i], &u) != 0) {
            printf("%s: not an http:// URL\n", argv[i]);
            failed++;
            continue;
        }
        printf("GET %s\n", u.path);
        FILE *out = NULL;
        if (save && i == argc - 1) {
            out = fopen(save, "wb");
            if (!out) {
                printf("  cannot write %s\n", save);
                failed++;
                continue;
            }
        }
        int r, hops = 0;
        while ((r = fetch(&u, &to, out)) == 1) {
            if (++hops > MAX_REDIRECTS) {
                printf("  too many redirects\n");
                r = -1;
                break;
            }
            u = to;
        }
        if (out)
            fclose(out);
        if (r == 0)
            done++;
        else
            failed++;
    }
    disconnect();
    printf("httpget: %d fetched, %d failed, %u connections\n", done, failed, connections);
    WSACleanup();
    return failed ? 1 : 0;
}
