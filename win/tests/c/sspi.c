/* secur32: a package that is not there, handles nobody gave, the table of
   functions, and the forms of the user's name (whether, not what). */
// libs: secur32 advapi32
#define SECURITY_WIN32
#include <windows.h>
#include <stdio.h>
#include <security.h>
#include <ntsecapi.h>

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

static void packages(void)
{
    static WCHAR none[] = L"No Such Package";
    CredHandle c;
    TimeStamp t;
    PSecPkgInfoA a;
    PSecPkgInfoW w;
    ULONG count = 77;
    SHOW(AcquireCredentialsHandleA(NULL, "No Such Package", SECPKG_CRED_OUTBOUND, NULL, NULL, NULL, NULL, &c, &t));
    SHOW(AcquireCredentialsHandleW(NULL, none, SECPKG_CRED_OUTBOUND, NULL, NULL, NULL, NULL, &c, &t));
    SHOW(QuerySecurityPackageInfoA("No Such Package", &a));
    SHOW(QuerySecurityPackageInfoW(none, &w));
    SHOW(EnumerateSecurityPackagesW(&count, &w));
    printf("counted %d\n", count != 77);
    SHOW(FreeContextBuffer(w));
    SHOW(FreeContextBuffer(NULL));
}

static void handles(void)
{
    CredHandle c;
    CtxtHandle t;
    TimeStamp s;
    SecBufferDesc d = {SECBUFFER_VERSION, 0, NULL};
    ULONG flags;
    HANDLE token;
    SecInvalidateHandle(&c);
    SecInvalidateHandle(&t);
    SHOW(InitializeSecurityContextA(&c, NULL, NULL, 0, 0, 0, NULL, 0, &t, &d, &flags, &s));
    SHOW(InitializeSecurityContextW(&c, NULL, NULL, 0, 0, 0, NULL, 0, &t, &d, &flags, &s));
    SHOW(AcceptSecurityContext(&c, NULL, NULL, 0, 0, &t, &d, &flags, &s));
    SHOW(CompleteAuthToken(&t, &d));
    SHOW(ApplyControlToken(&t, &d));
    SHOW(QueryContextAttributesA(&t, 0, &flags));
    SHOW(QueryContextAttributesW(&t, 0, &flags));
    SHOW(SetContextAttributesW(&t, 0, &flags, 4));
    SHOW(QueryCredentialsAttributesW(&c, 1, &flags));
    SHOW(ImpersonateSecurityContext(&t));
    SHOW(RevertSecurityContext(&t));
    SHOW(QuerySecurityContextToken(&t, &token));
    SHOW(MakeSignature(&t, 0, &d, 0));
    SHOW(VerifySignature(&t, &d, 0, &flags));
    SHOW(EncryptMessage(&t, 0, &d, 0));
    SHOW(DecryptMessage(&t, &d, 0, &flags));
    SHOW(DeleteSecurityContext(&t));
    SHOW(FreeCredentialsHandle(&c));
}

static void table(const char *which, void *const *t)
{
    int i;
    printf("%s: version %lu, ", which, *(const ULONG *)t);
    for (i = 1; i < 32; i++)
        printf("%d", t[i] != NULL);
    printf("\n");
}

static void tables(void)
{
    CtxtHandle t;
    PSecurityFunctionTableW w = InitSecurityInterfaceW();
    table("wide", (void *const *)w);
    table("narrow", (void *const *)InitSecurityInterfaceA());
    SecInvalidateHandle(&t);
    SHOW(w->DeleteSecurityContext(&t));
    SHOW(w->EncryptMessage(&t, 0, NULL, 0));
    printf("the same again %d\n", w == InitSecurityInterfaceW());
}

static void names(void)
{
    static const int forms[] = {0, 99};
    WCHAR wide[600];
    char narrow[600];
    ULONG n = 600, m = 600, room;
    DWORD e;
    BOOLEAN ok = GetUserNameExW(NameSamCompatible, wide, &n);
    printf("name: %d, whole %d, a backslash %d\n", ok, n == wcslen(wide), wcschr(wide, L'\\') != NULL);
    ok = GetUserNameExA(NameSamCompatible, narrow, &m);
    printf("narrow: %d, whole %d, as long %d\n", ok, m == strlen(narrow), m == n);
    room = n;
    ok = GetUserNameExW(NameSamCompatible, wide, &room);
    e = GetLastError();
    printf("without its NUL: %d %lu, asks for %ld more\n", ok, e, (long)(room - n));
    ok = GetUserNameExW(NameSamCompatible, wide, &room);
    printf("exactly: %d, %ld more\n", ok, (long)(room - n));
    room = 0;
    ok = GetUserNameExW(NameSamCompatible, NULL, &room);
    e = GetLastError();
    printf("no buffer: %d %lu, asks for %ld more\n", ok, e, (long)(room - n));
    for (n = 0; n < 2; n++) {
        room = 600;
        ok = GetUserNameExW((EXTENDED_NAME_FORMAT)forms[n], wide, &room);
        e = GetLastError();
        printf("form %d: %d %lu\n", forms[n], ok, e);
    }
}

int main(void)
{
    packages();
    handles();
    tables();
    SHOW(LsaFreeReturnBuffer(NULL));
    printf("no logon process: %d\n", LsaDeregisterLogonProcess(NULL) < 0);
    names();
    return 0;
}
