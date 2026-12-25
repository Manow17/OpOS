/* Whether a certificate is to be trusted: chains and policies. Nothing
   here may be found valid, for its root is known to nobody. */
// libs: crypt32
#include <windows.h>
#include <wincrypt.h>
#include <stdio.h>
#include <string.h>
#include "certs.h"

#define OFFLINE (CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL | CERT_CHAIN_DISABLE_AIA)

static void policy(const char *what, PCCERT_CHAIN_CONTEXT chain, LPCSTR which, DWORD flags, const WCHAR *host)
{
    SSL_EXTRA_CERT_CHAIN_POLICY_PARA ssl;
    CERT_CHAIN_POLICY_PARA para;
    CERT_CHAIN_POLICY_STATUS status;
    BOOL ok;
    memset(&ssl, 0, sizeof ssl);
    ssl.cbSize = sizeof ssl;
    ssl.dwAuthType = AUTHTYPE_SERVER;
    ssl.pwszServerName = (WCHAR *)host;
    memset(&para, 0, sizeof para);
    para.cbSize = sizeof para;
    para.dwFlags = flags;
    para.pvExtraPolicyPara = host ? &ssl : NULL;
    memset(&status, 0, sizeof status);
    status.cbSize = sizeof status;
    ok = CertVerifyCertificateChainPolicy(which, chain, &para, &status);
    printf("  %s: %d, %lx at %ld %ld\n", what, ok, status.dwError, status.lChainIndex, status.lElementIndex);
}

static void chain(const char *what, PCCERT_CONTEXT cert, HCERTSTORE more, WORD year, const char *usage)
{
    PCCERT_CHAIN_CONTEXT c = NULL;
    CERT_CHAIN_PARA para;
    SYSTEMTIME st = {2030, 1, 0, 1, 0, 0, 0, 0};
    FILETIME ft;
    DWORD i;
    BOOL ok;
    st.wYear = year;
    SystemTimeToFileTime(&st, &ft);
    memset(&para, 0, sizeof para);
    para.cbSize = sizeof para;
    if (usage) {
        para.RequestedUsage.dwType = USAGE_MATCH_TYPE_AND;
        para.RequestedUsage.Usage.cUsageIdentifier = 1;
        para.RequestedUsage.Usage.rgpszUsageIdentifier = (LPSTR *)&usage;
    }
    ok = CertGetCertificateChain(NULL, cert, &ft, more, &para, OFFLINE, NULL, &c);
    printf("%s: %d\n", what, ok);
    if (!ok)
        return;
    printf("  error %lx, info %lx, %lu chains, %lu elements\n", c->TrustStatus.dwErrorStatus, c->TrustStatus.dwInfoStatus, c->cChain, c->rgpChain[0]->cElement);
    printf("  its chain: %lx %lx, list %d\n", c->rgpChain[0]->TrustStatus.dwErrorStatus, c->rgpChain[0]->TrustStatus.dwInfoStatus, c->rgpChain[0]->pTrustListInfo != NULL);
    for (i = 0; i < c->rgpChain[0]->cElement; i++) {
        PCERT_CHAIN_ELEMENT e = c->rgpChain[0]->rgpElement[i];
        printf("  %lu bytes: %lx %lx, uses %d, revocation %d\n", e->pCertContext->cbCertEncoded, e->TrustStatus.dwErrorStatus, e->TrustStatus.dwInfoStatus,
               e->pApplicationUsage ? (int)e->pApplicationUsage->cUsageIdentifier : -1, e->pRevocationInfo != NULL);
    }
    policy("base", c, CERT_CHAIN_POLICY_BASE, 0, NULL);
    policy("ssl", c, CERT_CHAIN_POLICY_SSL, 0, L"game.example.test");
    policy("ssl, another host", c, CERT_CHAIN_POLICY_SSL, 0, L"other.test");
    policy("ssl, unknown roots allowed", c, CERT_CHAIN_POLICY_SSL, CERT_CHAIN_POLICY_ALLOW_UNKNOWN_CA_FLAG, L"game.example.test");
    policy("the same for a star", c, CERT_CHAIN_POLICY_SSL, CERT_CHAIN_POLICY_ALLOW_UNKNOWN_CA_FLAG, L"a.play.example.test");
    policy("the same for two parts", c, CERT_CHAIN_POLICY_SSL, CERT_CHAIN_POLICY_ALLOW_UNKNOWN_CA_FLAG, L"a.b.play.example.test");
    policy("the same for another host", c, CERT_CHAIN_POLICY_SSL, CERT_CHAIN_POLICY_ALLOW_UNKNOWN_CA_FLAG, L"other.test");
    policy("any time", c, CERT_CHAIN_POLICY_SSL, CERT_CHAIN_POLICY_ALLOW_UNKNOWN_CA_FLAG | CERT_CHAIN_POLICY_IGNORE_ALL_NOT_TIME_VALID_FLAGS, L"game.example.test");
    policy("authenticode", c, CERT_CHAIN_POLICY_AUTHENTICODE, 0, NULL);
    policy("constraints", c, CERT_CHAIN_POLICY_BASIC_CONSTRAINTS, 0, NULL);
    policy("microsoft", c, CERT_CHAIN_POLICY_MICROSOFT_ROOT, 0, NULL);
    CertFreeCertificateChain(CertDuplicateCertificateChain(c));
    CertFreeCertificateChain(c);
}

