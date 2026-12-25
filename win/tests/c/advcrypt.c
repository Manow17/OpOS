/* CryptoAPI: contexts and their errors, random numbers, hashes and HMAC,
   AES and RC4 keys (brought, derived from a password, made), encryption in
   pieces, the settings of keys, and an RSA signature that is right and ones
   that are not. The values are known answers. */
// libs: advapi32
#undef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <wincrypt.h>
#include <stdio.h>
#include <string.h>

static HCRYPTPROV prov;
static BYTE buf[512];
static DWORD len;
/* A null pointer the compiler does not know to be one. */
static void *volatile nothing;

static void show(const char *what, BOOL ok)
{
    DWORD error = GetLastError();
    if (ok)
        printf("%s: ok\n", what);
    else
        printf("%s: %#lx\n", what, (unsigned long)error);
}

#define RUN(call) do { BOOL ok_ = (call); show(#call, ok_); } while (0)

static void print(const char *what, const BYTE *p, DWORD n)
{
    DWORD i;
    printf("%s ", what);
    for (i = 0; i < n; i++)
        printf("%02x", p[i]);
    printf("\n");
}

static void contexts(void)
{
    HCRYPTPROV p = 0;
    DWORD type, i, n;
    int found = 0;

    RUN(CryptAcquireContextW(&p, NULL, NULL, 0, CRYPT_VERIFYCONTEXT));
    RUN(CryptAcquireContextW(&p, NULL, NULL, 999, CRYPT_VERIFYCONTEXT));
    RUN(CryptAcquireContextW(&p, NULL, L"No such provider", PROV_RSA_AES, CRYPT_VERIFYCONTEXT));
    RUN(CryptAcquireContextW(&p, NULL, MS_ENH_RSA_AES_PROV_W, PROV_RSA_FULL, CRYPT_VERIFYCONTEXT));
    RUN(CryptAcquireContextW(&p, L"OpOS test, not there", NULL, PROV_RSA_AES, 0));
    RUN(CryptAcquireContextW(&p, L"OpOS test, not there", NULL, PROV_RSA_AES, CRYPT_DELETEKEYSET));
    RUN(CryptAcquireContextW(&p, L"OpOS test, not there", NULL, PROV_RSA_AES, CRYPT_VERIFYCONTEXT));
    RUN(CryptAcquireContextW(&p, NULL, NULL, PROV_RSA_AES, CRYPT_VERIFYCONTEXT | 0x10000));
    RUN(CryptAcquireContextW(nothing, NULL, NULL, PROV_RSA_AES, CRYPT_VERIFYCONTEXT));
    RUN(CryptAcquireContextA(&p, NULL, MS_ENHANCED_PROV_A, PROV_RSA_FULL, CRYPT_VERIFYCONTEXT | CRYPT_SILENT));
    RUN(CryptContextAddRef(p, NULL, 0));
    RUN(CryptReleaseContext(p, 0));
    RUN(CryptReleaseContext(p, 1));
    RUN(CryptReleaseContext(p, 0));
    RUN(CryptAcquireContextA(&p, NULL, NULL, PROV_RSA_FULL, CRYPT_VERIFYCONTEXT));
    n = sizeof buf;
    RUN(CryptGetProvParam(p, PP_NAME, buf, &n, 0));
    printf("%s, %lu\n", (char *)buf, (unsigned long)n);
    n = 3;
    RUN(CryptGetProvParam(p, PP_NAME, buf, &n, 0));
    printf("%lu\n", (unsigned long)n);
    n = 4;
    RUN(CryptGetProvParam(p, PP_PROVTYPE, buf, &n, 0));
    RUN(CryptGetProvParam(p, 12345, buf, &n, 0));
    RUN(CryptGetProvParam(p, PP_NAME, buf, nothing, 0));
    RUN(CryptReleaseContext(p, 0));

    for (i = 0; n = sizeof buf, CryptEnumProvidersA(i, NULL, 0, &type, (char *)buf, &n); i++)
        found += type == PROV_RSA_AES && strcmp((char *)buf, MS_ENH_RSA_AES_PROV_A) == 0 && n == strlen((char *)buf) + 1;
    show("the end of the providers", FALSE);
    printf("found %d\n", found);
    RUN(CryptEnumProvidersW(0, NULL, 1, &type, NULL, &n));
}

