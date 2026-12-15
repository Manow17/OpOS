/* ws2_32's byte-order and address conversions: htons and the others,
   inet_addr's forms (octal, hex, the short forms, what may follow),
   inet_ntoa, inet_pton and inet_ntop for IPv4 and IPv6 (the strict forms,
   compression of zeros, embedded IPv4, every error), compared with
   Windows. None of them needs WSAStartup. */
// libs: ws2_32
#include <winsock2.h>
#include <ws2tcpip.h>
#include <stdio.h>
#include <string.h>

static void addr(const char *s)
{
    WSASetLastError(1234);
    unsigned long a = inet_addr(s);
    printf("inet_addr(\"%s\") = %08lx, error %d\n", s, (unsigned long)ntohl(a), WSAGetLastError());
}

static void pton4(const char *s)
{
    unsigned char b[4] = {0xEE, 0xEE, 0xEE, 0xEE};
    WSASetLastError(1234);
    int r = inet_pton(AF_INET, s, b);
    /* What a failed call leaves in the buffer is not part of its contract
       (Windows's parser writes as it goes). */
    if (r == 1)
        printf("inet_pton(4, \"%s\") = %d, %02x%02x%02x%02x\n", s, r, b[0], b[1], b[2], b[3]);
    else
        printf("inet_pton(4, \"%s\") = %d, error %d\n", s, r, WSAGetLastError());
}

static void pton6(const char *s)
{
    unsigned char b[16];
    memset(b, 0xEE, sizeof b);
    WSASetLastError(1234);
    int r = inet_pton(AF_INET6, s, b);
    printf("inet_pton(6, \"%s\") = %d, error %d", s, r, r == 1 ? 0 : WSAGetLastError());
    if (r == 1) {
        printf(", ");
        for (int i = 0; i < 16; i++)
            printf("%02x", b[i]);
    }
    printf("\n");
    if (r == 1) {
        char out[INET6_ADDRSTRLEN + 8];
        memset(out, 'x', sizeof out);
        const char *p = inet_ntop(AF_INET6, b, out, sizeof out);
        printf("  inet_ntop: %s\n", p ? p : "(null)");
    }
}

static void ntop6(const unsigned char *b, const char *what)
{
    char out[INET6_ADDRSTRLEN];
    const char *p = inet_ntop(AF_INET6, b, out, sizeof out);
    printf("inet_ntop(6, %s) = %s\n", what, p ? p : "(null)");
}

