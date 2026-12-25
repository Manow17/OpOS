/* netapi32: buffers, the workstation, the workgroup, names that are not
   there. The computer's name and its group are compared, not printed. */
// libs: netapi32
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <lm.h>
#include <dsrole.h>

static void buffers(void)
{
    BYTE *p = NULL;
    DWORD n = 0;
    NET_API_STATUS a = NetApiBufferAllocate(16, (void **)&p), b = NetApiBufferSize(p, &n);
    printf("16 bytes: %lu %lu, size %lu\n", a, b, n);
    a = NetApiBufferReallocate(p, 100, (void **)&p);
    b = NetApiBufferSize(p, &n);
    printf("100 bytes: %lu %lu, size %lu\n", a, b, n);
    printf("freed: %lu\n", NetApiBufferFree(p));
    a = NetApiBufferAllocate(0, (void **)&p);
    printf("nothing: %lu, a block %d\n", a, p != NULL);
    NetApiBufferFree(p);
    printf("null: free %lu, size %lu, to %lu\n", NetApiBufferFree(NULL), NetApiBufferSize(NULL, &n), NetApiBufferAllocate(1, NULL));
}

static void station(void)
{
    WCHAR name[300];
    DWORD size = 300;
    WKSTA_INFO_100 *w = NULL;
    WKSTA_INFO_102 *more = NULL;
    BYTE *p = NULL;
    NET_API_STATUS s = NetWkstaGetInfo(NULL, 100, (BYTE **)&w);
    GetComputerNameW(name, &size);
    printf("station: %lu, platform %lu, %lu.%lu, this computer %d, a group %d\n", s, w->wki100_platform_id, w->wki100_ver_major, w->wki100_ver_minor,
           !wcscmp(w->wki100_computername, name), w->wki100_langroup[0] != 0);
    NetApiBufferFree(w);
    s = NetWkstaGetInfo(name, 100, (BYTE **)&w);
    printf("by its name: %lu\n", s);
    NetApiBufferFree(w);
    s = NetWkstaGetInfo(NULL, 102, (BYTE **)&more);
    printf("more: %lu, root \"%ls\", users %d\n", s, more->wki102_lanroot, more->wki102_logged_on_users > 0);
    NetApiBufferFree(more);
    s = NetWkstaGetInfo(NULL, 77, &p);
    printf("no such level: %lu\n", s);
    printf("to null: %lu\n", NetWkstaGetInfo(NULL, 100, NULL));
}

static void domain(void)
{
    LPWSTR name = NULL;
    NETSETUP_JOIN_STATUS status = NetSetupUnknownStatus;
    DSROLE_PRIMARY_DOMAIN_INFO_BASIC *role = NULL;
    DWORD *p = NULL, e;
    HRESULT(WINAPI * cloud)(LPCWSTR, void **) = (HRESULT(WINAPI *)(LPCWSTR, void **))(void *)GetProcAddress(GetModuleHandleA("netapi32.dll"), "NetGetAadJoinInformation");
    void(WINAPI * forget)(void *) = (void(WINAPI *)(void *))(void *)GetProcAddress(GetModuleHandleA("netapi32.dll"), "NetFreeAadJoinInformation");
    NET_API_STATUS s = NetGetJoinInformation(NULL, &name, &status);
    e = DsRoleGetPrimaryDomainInformation(NULL, DsRolePrimaryDomainInfoBasic, (BYTE **)&role);
    printf("joined: %lu, known %d; role: %lu, the same group %d\n", s, status != NetSetupUnknownStatus, e, role->DomainNameFlat && !wcscmp(role->DomainNameFlat, name));
    NetApiBufferFree(name);
    DsRoleFreeMemory(role);
    e = DsRoleGetPrimaryDomainInformation(NULL, DsRoleUpgradeStatus, (BYTE **)&p);
    printf("upgrade: %lu, %lu %lu\n", e, p[0], p[1]);
    DsRoleFreeMemory(p);
    e = DsRoleGetPrimaryDomainInformation(NULL, DsRoleOperationState, (BYTE **)&p);
    printf("operation: %lu, %lu\n", e, p[0]);
    DsRoleFreeMemory(p);
    printf("no such level: %lu\n", DsRoleGetPrimaryDomainInformation(NULL, (DSROLE_PRIMARY_DOMAIN_INFO_LEVEL)99, (BYTE **)&p));
    printf("to null: %lu %lu %08lx\n", NetGetJoinInformation(NULL, NULL, NULL), DsRoleGetPrimaryDomainInformation(NULL, DsRolePrimaryDomainInfoBasic, NULL),
           (unsigned long)cloud(NULL, NULL));
    forget(NULL);
    DsRoleFreeMemory(NULL);
}

static void absent(void)
{
    BYTE *p = NULL;
    DWORD n, all;
    printf("user: %lu, null %lu\n", NetUserGetInfo(NULL, L"nosuchuserhere", 1, &p), NetUserGetInfo(NULL, NULL, 1, &p));
    printf("his groups: %lu\n", NetUserGetLocalGroups(NULL, L"nosuchuserhere", 0, 0, &p, MAX_PREFERRED_LENGTH, &n, &all));
    printf("group: %lu %lu\n", NetLocalGroupGetInfo(NULL, L"nosuchgrouphere", 1, &p), NetGroupGetInfo(NULL, L"nosuchgrouphere", 1, &p));
    printf("members: %lu\n", NetLocalGroupGetMembers(NULL, L"nosuchgrouphere", 1, &p, MAX_PREFERRED_LENGTH, &n, &all, NULL));
    printf("share: %lu, level %lu, null %lu\n", NetShareGetInfo(NULL, (LPWSTR)L"nosuchshare", 1, &p), NetShareGetInfo(NULL, (LPWSTR)L"nosuchshare", 99, &p),
           NetShareGetInfo(NULL, NULL, 1, &p));
    printf("shares, level: %lu\n", NetShareEnum(NULL, 99, &p, MAX_PREFERRED_LENGTH, &n, &all, NULL));
}

int main(void)
{
    buffers();
    station();
    domain();
    absent();
    return 0;
}