static void random_numbers(void)
{
    static const BYTE zeros[32];
    BYTE a[32] = {0}, b[32] = {0};
    RUN(CryptGenRandom(prov, sizeof a, a));
    RUN(CryptGenRandom(prov, sizeof b, b));
    printf("%d %d\n", memcmp(a, b, sizeof a) != 0, memcmp(a, zeros, sizeof a) != 0);
    RUN(CryptGenRandom(0, sizeof a, a));
    RUN(CryptGenRandom(prov, 4, nothing));
}

/* An algorithm in the provider's list. */
static void listed(ALG_ID id)
{
    PROV_ENUMALGS_EX alg;
    DWORD flags = CRYPT_FIRST;
    for (;;) {
        len = sizeof alg;
        if (!CryptGetProvParam(prov, PP_ENUMALGS_EX, (BYTE *)&alg, &len, flags))
            break;
        flags = 0;
        if (alg.aiAlgid == id)
            printf("%#x: %lu bits (%lu to %lu), %s, %lu, %s, %lu\n", id, (unsigned long)alg.dwDefaultLen,
                   (unsigned long)alg.dwMinLen, (unsigned long)alg.dwMaxLen, alg.szName, (unsigned long)alg.dwNameLen,
                   alg.szLongName, (unsigned long)alg.dwLongNameLen);
    }
    if (GetLastError() != ERROR_NO_MORE_ITEMS)
        show("the list", FALSE);
}

static void lists(void)
{
    listed(CALG_RC4);
    listed(CALG_SHA1);
    listed(CALG_SHA_512);
    listed(CALG_MD5);
    listed(CALG_HMAC);
    listed(CALG_AES_256);
}

static HCRYPTHASH hash_of(ALG_ID id, const char *text)
{
    HCRYPTHASH h = 0;
    if (!CryptCreateHash(prov, id, 0, 0, &h) || !CryptHashData(h, (const BYTE *)text, (DWORD)strlen(text), 0))
        show("a hash", FALSE);
    return h;
}

static void value(const char *what, HCRYPTHASH h)
{
    len = sizeof buf;
    if (CryptGetHashParam(h, HP_HASHVAL, buf, &len, 0))
        print(what, buf, len);
    else
        show(what, FALSE);
}

static void hashes(void)
{
    static const ALG_ID ids[] = {CALG_MD5, CALG_SHA1, CALG_SHA_256, CALG_SHA_384, CALG_SHA_512};
    HCRYPTHASH h, copy;
    int i;
    for (i = 0; i < 5; i++) {
        h = hash_of(ids[i], "abc");
        value("abc", h);
        CryptDestroyHash(h);
    }
    h = hash_of(CALG_SHA1, "a");
    len = 0;
    RUN(CryptGetHashParam(h, HP_HASHVAL, NULL, &len, 0));
    len = 19;
    RUN(CryptGetHashParam(h, HP_HASHVAL, buf, &len, 0));
    printf("%lu\n", (unsigned long)len);
    RUN(CryptHashData(h, (const BYTE *)"b", 1, 0));
    RUN(CryptDuplicateHash(h, NULL, 0, &copy));
    RUN(CryptHashData(h, (const BYTE *)"c", 1, 0));
    RUN(CryptHashData(h, (const BYTE *)"c", 1, 2));
    RUN(CryptHashData(h, nothing, 1, 0));
    value("abc", h);
    value("again", h);
    RUN(CryptHashData(h, (const BYTE *)"d", 1, 0));
    RUN(CryptSetHashParam(h, HP_HASHVAL, buf, 0));
    value("ab", copy);
    len = 4;
    RUN(CryptGetHashParam(h, HP_ALGID, buf, &len, 0));
    printf("%#lx\n", (unsigned long)*(DWORD *)buf);
    len = 4;
    RUN(CryptGetHashParam(h, HP_HASHSIZE, buf, &len, 0));
    printf("%lu\n", (unsigned long)*(DWORD *)buf);
    RUN(CryptGetHashParam(h, 99, buf, &len, 0));
    RUN(CryptDestroyHash(h));
    RUN(CryptDestroyHash(h));
    RUN(CryptDestroyHash(copy));
    h = hash_of(CALG_MD5, "abc");
    memset(buf, 0x5A, 16);
    RUN(CryptSetHashParam(h, HP_HASHVAL, buf, 0));
    value("set", h);
    CryptDestroyHash(h);
    RUN(CryptCreateHash(prov, CALG_AES_128 + 0x100, 0, 0, &h));
    RUN(CryptCreateHash(prov, CALG_MD5, 0, 1, &h));
    RUN(CryptCreateHash(prov, CALG_HMAC, 0, 0, &h));
    RUN(CryptCreateHash(0, CALG_MD5, 0, 0, &h));
}

