/* ASN.1 to C's structures and back: CryptDecodeObjectEx, CryptEncodeObjectEx
   and what opens certificates of any form. */
// libs: crypt32
#include <windows.h>
#include <wincrypt.h>
#include <stdio.h>
#include <string.h>
#include "certs.h"

#define CODE (X509_ASN_ENCODING | PKCS_7_ASN_ENCODING)

static BYTE room[4000];
static DWORD used;

static void hex(const char *what, const BYTE *p, DWORD n)
{
    DWORD i;
    printf("%s (%lu)", what, n);
    for (i = 0; i < n && i < 40; i++)
        printf(" %02x", p[i]);
    printf("\n");
}

static void utf(const WCHAR *w)
{
    for (; *w; w++)
        printf(*w < 127 && *w > 31 ? "%c" : "\\%04x", *w);
}

static BOOL decode(const char *what, LPCSTR type, const BYTE *p, DWORD n)
{
    DWORD need = 0;
    void *made = NULL;
    BOOL ok = CryptDecodeObjectEx(CODE, type, p, n, 0, NULL, NULL, &need), all;
    memset(room, 0xEE, sizeof room);
    used = sizeof room;
    SetLastError(0);
    ok = CryptDecodeObjectEx(CODE, type, p, n, 0, NULL, room, &used) && ok;
    printf("%s: %d", what, ok);
    if (!ok) {
        printf(" %lx\n", GetLastError());
        return FALSE;
    }
    all = CryptDecodeObjectEx(CODE, type, p, n, CRYPT_DECODE_ALLOC_FLAG, NULL, &made, &need);
    printf(" allocated %d %d ", all, made != NULL);
    LocalFree(made);
    return TRUE;
}

static BYTE *encode(const char *what, LPCSTR type, const void *data)
{
    static BYTE out[4000];
    DWORD need = 0, n = sizeof out;
    BYTE *made = NULL;
    BOOL ok = CryptEncodeObjectEx(CODE, type, data, 0, NULL, NULL, &need);
    ok = CryptEncodeObjectEx(CODE, type, data, 0, NULL, out, &n) && ok;
    if (!ok) {
        printf("%s: %lx\n", what, GetLastError());
        used = 0;
        return out;
    }
    printf("%lu ", need);
    hex(what, out, n);
    ok = CryptEncodeObjectEx(CODE, type, data, CRYPT_ENCODE_ALLOC_FLAG, NULL, &made, &need);
    printf("  allocated %d %d\n", ok, ok && need == n && !memcmp(made, out, n));
    LocalFree(made);
    used = n;
    return out;
}

static void name(const CERT_NAME_INFO *n)
{
    DWORD i, k;
    printf("%lu parts\n", n->cRDN);
    for (i = 0; i < n->cRDN; i++)
        for (k = 0; k < n->rgRDN[i].cRDNAttr; k++) {
            printf("  %s of type %lu ", n->rgRDN[i].rgRDNAttr[k].pszObjId, n->rgRDN[i].rgRDNAttr[k].dwValueType);
            hex("", n->rgRDN[i].rgRDNAttr[k].Value.pbData, n->rgRDN[i].rgRDNAttr[k].Value.cbData);
        }
}

