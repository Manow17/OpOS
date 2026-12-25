/* ncrypt without a provider, its hash functions that are bcrypt's, and
   bcryptprimitives' random bytes. */
// libs: ncrypt
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <ncrypt.h>

#define SHOW(call) shown(#call, (unsigned long)(call))

static void shown(const char *what, unsigned long result)
{
    char name[40];
    int i;
    for (i = 0; i < 39 && what[i] && what[i] != '('; i++)
        name[i] = what[i];
    name[i] = 0;
    printf("%s: %08lx\n", name, result);
}

static void keys(void)
{
    NCRYPT_PROV_HANDLE p = 1;
    NCRYPT_KEY_HANDLE k = 1;
    BYTE b[8] = {0};
    DWORD n;
    SECURITY_STATUS s = NCryptOpenStorageProvider(&p, L"No Such Provider", 0);
    printf("no such provider: refused %d, handle %d\n", s != 0, (int)p);
    SHOW(NCryptOpenStorageProvider(NULL, NULL, 0));
    SHOW(NCryptEnumStorageProviders(NULL, NULL, 0));
    SHOW(NCryptFreeObject(0));
    SHOW(NCryptGetProperty(0, L"x", b, 8, &n, 0));
    SHOW(NCryptSetProperty(0, L"x", b, 8, 0));
    SHOW(NCryptIsAlgSupported(0, L"RSA", 0));
    SHOW(NCryptOpenKey(0, &k, L"x", 0, 0));
    SHOW(NCryptCreatePersistedKey(0, &k, L"RSA", NULL, 0, 0));
    SHOW(NCryptFinalizeKey(0, 0));
    SHOW(NCryptDeleteKey(0, 0));
    SHOW(NCryptImportKey(0, 0, L"x", NULL, &k, b, 8, 0));
    SHOW(NCryptExportKey(0, 0, L"x", NULL, b, 8, &n, 0));
    SHOW(NCryptEncrypt(0, b, 8, NULL, b, 8, &n, 0));
    SHOW(NCryptDecrypt(0, b, 8, NULL, b, 8, &n, 0));
    SHOW(NCryptSignHash(0, NULL, b, 8, b, 8, &n, 0));
    SHOW(NCryptVerifySignature(0, NULL, b, 8, b, 8, 0));
    SHOW(NCryptFreeBuffer(NULL));
}

static void hash(void)
{
    typedef LONG(WINAPI * Open)(void **, const WCHAR *, const WCHAR *, ULONG);
    typedef LONG(WINAPI * Close)(void *, ULONG);
    HMODULE dll = GetModuleHandleA("ncrypt.dll");
    Open open = (Open)(void *)GetProcAddress(dll, "BCryptOpenAlgorithmProvider");
    Close close = (Close)(void *)GetProcAddress(dll, "BCryptCloseAlgorithmProvider");
    void *sha = NULL;
    LONG s = open(&sha, L"SHA256", NULL, 0);
    printf("bcrypt's here: %08lx, handle %d, ", (unsigned long)s, sha != NULL);
    printf("closed %08lx\n", (unsigned long)close(sha, 0));
}

static void random(void)
{
    static BYTE a[4096], b[4096];
    BOOL(WINAPI * prng)(BYTE *, SIZE_T) = (BOOL(WINAPI *)(BYTE *, SIZE_T))(void *)GetProcAddress(LoadLibraryA("bcryptprimitives.dll"), "ProcessPrng");
    int count[256] = {0}, i, seen = 0;
    BOOL ok = prng(a, sizeof a), again = prng(b, sizeof b);
    for (i = 0; i < 4096; i++)
        count[a[i]]++;
    for (i = 0; i < 256; i++)
        seen += count[i] != 0;
    printf("random: %d %d, two alike %d, most values %d\n", ok, again, memcmp(a, b, sizeof a) == 0, seen > 240);
    memset(a, 7, sizeof a);
    ok = prng(a, 0);
    again = prng(NULL, 0);
    printf("none: %d %d, untouched %d\n", ok, again, a[0] == 7);
}

int main(void)
{
    keys();
    hash();
    random();
    return 0;
}
