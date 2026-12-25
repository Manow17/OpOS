/* What must not be taken for done: the security of an object that OpOS does
   not keep, a privilege taken from a program that is started, random bytes for
   memory that is none, and a key copied into itself. It checks itself: a line
   for each thing that is not so, or else "ok". */
// opos only: Windows keeps the security of objects, and has the registry of its user
// libs: advapi32 bcrypt
// toolchains: md
#include <windows.h>
#include <bcrypt.h>
#include <stdio.h>
#include <string.h>

BOOLEAN NTAPI SystemFunction036(PVOID buffer, ULONG length);

#define KEY "Software\\OpOS advguard"

static int failed;

static void check(const char *what, BOOL right)
{
    if (!right) {
        printf("%s: no (error %lu)\n", what, GetLastError());
        failed++;
    }
}

static void objects(void)
{
    static const DWORD parts[] = {0x10, 0x20, 0x40, 0x80, 0x100, 0x10000};
    SECURITY_DESCRIPTOR sd;
    HANDLE event = CreateEventA(NULL, TRUE, FALSE, NULL);
    int i;
    InitializeSecurityDescriptor(&sd, SECURITY_DESCRIPTOR_REVISION);
    SetSecurityDescriptorDacl(&sd, TRUE, NULL, FALSE);
    check("an open list", SetKernelObjectSecurity(event, DACL_SECURITY_INFORMATION, &sd));
    for (i = 0; i < 6; i++) {
        char what[40];
        sprintf(what, "part %lx is refused", parts[i]);
        check(what, !SetKernelObjectSecurity(event, parts[i], &sd) && GetLastError() == ERROR_NOT_SUPPORTED);
    }
    CloseHandle(event);
}

static void privileges(void)
{
    HANDLE own, token = NULL;
    TOKEN_PRIVILEGES gone = {1};
    STARTUPINFOA how = {sizeof how};
    PROCESS_INFORMATION p;
    char line[] = "nothing.exe";
    OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &own);
    DuplicateTokenEx(own, TOKEN_ALL_ACCESS, NULL, SecurityImpersonation, TokenPrimary, &token);
    check("a token with all", !CreateProcessAsUserA(token, NULL, line, NULL, NULL, FALSE, 0, NULL, NULL, &how, &p) && GetLastError() == ERROR_FILE_NOT_FOUND);
    LookupPrivilegeValueA(NULL, "SeDebugPrivilege", &gone.Privileges[0].Luid);
    gone.Privileges[0].Attributes = SE_PRIVILEGE_REMOVED;
    check("a privilege taken away", AdjustTokenPrivileges(token, FALSE, &gone, 0, NULL, NULL));
    check("a token without one is refused", !CreateProcessAsUserA(token, NULL, line, NULL, NULL, FALSE, 0, NULL, NULL, &how, &p) && GetLastError() == ERROR_NOT_SUPPORTED);
    CloseHandle(token);
    CloseHandle(own);
}

static void randoms(void)
{
    HCRYPTPROV provider = 0;
    BYTE *none = VirtualAlloc(NULL, 4096, MEM_RESERVE, PAGE_NOACCESS), own[16] = {0}, zero[16] = {0};
    check("BCryptGenRandom", BCryptGenRandom(NULL, own, 16, BCRYPT_USE_SYSTEM_PREFERRED_RNG) == 0 && memcmp(own, zero, 16));
    check("BCryptGenRandom, no memory", BCryptGenRandom(NULL, none, 16, BCRYPT_USE_SYSTEM_PREFERRED_RNG) != 0);
    check("RtlGenRandom", SystemFunction036(own, 16));
    check("RtlGenRandom, no memory", !SystemFunction036(none, 16) && !SystemFunction036(NULL, 16));
    CryptAcquireContextA(&provider, NULL, NULL, PROV_RSA_AES, CRYPT_VERIFYCONTEXT);
    check("CryptGenRandom", CryptGenRandom(provider, 16, own));
    check("CryptGenRandom, no memory", !CryptGenRandom(provider, 16, none));
    CryptReleaseContext(provider, 0);
}

static BOOL is_there(const char *name)
{
    HKEY k;
    if (RegOpenKeyExA(HKEY_CURRENT_USER, name, 0, KEY_READ, &k))
        return FALSE;
    RegCloseKey(k);
    return TRUE;
}

static void tree(void)
{
    HKEY from, to;
    DWORD one = 1;
    RegCreateKeyExA(HKEY_CURRENT_USER, KEY, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &from, NULL);
    RegSetValueExA(from, "one", 0, REG_DWORD, (BYTE *)&one, 4);
    RegCreateKeyExA(from, "in\\deep", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &to, NULL);
    check("a key copied into itself", RegCopyTreeA(from, NULL, to) == 0);
    check("its value", RegQueryValueExA(to, "one", NULL, NULL, NULL, NULL) == 0);
    check("its keys", is_there(KEY "\\in\\deep\\in\\deep"));
    check("but no more", !is_there(KEY "\\in\\deep\\in\\deep\\in"));
    RegCloseKey(to);
    RegCloseKey(from);
    RegDeleteTreeA(HKEY_CURRENT_USER, KEY);
}

int main(void)
{
    objects();
    privileges();
    randoms();
    tree();
    if (!failed)
        printf("ok\n");
    return failed != 0;
}
