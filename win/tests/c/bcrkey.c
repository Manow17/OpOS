/* bcrypt.dll's keys: AES in every chaining mode against known answers, with
   padding, in pieces and copied, GCM's tags (right, cut and changed), key
   blobs, properties, RSA signatures that are right and ones that are not,
   and the errors of each call. */
// libs: bcrypt
#undef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <bcrypt.h>
#include <stdio.h>
#include <string.h>

/* Pseudo-handles, which older headers do not have. */
#define PSEUDO(n) ((BCRYPT_ALG_HANDLE)(ULONG_PTR)(n))
#define CBC PSEUDO(0x1a1)
#define ECB PSEUDO(0x1b1)
#define CFB PSEUDO(0x1c1)
#define GCM PSEUDO(0x1e1)
#define RSA PSEUDO(0xe1)
#define SHA_256 PSEUDO(0x41)

#define NAME(text) ((PUCHAR)(text)), sizeof(text)

static BCRYPT_ALG_HANDLE aes;
static UCHAR key_bytes[40], text[64], out[1024], back[1024], iv[16];
static ULONG len;
/* A null pointer the compiler does not know to be one. */
static void *volatile nothing;

static void show(const char *what, NTSTATUS s)
{
    printf("%s: %#lx\n", what, (unsigned long)s);
}

#define RUN(call) show(#call, call)

static void print(const char *what, const UCHAR *p, ULONG n)
{
    ULONG i;
    printf("%s ", what);
    for (i = 0; i < n; i++)
        printf("%02x", p[i]);
    printf("\n");
}

static void set_iv(void)
{
    int i;
    for (i = 0; i < 16; i++)
        iv[i] = (UCHAR)(0xF0 + i);
}

static BCRYPT_KEY_HANDLE make(BCRYPT_ALG_HANDLE algorithm, ULONG size)
{
    BCRYPT_KEY_HANDLE key = NULL;
    NTSTATUS s = BCryptGenerateSymmetricKey(algorithm, &key, NULL, 0, key_bytes, size, 0);
    if (s)
        show("a key", s);
    return key;
}

static void handles(void)
{
    BCRYPT_ALG_HANDLE h;
    BCRYPT_KEY_HANDLE key = NULL;
    BCRYPT_ALGORITHM_IDENTIFIER *list;
    ULONG count, i;
    int found = 0;

    RUN(BCryptOpenAlgorithmProvider(&aes, L"AES", NULL, 0));
    RUN(BCryptOpenAlgorithmProvider(&h, L"AES", NULL, 0x20));
    RUN(BCryptOpenAlgorithmProvider(&h, L"aes", NULL, 0));
    RUN(BCryptOpenAlgorithmProvider(&h, L"RSA", NULL, 8));
    RUN(BCryptOpenAlgorithmProvider(&h, L"No such cipher", NULL, 0));
    RUN(BCryptEnumAlgorithms(1, &count, &list, 0));
    for (i = 0; i < count; i++)
        found += wcscmp(list[i].pszName, L"AES") == 0 && list[i].dwClass == 1;
    BCryptFreeBuffer(list);
    RUN(BCryptEnumAlgorithms(4, &count, &list, 0));
    for (i = 0; i < count; i++)
        found += wcscmp(list[i].pszName, L"RSA") == 0 && list[i].dwClass == 3;
    BCryptFreeBuffer(list);
    printf("found %d\n", found);

    RUN(BCryptGenerateSymmetricKey(aes, &key, NULL, 0, key_bytes, 15, 0));
    RUN(BCryptGenerateSymmetricKey(aes, &key, NULL, 0, key_bytes, 17, 0));
    RUN(BCryptGenerateSymmetricKey(aes, &key, NULL, 0, key_bytes, 0, 0));
    RUN(BCryptGenerateSymmetricKey(aes, &key, NULL, 0, nothing, 16, 0));
    RUN(BCryptGenerateSymmetricKey(aes, &key, NULL, 0, key_bytes, 16, 1));
    RUN(BCryptGenerateSymmetricKey(aes, nothing, NULL, 0, key_bytes, 16, 0));
    RUN(BCryptGenerateSymmetricKey(aes, &key, out, 10, key_bytes, 16, 0));
    RUN(BCryptGenerateSymmetricKey(aes, &key, NULL, 10, key_bytes, 16, 0));
    RUN(BCryptGenerateSymmetricKey(NULL, &key, NULL, 0, key_bytes, 16, 0));
    RUN(BCryptGenerateSymmetricKey(SHA_256, &key, NULL, 0, key_bytes, 16, 0));
    RUN(BCryptGenerateSymmetricKey(RSA, &key, NULL, 0, key_bytes, 16, 0));
    RUN(BCryptGenRandom(aes, out, 4, 0));
    RUN(BCryptDestroyKey(NULL));
    RUN(BCryptDestroyKey(aes));
    RUN(BCryptGenerateSymmetricKey(aes, &key, NULL, 0, key_bytes, 40, 0));
    RUN(BCryptDestroyKey(key));
    RUN(BCryptDestroyKey(key));
}

