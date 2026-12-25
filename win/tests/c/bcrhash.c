/* bcrypt.dll's hashes: MD5, SHA-1 and SHA-2 digests, HMAC and PBKDF2 keys
   against known answers, whole and in pieces, copies and reusable hashes,
   the pseudo-handles, the properties, and the errors of each call. */
// libs: bcrypt
#undef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00 /* BCryptHash */
#include <windows.h>
#include <bcrypt.h>
#include <stdio.h>
#include <string.h>

/* Constants older headers do not have. */
#define REUSABLE 0x20
#define PSEUDO(n) ((BCRYPT_ALG_HANDLE)(ULONG_PTR)(n))

static UCHAR digest[64];
/* A null pointer the compiler does not know to be one. */
static void *volatile nothing;

static const WCHAR *const names[] = {L"MD5", L"SHA1", L"SHA256", L"SHA384", L"SHA512"};
static const ULONG sizes[] = {16, 20, 32, 48, 64};

static void show(const char *what, NTSTATUS s)
{
    printf("%s: %#lx\n", what, (unsigned long)s);
}

#define RUN(call) show(#call, call)

static void print(const char *what, ULONG n)
{
    ULONG i;
    printf("%s ", what);
    for (i = 0; i < n; i++)
        printf("%02x", digest[i]);
    printf("\n");
}

static UCHAR *bytes(const char *text)
{
    return (UCHAR *)text;
}

static BCRYPT_ALG_HANDLE algorithm(const WCHAR *name, ULONG flags)
{
    BCRYPT_ALG_HANDLE a = NULL;
    NTSTATUS s = BCryptOpenAlgorithmProvider(&a, name, NULL, flags);
    if (s != 0)
        printf("open %ls: %#lx\n", name, (unsigned long)s);
    return a;
}

/* Every algorithm: a digest whole, the same in pieces, HMACs, PBKDF2. */
static void answers(void)
{
    static UCHAR long_key[200], message[1000];
    int i;
    memset(long_key, 0xAA, sizeof long_key);
    for (i = 0; i < 1000; i++)
        message[i] = (UCHAR)(i * 7 + 1);
    for (i = 0; i < 5; i++) {
        BCRYPT_ALG_HANDLE a = algorithm(names[i], 0), m = algorithm(names[i], BCRYPT_ALG_HANDLE_HMAC_FLAG);
        BCRYPT_HASH_HANDLE h = NULL;
        ULONG at = 0, step = 1, n = sizes[i];
        printf("%ls\n", names[i]);
        BCryptHash(a, NULL, 0, bytes("abc"), 3, digest, n);
        print("  abc", n);
        BCryptHash(a, NULL, 0, message, 1000, digest, n);
        print("  whole", n);
        BCryptCreateHash(a, &h, NULL, 0, NULL, 0, 0);
        while (at < 1000) {
            ULONG k = step < 1000 - at ? step : 1000 - at;
            BCryptHashData(h, message + at, k, 0);
            at += k;
            step = step * 2 + 1;
        }
        BCryptFinishHash(h, digest, n, 0);
        BCryptDestroyHash(h);
        print("  pieces", n);
        BCryptHash(m, bytes("key"), 3, bytes("abc"), 3, digest, n);
        print("  hmac", n);
        BCryptHash(m, long_key, 200, message, 1000, digest, n);
        print("  hmac, long key", n);
        BCryptHash(m, NULL, 0, bytes("abc"), 3, digest, n);
        print("  hmac, no key", n);
        BCryptDeriveKeyPBKDF2(m, bytes("password"), 8, bytes("salt"), 4, 100, digest, 60, 0);
        print("  pbkdf2", 60);
        BCryptCloseAlgorithmProvider(a, 0);
        BCryptCloseAlgorithmProvider(m, 0);
    }
    BCryptHash(PSEUDO(0x31), NULL, 0, bytes("abc"), 3, digest, 20);
    print("pseudo-handle of SHA1", 20);
    BCryptHash(PSEUDO(0xB1), bytes("key"), 3, bytes("abc"), 3, digest, 32);
    print("pseudo-handle of HMAC-SHA256", 32);
}

