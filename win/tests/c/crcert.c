/* Certificates: what a context says of one, its names, properties and
   extensions, and the stores that hold them. */
// libs: crypt32
#include <windows.h>
#include <wincrypt.h>
#include <stdio.h>
#include <string.h>
#include "certs.h"

#define CODE X509_ASN_ENCODING

static void hex(const char *what, const BYTE *p, DWORD n)
{
    DWORD i;
    printf("%s (%lu)", what, n);
    for (i = 0; i < n && i < 24; i++)
        printf(" %02x", p[i]);
    printf("\n");
}

static void utf(const char *what, const WCHAR *w)
{
    printf("%s [", what);
    for (; *w; w++)
        printf(*w < 127 && *w > 31 ? "%c" : "\\%04x", *w);
    printf("]\n");
}

static void name(const char *what, PCCERT_CONTEXT c, DWORD type, DWORD flags, void *para)
{
    WCHAR w[200] = L"-";
    char a[200] = "-";
    DWORD need = CertGetNameStringW(c, type, flags, para, NULL, 0), n = CertGetNameStringW(c, type, flags, para, w, 200);
    printf("%s %lu %lu ", what, need, n);
    utf("", w);
    if (!(type == CERT_NAME_RDN_TYPE && flags == 0)) {
        n = CertGetNameStringA(c, type, flags, para, a, 200);
        printf("  narrow %lu [%s]\n", n, a);
    }
}