/* Encrypts with the IV F0 F1 ... and decrypts again. */
static void both_ways(const char *what, BCRYPT_KEY_HANDLE key, ULONG size, ULONG flags, int with_iv)
{
    ULONG n = 0;
    NTSTATUS s;
    set_iv();
    s = BCryptEncrypt(key, text, size, NULL, with_iv ? iv : NULL, with_iv ? 16 : 0, out, sizeof out, &len, flags);
    if (s) {
        show(what, s);
        printf("%lu\n", (unsigned long)len);
        return;
    }
    print(what, out, len);
    if (with_iv)
        print("IV", iv, 16);
    set_iv();
    s = BCryptDecrypt(key, out, len, NULL, with_iv ? iv : NULL, with_iv ? 16 : 0, back, sizeof back, &n, flags);
    printf("back: %#lx, %d\n", (unsigned long)s, n == size && memcmp(back, text, size) == 0);
}

static void modes(void)
{
    BCRYPT_KEY_HANDLE key;
    ULONG size;
    for (size = 16; size <= 32; size += 8) {
        key = make(CBC, size);
        both_ways("CBC", key, 48, 0, 1);
        BCryptDestroyKey(key);
    }
    key = make(aes, 16);
    both_ways("CBC, 20 bytes", key, 20, BCRYPT_BLOCK_PADDING, 1);
    both_ways("CBC, 16 bytes", key, 16, BCRYPT_BLOCK_PADDING, 1);
    both_ways("CBC, nothing", key, 0, BCRYPT_BLOCK_PADDING, 1);
    both_ways("CBC, no block", key, 20, 0, 1);
    BCryptDestroyKey(key);
    key = make(ECB, 16);
    both_ways("ECB", key, 32, 0, 0);
    both_ways("ECB, 5 bytes", key, 5, BCRYPT_BLOCK_PADDING, 0);
    both_ways("ECB with an IV", key, 16, 0, 1);
    BCryptDestroyKey(key);
    key = make(CFB, 16);
    both_ways("CFB", key, 20, 0, 1);
    BCryptDestroyKey(key);
}