typedef struct {
    BLOBHEADER header;
    DWORD size;
    BYTE key[40];
} PLAIN;

/* A key 00 01 02 ... */
static HCRYPTKEY key_of(ALG_ID id, DWORD size, DWORD flags)
{
    PLAIN blob;
    HCRYPTKEY key = 0;
    DWORD i;
    memset(&blob, 0, sizeof blob);
    blob.header.bType = PLAINTEXTKEYBLOB;
    blob.header.bVersion = CUR_BLOB_VERSION;
    blob.header.aiKeyAlg = id;
    blob.size = size;
    for (i = 0; i < size && i < sizeof blob.key; i++)
        blob.key[i] = (BYTE)i;
    if (!CryptImportKey(prov, (BYTE *)&blob, 12 + size, 0, flags, &key)) {
        DWORD error = GetLastError();
        printf("key %#x of %lu bytes: %#lx\n", id, (unsigned long)size, (unsigned long)error);
    }
    return key;
}

static void hmacs(void)
{
    HMAC_INFO info;
    HCRYPTKEY key = key_of(CALG_RC2, 3, CRYPT_IPSEC_HMAC_KEY);
    HCRYPTHASH h = 0;
    memset(&info, 0, sizeof info);
    RUN(CryptCreateHash(prov, CALG_HMAC, key, 0, &h));
    RUN(CryptHashData(h, (const BYTE *)"abc", 3, 0));
    info.HashAlgid = CALG_AES_128;
    RUN(CryptSetHashParam(h, HP_HMAC_INFO, (BYTE *)&info, 0));
    info.HashAlgid = CALG_SHA1;
    RUN(CryptSetHashParam(h, HP_HMAC_INFO, (BYTE *)&info, 0));
    RUN(CryptHashData(h, (const BYTE *)"abc", 3, 0));
    value("HMAC", h);
    CryptDestroyHash(h);
    CryptDestroyKey(key);
}

/* Bytes 0, 3, 6 ... */
static void fill(DWORD n)
{
    DWORD i;
    for (i = 0; i < n; i++)
        buf[i] = (BYTE)(i * 3);
    len = n;
}

static void encrypt(const char *what, HCRYPTKEY key, DWORD n, BOOL last)
{
    fill(n);
    if (CryptEncrypt(key, 0, last, 0, buf, &len, sizeof buf))
        print(what, buf, len);
    else
        show(what, FALSE);
}

static void number(HCRYPTKEY key, const char *what, DWORD param)
{
    DWORD n = 0;
    len = sizeof n;
    if (CryptGetKeyParam(key, param, (BYTE *)&n, &len, 0))
        printf("%s %lu\n", what, (unsigned long)n);
    else
        show(what, FALSE);
}

