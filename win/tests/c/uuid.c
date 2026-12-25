/* UUIDs of rpcrt4: made, written, read, compared, hashed. */
// libs: rpcrt4
#include <windows.h>
#include <rpc.h>
#include <stdio.h>
#include <string.h>

static const UUID DNS = {0x6ba7b810, 0x9dad, 0x11d1, {0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30, 0xc8}};

static void made(void)
{
    UUID a, b, c;
    RPC_STATUS s, t;
    s = UuidCreate(&a);
    t = UuidCreate(&b);
    printf("random: %ld %ld, version %x, variant %x, differ %d\n", s, t, a.Data3 >> 12, a.Data4[0] >> 6, memcmp(&a, &b, sizeof a) != 0);
    s = UuidCreateSequential(&a);
    t = UuidCreateSequential(&b);
    UuidCreateSequential(&c);
    /* RPC_S_UUID_LOCAL_ONLY where no network card gives the node. */
    printf("in order: %d %d, version %x, variant %x, one source %d, later %d\n", s == RPC_S_OK || s == RPC_S_UUID_LOCAL_ONLY, s == t, a.Data3 >> 12, a.Data4[0] >> 6, memcmp(a.Data4, b.Data4, 8) == 0, (LONG)(b.Data1 - a.Data1) > 0 && (LONG)(c.Data1 - b.Data1) > 0);
    s = UuidCreateNil(&a);
    printf("nil: %ld %lx %x\n", s, a.Data1, a.Data4[7]);
}

static void text(void)
{
    static const char *const TEXTS[] = {
        "6ba7b810-9dad-11d1-80b4-00c04fd430c8", "6BA7B810-9DAD-11D1-80B4-00C04FD430C8", "{6ba7b810-9dad-11d1-80b4-00c04fd430c8}", "6ba7b810-9dad-11d1-80b4-00c04fd430c",
        "6ba7b810-9dad-11d1-80b4-00c04fd430c8 ", " 6ba7b810-9dad-11d1-80b4-00c04fd430c8", "6ba7b8109dad11d180b400c04fd430c8", "6ba7b810-9dad-11d1-80b400-c04fd430c8",
        "gba7b810-9dad-11d1-80b4-00c04fd430c8", "", "00000000-0000-0000-0000-000000000000"};
    RPC_CSTR narrow = NULL;
    RPC_WSTR wide = NULL;
    wchar_t w[60];
    UUID u;
    RPC_STATUS s;
    int i, j;
    for (i = 0; i < 11; i++) {
        memset(&u, 0x55, sizeof u);
        s = UuidFromStringA((RPC_CSTR)TEXTS[i], &u);
        printf("[%s]: %ld %08lx %04x %04x", TEXTS[i], s, u.Data1, u.Data2, u.Data3);
        for (j = 0; j < 8; j++)
            printf(" %02x", u.Data4[j]);
        MultiByteToWideChar(CP_ACP, 0, TEXTS[i], -1, w, 60);
        printf(", wide: %ld\n", UuidFromStringW((RPC_WSTR)w, &u));
    }
    memset(&u, 0x55, sizeof u);
    s = UuidFromStringA(NULL, &u);
    printf("null: %ld %lx\n", s, u.Data1);
    u = DNS;
    s = UuidToStringA(&u, &narrow);
    printf("written: %ld %s", s, (char *)narrow);
    s = UuidToStringW(&u, &wide);
    printf(" %ld %ls\n", s, (wchar_t *)wide);
    s = RpcStringFreeA(&narrow);
    printf("freed: %ld %d, again: %ld", s, narrow == NULL, RpcStringFreeA(&narrow));
    s = RpcStringFreeW(&wide);
    printf(", wide: %ld %d\n", s, wide == NULL);
}

static void compared(void)
{
    UUID u[7], x;
    RPC_STATUS s = 9;
    int i, j;
    memset(u, 0, sizeof u);
    u[1].Data1 = 1;
    u[2].Data1 = 0x80000000;
    u[3].Data2 = 0x8000;
    u[4].Data4[0] = 0x80;
    u[5].Data4[7] = 1;
    u[6] = DNS;
    for (i = 0; i < 7; i++) {
        for (j = 0; j < 7; j++)
            printf("%2d ", UuidCompare(&u[i], &u[j], &s));
        printf(" hash %u, nil %d, like the last %d\n", UuidHash(&u[i], &s), UuidIsNil(&u[i], &s), UuidEqual(&u[i], &u[6], &s));
    }
    x = u[1];
    printf("status %ld, null: %d %d %d %d %d\n", s, UuidCompare(NULL, &x, &s), UuidCompare(&x, NULL, &s), UuidEqual(NULL, &u[0], &s), UuidIsNil(NULL, &s), UuidHash(NULL, &s));
}

int main(void)
{
    made();
    text();
    compared();
    return 0;
}