static void sizes(void)
{
    BCRYPT_KEY_HANDLE key = make(aes, 16), copy;

    /* The IV goes on from call to call, the program's or the key's. */
    set_iv();
    RUN(BCryptEncrypt(key, text, 16, NULL, iv, 16, out, sizeof out, &len, 0));
    RUN(BCryptDuplicateKey(key, &copy, NULL, 0, 0));
    RUN(BCryptEncrypt(key, text, 16, NULL, iv, 16, out, sizeof out, &len, 0));
    print("goes on", out, len);
    RUN(BCryptEncrypt(copy, text, 16, NULL, NULL, 0, out, sizeof out, &len, 0));
    print("the copy", out, len);
    RUN(BCryptDuplicateKey(key, nothing, NULL, 0, 0));
    RUN(BCryptDuplicateKey(key, &copy, NULL, 0, 1));
    RUN(BCryptDuplicateKey(NULL, &copy, NULL, 0, 0));
    BCryptDestroyKey(copy);

    RUN(BCryptEncrypt(key, text, 20, NULL, iv, 16, NULL, 0, &len, BCRYPT_BLOCK_PADDING));
    printf("%lu\n", (unsigned long)len);
    RUN(BCryptEncrypt(key, text, 20, NULL, iv, 16, NULL, 0, &len, 0));
    printf("%lu\n", (unsigned long)len);
    RUN(BCryptEncrypt(key, text, 20, NULL, iv, 16, out, 31, &len, BCRYPT_BLOCK_PADDING));
    printf("%lu\n", (unsigned long)len);
    RUN(BCryptEncrypt(key, text, 16, NULL, iv, 15, out, sizeof out, &len, 0));
    RUN(BCryptEncrypt(key, text, 16, text, iv, 16, out, sizeof out, &len, 0));
    RUN(BCryptEncrypt(key, text, 16, NULL, iv, 16, out, sizeof out, nothing, 0));
    RUN(BCryptEncrypt(NULL, text, 16, NULL, iv, 16, out, sizeof out, &len, 0));
    RUN(BCryptEncrypt(aes, text, 16, NULL, iv, 16, out, sizeof out, &len, 0));

    set_iv();
    RUN(BCryptEncrypt(key, text, 20, NULL, iv, 16, out, sizeof out, &len, BCRYPT_BLOCK_PADDING));
    set_iv();
    RUN(BCryptDecrypt(key, out, 32, NULL, iv, 16, NULL, 0, &len, BCRYPT_BLOCK_PADDING));
    printf("%lu\n", (unsigned long)len);
    RUN(BCryptDecrypt(key, out, 31, NULL, iv, 16, back, sizeof back, &len, BCRYPT_BLOCK_PADDING));
    RUN(BCryptDecrypt(key, out, 32, NULL, iv, 16, back, 20, &len, BCRYPT_BLOCK_PADDING));
    printf("%lu, %d\n", (unsigned long)len, memcmp(back, text, 20) == 0);
    set_iv();
    RUN(BCryptDecrypt(key, out, 32, NULL, iv, 16, back, 19, &len, BCRYPT_BLOCK_PADDING));
    printf("%lu\n", (unsigned long)len);
    set_iv();
    RUN(BCryptDecrypt(key, out, 16, NULL, iv, 16, back, sizeof back, &len, BCRYPT_BLOCK_PADDING));
    RUN(BCryptDecrypt(key, out, 32, NULL, iv, 16, back, 16, &len, 0));
    /* In the same buffer. */
    memcpy(out, text, 20);
    set_iv();
    RUN(BCryptEncrypt(key, out, 20, NULL, iv, 16, out, sizeof out, &len, BCRYPT_BLOCK_PADDING));
    set_iv();
    RUN(BCryptDecrypt(key, out, len, NULL, iv, 16, out, sizeof out, &len, BCRYPT_BLOCK_PADDING));
    print("in place", out, len);
    BCryptDestroyKey(key);
}

static BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO info;
static UCHAR nonce[16] = {1, 2, 3}, tag[16];

static void set_info(void)
{
    BCRYPT_INIT_AUTH_MODE_INFO(info);
    info.pbNonce = nonce;
    info.cbNonce = 12;
    info.pbTag = tag;
    info.cbTag = 16;
    info.pbAuthData = text;
    info.cbAuthData = 5;
}