int main(void)
{
    PCCERT_CONTEXT root, leaf;
    PCCERT_CHAIN_CONTEXT c = NULL;
    CERT_CHAIN_ENGINE_CONFIG config;
    CERT_CHAIN_PARA para;
    CERT_CHAIN_POLICY_STATUS status;
    HCERTCHAINENGINE engine = NULL;
    HCERTSTORE s = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, NULL);
    BOOL ok;
    setvbuf(stdout, NULL, _IONBF, 0);
    root = CertCreateCertificateContext(X509_ASN_ENCODING, ROOT_CERT, sizeof ROOT_CERT);
    leaf = CertCreateCertificateContext(X509_ASN_ENCODING, LEAF_CERT, sizeof LEAF_CERT);
    chain("alone", leaf, NULL, 2030, NULL);
    CertAddCertificateContextToStore(s, root, CERT_STORE_ADD_ALWAYS, NULL);
    chain("with its root", leaf, s, 2030, NULL);
    chain("for a server", leaf, s, 2030, szOID_PKIX_KP_SERVER_AUTH);
    chain("for code", leaf, s, 2030, szOID_PKIX_KP_CODE_SIGNING);
    chain("too late", leaf, s, 2050, NULL);
    chain("the root", root, NULL, 2030, NULL);

    memset(&config, 0, sizeof config);
    config.cbSize = sizeof config;
    ok = CertCreateCertificateChainEngine(&config, &engine);
    printf("an engine: %d %d\n", ok, engine != NULL);
    CertFreeCertificateChainEngine(engine);
    CertFreeCertificateChainEngine(NULL);
    config.cbSize = 5;
    ok = CertCreateCertificateChainEngine(&config, &engine);
    printf("of a wrong size: %d %lx\n", ok, GetLastError());
    memset(&para, 0, sizeof para);
    para.cbSize = sizeof para;
    ok = CertGetCertificateChain(NULL, root, NULL, NULL, &para, OFFLINE, NULL, &c);
    printf("now: %d %lx\n", ok, c->TrustStatus.dwErrorStatus);
    memset(&status, 0, sizeof status);
    status.cbSize = sizeof status;
    ok = CertVerifyCertificateChainPolicy((LPCSTR)99, c, NULL, &status);
    printf("an unknown policy: %d %lx\n", ok, GetLastError());
    CertFreeCertificateChain(c);
    CertFreeCertificateContext(root);
    CertFreeCertificateContext(leaf);
    CertCloseStore(s, 0);
    return 0;
}
