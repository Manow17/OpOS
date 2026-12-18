/* Drives chatsrv and chatcli (net/tests/apps), the chat server on select
   and its client: three clients (ann, bob, cy) typed into through their
   standard input; names taken and refused; /who; a line too long; a
   client of the driver's own that sends its lines in pieces and then
   resets its connection; 40 lines sent at once by one client, which
   everyone gets in order; /quit; the last clients' input ended, after
   which the server (-o) stops. Each step waits for the lines it must
   give, so the printed transcript is the same on every run. */
// app: chatsrv chatcli
// libs: ws2_32
#include "helpers/netdrive.h"

static unsigned short port;

/* Starts a client labelled `tag` that asks for the name `nick`. */
static void join(Prog *p, const char *tag, const char *nick)
{
    char args[64];
    snprintf(args, sizeof args, "127.0.0.1 %u %s", port, nick);
    nd_start(p, tag, "chatcli", args, 1);
}

static int send_text(SOCKET s, const char *text)
{
    return send(s, text, (int)strlen(text), 0) == (int)strlen(text) ? 0 : -1;
}

/* Reads from the driver's own client until `want` came. */
static void raw_expect(SOCKET s, const char *want)
{
    static char got[4096];
    static int len;
    DWORD start = GetTickCount();
    for (;;) {
        char *nl;
        while ((nl = memchr(got, '\n', len)) != NULL) {
            int n = (int)(nl - got);
            got[n] = 0;
            printf("dan: %s\n", got);
            int found = strstr(got, want) != NULL;
            memmove(got, nl + 1, len - n - 1);
            len -= n + 1;
            if (found)
                return;
        }
        if (GetTickCount() - start > ND_STEP_MS)
            nd_fail("dan: nothing came");
        int k = recv(s, got + len, (int)sizeof got - 1 - len, 0);
        if (k <= 0)
            nd_fail("dan: the connection ended");
        len += k;
    }
}

int main(void)
{
    WSADATA wsa;
    Prog server, ann, bob, cy;
    char line[1024];
    setvbuf(stdout, NULL, _IONBF, 0);
    WSAStartup(MAKEWORD(2, 2), &wsa);

    nd_start(&server, "server", "chatsrv", "-o", 0);
    port = nd_port(&server);

    join(&ann, "ann", "ann");
    nd_expect(&ann, "* welcome ann");
    nd_expect(&server, "ann joined");
    join(&bob, "bob", "bob");
    nd_expect(&bob, "* welcome bob");
    nd_expect(&ann, "* bob joined");
    nd_expect(&server, "bob joined");

    /* A name already taken: refused, then a free one. */
    join(&cy, "cy", "ann");
    nd_expect(&cy, "* say NICK");
    nd_say(&cy, "NICK cy");
    nd_expect(&cy, "* welcome cy");
    nd_expect(&ann, "* cy joined");
    nd_expect(&bob, "* cy joined");
    nd_expect(&server, "cy joined");

    nd_say(&ann, "hello, everyone");
    nd_expect(&ann, "<ann> hello");
    nd_expect(&bob, "<ann> hello");
    nd_expect(&cy, "<ann> hello");

    nd_say(&bob, "/who");
    nd_expect(&bob, "* here:");

    /* 600 bytes: too long, refused and thrown away; the next is fine. */
    memset(line, 'x', 600);
    line[600] = 0;
    nd_say(&cy, line);
    nd_expect(&cy, "* line too long");
    nd_say(&cy, "short again");
    nd_expect(&cy, "<cy> short again");
    nd_expect(&ann, "<cy> short again");
    nd_expect(&bob, "<cy> short again");

    /* The driver's own client: its lines in pieces, then a reset. */
    SOCKET dan = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    struct sockaddr_in at;
    memset(&at, 0, sizeof at);
    at.sin_family = AF_INET;
    at.sin_port = htons(port);
    at.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (connect(dan, (struct sockaddr *)&at, sizeof at) != 0)
        nd_fail("dan: connect");
    BOOL nodelay = TRUE;
    setsockopt(dan, IPPROTO_TCP, TCP_NODELAY, (char *)&nodelay, sizeof nodelay);
    send_text(dan, "NI");
    Sleep(50);
    send_text(dan, "CK dan\r\nhel");
    raw_expect(dan, "* welcome dan");
    nd_expect(&ann, "* dan joined");
    nd_expect(&bob, "* dan joined");
    nd_expect(&cy, "* dan joined");
    nd_expect(&server, "dan joined");
    Sleep(50);
    send_text(dan, "lo from pieces\n");
    raw_expect(dan, "<dan> hello from pieces");
    nd_expect(&ann, "<dan> hello from pieces");
    nd_expect(&bob, "<dan> hello from pieces");
    nd_expect(&cy, "<dan> hello from pieces");
    struct linger lg = {1, 0};
    setsockopt(dan, SOL_SOCKET, SO_LINGER, (char *)&lg, sizeof lg);
    closesocket(dan);
    nd_expect(&server, "dan dropped");
    nd_expect(&ann, "* dan dropped");
    nd_expect(&bob, "* dan dropped");
    nd_expect(&cy, "* dan dropped");

    /* 40 lines at once: everyone gets them all, in order. */
    {
        static char many[4096];
        int n = 0;
        for (int i = 1; i <= 40; i++)
            n += snprintf(many + n, sizeof many - n, "line %d of 40%s", i, i < 40 ? "\n" : "");
        nd_say(&bob, many);
        nd_expect(&ann, "<bob> line 40 of 40");
        nd_expect(&bob, "<bob> line 40 of 40");
        nd_expect(&cy, "<bob> line 40 of 40");
    }

    nd_say(&ann, "/quit");
    nd_expect(&ann, "* bye");
    nd_finish(&ann);
    nd_expect(&server, "ann left");
    nd_expect(&bob, "* ann left");
    nd_expect(&cy, "* ann left");

    /* The input ends: the client says /quit itself. */
    nd_close_input(&bob);
    nd_expect(&bob, "* bye");
    nd_finish(&bob);
    nd_expect(&server, "bob left");
    nd_expect(&cy, "* bob left");
    nd_close_input(&cy);
    nd_finish(&cy);
    nd_finish(&server);
    WSACleanup();
    return 0;
}