static void gcm(void)
{
    BCRYPT_KEY_HANDLE key = make(GCM, 16);
    int i;

    set_info();
    RUN(BCryptEncrypt(key, text, 20, &info, NULL, 0, out, sizeof out, &len, 0));
    print("GCM", out, len);
    print("tag", tag, 16);
    RUN(BCryptDecrypt(key, out, 20, &info, NULL, 0, back, sizeof back, &len, 0));
    print("back", back, len);
    info.cbTag = 12;
    RUN(BCryptDecrypt(key, out, 20, &info, NULL, 0, back, sizeof back, &len, 0));
    info.cbTag = 11;
    RUN(BCryptDecrypt(key, out, 20, &info, NULL, 0, back, sizeof back, &len, 0));
    info.cbTag = 16;
    for (i = 0; i < 16; i += 5) {
        tag[i] ^= 0x10;
        RUN(BCryptDecrypt(key, out, 20, &info, NULL, 0, back, sizeof back, &len, 0));
        tag[i] ^= 0x10;
    }
    out[19] ^= 1;
    RUN(BCryptDecrypt(key, out, 20, &info, NULL, 0, back, sizeof back, &len, 0));
    out[19] ^= 1;
    info.cbAuthData = 4;
    RUN(BCryptDecrypt(key, out, 20, &info, NULL, 0, back, sizeof back, &len, 0));
    info.cbAuthData = 5;
    nonce[11] ^= 1;
    RUN(BCryptDecrypt(key, out, 20, &info, NULL, 0, back, sizeof back, &len, 0));
    nonce[11] ^= 1;
    RUN(BCryptDecrypt(key, out, 20, &info, NULL, 0, back, 10, &len, 0));
    RUN(BCryptDecrypt(key, out, 20, &info, NULL, 0, back, sizeof back, &len, 0));

    RUN(BCryptEncrypt(key, text, 20, &info, NULL, 0, NULL, 0, &len, 0));
    printf("%lu\n", (unsigned long)len);
    RUN(BCryptEncrypt(key, text, 20, &info, NULL, 0, out, 19, &len, 0));
    RUN(BCryptEncrypt(key, text, 20, NULL, NULL, 0, out, sizeof out, &len, 0));
    RUN(BCryptEncrypt(key, text, 20, &info, NULL, 0, out, sizeof out, &len, BCRYPT_BLOCK_PADDING));
    info.cbTag = 17;
    RUN(BCryptEncrypt(key, text, 20, &info, NULL, 0, out, sizeof out, &len, 0));
    set_info();
    info.cbSize--;
    RUN(BCryptEncrypt(key, text, 20, &info, NULL, 0, out, sizeof out, &len, 0));
    set_info();
    info.dwInfoVersion++;
    RUN(BCryptEncrypt(key, text, 20, &info, NULL, 0, out, sizeof out, &len, 0));
    set_info();
    info.pbNonce = NULL;
    info.cbNonce = 0;
    RUN(BCryptEncrypt(key, text, 20, &info, NULL, 0, out, sizeof out, &len, 0));
    set_info();
    info.pbAuthData = NULL;
    info.cbAuthData = 0;
    RUN(BCryptEncrypt(key, text, 0, &info, NULL, 0, out, sizeof out, &len, 0));
    print("tag of nothing", tag, 16);
    BCryptDestroyKey(key);
}

static void blobs(void)
{
    BCRYPT_KEY_HANDLE key = make(aes, 16), twin;
    UCHAR blob[64] = {0};
    RUN(BCryptExportKey(key, NULL, BCRYPT_KEY_DATA_BLOB, NULL, 0, &len, 0));
    printf("%lu\n", (unsigned long)len);
    RUN(BCryptExportKey(key, NULL, BCRYPT_KEY_DATA_BLOB, blob, 27, &len, 0));
    RUN(BCryptExportKey(key, NULL, BCRYPT_KEY_DATA_BLOB, blob, sizeof blob, &len, 0));
    print("blob", blob, len);
    RUN(BCryptExportKey(key, NULL, L"No such blob", blob, sizeof blob, &len, 0));
    RUN(BCryptImportKey(CBC, NULL, BCRYPT_KEY_DATA_BLOB, &twin, NULL, 0, blob, 28, 0));
    both_ways("the twin", twin, 16, 0, 1);
    RUN(BCryptDestroyKey(twin));
    RUN(BCryptImportKey(aes, NULL, BCRYPT_KEY_DATA_BLOB, &twin, NULL, 0, blob, 27, 0));
    RUN(BCryptImportKey(aes, NULL, BCRYPT_KEY_DATA_BLOB, &twin, NULL, 0, blob, 5, 0));
    RUN(BCryptImportKey(aes, NULL, L"No such blob", &twin, NULL, 0, blob, 28, 0));
    RUN(BCryptImportKey(SHA_256, NULL, BCRYPT_KEY_DATA_BLOB, &twin, NULL, 0, blob, 28, 0));
    blob[8]--;
    RUN(BCryptImportKey(aes, NULL, BCRYPT_KEY_DATA_BLOB, &twin, NULL, 0, blob, 28, 0));
    blob[8]++;
    blob[0]++;
    RUN(BCryptImportKey(aes, NULL, BCRYPT_KEY_DATA_BLOB, &twin, NULL, 0, blob, 28, 0));
    BCryptDestroyKey(key);
}

static void property(BCRYPT_HANDLE h, const WCHAR *name)
{
    UCHAR value[64];
    NTSTATUS s = BCryptGetProperty(h, name, value, sizeof value, &len, 0);
    printf("%ls: ", name);
    if (s)
        printf("%#lx\n", (unsigned long)s);
    else
        print("", value, len);
}