static void aes(void)
{
    BYTE iv[16];
    DWORD mode, i;
    HCRYPTKEY key = key_of(CALG_AES_128, 16, CRYPT_EXPORTABLE), other;
    HCRYPTHASH h;

    encrypt("CBC", key, 16, TRUE);
    encrypt("5 bytes", key, 5, TRUE);
    encrypt("nothing", key, 0, TRUE);
    encrypt("first part", key, 16, FALSE);
    RUN(CryptDuplicateKey(key, NULL, 0, &other));
    encrypt("second part", key, 16, TRUE);
    encrypt("the copy", other, 16, TRUE);
    CryptDestroyKey(other);
    encrypt("not a block", key, 5, FALSE);
    len = 16;
    RUN(CryptEncrypt(key, 0, TRUE, 0, NULL, &len, 0));
    printf("%lu\n", (unsigned long)len);
    fill(16);
    RUN(CryptEncrypt(key, 0, TRUE, 0, buf, &len, 31));
    printf("%lu\n", (unsigned long)len);

    encrypt("40 bytes", key, 40, TRUE);
    h = 0;
    CryptCreateHash(prov, CALG_MD5, 0, 0, &h);
    RUN(CryptDecrypt(key, h, TRUE, 0, buf, &len));
    print("back", buf, len);
    value("and its hash", h);
    CryptDestroyHash(h);
    fill(16);
    RUN(CryptDecrypt(key, 0, TRUE, 0, buf, &len));
    len = 15;
    RUN(CryptDecrypt(key, 0, TRUE, 0, buf, &len));

    for (i = 0; i < 16; i++)
        iv[i] = (BYTE)(0xF0 + i);
    RUN(CryptSetKeyParam(key, KP_IV, iv, 0));
    encrypt("IV", key, 16, TRUE);
    len = sizeof buf;
    RUN(CryptGetKeyParam(key, KP_IV, buf, &len, 0));
    print("IV", buf, len);
    mode = CRYPT_MODE_CFB;
    RUN(CryptSetKeyParam(key, KP_MODE, (BYTE *)&mode, 0));
    encrypt("CFB", key, 20, TRUE);
    RUN(CryptDecrypt(key, 0, TRUE, 0, buf, &len));
    print("back", buf, len);
    mode = CRYPT_MODE_ECB;
    RUN(CryptSetKeyParam(key, KP_MODE, (BYTE *)&mode, 0));
    memset(buf, 7, 32);
    len = 32;
    RUN(CryptEncrypt(key, 0, FALSE, 0, buf, &len, sizeof buf));
    printf("blocks alike: %d\n", memcmp(buf, buf + 16, 16) == 0);
    mode = 77;
    RUN(CryptSetKeyParam(key, KP_MODE, (BYTE *)&mode, 0));
    RUN(CryptSetKeyParam(key, 99, (BYTE *)&mode, 0));
    number(key, "algorithm", KP_ALGID);
    number(key, "block", KP_BLOCKLEN);
    number(key, "key", KP_KEYLEN);
    number(key, "mode", KP_MODE);
    number(key, "padding", KP_PADDING);
    number(key, "permissions", KP_PERMISSIONS);
    number(key, "unknown", 99);

    len = sizeof buf;
    RUN(CryptExportKey(key, 0, PLAINTEXTKEYBLOB, 0, buf, &len));
    print("blob", buf, len);
    len = 27;
    RUN(CryptExportKey(key, 0, PLAINTEXTKEYBLOB, 0, buf, &len));
    RUN(CryptExportKey(key, 0, SIMPLEBLOB, 0, buf, &len));
    RUN(CryptExportKey(key, 0, PUBLICKEYBLOB, 0, buf, &len));
    RUN(CryptDestroyKey(key));
    RUN(CryptDestroyKey(key));

    key = key_of(CALG_AES_192, 24, 0);
    encrypt("AES-192", key, 16, TRUE);
    len = sizeof buf;
    RUN(CryptExportKey(key, 0, PLAINTEXTKEYBLOB, 0, buf, &len));
    CryptDestroyKey(key);
    key = key_of(CALG_AES_256, 32, 0);
    encrypt("AES-256", key, 16, TRUE);
    CryptDestroyKey(key);
}

static void rc4(void)
{
    HCRYPTKEY key = key_of(CALG_RC4, 16, 0);
    encrypt("RC4", key, 20, TRUE);
    encrypt("RC4, a part", key, 7, FALSE);
    encrypt("RC4, more", key, 7, TRUE);
    encrypt("RC4, again", key, 7, TRUE);
    number(key, "block", KP_BLOCKLEN);
    number(key, "key", KP_KEYLEN);
    CryptDestroyKey(key);
    key = key_of(CALG_RC4, 5, 0);
    encrypt("40 bits and salt", key, 20, TRUE);
    CryptDestroyKey(key);
    key = key_of(CALG_RC4, 5, CRYPT_NO_SALT);
    encrypt("40 bits", key, 20, TRUE);
    CryptDestroyKey(key);
}

