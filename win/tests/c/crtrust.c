/* Chains to a root that the program itself trusts: revocation that nobody
   knows and the flags that forgive it, keys that are too short, a middle one
   for clients only, names with a NUL inside, and bytes behind a certificate. */
// libs: crypt32
#include <windows.h>
#include <wincrypt.h>
#include <stdio.h>
#include <string.h>
#include "certs.h"

#define OFFLINE (CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL | CERT_CHAIN_DISABLE_AIA)
#define CERT(bytes) CertCreateCertificateContext(X509_ASN_ENCODING, bytes, sizeof bytes)

static HCERTCHAINENGINE engine;
static HCERTSTORE others;

static PCCERT_CHAIN_CONTEXT chain(const char *what, PCCERT_CONTEXT cert, DWORD flags)
{
    PCCERT_CHAIN_CONTEXT c = NULL;
    CERT_CHAIN_PARA para;
    SYSTEMTIME st = {2030, 1, 0, 1, 0, 0, 0, 0};
    FILETIME ft;
    DWORD i;
    BOOL ok;
    SystemTimeToFileTime(&st, &ft);
    memset(&para, 0, sizeof para);
    para.cbSize = sizeof para;
    ok = CertGetCertificateChain(engine, cert, &ft, others, &para, flags | OFFLINE, NULL, &c);
    printf("== %s: %d\n", what, ok);
    if (!ok)
        return NULL;
    printf("  all: %lx\n", c->TrustStatus.dwErrorStatus);
    for (i = 0; i < c->rgpChain[0]->cElement; i++) {
        PCERT_CHAIN_ELEMENT e = c->rgpChain[0]->rgpElement[i];
        printf("  %lx %lx, uses %d\n", e->TrustStatus.dwErrorStatus, e->TrustStatus.dwInfoStatus, e->pApplicationUsage ? (int)e->pApplicationUsage->cUsageIdentifier : -1);
    }
    return c;
}

static void policy(PCCERT_CHAIN_CONTEXT c, const char *name, LPCSTR which, DWORD flags, DWORD kind, DWORD checks, const WCHAR *host)
{
    SSL_EXTRA_CERT_CHAIN_POLICY_PARA ssl;
    CERT_CHAIN_POLICY_PARA para;
    CERT_CHAIN_POLICY_STATUS status;
    memset(&ssl, 0, sizeof ssl);
    ssl.cbSize = sizeof ssl;
    ssl.dwAuthType = kind;
    ssl.fdwChecks = checks;
    ssl.pwszServerName = (WCHAR *)host;
    memset(&para, 0, sizeof para);
    para.cbSize = sizeof para;
    para.dwFlags = flags;
    para.pvExtraPolicyPara = host ? &ssl : NULL;
    memset(&status, 0, sizeof status);
    status.cbSize = sizeof status;
    CertVerifyCertificateChainPolicy(which, c, &para, &status);
    printf("  %s, flags %lx, checks %lx: %lx at %ld %ld\n", name, flags, checks, status.dwError, status.lChainIndex, status.lElementIndex);
}

/* With each of the flags that forgive a revocation which is not known. */
static void forgiven(PCCERT_CHAIN_CONTEXT c)
{
    static const DWORD flags[] = {0, 0x100, 0x400, 0x800, 0x500, 0x900, 0xC00, 0xD00};
    int i;
    for (i = 0; i < 8; i++)
        policy(c, "base", CERT_CHAIN_POLICY_BASE, flags[i], 0, 0, NULL);
    for (i = 0; i < 8; i++)
        policy(c, "ssl", CERT_CHAIN_POLICY_SSL, flags[i], AUTHTYPE_CLIENT, 0, L"game.example.test");
    policy(c, "ssl", CERT_CHAIN_POLICY_SSL, 0, AUTHTYPE_CLIENT, 0x80, L"game.example.test");
}

static void names(void)
{
    PCCERT_CONTEXT cert = CERT(NUL_CERT);
    PCCERT_CHAIN_CONTEXT c;
    WCHAR wide[100];
    char text[100];
    DWORD kind, n;
    printf("== a NUL in the names\n");
    for (kind = CERT_NAME_EMAIL_TYPE; kind <= CERT_NAME_UPN_TYPE; kind++) {
        strcpy(text, "?");
        wcscpy(wide, L"?");
        n = CertGetNameStringA(cert, kind, 0, NULL, text, 100);
        printf("  %lu: %lu '%s'", kind, n, text);
        n = CertGetNameStringW(cert, kind, 0, NULL, wide, 100);
        printf(", %lu '%ls'\n", n, wide);
    }
    n = CertGetNameStringA(cert, CERT_NAME_ATTR_TYPE, 0, szOID_COMMON_NAME, text, 100);
    printf("  its CN: %lu '%s'\n", n, text);
    n = CertNameToStrA(X509_ASN_ENCODING, &cert->pCertInfo->Subject, CERT_X500_NAME_STR, text, 100);
    printf("  all of it: %lu '%s'\n", n, text);
    c = chain("its chain", cert, 0);
    policy(c, "ssl", CERT_CHAIN_POLICY_SSL, CERT_CHAIN_POLICY_ALLOW_UNKNOWN_CA_FLAG, AUTHTYPE_SERVER, 0, L"good.test");
    CertFreeCertificateChain(c);
    CertFreeCertificateContext(cert);
}