static void properties(void)
{
    static const WCHAR *const names[] = {L"AlgorithmName", L"PrimitiveType", L"BlockLength", L"BlockSizeList",
        L"MessageBlockLength", L"ChainingMode", L"IV", L"KeyLength", L"KeyLengths", L"KeyStrength", L"AuthTagLength",
        L"HashDigestLength"};
    BCRYPT_KEY_HANDLE key;
    int i;
    for (i = 0; i < 12; i++)
        property(aes, names[i]);
    for (i = 0; i < 12; i++)
        property(GCM, names[i]);
    RUN(BCryptSetProperty(aes, L"ChainingMode", NAME(L"ChainingModeXYZ"), 0));
    RUN(BCryptSetProperty(aes, L"ChainingMode", NAME(L"ChainingModeN/A"), 0));
    RUN(BCryptSetProperty(aes, L"ChainingMode", NAME(L"ChainingModeCFB"), 1));
    RUN(BCryptSetProperty(aes, L"ChainingMode", nothing, 32, 0));
    RUN(BCryptSetProperty(aes, L"BlockLength", text, 4, 0));
    RUN(BCryptSetProperty(CBC, L"ChainingMode", NAME(L"ChainingModeCFB"), 0));
    RUN(BCryptSetProperty(aes, L"ChainingMode", NAME(L"ChainingModeCFB"), 0));
    property(aes, L"ChainingMode");
    key = make(aes, 24);
    for (i = 0; i < 12; i++)
        property(key, names[i]);
    RUN(BCryptSetProperty(aes, L"ChainingMode", NAME(L"ChainingModeCBC"), 0));
    property(key, L"ChainingMode");
    RUN(BCryptSetProperty(key, L"ChainingMode", NAME(L"ChainingModeECB"), 0));
    both_ways("ECB", key, 16, 0, 0);
    RUN(BCryptSetProperty(key, L"ChainingMode", NAME(L"ChainingModeCBC"), 0));
    RUN(BCryptSetProperty(key, L"IV", iv, 15, 0));
    RUN(BCryptSetProperty(key, L"IV", iv, 16, 0));
    RUN(BCryptEncrypt(key, text, 16, NULL, NULL, 0, out, sizeof out, &len, 0));
    print("the key's IV", out, len);
    property(key, L"IV");
    RUN(BCryptSetProperty(key, L"KeyLength", iv, 4, 0));
    BCryptDestroyKey(key);
}

/* An RSA key of 2048 bits (exponent 65537) and its signature of "OpOS" with
   SHA-256. */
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

static void bytes(const char *hex, UCHAR *to)
{
    size_t i;
    for (i = 0; i < strlen(hex) / 2; i++) {
        unsigned byte = 0;
        if (sscanf(hex + 2 * i, "%2x", &byte) == 1)
            to[i] = (UCHAR)byte;
    }
}

