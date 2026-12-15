/* Blocking TCP on 127.0.0.1, both ends in one program: bind, listen,
   connect, accept and the addresses each end sees; send and recv with
   MSG_PEEK and MSG_WAITALL; a megabyte each way with a thread reading;
   shutdown of either side; and the errors of each call in the wrong state
   or with bad arguments, compared with Windows. */
// libs: ws2_32
#include "helpers/sock.h"

static SOCKET reader_sock;
static long long reader_got;
static unsigned reader_sum;

static DWORD WINAPI reader(void *arg)
{
    (void)arg;
    char buf[7000];
    int n;
    while ((n = recv(reader_sock, buf, sizeof buf, 0)) > 0) {
        for (int i = 0; i < n; i++)
            reader_sum = reader_sum * 31 + (unsigned char)buf[i];
        reader_got += n;
    }
    return n == 0 ? 0 : (DWORD)WSAGetLastError();
}

int main(void)
{
    start();
    SOCKET s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    struct sockaddr_in a, b;
    int len;

    /* Names before bind. */
    len = sizeof a;
    SHOW("getsockname before bind", getsockname(s, (struct sockaddr *)&a, &len));
    len = sizeof a;
    SHOW("getpeername before bind", getpeername(s, (struct sockaddr *)&a, &len));
    SHOW("listen before bind", listen(s, 5));
    SHOW("accept before listen", (int)accept(s, NULL, NULL));

    /* bind's arguments. */
    a = loop_addr(0);
    SHOW("bind with length 15", bind(s, (struct sockaddr *)&a, 15));
    SHOW("bind with length 0", bind(s, (struct sockaddr *)&a, 0));
    SHOW("bind with NULL", bind(s, NULL, sizeof a));
    b = a;
    b.sin_family = AF_INET6;
    SHOW("bind with family AF_INET6", bind(s, (struct sockaddr *)&b, sizeof b));
    b.sin_family = AF_UNSPEC;
    SHOW("bind with family AF_UNSPEC", bind(s, (struct sockaddr *)&b, sizeof b));
    b = loop_addr(0);
    b.sin_addr.s_addr = inet_addr("192.0.2.77");
    SHOW("bind to an address not ours", bind(s, (struct sockaddr *)&b, sizeof b));
    SHOW("bind with length 32", bind(s, (struct sockaddr *)&a, 32));
    SHOW("bind again", bind(s, (struct sockaddr *)&a, sizeof a));
    len = sizeof a;
    memset(&a, 0xEE, sizeof a);
    SHOW("getsockname", getsockname(s, (struct sockaddr *)&a, &len));
    printf("  %s, length %d, port set %d, zero %d\n", addr_text(&a, 0), len, a.sin_port != 0, a.sin_zero[0] == 0 && a.sin_zero[7] == 0);
    len = 15;
    SHOW("getsockname with length 15", getsockname(s, (struct sockaddr *)&a, &len));
    printf("  length %d\n", len);
    len = 64;
    SHOW("getsockname with length 64", getsockname(s, (struct sockaddr *)&a, &len));
    printf("  length %d\n", len);
    SHOW("getsockname with no length", getsockname(s, (struct sockaddr *)&a, NULL));
    len = sizeof a;
    SHOW("getsockname with no buffer", getsockname(s, NULL, &len));

    /* The same address and port again. */
    unsigned short port = port_of(s);
    SOCKET t = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    b = loop_addr(port);
    SHOW("bind a second socket to the same port", bind(t, (struct sockaddr *)&b, sizeof b));
    closesocket(t);

    SHOW("listen", listen(s, 5));
    SHOW("listen again with another backlog", listen(s, SOMAXCONN));
    SHOW("connect on a listener", connect(s, (struct sockaddr *)&b, sizeof b));
    char buf[256];
    SHOW("send on a listener", send(s, "x", 1, 0));
    SHOW("recv on a listener", recv(s, buf, 1, 0));
    SHOW("shutdown on a listener", shutdown(s, SD_SEND));

    /* A client. */
    SOCKET c = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    SHOW("send before connect", send(c, "x", 1, 0));
    SHOW("recv before connect", recv(c, buf, 1, 0));
    SHOW("shutdown before connect", shutdown(c, SD_BOTH));
    SHOW("connect with length 8", connect(c, (struct sockaddr *)&b, 8));
    a = b;
    a.sin_port = 0;
    SHOW("connect to port 0", connect(c, (struct sockaddr *)&a, sizeof a));
    a = b;
    a.sin_addr.s_addr = 0;
    SOCKET z = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    SHOW("connect to 0.0.0.0", connect(z, (struct sockaddr *)&a, sizeof a));
    closesocket(z);
    SHOW("connect", connect(c, (struct sockaddr *)&b, sizeof b));
    SHOW("connect again", connect(c, (struct sockaddr *)&b, sizeof b));
    SHOW("bind after connect", bind(c, (struct sockaddr *)&b, sizeof b));
    SHOW("listen after connect", listen(c, 5));

    struct sockaddr_in from;
    len = sizeof from;
    SOCKET d;
    SHOW("accept with length 8", (int)(d = accept(s, (struct sockaddr *)&from, (len = 8, &len))));
    len = sizeof from;
    memset(&from, 0xEE, sizeof from);
    d = accept(s, (struct sockaddr *)&from, &len);
    printf("accept: %s, length %d\n", d == INVALID_SOCKET ? "failed" : "a socket", len);
    struct sockaddr_in cn, cp, dn, dp;
    len = sizeof cn;
    getsockname(c, (struct sockaddr *)&cn, &len);
    len = sizeof cp;
    getpeername(c, (struct sockaddr *)&cp, &len);
    len = sizeof dn;
    getsockname(d, (struct sockaddr *)&dn, &len);
    len = sizeof dp;
    SHOW("getpeername", getpeername(d, (struct sockaddr *)&dp, &len));
    printf("  client's name %s\n", addr_text(&cn, 0));
    printf("  the peer accept gave is the client's name: %d; getpeername agrees: %d\n", memcmp(&from, &cn, sizeof cn) == 0, memcmp(&dp, &cn, sizeof cn) == 0);
    printf("  the client's peer is the listener's port: %d; the accepted socket's name too: %d\n", cp.sin_port == htons(port) && cp.sin_addr.s_addr == htonl(INADDR_LOOPBACK),
           memcmp(&dn, &cp, sizeof dn) == 0);
    printf("  the client got an ephemeral port: %d\n", ntohs(cn.sin_port) >= 49152);
    len = 4;
    SHOW("getpeername with length 4", getpeername(d, (struct sockaddr *)&dp, &len));

    /* Data. */
    SHOW("send 5", send(c, "hello", 5, 0));
    SHOW("send 0", send(c, "", 0, 0));
    SHOW("send 6", send(c, " world", 6, 0));
    Sleep(100);
    memset(buf, 0, sizeof buf);
    SHOW("recv peek 4", recv(d, buf, 4, MSG_PEEK));
    printf("  [%s]\n", buf);
    memset(buf, 0, sizeof buf);
    SHOW("recv peek 100", recv(d, buf, 100, MSG_PEEK));
    printf("  [%s]\n", buf);
    memset(buf, 0, sizeof buf);
    SHOW("recv 3", recv(d, buf, 3, 0));
    printf("  [%s]\n", buf);
    memset(buf, 0, sizeof buf);
    SHOW("recv 100", recv(d, buf, 100, 0));
    printf("  [%s]\n", buf);
    SHOW("send with MSG_DONTROUTE", send(c, "abc", 3, MSG_DONTROUTE));
    Sleep(100);
    /* (With nothing to read, a recv of 0 bytes waits for data.) */
    SHOW("recv 0 bytes", recv(d, buf, 0, 0));
    SHOW("recv with a bad flag", recv(d, buf, 10, 0x4000));
    SHOW("send with a bad flag", send(c, "abc", 3, 0x4000));
    SHOW("send with a NULL buffer", send(c, NULL, 3, 0));
    SHOW("send with a negative length", send(c, "abc", -1, 0));
    SHOW("recv 3", recv(d, buf, 3, 0));

    /* MSG_WAITALL waits for all of it, across sends. */
    SHOW("send 3", send(c, "one", 3, 0));
    SHOW("send 3", send(c, "two", 3, 0));
    memset(buf, 0, sizeof buf);
    SHOW("recv 6 waitall", recv(d, buf, 6, MSG_WAITALL));
    printf("  [%s]\n", buf);

    /* A megabyte one way with a thread reading, blocking sends of 100 KB. */
    static char big[100000];
    unsigned want = 0;
    for (int i = 0; i < 1000000; i++)
        want = want * 31 + (unsigned char)(i * 7 + (i >> 8));
    reader_sock = d;
    HANDLE th = CreateThread(NULL, 0, reader, NULL, 0, NULL);
    int sent = 0, ok = 1;
    for (int k = 0; k < 10; k++) {
        for (int i = 0; i < (int)sizeof big; i++)
            big[i] = (char)((k * 100000 + i) * 7 + ((k * 100000 + i) >> 8));
        int n = send(c, big, sizeof big, 0);
        if (n != (int)sizeof big)
            ok = 0;
        sent += n;
    }
    SHOW("shutdown send", shutdown(c, SD_SEND));
    WaitForSingleObject(th, INFINITE);
    DWORD code;
    GetExitCodeThread(th, &code);
    CloseHandle(th);
    printf("each send took all: %d, sent %d, the reader got %lld, same bytes %d, it ended with %lu\n", ok, sent, reader_got, reader_sum == want, code);

    SHOW("send after shutdown", send(c, "x", 1, 0));
    SHOW("shutdown send again", shutdown(c, SD_SEND));
    SHOW("recv on the end that read the FIN", recv(d, buf, 10, 0));
    SHOW("recv again", recv(d, buf, 10, 0));
    SHOW("send the other way", send(d, "back", 4, 0));
    memset(buf, 0, sizeof buf);
    SHOW("recv on the end that shut down sending", recv(c, buf, 10, 0));
    printf("  [%s]\n", buf);
    SHOW("shutdown with 3", shutdown(d, 3));
    SHOW("shutdown with -1", shutdown(d, -1));
    SHOW("shutdown receive", shutdown(c, SD_RECEIVE));
    SHOW("recv after shutdown receive", recv(c, buf, 10, 0));
    SHOW("shutdown both", shutdown(d, SD_BOTH));
    SHOW("send after shutdown both", send(d, "x", 1, 0));
    SHOW("recv after shutdown both", recv(d, buf, 10, 0));
    SHOW("getpeername after shutdown both", getpeername(d, (struct sockaddr *)&dp, (len = sizeof dp, &len)));
    SHOW("closesocket", closesocket(d));
    SHOW("closesocket", closesocket(c));

    /* A port nobody listens on. */
    SOCKET gone = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    a = loop_addr(0);
    bind(gone, (struct sockaddr *)&a, sizeof a);
    unsigned short free_port = port_of(gone);
    closesocket(gone);
    c = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    a = loop_addr(free_port);
    SHOW("connect to a closed port", connect(c, (struct sockaddr *)&a, sizeof a));
    SHOW("connect to it again", connect(c, (struct sockaddr *)&a, sizeof a));
    len = sizeof a;
    SHOW("getpeername after the refusal", getpeername(c, (struct sockaddr *)&a, &len));
    closesocket(c);

    /* An explicit bind, then connect: the address and port bound are kept. */
    c = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    a = loop_addr(0);
    bind(c, (struct sockaddr *)&a, sizeof a);
    unsigned short mine = port_of(c);
    b = loop_addr(port);
    SHOW("connect after bind", connect(c, (struct sockaddr *)&b, sizeof b));
    printf("  kept its port: %d\n", port_of(c) == mine);
    d = accept(s, (struct sockaddr *)&from, (len = sizeof from, &len));
    printf("  accept saw that port: %d\n", ntohs(from.sin_port) == mine);
    closesocket(d);
    closesocket(c);

    /* A backlog of 1: connections beyond it while nobody accepts. */
    SOCKET l1 = listener(1);
    b = loop_addr(port_of(l1));
    SOCKET cs[3];
    for (int i = 0; i < 3; i++) {
        cs[i] = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
        u_long nb = 1;
        ioctlsocket(cs[i], FIONBIO, &nb);
        connect(cs[i], (struct sockaddr *)&b, sizeof b);
    }
    Sleep(300);
    SOCKET acc = accept(l1, NULL, NULL);
    printf("a backlog of 1: the first is accepted %d\n", acc != INVALID_SOCKET);
    closesocket(acc);
    for (int i = 0; i < 3; i++)
        closesocket(cs[i]);
    closesocket(l1);

    /* A receive buffer that is not memory: the data taken out cannot be
       given, and Windows ends the connection. */
    for (int k = 0; k < 2; k++) {
        d = connect_pair(s, &c);
        SHOW("send 4", send(c, "abcd", 4, 0));
        Sleep(100);
        if (k == 0)
            SHOW("recv with a NULL buffer", recv(d, NULL, 3, 0));
        else
            SHOW("recv into memory not ours", recv(d, (char *)16, 4, 0));
        SHOW("recv again", recv(d, buf, 4, 0));
        SHOW("send on that end", send(d, "x", 1, 0));
        Sleep(100);
        SHOW("the peer's recv", recv(c, buf, 4, 0));
        SHOW("the peer's send", send(c, "abcd", 4, 0));
        closesocket(c);
        closesocket(d);
    }
    /* With nothing to read yet. */
    d = connect_pair(s, &c);
    SHOW("recv with a NULL buffer, nothing to read", recv(d, NULL, 3, 0));
    closesocket(c);
    closesocket(d);

    SHOW("closesocket the listener", closesocket(s));
    WSACleanup();
    return 0;
}