static void objects(void)
{
    static UCHAR memory[2000];
    BCRYPT_ALG_HANDLE a = algorithm(L"SHA256", 0), m = algorithm(L"SHA256", BCRYPT_ALG_HANDLE_HMAC_FLAG), r = algorithm(L"SHA256", REUSABLE);
    BCRYPT_ALG_HANDLE g = algorithm(L"RNG", 0);
    BCRYPT_HASH_HANDLE h = NULL, h2 = NULL;

    RUN(BCryptCreateHash(a, &h, NULL, 0, NULL, 0, 0));
    RUN(BCryptFinishHash(h, digest, 31, 0));
    RUN(BCryptFinishHash(h, digest, 33, 0));
    RUN(BCryptFinishHash(h, nothing, 32, 0));
    RUN(BCryptFinishHash(h, digest, 32, 1));
    RUN(BCryptHashData(h, bytes("a"), 1, 1));
    RUN(BCryptHashData(h, nothing, 0, 0));
    RUN(BCryptHashData(h, bytes("ab"), 2, 0));
    RUN(BCryptDuplicateHash(h, &h2, NULL, 0, 0));
    RUN(BCryptDuplicateHash(h, nothing, NULL, 0, 0));
    RUN(BCryptHashData(h2, bytes("c"), 1, 0));
    RUN(BCryptFinishHash(h2, digest, 32, 0));
    print("the copy, abc", 32);
    RUN(BCryptFinishHash(h, digest, 32, 0));
    print("the first, ab", 32);
    RUN(BCryptFinishHash(h, digest, 32, 0));
    RUN(BCryptHashData(h, bytes("a"), 1, 0));
    RUN(BCryptDestroyHash(h));
    RUN(BCryptDestroyHash(h2));
    RUN(BCryptDestroyHash(NULL));
    RUN(BCryptDestroyHash(a));

    RUN(BCryptCreateHash(r, &h, NULL, 0, NULL, 0, 0));
    BCryptHashData(h, bytes("abc"), 3, 0);
    BCryptFinishHash(h, digest, 32, 0);
    print("reusable, abc", 32);
    BCryptFinishHash(h, digest, 32, 0);
    print("then empty", 32);
    BCryptDestroyHash(h);
    RUN(BCryptCreateHash(m, &h, NULL, 0, bytes("key"), 3, REUSABLE));
    BCryptFinishHash(h, digest, 32, 0);
    BCryptHashData(h, bytes("abc"), 3, 0);
    BCryptFinishHash(h, digest, 32, 0);
    print("reusable with a key, abc", 32);
    BCryptDestroyHash(h);

    RUN(BCryptCreateHash(a, &h, memory, 10, NULL, 0, 0));
    RUN(BCryptCreateHash(a, &h, NULL, 2000, NULL, 0, 0));
    RUN(BCryptCreateHash(a, &h, memory, sizeof memory, NULL, 0, 0));
    BCryptHashData(h, bytes("abc"), 3, 0);
    RUN(BCryptCloseAlgorithmProvider(a, 0));
    RUN(BCryptFinishHash(h, digest, 32, 0));
    print("in the program's memory, after its algorithm is closed", 32);
    BCryptDestroyHash(h);

    a = algorithm(L"SHA256", 0);
    RUN(BCryptCreateHash(a, &h, NULL, 0, bytes("key"), 3, 0));
    RUN(BCryptCreateHash(a, &h, NULL, 0, NULL, 0, 1));
    RUN(BCryptCreateHash(a, nothing, NULL, 0, NULL, 0, 0));
    RUN(BCryptCreateHash(NULL, &h, NULL, 0, NULL, 0, 0));
    RUN(BCryptCreateHash(g, &h, NULL, 0, NULL, 0, 0));
    RUN(BCryptHashData(a, bytes("a"), 1, 0));
    RUN(BCryptHashData(NULL, bytes("a"), 1, 0));
    RUN(BCryptHash(a, bytes("key"), 3, bytes("abc"), 3, digest, 32));
    RUN(BCryptHash(a, NULL, 0, bytes("abc"), 3, digest, 31));
    RUN(BCryptHash(NULL, NULL, 0, bytes("abc"), 3, digest, 32));
    RUN(BCryptHash(g, NULL, 0, bytes("abc"), 3, digest, 32));
    RUN(BCryptGenRandom(a, digest, 3, 0));

    RUN(BCryptDeriveKeyPBKDF2(a, bytes("p"), 1, bytes("s"), 1, 1, digest, 20, 0));
    RUN(BCryptDeriveKeyPBKDF2(NULL, bytes("p"), 1, bytes("s"), 1, 1, digest, 20, 0));
    RUN(BCryptDeriveKeyPBKDF2(m, bytes("p"), 1, bytes("s"), 1, 0, digest, 20, 0));
    RUN(BCryptDeriveKeyPBKDF2(m, bytes("p"), 1, bytes("s"), 1, 1, digest, 0, 0));
    RUN(BCryptDeriveKeyPBKDF2(m, bytes("p"), 1, bytes("s"), 1, 1, digest, 20, 1));
    RUN(BCryptDeriveKeyPBKDF2(m, nothing, 1, bytes("s"), 1, 1, digest, 20, 0));
    RUN(BCryptDeriveKeyPBKDF2(m, NULL, 0, NULL, 0, 1, digest, 20, 0));
    print("no password, no salt", 20);
}