static void about(PCCERT_CONTEXT c)
{
    const CERT_INFO *i = c->pCertInfo;
    DWORD k;
    SYSTEMTIME t;
    printf("encoding %lx, %lu bytes, version %lu, algorithm %s, parameters %lu\n", c->dwCertEncodingType, c->cbCertEncoded, i->dwVersion, i->SignatureAlgorithm.pszObjId,
           i->SignatureAlgorithm.Parameters.cbData);
    hex("serial number", i->SerialNumber.pbData, i->SerialNumber.cbData);
    hex("issuer", i->Issuer.pbData, i->Issuer.cbData);
    hex("subject", i->Subject.pbData, i->Subject.cbData);
    FileTimeToSystemTime(&i->NotBefore, &t);
    printf("from %d-%d-%d %d:%d:%d", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    FileTimeToSystemTime(&i->NotAfter, &t);
    printf(" to %d-%d-%d %d:%d:%d\n", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    printf("key %s, unused bits %lu\n", i->SubjectPublicKeyInfo.Algorithm.pszObjId, i->SubjectPublicKeyInfo.PublicKey.cUnusedBits);
    hex("its parameters", i->SubjectPublicKeyInfo.Algorithm.Parameters.pbData, i->SubjectPublicKeyInfo.Algorithm.Parameters.cbData);
    hex("the key", i->SubjectPublicKeyInfo.PublicKey.pbData, i->SubjectPublicKeyInfo.PublicKey.cbData);
    printf("key length %lu\n", CertGetPublicKeyLength(CODE, (PCERT_PUBLIC_KEY_INFO)&i->SubjectPublicKeyInfo));
    for (k = 0; k < i->cExtension; k++) {
        printf("extension %s, critical %d ", i->rgExtension[k].pszObjId, i->rgExtension[k].fCritical);
        hex("", i->rgExtension[k].Value.pbData, i->rgExtension[k].Value.cbData);
    }
}

static void property(PCCERT_CONTEXT c, DWORD id)
{
    BYTE b[600];
    DWORD n = 0, m = sizeof b;
    BOOL ok = CertGetCertificateContextProperty(c, id, NULL, &n);
    printf("property %lu: %d, %lu", id, ok, n);
    SetLastError(0);
    ok = CertGetCertificateContextProperty(c, id, b, &m);
    printf(", %d, error %lx ", ok, ok ? 0 : GetLastError());
    hex("", b, ok ? m : 0);
}

int main(void)
{
    PCCERT_CONTEXT root, leaf, old, c, d;
    HCERTSTORE s, t, both;
    CERT_ENHKEY_USAGE *use;
    CRYPT_DATA_BLOB blob;
    CRYPT_HASH_BLOB hash;
    CERT_EXTENSION *e;
    CERT_ID id;
    BYTE b[400], usage[2];
    DWORD n;
    LONG early;
    FILETIME ft = {0, 0};
    SYSTEMTIME when = {2030, 1, 0, 1, 0, 0, 0, 0};
    BOOL ok;
    DWORD strtype = CERT_X500_NAME_STR;
    WCHAR w[400];

    setvbuf(stdout, NULL, _IONBF, 0);
    root = CertCreateCertificateContext(CODE | PKCS_7_ASN_ENCODING, ROOT_CERT, sizeof ROOT_CERT);
    leaf = CertCreateCertificateContext(CODE, LEAF_CERT, sizeof LEAF_CERT);
    old = CertCreateCertificateContext(CODE, OLD_CERT, sizeof OLD_CERT);
    printf("made: %d %d %d\n", root != NULL, leaf != NULL, old != NULL);
    about(root);
    about(leaf);
    about(old);
    c = CertCreateCertificateContext(CODE, LEAF_CERT, sizeof LEAF_CERT - 1);
    printf("cut short: %d, %lx\n", c != NULL, GetLastError());
    c = CertCreateCertificateContext(CODE, (const BYTE *)"hello, world", 12);
    printf("no certificate: %d, %lx\n", c != NULL, GetLastError());
    c = CertCreateCertificateContext(0, LEAF_CERT, sizeof LEAF_CERT);
    printf("no encoding: %d, %lx\n", c != NULL, c ? 0 : GetLastError());

    name("simple", leaf, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, NULL);
    name("friendly", leaf, CERT_NAME_FRIENDLY_DISPLAY_TYPE, 0, NULL);
    name("issuer", leaf, CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_NAME_ISSUER_FLAG, NULL);
    name("mail", leaf, CERT_NAME_EMAIL_TYPE, 0, NULL);
    name("dns", leaf, CERT_NAME_DNS_TYPE, 0, NULL);
    name("url", leaf, CERT_NAME_URL_TYPE, 0, NULL);
    name("upn", leaf, CERT_NAME_UPN_TYPE, 0, NULL);
    name("root's dns", root, CERT_NAME_DNS_TYPE, 0, NULL);
    name("root's mail", root, CERT_NAME_EMAIL_TYPE, 0, NULL);
    name("town", leaf, CERT_NAME_ATTR_TYPE, 0, szOID_LOCALITY_NAME);
    name("common", leaf, CERT_NAME_ATTR_TYPE, 0, szOID_COMMON_NAME);
    name("any", leaf, CERT_NAME_ATTR_TYPE, 0, NULL);
    name("none", root, CERT_NAME_ATTR_TYPE, 0, szOID_LOCALITY_NAME);
    name("all", leaf, CERT_NAME_RDN_TYPE, 0, NULL);
    name("x500", leaf, CERT_NAME_RDN_TYPE, 0, &strtype);
    name("x500 issuer", leaf, CERT_NAME_RDN_TYPE, CERT_NAME_ISSUER_FLAG, &strtype);
    strtype = CERT_OID_NAME_STR;
    name("by numbers", root, CERT_NAME_RDN_TYPE, 0, &strtype);
    strtype = CERT_X500_NAME_STR | CERT_NAME_STR_REVERSE_FLAG;
    name("backwards", root, CERT_NAME_RDN_TYPE, 0, &strtype);
    strtype = CERT_X500_NAME_STR | CERT_NAME_STR_SEMICOLON_FLAG;
    name("semicolons", root, CERT_NAME_RDN_TYPE, 0, &strtype);
    strtype = CERT_X500_NAME_STR | CERT_NAME_STR_CRLF_FLAG | CERT_NAME_STR_NO_QUOTING_FLAG;
    name("lines", root, CERT_NAME_RDN_TYPE, 0, &strtype);
    memset(w, 0, sizeof w);
    n = CertGetNameStringW(leaf, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, NULL, w, 6);
    printf("too short %lu ", n);
    utf("", w);
    memset(w, 0, sizeof w);
    n = CertNameToStrW(CODE, &root->pCertInfo->Subject, CERT_SIMPLE_NAME_STR, w, 400);
    printf("as text %lu ", n);
    utf("", w);

    property(leaf, CERT_SHA1_HASH_PROP_ID);
    property(leaf, CERT_MD5_HASH_PROP_ID);
    property(leaf, CERT_SHA256_HASH_PROP_ID);
    property(leaf, CERT_SIGNATURE_HASH_PROP_ID);
    property(leaf, CERT_KEY_IDENTIFIER_PROP_ID);
    property(old, CERT_KEY_IDENTIFIER_PROP_ID);
    property(leaf, CERT_SUBJECT_NAME_MD5_HASH_PROP_ID);
    property(leaf, CERT_ISSUER_SERIAL_NUMBER_MD5_HASH_PROP_ID);
    property(leaf, CERT_SUBJECT_PUBLIC_KEY_MD5_HASH_PROP_ID);
    property(leaf, CERT_KEY_PROV_INFO_PROP_ID);
    property(leaf, CERT_FRIENDLY_NAME_PROP_ID);
    property(leaf, CERT_ACCESS_STATE_PROP_ID);
    blob.pbData = (BYTE *)L"Friend";
    blob.cbData = 14;
    ok = CertSetCertificateContextProperty(leaf, CERT_FRIENDLY_NAME_PROP_ID, 0, &blob);
    printf("named: %d\n", ok);
    property(leaf, CERT_FRIENDLY_NAME_PROP_ID);
    name("friendly now", leaf, CERT_NAME_FRIENDLY_DISPLAY_TYPE, 0, NULL);
    n = 3;
    ok = CertGetCertificateContextProperty(leaf, CERT_FRIENDLY_NAME_PROP_ID, b, &n);
    printf("little room: %d, %lx, %lu\n", ok, GetLastError(), n);
    for (n = 0; (n = CertEnumCertificateContextProperties(leaf, n)) != 0;)
        printf("has %lu\n", n);
    ok = CertSetCertificateContextProperty(leaf, CERT_FRIENDLY_NAME_PROP_ID, 0, NULL);
    printf("taken away: %d\n", ok);
    property(leaf, CERT_FRIENDLY_NAME_PROP_ID);

    e = CertFindExtension(szOID_SUBJECT_ALT_NAME2, leaf->pCertInfo->cExtension, leaf->pCertInfo->rgExtension);
    printf("extension found: %d", e != NULL);
    e = CertFindExtension("1.2.3", leaf->pCertInfo->cExtension, leaf->pCertInfo->rgExtension);
    printf(", another %d\n", e != NULL);
    ok = CertGetIntendedKeyUsage(CODE, leaf->pCertInfo, usage, 2);
    printf("key usage: %d %x %x", ok, usage[0], usage[1]);
    ok = CertGetIntendedKeyUsage(CODE, old->pCertInfo, usage, 2);
    printf(", none %d %x %lx\n", ok, usage[0], ok ? 0 : GetLastError());
    use = (CERT_ENHKEY_USAGE *)b;
    n = sizeof b;
    ok = CertGetEnhancedKeyUsage(leaf, 0, use, &n);
    printf("uses: %d, %lu, %lu: %s %s\n", ok, n, use->cUsageIdentifier, use->rgpszUsageIdentifier[0], use->rgpszUsageIdentifier[1]);
    n = sizeof b;
    SetLastError(5);
    ok = CertGetEnhancedKeyUsage(root, 0, use, &n);
    printf("uses of the root: %d, %lu, %lu, %lx\n", ok, n, use->cUsageIdentifier, GetLastError());
    SystemTimeToFileTime(&when, &ft);
    early = CertVerifyTimeValidity(&ft, leaf->pCertInfo);
    printf("in time: %ld, too late %ld", early, CertVerifyTimeValidity(&ft, old->pCertInfo));
    when.wYear = 1999;
    SystemTimeToFileTime(&when, &ft);
    printf(", too early %ld\n", CertVerifyTimeValidity(&ft, leaf->pCertInfo));
    printf("names equal: %d %d, certificates %d %d\n", CertCompareCertificateName(CODE, &leaf->pCertInfo->Issuer, &root->pCertInfo->Subject),
           CertCompareCertificateName(CODE, &leaf->pCertInfo->Subject, &root->pCertInfo->Subject), CertCompareCertificate(CODE, leaf->pCertInfo, leaf->pCertInfo),
           CertCompareCertificate(CODE, leaf->pCertInfo, root->pCertInfo));

    s = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, CERT_STORE_CREATE_NEW_FLAG, NULL);
    printf("a store: %d, empty %d, %lx\n", s != NULL, CertEnumCertificatesInStore(s, NULL) == NULL, GetLastError());
    d = NULL;
    ok = CertAddCertificateContextToStore(s, leaf, CERT_STORE_ADD_ALWAYS, &d);
    printf("added: %d, another %d, its bytes %d, its store %d\n", ok, d != leaf, d->pbCertEncoded != leaf->pbCertEncoded, d->hCertStore == s);
    CertFreeCertificateContext(d);
    ok = CertAddCertificateContextToStore(s, leaf, CERT_STORE_ADD_NEW, NULL);
    printf("again as new: %d, %lx\n", ok, GetLastError());
    ok = CertAddEncodedCertificateToStore(s, CODE, ROOT_CERT, sizeof ROOT_CERT, CERT_STORE_ADD_REPLACE_EXISTING, NULL);
    printf("as bytes: %d", ok);
    ok = CertAddEncodedCertificateToStore(s, CODE, ROOT_CERT, sizeof ROOT_CERT, CERT_STORE_ADD_USE_EXISTING, NULL);
    printf(" %d", ok);
    ok = CertAddCertificateContextToStore(s, old, CERT_STORE_ADD_NEWER, NULL);
    printf(" %d", ok);
    ok = CertAddCertificateContextToStore(s, old, 77, NULL);
    printf(" %d %lx\n", ok, GetLastError());
    for (n = 0, c = NULL; (c = CertEnumCertificatesInStore(s, c)) != NULL; n++)
        printf("holds %lu bytes\n", c->cbCertEncoded);
    printf("the end: %lx\n", GetLastError());

    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_SUBJECT_STR_W, L"PLAY", NULL);
    printf("found by a part: %d %lx", c != NULL, c ? 0 : GetLastError());
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_SUBJECT_STR_W, L"GAME.example", NULL);
    printf(", by another %lu", c ? c->cbCertEncoded : 0);
    CertFreeCertificateContext(c);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_SUBJECT_STR_A, "root", NULL);
    printf(", narrow %lu", c ? c->cbCertEncoded : 0);
    CertFreeCertificateContext(c);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_ISSUER_STR_W, L"Test Root", NULL);
    printf(", by issuer %lu", c ? c->cbCertEncoded : 0);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_ISSUER_STR_W, L"Test Root", c);
    printf(" %lu", c ? c->cbCertEncoded : 0);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_ISSUER_STR_W, L"Test Root", c);
    printf(" %lu\n", c ? c->cbCertEncoded : 0);
    hash.pbData = b;
    hash.cbData = n = 20;
    CertGetCertificateContextProperty(root, CERT_SHA1_HASH_PROP_ID, b, &n);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_SHA1_HASH, &hash, NULL);
    printf("by hash %lu", c ? c->cbCertEncoded : 0);
    CertFreeCertificateContext(c);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_SUBJECT_NAME, &leaf->pCertInfo->Issuer, NULL);
    printf(", by name %lu", c ? c->cbCertEncoded : 0);
    CertFreeCertificateContext(c);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_ISSUER_NAME, &old->pCertInfo->Issuer, NULL);
    printf(", by issuer's %lu", c ? c->cbCertEncoded : 0);
    CertFreeCertificateContext(c);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_SUBJECT_CERT, leaf->pCertInfo, NULL);
    printf(", as it is %lu", c ? c->cbCertEncoded : 0);
    CertFreeCertificateContext(c);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_EXISTING, root, NULL);
    printf(", the same %lu", c ? c->cbCertEncoded : 0);
    CertFreeCertificateContext(c);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_ISSUER_OF, leaf, NULL);
    printf(", its issuer %lu", c ? c->cbCertEncoded : 0);
    CertFreeCertificateContext(c);
    id.dwIdChoice = CERT_ID_ISSUER_SERIAL_NUMBER;
    id.IssuerSerialNumber.Issuer = leaf->pCertInfo->Issuer;
    id.IssuerSerialNumber.SerialNumber = leaf->pCertInfo->SerialNumber;
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_CERT_ID, &id, NULL);
    printf(", by number %lu", c ? c->cbCertEncoded : 0);
    CertFreeCertificateContext(c);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_HAS_PRIVATE_KEY, NULL, NULL);
    printf(", with a key %lu", c ? c->cbCertEncoded : 0);
    c = CertFindCertificateInStore(s, CODE, 0, CERT_FIND_ANY, NULL, NULL);
    printf(", any %lu\n", c ? c->cbCertEncoded : 0);
    CertFreeCertificateContext(c);
    c = CertFindCertificateInStore(s, CODE, 0, 99 << 16, NULL, NULL);
    printf("by nothing known: %d %lx\n", c != NULL, GetLastError());
    n = 0;
    c = CertGetIssuerCertificateFromStore(s, leaf, NULL, &n);
    printf("the issuer: %lu, checks left %lx", c ? c->cbCertEncoded : 0, n);
    CertFreeCertificateContext(c);
    n = CERT_STORE_TIME_VALIDITY_FLAG;
    c = CertGetIssuerCertificateFromStore(s, root, NULL, &n);
    printf(", the root's %d %lx\n", c != NULL, GetLastError());

    t = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, NULL);
    both = CertOpenStore(CERT_STORE_PROV_COLLECTION, 0, 0, 0, NULL);
    ok = CertAddCertificateContextToStore(both, old, CERT_STORE_ADD_ALWAYS, NULL);
    printf("into an empty collection: %d %lx\n", ok, GetLastError());
    printf("joined: %d %d\n", CertAddStoreToCollection(both, s, 0, 0), CertAddStoreToCollection(both, t, CERT_PHYSICAL_STORE_ADD_ENABLE_FLAG, 1));
    ok = CertAddCertificateContextToStore(both, old, CERT_STORE_ADD_ALWAYS, NULL);
    printf("into the collection: %d\n", ok);
    for (c = NULL; (c = CertEnumCertificatesInStore(both, c)) != NULL;)
        printf("together %lu, of the collection %d\n", c->cbCertEncoded, c->hCertStore == both);
    CertRemoveStoreFromCollection(both, s);
    for (c = NULL; (c = CertEnumCertificatesInStore(both, c)) != NULL;)
        printf("alone %lu\n", c->cbCertEncoded);
    CertCloseStore(both, 0);

    c = CertEnumCertificatesInStore(s, NULL);
    printf("deleted: %d", CertDeleteCertificateFromStore(CertDuplicateCertificateContext(c)));
    printf(", still readable %lu", c->cbCertEncoded);
    CertFreeCertificateContext(c);
    for (n = 0, c = NULL; (c = CertEnumCertificatesInStore(s, c)) != NULL; n++)
        ;
    printf(", left %lu\n", n);
    c = CertEnumCertificatesInStore(s, NULL);
    printf("closed with one in use: %d", CertCloseStore(s, CERT_CLOSE_STORE_CHECK_FLAG));
    printf(" %lx, still readable %lu\n", GetLastError(), c->cbCertEncoded);
    CertFreeCertificateContext(c);
    printf("closed: %d, none %d\n", CertCloseStore(t, CERT_CLOSE_STORE_CHECK_FLAG), CertCloseStore(NULL, 0));

    s = CertOpenStore((LPCSTR)99, 0, 0, 0, NULL);
    printf("an unknown kind: %d %lx\n", s != NULL, GetLastError());
    s = CertOpenSystemStoreW(0, L"ROOT");
    printf("ROOT: %d", s != NULL);
    CertCloseStore(s, 0);
    s = CertOpenStore(CERT_STORE_PROV_SYSTEM_W, 0, 0, CERT_SYSTEM_STORE_CURRENT_USER | CERT_STORE_READONLY_FLAG | CERT_STORE_OPEN_EXISTING_FLAG, L"CA");
    printf(", CA: %d", s != NULL);
    ok = CertAddCertificateContextToStore(s, old, CERT_STORE_ADD_ALWAYS, NULL);
    printf(", adding to it %d %lx", ok, GetLastError());
    CertCloseStore(s, 0);
    s = CertOpenStore(CERT_STORE_PROV_SYSTEM_A, 0, 0, CERT_SYSTEM_STORE_CURRENT_USER | CERT_STORE_OPEN_EXISTING_FLAG, "OpOSNoSuchStore");
    printf(", one that is not there: %d %lx\n", s != NULL, GetLastError());
    s = CertOpenStore(CERT_STORE_PROV_SYSTEM_W, 0, 0, 0, L"MY");
    printf("of nobody: %d %lx\n", s != NULL, GetLastError());

    c = CertDuplicateCertificateContext(old);
    printf("a copy is the same: %d\n", c == old);
    CertFreeCertificateContext(c);
    CertFreeCertificateContext(root);
    CertFreeCertificateContext(leaf);
    CertFreeCertificateContext(old);
    printf("freed none: %d\n", CertFreeCertificateContext(NULL));
    return 0;
}
