/* What a plain 64-bit program hears about packages, 32-bit programs, crash
 * reports and the protections of its process. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

/* MinGW has no import library for some of these. */
#define FUNCTION(type, name, arguments) typedef type (WINAPI *P##name) arguments; static P##name p##name
#define FIND(name) (p##name = (P##name)(void *)GetProcAddress(GetModuleHandleA("kernel32.dll"), #name))

FUNCTION(LONG, GetCurrentPackageFullName, (UINT32 *, WCHAR *));
FUNCTION(LONG, GetPackagesByPackageFamily, (const WCHAR *, UINT32 *, WCHAR **, UINT32 *, WCHAR *));
FUNCTION(LONG, GetCurrentPackageFamilyName, (UINT32 *, WCHAR *));
FUNCTION(LONG, GetCurrentPackagePath, (UINT32 *, WCHAR *));
FUNCTION(LONG, GetCurrentPackageId, (UINT32 *, BYTE *));
FUNCTION(LONG, GetCurrentApplicationUserModelId, (UINT32 *, WCHAR *));
FUNCTION(LONG, GetPackageFullName, (HANDLE, UINT32 *, WCHAR *));
FUNCTION(LONG, GetPackagePathByFullName, (const WCHAR *, UINT32 *, WCHAR *));
FUNCTION(HRESULT, WerRegisterMemoryBlock, (void *, DWORD));
FUNCTION(HRESULT, WerUnregisterMemoryBlock, (void *));
FUNCTION(HRESULT, WerRegisterExcludedMemoryBlock, (const void *, DWORD));
FUNCTION(HRESULT, WerUnregisterExcludedMemoryBlock, (const void *));
FUNCTION(HRESULT, WerSetFlags, (DWORD));
FUNCTION(HRESULT, WerGetFlags, (HANDLE, DWORD *));
FUNCTION(HRESULT, RegisterApplicationRestart, (const WCHAR *, DWORD));
FUNCTION(HRESULT, UnregisterApplicationRestart, (void));
FUNCTION(BOOL, GetProcessMitigationPolicy, (HANDLE, int, void *, SIZE_T));
FUNCTION(BOOL, SetProcessMitigationPolicy, (int, void *, SIZE_T));

static void families(void)
{
    static const WCHAR *const names[] = {L"K32.None_8wekyb3d8bbwe", L"K32.None", L"a_b", NULL};
    WCHAR *found[5], text[100];
    UINT32 count, length;
    LONG r;
    int i;
    for (i = 0; i < 4; i++) {
        count = 5;
        length = 100;
        r = pGetPackagesByPackageFamily(names[i], &count, found, &length, text);
        printf("family %d: %ld, %u %u\n", i, r, count, length);
    }
    count = 0;
    r = pGetPackagesByPackageFamily(names[0], NULL, NULL, &count, NULL);
    printf("no count %ld\n", r);
    r = pGetPackagesByPackageFamily(names[0], &count, NULL, NULL, NULL);
    printf("no length %ld\n", r);
    count = 1;
    length = 0;
    r = pGetPackagesByPackageFamily(names[0], &count, NULL, &length, NULL);
    printf("no names %ld\n", r);
}

static void packages(void)
{
    WCHAR text[100];
    BYTE id[200];
    UINT32 n = 0;
    LONG r;
    r = pGetCurrentPackageFullName(&n, NULL);
    printf("full name %ld, %u\n", r, n);
    n = 100;
    r = pGetCurrentPackageFullName(&n, text);
    printf("full name %ld, %u\n", r, n);
    r = pGetCurrentPackageFullName(&n, NULL);
    printf("nowhere %ld\n", r);
    r = pGetCurrentPackageFamilyName(&n, text);
    printf("family %ld\n", r);
    r = pGetCurrentPackagePath(&n, text);
    printf("path %ld\n", r);
    n = sizeof id;
    r = pGetCurrentPackageId(&n, id);
    printf("id %ld\n", r);
    n = 100;
    r = pGetCurrentApplicationUserModelId(&n, text);
    printf("app %ld\n", r);
    r = pGetPackageFullName(GetCurrentProcess(), &n, text);
    printf("of a process %ld\n", r);
    r = pGetPackagePathByFullName(L"K32None_1.0.0.0_x64__abcdefghjkmnp", &n, text);
    printf("another's path %ld\n", r);
}