int main(void)
{
    static const BYTE octets[] = {4, 3, 1, 2, 3}, number[] = {2, 2, 1, 0}, minus[] = {2, 1, 0xFE}, wide[] = {2, 5, 1, 0, 0, 0, 0}, sig[] = {48, 8, 2, 2, 0, 200, 2, 2, 5, 6};
    static const BYTE cut[] = {4, 5, 1, 2, 3};
    PCCERT_CONTEXT root = CertCreateCertificateContext(CODE, ROOT_CERT, sizeof ROOT_CERT), leaf = CertCreateCertificateContext(CODE, LEAF_CERT, sizeof LEAF_CERT);
    PCCERT_CONTEXT old = CertCreateCertificateContext(CODE, OLD_CERT, sizeof OLD_CERT), c = NULL;
    const CERT_INFO *i = leaf->pCertInfo;
    CERT_ALT_NAME_INFO *alt = (CERT_ALT_NAME_INFO *)room;
    CERT_BASIC_CONSTRAINTS2_INFO *basic = (CERT_BASIC_CONSTRAINTS2_INFO *)room, limits = {TRUE, TRUE, 3};
    CERT_ENHKEY_USAGE *uses = (CERT_ENHKEY_USAGE *)room, one;
    CRYPT_DATA_BLOB blob;
    CRYPT_BIT_BLOB *bits = (CRYPT_BIT_BLOB *)room, some;
    CERT_AUTHORITY_KEY_ID2_INFO *key = (CERT_AUTHORITY_KEY_ID2_INFO *)room;
    CERT_RDN_ATTR attr[2];
    CERT_RDN rdn[2];
    CERT_NAME_INFO names;
    CERT_NAME_BLOB nb;
    char *oid = "1.3.6.1.4.1.311.60.2.1.3";
    BYTE keep[600];
    WCHAR w[300];
    DWORD k, n, enc = 9, content = 9, format = 9;
    HCERTSTORE s = NULL;
    HCRYPTMSG m = NULL;
    BOOL ok;
    int value;

    setvbuf(stdout, NULL, _IONBF, 0);
    if (decode("the subject", X509_NAME, i->Subject.pbData, i->Subject.cbData))
        name((CERT_NAME_INFO *)room);
    if (decode("as text", X509_UNICODE_NAME, i->Subject.pbData, i->Subject.cbData))
        name((CERT_NAME_INFO *)room);
    if (decode("other names", X509_ALTERNATE_NAME, i->rgExtension[3].Value.pbData, i->rgExtension[3].Value.cbData)) {
        printf("%lu\n", alt->cAltEntry);
        for (k = 0; k < alt->cAltEntry; k++) {
            printf("  %lu ", alt->rgAltEntry[k].dwAltNameChoice);
            if (alt->rgAltEntry[k].dwAltNameChoice == CERT_ALT_NAME_IP_ADDRESS)
                hex("", alt->rgAltEntry[k].IPAddress.pbData, alt->rgAltEntry[k].IPAddress.cbData);
            else
                utf(alt->rgAltEntry[k].pwszDNSName);
            printf("\n");
        }
    }
    if (decode("by the extension's number", szOID_SUBJECT_ALT_NAME2, i->rgExtension[3].Value.pbData, i->rgExtension[3].Value.cbData))
        printf("%lu\n", alt->cAltEntry);
    if (decode("constraints", X509_BASIC_CONSTRAINTS2, root->pCertInfo->rgExtension[0].Value.pbData, root->pCertInfo->rgExtension[0].Value.cbData))
        printf("%d %d %lu\n", basic->fCA, basic->fPathLenConstraint, basic->dwPathLenConstraint);
    if (decode("a server's", szOID_BASIC_CONSTRAINTS2, i->rgExtension[0].Value.pbData, i->rgExtension[0].Value.cbData))
        printf("%d %d %lu\n", basic->fCA, basic->fPathLenConstraint, basic->dwPathLenConstraint);
    if (decode("key usage", X509_KEY_USAGE, i->rgExtension[1].Value.pbData, i->rgExtension[1].Value.cbData))
        printf("%lu bytes, %x, %lu unused\n", bits->cbData, bits->pbData[0], bits->cUnusedBits);
    if (decode("uses", X509_ENHANCED_KEY_USAGE, i->rgExtension[2].Value.pbData, i->rgExtension[2].Value.cbData))
        printf("%lu: %s, %s\n", uses->cUsageIdentifier, uses->rgpszUsageIdentifier[0], uses->rgpszUsageIdentifier[1]);
    if (decode("its key's name", szOID_SUBJECT_KEY_IDENTIFIER, i->rgExtension[4].Value.pbData, i->rgExtension[4].Value.cbData))
        hex("", ((CRYPT_DATA_BLOB *)room)->pbData, ((CRYPT_DATA_BLOB *)room)->cbData);
    if (decode("the issuer's key", X509_AUTHORITY_KEY_ID2, i->rgExtension[5].Value.pbData, i->rgExtension[5].Value.cbData))
        hex("", key->KeyId.pbData, key->KeyId.cbData);
    if (decode("a public key", RSA_CSP_PUBLICKEYBLOB, i->SubjectPublicKeyInfo.PublicKey.pbData, i->SubjectPublicKeyInfo.PublicKey.cbData))
        hex("", room, used);
    if (decode("a certificate", X509_CERT, LEAF_CERT, sizeof LEAF_CERT)) {
        CERT_SIGNED_CONTENT_INFO *all = (CERT_SIGNED_CONTENT_INFO *)room;
        printf("%lu signed by %s ", all->ToBeSigned.cbData, all->SignatureAlgorithm.pszObjId);
        hex("", all->Signature.pbData, all->Signature.cbData);
    }
    if (decode("what is signed", X509_CERT_TO_BE_SIGNED, LEAF_CERT, sizeof LEAF_CERT))
        printf("%lu extensions, %s\n", ((CERT_INFO *)room)->cExtension, ((CERT_INFO *)room)->rgExtension[2].pszObjId);
    if (decode("bytes", X509_OCTET_STRING, octets, sizeof octets))
        hex("", ((CRYPT_DATA_BLOB *)room)->pbData, ((CRYPT_DATA_BLOB *)room)->cbData);
    decode("bytes cut short", X509_OCTET_STRING, cut, sizeof cut);
    decode("a number as bytes", X509_OCTET_STRING, number, sizeof number);
    if (decode("a number", X509_INTEGER, number, sizeof number))
        printf("%d\n", *(int *)room);
    if (decode("a negative one", X509_INTEGER, minus, sizeof minus))
        printf("%d\n", *(int *)room);
    decode("too wide a one", X509_INTEGER, wide, sizeof wide);
    if (decode("as many bytes", X509_MULTI_BYTE_INTEGER, wide, sizeof wide))
        hex("", ((CRYPT_DATA_BLOB *)room)->pbData, ((CRYPT_DATA_BLOB *)room)->cbData);
    if (decode("a signature", X509_ECC_SIGNATURE, sig, sizeof sig))
        hex("", ((CERT_ECC_SIGNATURE *)room)->r.pbData, ((CERT_ECC_SIGNATURE *)room)->r.cbData);
    if (decode("a key's algorithm", X509_OBJECT_IDENTIFIER, old->pCertInfo->SubjectPublicKeyInfo.Algorithm.Parameters.pbData, 10))
        printf("%s\n", *(char **)room);
    decode("something unknown", (LPCSTR)999, octets, sizeof octets);
    decode("an unknown number", "1.2.3.4", octets, sizeof octets);
    n = 3;
    ok = CryptDecodeObject(CODE, X509_OCTET_STRING, octets, sizeof octets, 0, room, &n);
    printf("no room: %d %lx %lu\n", ok, GetLastError(), n);

    value = 200;
    encode("200", X509_INTEGER, &value);
    value = -129;
    encode("-129", X509_INTEGER, &value);
    blob.pbData = room;
    blob.cbData = 200;
    memset(room, 7, 200);
    encode("bytes", X509_OCTET_STRING, &blob);
    encode("limits", X509_BASIC_CONSTRAINTS2, &limits);
    limits.fCA = FALSE;
    limits.fPathLenConstraint = FALSE;
    encode("no limits", X509_BASIC_CONSTRAINTS2, &limits);
    one.cUsageIdentifier = 1;
    one.rgpszUsageIdentifier = &oid;
    encode("uses", X509_ENHANCED_KEY_USAGE, &one);
    encode("a long number", X509_OBJECT_IDENTIFIER, &oid);
    keep[0] = 0xA0;
    keep[1] = 0;
    some.cbData = 2;
    some.pbData = keep;
    some.cUnusedBits = 0;
    encode("usage", X509_KEY_USAGE, &some);
    encode("bits", X509_BITS, &some);
    encode("a key", X509_PUBLIC_KEY_INFO, &i->SubjectPublicKeyInfo);
    n = sizeof keep;
    CryptDecodeObject(CODE, RSA_CSP_PUBLICKEYBLOB, i->SubjectPublicKeyInfo.PublicKey.pbData, i->SubjectPublicKeyInfo.PublicKey.cbData, 0, keep, &n);
    encode("the key's numbers", RSA_CSP_PUBLICKEYBLOB, keep);
    attr[0].pszObjId = szOID_COUNTRY_NAME;
    attr[0].dwValueType = CERT_RDN_PRINTABLE_STRING;
    attr[0].Value.pbData = (BYTE *)"DE";
    attr[0].Value.cbData = 2;
    attr[1].pszObjId = szOID_COMMON_NAME;
    attr[1].dwValueType = CERT_RDN_UTF8_STRING;
    attr[1].Value.pbData = (BYTE *)L"M\u00fcller";
    attr[1].Value.cbData = 12;
    rdn[0].cRDNAttr = rdn[1].cRDNAttr = 1;
    rdn[0].rgRDNAttr = attr;
    rdn[1].rgRDNAttr = attr + 1;
    names.cRDN = 2;
    names.rgRDN = rdn;
    attr[1].Value.cbData = 5;
    attr[1].Value.pbData = (BYTE *)"Mayer";
    encode("a name", X509_NAME, &names);
    encode("something unknown", (LPCSTR)999, &value);

    for (k = 0; k < 6; k++) {
        static const WCHAR *const texts[] = {L"CN=OpOS Test, O=\"a, b\"", L"cn = x ; c=DE", L"O=a+OU=b, 2.5.4.3=y", L"XX=1", L"CN", L"C=DEU, CN=\u00fc"};
        LPCWSTR where = NULL;
        n = sizeof keep;
        ok = CertStrToNameW(X509_ASN_ENCODING, texts[k], CERT_X500_NAME_STR, NULL, keep, &n, &where);
        if (!ok) {
            printf("text %lu: %lx at %d\n", k, GetLastError(), where ? (int)(where - texts[k]) : -1);
            continue;
        }
        hex("text", keep, n);
        nb.pbData = keep;
        nb.cbData = n;
        n = CertNameToStrW(X509_ASN_ENCODING, &nb, CERT_X500_NAME_STR, w, 300);
        printf("  %lu ", n);
        utf(w);
        printf("\n");
    }

    blob.pbData = (BYTE *)LEAF_CERT;
    blob.cbData = sizeof LEAF_CERT;
    ok = CryptQueryObject(CERT_QUERY_OBJECT_BLOB, &blob, CERT_QUERY_CONTENT_FLAG_ALL, CERT_QUERY_FORMAT_FLAG_ALL, 0, &enc, &content, &format, &s, &m, (const void **)&c);
    printf("opened: %d, %lx %lu %lu, store %d, message %d, certificate %d\n", ok, enc, content, format, s != NULL, m != NULL, c != NULL);
    n = 0;
    if (s) {
        PCCERT_CONTEXT e = NULL;
        while ((e = CertEnumCertificatesInStore(s, e)) != NULL)
            n++;
    }
    printf("in its store: %lu\n", n);
    CertCloseStore(s, 0);
    CertFreeCertificateContext(c);
    n = sizeof room;
    CryptBinaryToStringA(LEAF_CERT, sizeof LEAF_CERT, CRYPT_STRING_BASE64HEADER, (char *)room, &n);
    blob.pbData = room;
    blob.cbData = n;
    ok = CryptQueryObject(CERT_QUERY_OBJECT_BLOB, &blob, CERT_QUERY_CONTENT_FLAG_CERT, CERT_QUERY_FORMAT_FLAG_ALL, 0, &enc, &content, &format, NULL, NULL, NULL);
    printf("as text: %d, %lx %lu %lu\n", ok, enc, content, format);
    ok = CryptQueryObject(CERT_QUERY_OBJECT_BLOB, &blob, CERT_QUERY_CONTENT_FLAG_CERT, CERT_QUERY_FORMAT_FLAG_BINARY, 0, &enc, &content, &format, NULL, NULL, NULL);
    printf("only binary: %d %lx\n", ok, GetLastError());
    blob.pbData = (BYTE *)octets;
    blob.cbData = 5;
    ok = CryptQueryObject(CERT_QUERY_OBJECT_BLOB, &blob, CERT_QUERY_CONTENT_FLAG_ALL, CERT_QUERY_FORMAT_FLAG_ALL, 0, &enc, &content, &format, NULL, NULL, NULL);
    printf("nothing of it: %d %lx\n", ok, GetLastError());
    ok = CryptQueryObject(CERT_QUERY_OBJECT_FILE, L"no-such-file.cer", CERT_QUERY_CONTENT_FLAG_ALL, CERT_QUERY_FORMAT_FLAG_ALL, 0, &enc, &content, &format, NULL, NULL, NULL);
    printf("no file: %d %lx\n", ok, GetLastError());

    n = sizeof keep;
    ok = CryptHashCertificate(0, CALG_SHA1, 0, octets, 5, keep, &n);
    printf("hash: %d ", ok);
    hex("", keep, n);
    n = sizeof keep;
    ok = CryptHashCertificate2(L"SHA256", 0, NULL, octets, 5, keep, &n);
    printf("hash: %d ", ok);
    hex("", keep, n);
    n = 5;
    ok = CryptHashCertificate2(L"SHA256", 0, NULL, octets, 5, keep, &n);
    printf("no room: %d %lx %lu\n", ok, GetLastError(), n);
    ok = CryptHashCertificate2(L"NONE", 0, NULL, octets, 5, keep, &n);
    printf("no such hash: %d %lx\n", ok, GetLastError());
    ok = CryptVerifyCertificateSignature(0, CODE, (BYTE *)LEAF_CERT, sizeof LEAF_CERT, &root->pCertInfo->SubjectPublicKeyInfo);
    printf("signed by the root: %d", ok);
    ok = CryptVerifyCertificateSignature(0, CODE, (BYTE *)LEAF_CERT, sizeof LEAF_CERT, &leaf->pCertInfo->SubjectPublicKeyInfo);
    printf(", by itself: %d %lx\n", ok, GetLastError());
    ok = CryptVerifyCertificateSignatureEx(0, CODE, CRYPT_VERIFY_CERT_SIGN_SUBJECT_CERT, (void *)leaf, CRYPT_VERIFY_CERT_SIGN_ISSUER_CERT, (void *)root, 0, NULL);
    printf("the same, asked otherwise: %d", ok);
    memcpy(keep, ROOT_CERT, 600);
    ok = CryptVerifyCertificateSignatureEx(0, CODE, CRYPT_VERIFY_CERT_SIGN_SUBJECT_CERT, (void *)root, CRYPT_VERIFY_CERT_SIGN_ISSUER_CERT, (void *)leaf, 0, NULL);
    printf(", wrongly %d %lx\n", ok, GetLastError());
    memcpy(room, ROOT_CERT, sizeof ROOT_CERT);
    room[200] ^= 1;
    ok = CryptVerifyCertificateSignature(0, CODE, room, sizeof ROOT_CERT, &root->pCertInfo->SubjectPublicKeyInfo);
    printf("changed: %d %lx\n", ok, GetLastError());
    return 0;
}