static void signatures(void)
{
    struct {
        BCRYPT_RSAKEY_BLOB header;
        UCHAR exponent[3], modulus[256], spare;
    } blob = {{BCRYPT_RSAPUBLIC_MAGIC, 2048, 3, 256, 0, 0}, {1, 0, 1}, {0}, 0};
    const ULONG size = sizeof blob.header + 3 + 256;
    BCRYPT_PKCS1_PADDING_INFO pad = {L"SHA256"};
    BCRYPT_ALG_HANDLE rsa;
    BCRYPT_KEY_HANDLE key = NULL, other;
    UCHAR sig[256], digest[32];
    bytes(modulus, blob.modulus);
    bytes(signature, sig);
    BCryptHash(SHA_256, NULL, 0, (PUCHAR)"OpOS", 4, digest, 32);

    RUN(BCryptOpenAlgorithmProvider(&rsa, BCRYPT_RSA_ALGORITHM, NULL, 0));
    property(rsa, L"KeyLengths");
    property(rsa, L"PrimitiveType");
    property(rsa, L"KeyLength");
    RUN(BCryptImportKeyPair(rsa, NULL, BCRYPT_RSAPUBLIC_BLOB, &other, (PUCHAR)&blob, size - 1, 0));
    RUN(BCryptImportKeyPair(rsa, NULL, BCRYPT_RSAPUBLIC_BLOB, &other, (PUCHAR)&blob, size + 1, 0));
    RUN(BCryptImportKeyPair(rsa, NULL, BCRYPT_RSAPUBLIC_BLOB, &other, (PUCHAR)&blob, 20, 0));
    RUN(BCryptImportKeyPair(rsa, NULL, L"No such blob", &other, (PUCHAR)&blob, size, 0));
    RUN(BCryptImportKeyPair(rsa, NULL, BCRYPT_RSAPUBLIC_BLOB, &other, (PUCHAR)&blob, size, 1));
    RUN(BCryptImportKeyPair(rsa, NULL, BCRYPT_RSAPUBLIC_BLOB, nothing, (PUCHAR)&blob, size, 0));
    RUN(BCryptImportKeyPair(CBC, NULL, BCRYPT_RSAPUBLIC_BLOB, &other, (PUCHAR)&blob, size, 0));
    RUN(BCryptImportKeyPair(NULL, NULL, BCRYPT_RSAPUBLIC_BLOB, &other, (PUCHAR)&blob, size, 0));
    RUN(BCryptImportKeyPair(RSA, NULL, BCRYPT_PUBLIC_KEY_BLOB, &other, (PUCHAR)&blob, size, 0));
    RUN(BCryptDestroyKey(other));
    RUN(BCryptImportKeyPair(rsa, NULL, BCRYPT_RSAPUBLIC_BLOB, &key, (PUCHAR)&blob, size, 0));
    property(key, L"AlgorithmName");
    property(key, L"KeyLength");
    property(key, L"KeyStrength");
    property(key, L"BlockLength");
    property(key, L"SignatureLength");
    property(key, L"ChainingMode");

    RUN(BCryptVerifySignature(key, &pad, digest, 32, sig, 256, BCRYPT_PAD_PKCS1));
    sig[100] ^= 1;
    RUN(BCryptVerifySignature(key, &pad, digest, 32, sig, 256, BCRYPT_PAD_PKCS1));
    sig[100] ^= 1;
    digest[31] ^= 1;
    RUN(BCryptVerifySignature(key, &pad, digest, 32, sig, 256, BCRYPT_PAD_PKCS1));
    digest[31] ^= 1;
    RUN(BCryptVerifySignature(key, &pad, digest, 31, sig, 256, BCRYPT_PAD_PKCS1));
    RUN(BCryptVerifySignature(key, &pad, digest, 32, sig, 255, BCRYPT_PAD_PKCS1));
    RUN(BCryptVerifySignature(key, NULL, digest, 32, sig, 256, BCRYPT_PAD_PKCS1));
    RUN(BCryptVerifySignature(key, &pad, digest, 32, sig, 256, 0));
    RUN(BCryptVerifySignature(NULL, &pad, digest, 32, sig, 256, BCRYPT_PAD_PKCS1));
    pad.pszAlgId = L"SHA1";
    RUN(BCryptVerifySignature(key, &pad, digest, 20, sig, 256, BCRYPT_PAD_PKCS1));
    pad.pszAlgId = L"No such hash";
    RUN(BCryptVerifySignature(key, &pad, digest, 32, sig, 256, BCRYPT_PAD_PKCS1));
    pad.pszAlgId = L"SHA256";
    RUN(BCryptVerifySignature(key, &pad, digest, 32, sig, 256, BCRYPT_PAD_PKCS1));

    RUN(BCryptExportKey(key, NULL, BCRYPT_RSAPUBLIC_BLOB, out, sizeof out, &len, 0));
    printf("%lu, %d\n", (unsigned long)len, memcmp(out, &blob, size) == 0);
    RUN(BCryptExportKey(key, NULL, BCRYPT_KEY_DATA_BLOB, out, sizeof out, &len, 0));
    RUN(BCryptDuplicateKey(key, &other, NULL, 0, 0));
    RUN(BCryptCloseAlgorithmProvider(rsa, 0));
    RUN(BCryptVerifySignature(key, &pad, digest, 32, sig, 256, BCRYPT_PAD_PKCS1));
    RUN(BCryptDestroyKey(key));
    key = make(aes, 16);
    RUN(BCryptVerifySignature(key, &pad, digest, 32, sig, 256, BCRYPT_PAD_PKCS1));
    BCryptDestroyKey(key);
}

int main(void)
{
    int i;
    for (i = 0; i < 40; i++)
        key_bytes[i] = (UCHAR)i;
    for (i = 0; i < 64; i++)
        text[i] = (UCHAR)(i * 3);
    handles();
    modes();
    sizes();
    gcm();
    blobs();
    properties();
    signatures();
    RUN(BCryptCloseAlgorithmProvider(aes, 0));
    return 0;
}