static void bad_keys(void)
{
    HCRYPTKEY key;
    key_of(CALG_AES_128, 15, 0);
    key_of(CALG_AES_256, 16, 0);
    key_of(CALG_RC4, 4, 0);
    key_of(CALG_RC4, 17, 0);
    key_of(CALG_HMAC, 16, 0);
    memset(buf, 0, 40);
    RUN(CryptImportKey(prov, buf, 7, 0, 0, &key));
    RUN(CryptImportKey(prov, buf, 40, 0, 0, &key));
    RUN(CryptGetUserKey(prov, AT_SIGNATURE, &key));
    RUN(CryptGetUserKey(prov, 9, &key));
}

static void derive(const char *what, ALG_ID hash, ALG_ID id, DWORD flags)
{
    HCRYPTHASH h = hash_of(hash, "password");
    HCRYPTKEY key;
    if (CryptDeriveKey(prov, id, h, flags | CRYPT_EXPORTABLE, &key)) {
        len = sizeof buf;
        if (CryptExportKey(key, 0, PLAINTEXTKEYBLOB, 0, buf, &len))
            print(what, buf + 12, len - 12);
        CryptDestroyKey(key);
    } else
        show(what, FALSE);
    CryptDestroyHash(h);
}

static void made_keys(void)
{
    HCRYPTKEY key, twin;
    derive("MD5, AES-128", CALG_MD5, CALG_AES_128, 0);
    derive("MD5, AES-256", CALG_MD5, CALG_AES_256, 0);
    derive("SHA-1, AES-128", CALG_SHA1, CALG_AES_128, 0);
    derive("SHA-1, AES-256", CALG_SHA1, CALG_AES_256, 0);
    derive("SHA-256, AES-256", CALG_SHA_256, CALG_AES_256, 0);
    derive("SHA-512, AES-192", CALG_SHA_512, CALG_AES_192, 0);
    derive("SHA-1, RC4", CALG_SHA1, CALG_RC4, 0);
    derive("SHA-1, RC4 of 56 bits", CALG_SHA1, CALG_RC4, 56 << 16);
    derive("SHA-1, RC4 of 136 bits", CALG_SHA1, CALG_RC4, 136 << 16);
    derive("AES-128 of 256 bits", CALG_SHA_256, CALG_AES_128, 256 << 16);
    derive("a hash", CALG_SHA_256, CALG_MD5, 0);

    RUN(CryptGenKey(prov, CALG_AES_256, CRYPT_EXPORTABLE, &key));
    len = sizeof buf;
    RUN(CryptExportKey(key, 0, PLAINTEXTKEYBLOB, 0, buf, &len));
    RUN(CryptImportKey(prov, buf, len, 0, 0, &twin));
    fill(20);
    RUN(CryptEncrypt(key, 0, TRUE, 0, buf, &len, sizeof buf));
    RUN(CryptDecrypt(twin, 0, TRUE, 0, buf, &len));
    print("back", buf, len);
    CryptDestroyKey(key);
    CryptDestroyKey(twin);
    RUN(CryptGenKey(prov, CALG_MD5, 0, &key));
}

/* An RSA key of 2048 bits and its signature of "OpOS" with SHA-256, both
   with the highest byte first. */
static const char modulus[] =
    "c564248a8c11463fe1344a4da45cac28f8feba76d7927b0b44aecb52b94fa4a6767523a9e661cdfd0698803e93e340b92a70"
    "679d8773e47fb836c4ee6e2f27dc8398862fbf4605bb9f45df6e562a009385b10e899025be2ec57eba9249fea5c7b0c2772b"
    "d343879e08faede20d5d70d9187013d29ab3e0973379cfa4b0d3942e0f9e11721825abd55e36e1c743e8a1586fcd38f5ed35"
    "3ade250ce9e254ae1d614a7453de3fb89915fd6d5d2bf25b42c871aa6f2b3d679bbd0b66f7b27aac19762537a3d88bc008be"
    "be82ff147768e88dd5e4af98c55f4c7b0ac545996f6f8c13c6458bacf2f20213828fdbce0d0416859ee133805f510f101434"
    "2663288b54c1";
