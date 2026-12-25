/* ntdll's IP addresses: RtlIpv4AddressToString, RtlIpv6StringToAddress and
   the others, narrow and wide. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

#define FIND(p, name) (p = (void *)GetProcAddress(GetModuleHandleA("ntdll.dll"), name))
#define COUNT(a) ((int)(sizeof(a) / sizeof *(a)))

static LONG(NTAPI *from4)(const char *, BOOLEAN, const char **, BYTE *);
static LONG(NTAPI *from4_ex)(const char *, BOOLEAN, BYTE *, USHORT *);
static LONG(NTAPI *from6)(const char *, const char **, BYTE *);
static LONG(NTAPI *from6_ex)(const char *, BYTE *, ULONG *, USHORT *);
static char *(NTAPI *to4)(const BYTE *, char *);
static LONG(NTAPI *to4_ex)(const BYTE *, USHORT, char *, ULONG *);
static char *(NTAPI *to6)(const BYTE *, char *);
static LONG(NTAPI *to6_ex)(const BYTE *, ULONG, USHORT, char *, ULONG *);
static LONG(NTAPI *from6_wide)(const WCHAR *, BYTE *, ULONG *, USHORT *);
static LONG(NTAPI *to6_wide)(const BYTE *, ULONG, USHORT, WCHAR *, ULONG *);

static USHORT swap(USHORT v)
{
    return (USHORT)(v << 8 | v >> 8);
}

static void v4(const char *s, BOOLEAN strict)
{
    BYTE a[4] = {0}, b[4] = {0};
    const char *end = NULL;
    USHORT port = 0;
    LONG r = from4(s, strict, &end, a), x = from4_ex(s, strict, b, &port);
    printf("[%s]%s %lx at %d", s, strict ? " strictly" : "", (unsigned long)r, (int)(end - s));
    if (r >= 0)
        printf(" %d.%d.%d.%d", a[0], a[1], a[2], a[3]);
    printf("; with a port %lx %d.%d.%d.%d %d\n", (unsigned long)x, b[0], b[1], b[2], b[3], swap(port));
}

static void hex(const BYTE *a)
{
    int i;
    for (i = 0; i < 16; i++)
        printf("%02x", a[i]);
}

static void v6(const char *s)
{
    BYTE a[16];
    const char *end = NULL;
    ULONG scope = 0;
    USHORT port = 0;
    LONG r = from6(s, &end, a);
    printf("[%s] %lx", s, (unsigned long)r);
    if (r >= 0) {
        printf(" at %d ", (int)(end - s));
        hex(a);
    }
    r = from6_ex(s, a, &scope, &port);
    printf("; whole %lx", (unsigned long)r);
    if (r >= 0) {
        printf(" ");
        hex(a);
        printf(" %lu %d", scope, swap(port));
    }
    printf("\n");
}

static void text6(const WORD *w)
{
    BYTE a[16];
    char s[80];
    ULONG n = 80;
    int i, end;
    for (i = 0; i < 8; i++) {
        a[2 * i] = (BYTE)(w[i] >> 8);
        a[2 * i + 1] = (BYTE)w[i];
    }
    end = (int)(to6(a, s) - s);
    printf("[%s] %d", s, end);
    to6_ex(a, 7, swap(80), s, &n);
    printf(" [%s] %lu", s, n);
    n = 80;
    to6_ex(a, 7, 0, s, &n);
    printf(" [%s] %lu\n", s, n);
}

static void room(void)
{
    static const BYTE a[4] = {1, 20, 0, 255};
    static const ULONG sizes[] = {0, 10, 11, 14, 15, 40};
    char s[40];
    WCHAR w[60];
    ULONG n, scope = 0;
    USHORT port = 0;
    BYTE b[16];
    LONG r;
    int i;
    for (i = 0; i < 6; i++) {
        n = sizes[i];
        memcpy(s, "zz", 3);
        r = to4_ex(a, swap(80), s, &n);
        printf("in %lu: %lx, %lu [%s]\n", sizes[i], (unsigned long)r, n, s);
    }
    i = (int)(to4(a, s) - s);
    printf("[%s] %d\n", s, i);
    printf("null: %lx", (unsigned long)to4_ex(NULL, 0, s, &n));
    printf(" %lx\n", (unsigned long)to4_ex(a, 0, s, NULL));
    r = from6_wide(L"[fe80::1%9]:443", b, &scope, &port);
    printf("wide: %lx %lu %d", (unsigned long)r, scope, swap(port));
    n = 60;
    r = to6_wide(b, scope, port, w, &n);
    printf(" %lx [%ls] %lu\n", (unsigned long)r, w, n);
}

int main(void)
{
    static const char *const four[] = {"", "0", "1", "1.2", "1.2.3.4", "1.2.3.4.", "1.2.3.4x", "1..2", "x", "010.1.1.1", "08.1.1.1", "0x7f.1", "0x.1.1.1",
                                       "256.1.1.1", "1.2.65535", "1.2.65536", "4294967295", "4294967296", "1.2.3.4:80", "1.2.3.4:", "1.2.3.4:0", "1.2.3.4:010",
                                       "1.2.3.4:0x50", "1.2.3.4:65536"};
    static const char *const six[] = {"::", "::1", "1::", "1:2:3:4:5:6:7:8", "1:2:3:4:5:6:7", "1:2:3:4:5:6:7:8:9", "1:2:3:4:5:6:7::", "1:2:3:4::5:6:7:8",
                                      "1::2::3", "::ffff:1.2.3.4", "1:2:3:4:5:6:1.2.3.4", "1.2.3.4", "::1.2.3.256", "::1:g", "::g", ":1", "ABCD::abcd", "::1%5",
                                      "::1%", "::1%x", "[::1]", "[::1", "[::1]:80", "[::1]:", "[::1]:0x50", "[::1]:99999", "[::1%5]:80", "::1/64"};
    static const WORD words[][8] = {{0}, {0, 0, 0, 0, 0, 0, 0, 1}, {1, 2, 3, 4, 5, 6, 7, 8}, {0, 0, 0, 0, 0, 0, 0xA00, 1}, {0, 0, 0, 0, 0, 0xFFFF, 0x102, 0x304},
                                    {0, 0, 0, 0, 0xFFFF, 0, 0x102, 0x304}, {0xFE80, 0, 0, 0, 0xABCD, 0, 0, 0xEF01}, {1, 0, 0, 2, 0, 0, 0, 3},
                                    {1, 0, 2, 3, 4, 5, 6, 7}, {0xFE80, 0, 0, 0, 0x200, 0x5EFE, 0x102, 0x304}, {1, 2, 3, 0, 0, 0, 0, 0}};
    int i;
    FIND(from4, "RtlIpv4StringToAddressA");
    FIND(from4_ex, "RtlIpv4StringToAddressExA");
    FIND(from6, "RtlIpv6StringToAddressA");
    FIND(from6_ex, "RtlIpv6StringToAddressExA");
    FIND(to4, "RtlIpv4AddressToStringA");
    FIND(to4_ex, "RtlIpv4AddressToStringExA");
    FIND(to6, "RtlIpv6AddressToStringA");
    FIND(to6_ex, "RtlIpv6AddressToStringExA");
    FIND(from6_wide, "RtlIpv6StringToAddressExW");
    FIND(to6_wide, "RtlIpv6AddressToStringExW");
    for (i = 0; i < COUNT(four); i++) {
        v4(four[i], FALSE);
        v4(four[i], TRUE);
    }
    for (i = 0; i < COUNT(six); i++)
        v6(six[i]);
    for (i = 0; i < COUNT(words); i++)
        text6(words[i]);
    room();
    return 0;
}