static void redirection(void)
{
    void *old = &old;
    BOOL ok;
    DWORD e;
    SetLastError(0);
    ok = Wow64DisableWow64FsRedirection(&old);
    e = GetLastError();
    printf("redirection off %d, error %lu, untouched %d\n", ok, e, old == &old);
    SetLastError(0);
    ok = Wow64RevertWow64FsRedirection(NULL);
    e = GetLastError();
    printf("redirection back %d, error %lu\n", ok, e);
}

static void reports(void)
{
    static char block[64];
    DWORD flags = 77;
    printf("block %lx", pWerRegisterMemoryBlock(block, sizeof block));
    printf(" %lx", pWerUnregisterMemoryBlock(block));
    printf(" %lx\n", pWerUnregisterMemoryBlock(block));
    printf("excluded %lx", pWerRegisterExcludedMemoryBlock(block, sizeof block));
    printf(" %lx", pWerUnregisterExcludedMemoryBlock(block));
    printf(" %lx\n", pWerUnregisterExcludedMemoryBlock(block));
    printf("flags %lx", pWerSetFlags(1));
    printf(" %lx", pWerGetFlags(GetCurrentProcess(), &flags));
    printf(" %lu\n", flags);
    printf("restart %lx", pRegisterApplicationRestart(L"/again", 0));
    printf(" %lx\n", pUnregisterApplicationRestart());
}

static void get(int policy, SIZE_T size)
{
    DWORD value[4], e;
    BOOL ok;
    memset(value, 0, sizeof value);
    SetLastError(0);
    ok = pGetProcessMitigationPolicy(GetCurrentProcess(), policy, value, size);
    e = GetLastError();
    printf("policy %d of %d bytes: %d, error %lu", policy, (int)size, ok, e);
    if (ok && policy == 0)
        printf(", data is not code %lu", value[0] & 1);
    printf("\n");
}

static void set(int policy, SIZE_T size)
{
    DWORD value = 0, e;
    BOOL ok;
    SetLastError(0);
    ok = pSetProcessMitigationPolicy(policy, &value, size);
    e = GetLastError();
    printf("policy %d left off: %d, error %lu\n", policy, ok, e);
}

static void policies(void)
{
    int i;
    get(0, 8);
    get(0, 4);
    for (i = 1; i < 17; i++)
        if (i != 5)
            get(i, 4);
    get(1, 5);
    for (i = 0; i < 17; i++)
        set(i, 4);
    set(2, 5);
}

int main(void)
{
    FIND(GetCurrentPackageFullName);
    FIND(GetPackagesByPackageFamily);
    FIND(GetCurrentPackageFamilyName);
    FIND(GetCurrentPackagePath);
    FIND(GetCurrentPackageId);
    FIND(GetCurrentApplicationUserModelId);
    FIND(GetPackageFullName);
    FIND(GetPackagePathByFullName);
    FIND(WerRegisterMemoryBlock);
    FIND(WerUnregisterMemoryBlock);
    FIND(WerRegisterExcludedMemoryBlock);
    FIND(WerUnregisterExcludedMemoryBlock);
    FIND(WerSetFlags);
    FIND(WerGetFlags);
    FIND(RegisterApplicationRestart);
    FIND(UnregisterApplicationRestart);
    FIND(GetProcessMitigationPolicy);
    FIND(SetProcessMitigationPolicy);
    packages();
    families();
    redirection();
    reports();
    policies();
    return 0;
}
