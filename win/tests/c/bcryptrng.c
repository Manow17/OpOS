/* bcrypt.dll's random numbers: BCryptGenRandom with the system's preferred
   generator, with a handle from BCryptOpenAlgorithmProvider and with the
   RNG pseudo-handle, and the errors of each call, compared with Windows.
   The bytes themselves are random: only relations are printed. */
// libs: bcrypt
#include <windows.h>
#include <bcrypt.h>
#include <stdio.h>
#include <string.h>

#ifndef BCRYPT_RNG_ALG_HANDLE
#define BCRYPT_RNG_ALG_HANDLE ((BCRYPT_ALG_HANDLE)0x00000081)
#endif

static int nonzero(const unsigned char *p, size_t n)
{
    size_t i;
    for (i = 0; i < n; i++)
        if (p[i])
            return 1;
    return 0;
}

/* Whether every byte value turns up about equally often in 256 KiB. */
static int looks_uniform(BCRYPT_ALG_HANDLE h, ULONG flags)
{
    static unsigned char buf[256 * 1024];
    unsigned counts[256] = {0};
    size_t i;
    if (BCryptGenRandom(h, buf, sizeof buf, flags) != 0)
        return 0;
    for (i = 0; i < sizeof buf; i++)
        counts[buf[i]]++;
    for (i = 0; i < 256; i++)
        if (counts[i] < 1024 - 160 || counts[i] > 1024 + 160)
            return 0;
    return 1;
}

int main(void)
{
    unsigned char a[64], b[64], guard[80];
    BCRYPT_ALG_HANDLE h = NULL, h2 = NULL;
    NTSTATUS s1, s2;

    memset(a, 0, sizeof a);
    memset(b, 0, sizeof b);
    s1 = BCryptGenRandom(NULL, a, sizeof a, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
    s2 = BCryptGenRandom(NULL, b, sizeof b, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
    printf("system preferred: %#lx %#lx, filled %d %d, differ %d\n", (unsigned long)s1, (unsigned long)s2, nonzero(a, sizeof a), nonzero(b, sizeof b), memcmp(a, b, sizeof a) != 0);
    printf("uniform: %d\n", looks_uniform(NULL, BCRYPT_USE_SYSTEM_PREFERRED_RNG));

    /* Only the bytes asked for are written. */
    memset(guard, 0xA5, sizeof guard);
    s1 = BCryptGenRandom(NULL, guard + 8, 5, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
    printf("5 bytes: %#lx, before untouched %d, after untouched %d\n", (unsigned long)s1, guard[7] == 0xA5, guard[13] == 0xA5 && guard[79] == 0xA5);
    s1 = BCryptGenRandom(NULL, a, 0, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
    printf("0 bytes: %#lx\n", (unsigned long)s1);
    s1 = BCryptGenRandom(NULL, NULL, 0, BCRYPT_USE_SYSTEM_PREFERRED_RNG);
    printf("0 bytes, no buffer: %#lx\n", (unsigned long)s1);

    /* Errors without a handle. */
    printf("no handle, no flag: %#lx\n", (unsigned long)BCryptGenRandom(NULL, a, 16, 0));
    printf("no handle, unknown flag: %#lx\n", (unsigned long)BCryptGenRandom(NULL, a, 16, 0x100));
    printf("no handle, both flags: %#lx\n", (unsigned long)BCryptGenRandom(NULL, a, 16, BCRYPT_USE_SYSTEM_PREFERRED_RNG | BCRYPT_RNG_USE_ENTROPY_IN_BUFFER));

    /* A provider. */
    s1 = BCryptOpenAlgorithmProvider(&h, BCRYPT_RNG_ALGORITHM, NULL, 0);
    printf("open RNG: %#lx, handle %s\n", (unsigned long)s1, h ? "set" : "null");
    memset(a, 0, sizeof a);
    s1 = BCryptGenRandom(h, a, sizeof a, 0);
    printf("with the handle: %#lx, filled %d\n", (unsigned long)s1, nonzero(a, sizeof a));
    printf("with the handle, entropy flag: %#lx\n", (unsigned long)BCryptGenRandom(h, a, 16, BCRYPT_RNG_USE_ENTROPY_IN_BUFFER));
    printf("with the handle and the preferred flag: %#lx\n", (unsigned long)BCryptGenRandom(h, a, 16, BCRYPT_USE_SYSTEM_PREFERRED_RNG));
    printf("uniform with the handle: %d\n", looks_uniform(h, 0));
    s1 = BCryptOpenAlgorithmProvider(&h2, L"rng", NULL, 0);
    printf("open \"rng\": %#lx\n", (unsigned long)s1);
    if (s1 == 0)
        BCryptCloseAlgorithmProvider(h2, 0);
    printf("close: %#lx\n", (unsigned long)BCryptCloseAlgorithmProvider(h, 0));
    printf("close null: %#lx\n", (unsigned long)BCryptCloseAlgorithmProvider(NULL, 0));

    /* The pseudo-handle (Windows 10 and later). */
    memset(a, 0, sizeof a);
    s1 = BCryptGenRandom(BCRYPT_RNG_ALG_HANDLE, a, sizeof a, 0);
    printf("pseudo-handle: %#lx, filled %d\n", (unsigned long)s1, nonzero(a, sizeof a));

    /* Providers that do not exist, and bad arguments. */
    h2 = NULL;
    printf("open \"NOPE\": %#lx\n", (unsigned long)BCryptOpenAlgorithmProvider(&h2, L"NOPE", NULL, 0));
    printf("open with no out pointer: %#lx\n", (unsigned long)BCryptOpenAlgorithmProvider(NULL, BCRYPT_RNG_ALGORITHM, NULL, 0));
    printf("open with no name: %#lx\n", (unsigned long)BCryptOpenAlgorithmProvider(&h2, NULL, NULL, 0));
    printf("open with a bad flag: %#lx\n", (unsigned long)BCryptOpenAlgorithmProvider(&h2, BCRYPT_RNG_ALGORITHM, NULL, 0x80000000));
    return 0;
}