int main(void)
{
    printf("htons(0x1234) = %04x, ntohs = %04x\n", htons(0x1234), ntohs(0x1234));
    printf("htonl(0x12345678) = %08lx, ntohl = %08lx\n", (unsigned long)htonl(0x12345678), (unsigned long)ntohl(0x12345678));

    const char *forms[] = {
        "127.0.0.1", "1.2.3.4", "0.0.0.0", "255.255.255.255", "255.255.255.254",
        "127.1", "1.2.3", "10.65536", "1.16777215", "4294967295", "4294967296",
        "0x7f.0.0.1", "0x7F000001", "017.0.0.1", "0177.1", "08.1.1.1", "09",
        "1.2.3.4 ", " 1.2.3.4", "1.2.3.4x", "1.2.3.4\t5", "1.2.3.4.5", "1..2.3",
        "1.2.3.", ".1.2.3", "", " ", "x", "256.1.1.1", "1.256.1.1", "1.2.256.1", "1.2.3.256",
        "0x", "0x1g", "1.2.3.4 garbage", "1.2.3.-4", "+1.2.3.4", "00000000001.2.3.4",
    };
    for (size_t i = 0; i < sizeof forms / sizeof forms[0]; i++)
        addr(forms[i]);
    WSASetLastError(1234);
    printf("inet_addr(NULL) = %08lx, error %d\n", (unsigned long)inet_addr(NULL), WSAGetLastError());

    struct in_addr in;
    in.s_addr = htonl(0x7F000001);
    char *a = inet_ntoa(in);
    printf("inet_ntoa(127.0.0.1) = %s\n", a);
    in.s_addr = htonl(0xFFFFFFFF);
    char *b = inet_ntoa(in);
    printf("inet_ntoa(255.255.255.255) = %s, same buffer %d\n", b, a == b);
    in.s_addr = 0;
    printf("inet_ntoa(0) = %s\n", inet_ntoa(in));
    in.s_addr = htonl(0x0A00020F);
    printf("inet_ntoa(10.0.2.15) = %s\n", inet_ntoa(in));

    const char *strict[] = {"127.0.0.1", "0.0.0.0", "255.255.255.255", "127.1", "0x7f.0.0.1", "017.0.0.1",
                            "01.2.3.4", "1.2.3.4 ", "1.2.3.256", "", "1.2.3.4.5", "1..2.3", "00.0.0.0", "1.2.3.04"};
    for (size_t i = 0; i < sizeof strict / sizeof strict[0]; i++)
        pton4(strict[i]);

    const char *six[] = {"::", "::1", "1::", "1:2:3:4:5:6:7:8", "1:0:0:0:0:0:0:8", "1:0:0:2:0:0:0:3",
                         "1:0:0:2:0:0:3:4", "0:0:1:0:0:0:0:0", "fe80::1", "FE80::ABCD:ef01", "::ffff:1.2.3.4",
                         "::1.2.3.4", "1::2:3.4.5.6", "::ffff:0:1.2.3.4", "64:ff9b::1.2.3.4", "1:2:3:4:5:6:1.2.3.4",
                         ":::", "1:::2", "1::2::3", "12345::", "1:2:3:4:5:6:7:8:9", "1:2:3:4:5:6:7", "g::",
                         "::ffff:1.2.3", "::ffff:1.2.3.256", "fe80::1%1", " ::1", "::1 ", "1:2:3:4:5:6:7::",
                         "::2:3:4:5:6:7:8", "0001:0002::", "00001::", "::0:0", "1:0::"};
    for (size_t i = 0; i < sizeof six / sizeof six[0]; i++)
        pton6(six[i]);

    unsigned char v6[16];
    memset(v6, 0, sizeof v6);
    ntop6(v6, "zeros");
    v6[15] = 1;
    ntop6(v6, "::1");
    memset(v6, 0, sizeof v6);
    v6[10] = 0xFF;
    v6[11] = 0xFF;
    v6[12] = 192;
    v6[13] = 168;
    v6[15] = 1;
    ntop6(v6, "mapped");
    v6[10] = 0;
    v6[11] = 0;
    ntop6(v6, "compatible");
    memset(v6, 0, sizeof v6);
    v6[0] = 0x20;
    v6[1] = 0x01;
    v6[2] = 0x0d;
    v6[3] = 0xb8;
    v6[13] = 1;
    ntop6(v6, "2001:db8::1:0 style");
    for (int i = 0; i < 16; i++)
        v6[i] = (unsigned char)(i * 17);
    ntop6(v6, "every byte");
    memset(v6, 0, sizeof v6);
    v6[1] = 1;
    v6[9] = 1;
    ntop6(v6, "two runs of three");
    memset(v6, 0, sizeof v6);
    v6[1] = 1;
    v6[7] = 1;
    ntop6(v6, "runs of two and four");
    memset(v6, 0, sizeof v6);
    v6[3] = 1;
    v6[15] = 1;
    ntop6(v6, "runs of five and one... 0:1:0:0:0:0:0:1");
    memset(v6, 0, sizeof v6);
    v6[0] = 0x12;
    v6[15] = 0x34;
    ntop6(v6, "one hextet each end");
    memset(v6, 0xFF, sizeof v6);
    v6[2] = 0;
    v6[3] = 0;
    ntop6(v6, "one zero hextet");
    /* Which addresses are written with an IPv4 part. */
    static const unsigned short words[][8] = {
        {0, 0, 0, 0, 0, 0, 0, 0x0100}, {0, 0, 0, 0, 0, 0, 0, 0xFFFF}, {0, 0, 0, 0, 0, 0, 1, 0},
        {0, 0, 0, 0, 0, 0xFFFF, 0, 1}, {0, 0, 0, 0, 0, 0xFFFF, 0, 0}, {0, 0, 0, 0, 0xFFFF, 0, 0, 1},
        {0, 0, 0, 0, 0xFFFF, 0, 0x0102, 0x0304}, {0, 0, 0, 0, 0, 1, 0x0102, 0x0304}, {0, 0, 0, 0, 0, 0xFFFE, 0x0102, 0x0304},
        {1, 0, 0, 0, 0, 0xFFFF, 0x0102, 0x0304}, {0, 0, 0, 0, 0xFFFF, 0xFFFF, 0x0102, 0x0304}, {0x64, 0xff9b, 0, 0, 0, 0, 0x0102, 0x0304},
    };
    for (size_t k = 0; k < sizeof words / sizeof words[0]; k++) {
        char what[64];
        for (int i = 0; i < 8; i++) {
            v6[2 * i] = (unsigned char)(words[k][i] >> 8);
            v6[2 * i + 1] = (unsigned char)words[k][i];
        }
        snprintf(what, sizeof what, "%x %x %x %x %x %x %x %x", words[k][0], words[k][1], words[k][2], words[k][3], words[k][4], words[k][5], words[k][6], words[k][7]);
        ntop6(v6, what);
    }

    /* inet_ntop's buffers and families. */
    unsigned char v4[4] = {192, 168, 0, 1};
    char tiny[32];
    const char *r;
    for (size_t len = 10; len <= 17; len++) {
        memset(tiny, 'x', sizeof tiny);
        WSASetLastError(1234);
        r = inet_ntop(AF_INET, v4, tiny, len);
        printf("inet_ntop(4, len %u) = %s, error %d\n", (unsigned)len, r ? r : "(null)", r ? 0 : WSAGetLastError());
    }
    memset(v6, 0, sizeof v6);
    v6[15] = 1;
    for (size_t len = 2; len <= 4; len++) {
        WSASetLastError(1234);
        r = inet_ntop(AF_INET6, v6, tiny, len);
        printf("inet_ntop(6 ::1, len %u) = %s, error %d\n", (unsigned)len, r ? r : "(null)", r ? 0 : WSAGetLastError());
    }
    WSASetLastError(1234);
    r = inet_ntop(AF_INET, v4, NULL, 32);
    printf("inet_ntop(no buffer) = %s, error %d\n", r ? r : "(null)", r ? 0 : WSAGetLastError());
    WSASetLastError(1234);
    r = inet_ntop(7, v4, tiny, sizeof tiny);
    printf("inet_ntop(family 7) = %s, error %d\n", r ? r : "(null)", r ? 0 : WSAGetLastError());
    WSASetLastError(1234);
    int p = inet_pton(7, "1.2.3.4", v4);
    printf("inet_pton(family 7) = %d, error %d\n", p, WSAGetLastError());
    WSASetLastError(1234);
    p = inet_pton(AF_INET, NULL, v4);
    printf("inet_pton(NULL string) = %d, error %d\n", p, WSAGetLastError());
    WSASetLastError(1234);
    p = inet_pton(AF_INET, "1.2.3.4", NULL);
    printf("inet_pton(NULL out) = %d, error %d\n", p, WSAGetLastError());
    return 0;
}