static void property(const char *what, BCRYPT_HANDLE h, const WCHAR *name)
{
    union {
        UCHAR bytes[200];
        WCHAR text[100];
        ULONG number;
        BCRYPT_OID_LIST oids;
    } v;
    ULONG n = 0, i;
    NTSTATUS s = BCryptGetProperty(h, name, v.bytes, sizeof v, &n, 0);
    printf("%s %ls: %#lx", what, name, (unsigned long)s);
    if (s == 0 && wcscmp(name, L"AlgorithmName") == 0)
        printf(" %ls, %lu bytes", v.text, (unsigned long)n);
    else if (s == 0 && wcscmp(name, L"HashOIDList") == 0)
        for (i = 0; i < v.oids.dwOIDCount; i++)
            printf(" %lu:%02x", (unsigned long)v.oids.pOIDs[i].cbOID, v.oids.pOIDs[i].pbOID[2]);
    else if (s == 0 && n == 4 && wcscmp(name, L"ObjectLength") != 0)
        printf(" %lu", (unsigned long)v.number);
    printf("\n");
}

static void properties(void)
{
    static const WCHAR *const known[] = {L"AlgorithmName", L"ObjectLength", L"HashDigestLength", L"HashBlockLength", L"HashOIDList", L"IsKeyedHash", L"nope", L"algorithmname"};
    BCRYPT_ALG_HANDLE m = algorithm(L"SHA1", BCRYPT_ALG_HANDLE_HMAC_FLAG), g = algorithm(L"RNG", 0), a;
    BCRYPT_HASH_HANDLE h = NULL;
    UCHAR tight[4];
    ULONG n = 0, i;
    BCryptCreateHash(m, &h, NULL, 0, bytes("k"), 1, 0);
    for (i = 0; i < 8; i++) {
        property("SHA1", m, known[i]);
        property("its hash", h, known[i]);
        property("pseudo SHA512", PSEUDO(0x61), known[i]);
        property("RNG", g, known[i]);
    }
    RUN(BCryptGetProperty(m, L"AlgorithmName", tight, 3, &n, 0));
    printf("needed %lu\n", (unsigned long)n);
    RUN(BCryptGetProperty(m, L"AlgorithmName", NULL, 0, &n, 0));
    RUN(BCryptGetProperty(m, L"AlgorithmName", tight, 4, nothing, 0));
    RUN(BCryptGetProperty(m, L"AlgorithmName", tight, 4, &n, 1));
    RUN(BCryptGetProperty(m, nothing, tight, 4, &n, 0));
    RUN(BCryptGetProperty(NULL, L"AlgorithmName", tight, 4, &n, 0));
    RUN(BCryptSetProperty(m, L"nope", tight, 4, 0));
    RUN(BCryptSetProperty(h, L"nope", tight, 4, 0));
    RUN(BCryptSetProperty(g, L"nope", tight, 4, 0));
    RUN(BCryptSetProperty(PSEUDO(0x61), L"nope", tight, 4, 0));

    RUN(BCryptOpenAlgorithmProvider(&a, L"sha1", NULL, 0));
    RUN(BCryptOpenAlgorithmProvider(&a, L"SHA", NULL, 0));
    RUN(BCryptOpenAlgorithmProvider(&a, L"SHA1", L"nope", 0));
    RUN(BCryptOpenAlgorithmProvider(&a, L"SHA1", MS_PRIMITIVE_PROVIDER, 0));
    RUN(BCryptOpenAlgorithmProvider(&a, L"SHA1", NULL, 1));
    RUN(BCryptOpenAlgorithmProvider(&a, L"RNG", NULL, BCRYPT_ALG_HANDLE_HMAC_FLAG));
    RUN(BCryptCloseAlgorithmProvider(PSEUDO(0x31), 0));
    BCryptDestroyHash(h);
    RUN(BCryptCloseAlgorithmProvider(m, 0));
    RUN(BCryptCloseAlgorithmProvider(m, 0));
}

/* Windows has more algorithms: whether ours are among them. */
static void lists(void)
{
    BCRYPT_ALGORITHM_IDENTIFIER *list = NULL;
    BCRYPT_PROVIDER_NAME *providers = NULL;
    ULONG count = 0, i, found = 0;
    int k;
    RUN(BCryptEnumAlgorithms(BCRYPT_HASH_OPERATION, &count, &list, 0));
    for (i = 0; i < count; i++)
        for (k = 0; k < 5; k++)
            found += wcscmp(list[i].pszName, names[k]) == 0 && list[i].dwClass == BCRYPT_HASH_INTERFACE;
    printf("found %lu\n", (unsigned long)found);
    BCryptFreeBuffer(list);
    RUN(BCryptEnumAlgorithms(0x1000, &count, &list, 0));
    RUN(BCryptEnumAlgorithms(BCRYPT_HASH_OPERATION, nothing, &list, 0));
    RUN(BCryptEnumProviders(L"SHA1", &count, &providers, 0));
    if (count)
        printf("%lu %ls\n", (unsigned long)count, providers[0].pszProviderName);
    BCryptFreeBuffer(providers);
    RUN(BCryptEnumProviders(L"nope", &count, &providers, 0));
    BCryptFreeBuffer(NULL);
}

int main(void)
{
    answers();
    objects();
    properties();
    lists();
    return 0;
}