static const char signature[] =
    "0a0d47efd2d874f7e0f396170b1d20d3741d955929bdbcbba440fe05b66a88d687b649ef7b75ed459ef65e5aa77893f8569a"
    "abdf5c30f9ee444c41d5a34dcf815dbc9189e134dcd0bfc35774bc54caa7ce4c883ef71c1c9885dcc78ee8a4a12680ed53fd"
    "be13865aaefd1ea1603f8c33b9d6653103901c33455e5d7eb5d6b9179ef48c44135b14eed73b9f78af23d38f9762e3197a7e"
    "8463d6b66410ddd50cc63125f40fc52765a72f7bf0a11d77a3ebe69f341d8f0c82bd371d0fa3c2ddeb66ba3ac54fc430f0c5"
    "0970cc14bed76713146ec2d6b209ff3a135e403db40ca1c27029f068d817739c9d5e916605d50e8c4cbe390b063c7cd16f0b"
    "792bbd7dc6c4";

/* The bytes of a text, turned round. */
static void turned(const char *hex, BYTE *out)
{
    int i, n = (int)strlen(hex) / 2;
    for (i = 0; i < n; i++) {
        unsigned byte = 0;
        if (sscanf(hex + 2 * i, "%2x", &byte) == 1)
            out[n - 1 - i] = (BYTE)byte;
    }
}

static void signatures(void)
{
    struct {
        BLOBHEADER header;
        RSAPUBKEY rsa;
        BYTE modulus[256];
    } blob;
    BYTE sig[256];
    HCRYPTKEY key = 0;
    HCRYPTHASH h;
    memset(&blob, 0, sizeof blob);
    blob.header.bType = PUBLICKEYBLOB;
    blob.header.bVersion = CUR_BLOB_VERSION;
    blob.header.aiKeyAlg = CALG_RSA_SIGN;
    blob.rsa.magic = 0x31415352;
    blob.rsa.bitlen = 2048;
    blob.rsa.pubexp = 65537;
    turned(modulus, blob.modulus);
    turned(signature, sig);
    RUN(CryptImportKey(prov, (BYTE *)&blob, sizeof blob, 0, 0, &key));
    number(key, "bits", KP_KEYLEN);
    h = hash_of(CALG_SHA_256, "OpOS");
    RUN(CryptVerifySignatureW(h, sig, sizeof sig, key, NULL, 0));
    sig[77] ^= 1;
    RUN(CryptVerifySignatureW(h, sig, sizeof sig, key, NULL, 0));
    sig[77] ^= 1;
    RUN(CryptVerifySignatureA(h, sig, sizeof sig, key, NULL, 0));
    RUN(CryptVerifySignatureW(h, sig, sizeof sig - 1, key, NULL, 0));
    RUN(CryptVerifySignatureW(h, sig, sizeof sig, 0, NULL, 0));
    CryptDestroyHash(h);
    h = hash_of(CALG_SHA_256, "OpoS");
    RUN(CryptVerifySignatureW(h, sig, sizeof sig, key, NULL, 0));
    len = sizeof buf;
    RUN(CryptSignHashW(h, AT_SIGNATURE, NULL, 0, buf, &len));
    CryptDestroyHash(h);
    len = sizeof buf;
    RUN(CryptExportKey(key, 0, PUBLICKEYBLOB, 0, buf, &len));
    printf("the same: %d\n", len == sizeof blob && memcmp(buf, &blob, sizeof blob) == 0);
    CryptDestroyKey(key);
}

int main(void)
{
    contexts();
    RUN(CryptAcquireContextW(&prov, NULL, NULL, PROV_RSA_AES, CRYPT_VERIFYCONTEXT));
    random_numbers();
    lists();
    hashes();
    hmacs();
    aes();
    rc4();
    bad_keys();
    made_keys();
    signatures();
    RUN(CryptReleaseContext(prov, 0));
    return 0;
}