static void behind(void)
{
    static BYTE bytes[sizeof CHAIN_ROOT + 10];
    HCERTSTORE s = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, NULL);
    PCCERT_CONTEXT cert, added = NULL;
    BOOL ok;
    memcpy(bytes, CHAIN_ROOT, sizeof CHAIN_ROOT);
    memset(bytes + sizeof CHAIN_ROOT, 0x41, 10);
    cert = CERT(bytes);
    printf("== bytes behind a certificate: %d", cert != NULL);
    if (cert)
        printf(", %d of them kept", (int)cert->cbCertEncoded - (int)sizeof CHAIN_ROOT);
    ok = CertAddEncodedCertificateToStore(s, X509_ASN_ENCODING, bytes, sizeof bytes, CERT_STORE_ADD_ALWAYS, &added);
    printf("\nin a store: %d", ok);
    if (ok)
        printf(", %d of them kept", (int)added->cbCertEncoded - (int)sizeof CHAIN_ROOT);
    printf("\n");
    CertFreeCertificateContext(cert);
    CertFreeCertificateContext(added);
    CertCloseStore(s, 0);
}

int main(void)
{
    CERT_CHAIN_ENGINE_CONFIG config;
    HCERTSTORE roots = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, NULL);
    PCCERT_CONTEXT root = CERT(CHAIN_ROOT), middle = CERT(CHAIN_MIDDLE), leaf = CERT(CHAIN_LEAF), weak = CERT(WEAK_ROOT);
    PCCERT_CHAIN_CONTEXT c;
    BOOL ok;
    setvbuf(stdout, NULL, _IONBF, 0);
    others = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, NULL);
    CertAddCertificateContextToStore(others, middle, CERT_STORE_ADD_ALWAYS, NULL);
    CertAddCertificateContextToStore(roots, root, CERT_STORE_ADD_ALWAYS, NULL);
    CertAddCertificateContextToStore(roots, weak, CERT_STORE_ADD_ALWAYS, NULL);
    memset(&config, 0, sizeof config);
    config.cbSize = sizeof config;
    config.hExclusiveRoot = roots;
    ok = CertCreateCertificateChainEngine(&config, &engine);
    printf("an engine: %d\n", ok);

    c = chain("the middle one is for clients", leaf, 0);
    policy(c, "ssl, a client", CERT_CHAIN_POLICY_SSL, 0, AUTHTYPE_CLIENT, 0, L"game.example.test");
    policy(c, "ssl, a server", CERT_CHAIN_POLICY_SSL, 0, AUTHTYPE_SERVER, 0, L"game.example.test");
    CertFreeCertificateChain(c);

    c = chain("revocation of all", leaf, CERT_CHAIN_REVOCATION_CHECK_CHAIN);
    forgiven(c);
    CertFreeCertificateChain(c);
    c = chain("of all but the root", leaf, CERT_CHAIN_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT);
    CertFreeCertificateChain(c);
    c = chain("of the first", leaf, CERT_CHAIN_REVOCATION_CHECK_END_CERT);
    CertFreeCertificateChain(c);
    c = chain("of one that names a list", CERT(LISTED_LEAF), CERT_CHAIN_REVOCATION_CHECK_CHAIN);
    forgiven(c);
    CertFreeCertificateChain(c);
    c = chain("of the root alone", root, CERT_CHAIN_REVOCATION_CHECK_CHAIN);
    CertFreeCertificateChain(c);

    c = chain("a short key", CERT(SMALL_LEAF), 0);
    policy(c, "base", CERT_CHAIN_POLICY_BASE, 0, 0, 0, NULL);
    CertFreeCertificateChain(c);
    c = chain("signed by a short key", CERT(WEAK_LEAF), 0);
    policy(c, "base", CERT_CHAIN_POLICY_BASE, 0, 0, 0, NULL);
    CertFreeCertificateChain(c);
    c = chain("a root with a short key", weak, 0);
    CertFreeCertificateChain(c);
    ok = CryptVerifyCertificateSignature(0, X509_ASN_ENCODING, WEAK_LEAF, sizeof WEAK_LEAF, &weak->pCertInfo->SubjectPublicKeyInfo);
    printf("its signature: %d\n", ok);

    names();
    behind();
    CertFreeCertificateChainEngine(engine);
    CertFreeCertificateContext(root);
    CertFreeCertificateContext(middle);
    CertFreeCertificateContext(leaf);
    CertFreeCertificateContext(weak);
    CertCloseStore(roots, 0);
    CertCloseStore(others, 0);
    return 0;
}
