// Tokens and privileges, impersonation, and the security of files, keys and
// handles: what is the same for every user on every computer.
// libs: advapi32

#define _CRT_SECURE_NO_WARNINGS
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <sddl.h>
#include <aclapi.h>
#include <stdio.h>
#include <string.h>

static union { BYTE b[4096]; void *align; } room;

static void opening(void) {
    HANDLE token = NULL, event = CreateEventA(NULL, FALSE, FALSE, NULL);
    DWORD size = 0;
    BOOL ok = OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token);
    printf("process %d\n", ok);
    ok = CloseHandle(token);
    printf("closed %d\n", ok);
    ok = OpenProcessToken(NULL, TOKEN_QUERY, &token);
    printf("no process %d error %lu\n", ok, GetLastError());
    ok = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &token);
    printf("thread %d error %lu\n", ok, GetLastError());
    ok = GetTokenInformation(event, TokenUser, room.b, sizeof room, &size);
    printf("an event %d error %lu\n", ok, GetLastError());
    ok = GetTokenInformation(NULL, TokenUser, room.b, sizeof room, &size);
    printf("none %d error %lu\n", ok, GetLastError());
    CloseHandle(event);
}

static int is_member(PTOKEN_GROUPS groups, const char *text) {
    PSID sid = NULL;
    DWORD i, found = 0;
    ConvertStringSidToSidA(text, &sid);
    for (i = 0; i < groups->GroupCount; i++)
        found |= EqualSid(sid, groups->Groups[i].Sid) && (groups->Groups[i].Attributes & SE_GROUP_ENABLED);
    LocalFree(sid);
    return found != 0;
}

static void information(void) {
    HANDLE token = NULL;
    DWORD size = 0, value = 9;
    BOOL ok;
    char user[256];
    BYTE sid[SECURITY_MAX_SID_SIZE];
    char domain[256];
    DWORD names = sizeof user, sids = sizeof sid, domains = sizeof domain;
    SID_NAME_USE use;
    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token);
    ok = GetTokenInformation(token, TokenUser, NULL, 0, &size);
    printf("user, no room %d error %lu asks for some %d\n", ok, GetLastError(), size > 16);
    ok = GetTokenInformation(token, TokenUser, room.b, size, &size);
    GetUserNameA(user, &names);
    LookupAccountNameA(NULL, user, sid, &sids, domain, &domains, &use);
    printf("user %d is the user %d attributes %lu\n", ok, EqualSid(sid, ((PTOKEN_USER)room.b)->User.Sid), ((PTOKEN_USER)room.b)->User.Attributes);
    ok = GetTokenInformation(token, TokenGroups, room.b, sizeof room, &size);
    printf("groups %d everyone %d authenticated %d users %d system %d\n", ok, is_member((PTOKEN_GROUPS)room.b, "WD"), is_member((PTOKEN_GROUPS)room.b, "AU"), is_member((PTOKEN_GROUPS)room.b, "BU"),
        is_member((PTOKEN_GROUPS)room.b, "SY"));
    ok = GetTokenInformation(token, TokenType, &value, sizeof value, &size);
    printf("type %d %lu size %lu\n", ok, value, size);
    ok = GetTokenInformation(token, TokenImpersonationLevel, &value, sizeof value, &size);
    printf("level %d error %lu\n", ok, GetLastError());
    ok = GetTokenInformation(token, TokenElevation, &value, 2, &size);
    printf("elevation, two bytes %d error %lu size %lu\n", ok, GetLastError(), size);
    ok = GetTokenInformation(token, TokenElevation, &value, sizeof value, &size);
    printf("elevation %d\n", ok);
    ok = GetTokenInformation(token, TokenIsAppContainer, &value, sizeof value, &size);
    printf("container %d %lu\n", ok, value);
    ok = GetTokenInformation(token, TokenUIAccess, &value, sizeof value, &size);
    printf("ui access %d %lu\n", ok, value);
    ok = GetTokenInformation(token, TokenIntegrityLevel, room.b, sizeof room, &size);
    printf("integrity %d attributes %lx parts %d\n", ok, ((PTOKEN_MANDATORY_LABEL)room.b)->Label.Attributes, *GetSidSubAuthorityCount(((PTOKEN_MANDATORY_LABEL)room.b)->Label.Sid));
    ok = GetTokenInformation(token, (TOKEN_INFORMATION_CLASS)99, room.b, sizeof room, &size);
    printf("class 99 %d error %lu\n", ok, GetLastError());
    ok = GetTokenInformation(GetCurrentProcessToken(), TokenType, &value, sizeof value, &size);
    printf("pseudo handle %d %lu\n", ok, value);
    printf("restricted %d\n", IsTokenRestricted(token));
    CloseHandle(token);
}

static void privileges(void) {
    static const char *names[] = {"SeShutdownPrivilege", "sedebugprivilege", "SeChangeNotifyPrivilege", "SeCreateSymbolicLinkPrivilege", "SeNothingPrivilege", ""};
    HANDLE token = NULL;
    TOKEN_PRIVILEGES change, old;
    PRIVILEGE_SET set;
    LUID luid;
    char name[64];
    DWORD size;
    BOOL ok, on = 9;
    int i;
    for (i = 0; i < (int)(sizeof names / sizeof *names); i++) {
        ok = LookupPrivilegeValueA(NULL, names[i], &luid);
        if (ok)
            printf("%s %lu %ld\n", names[i], luid.LowPart, luid.HighPart);
        else
            printf("%s error %lu\n", names[i], GetLastError());
    }
    luid.LowPart = 20;
    luid.HighPart = 0;
    size = sizeof name;
    ok = LookupPrivilegeNameA(NULL, &luid, name, &size);
    printf("20: %d %s %lu\n", ok, name, size);
    size = 3;
    ok = LookupPrivilegeNameA(NULL, &luid, name, &size);
    printf("small %d error %lu %lu\n", ok, GetLastError(), size);

    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_ADJUST_PRIVILEGES, &token);
    change.PrivilegeCount = 1;
    change.Privileges[0].Luid.LowPart = 19; // shutdown, which every user has
    change.Privileges[0].Luid.HighPart = 0;
    change.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
    size = 0;
    ok = AdjustTokenPrivileges(token, FALSE, &change, sizeof old, &old, &size);
    printf("on %d error %lu before %lu %lx\n", ok, GetLastError(), old.PrivilegeCount, old.Privileges[0].Attributes);
    ok = AdjustTokenPrivileges(token, FALSE, &change, sizeof old, &old, &size);
    printf("again %d error %lu changed %lu\n", ok, GetLastError(), old.PrivilegeCount);
    memset(&set, 0, sizeof set);
    set.PrivilegeCount = 1;
    set.Control = PRIVILEGE_SET_ALL_NECESSARY;
    set.Privilege[0].Luid = change.Privileges[0].Luid;
    ok = PrivilegeCheck(token, &set, &on);
    printf("check %d %d\n", ok, on);
    change.Privileges[0].Attributes = 0;
    ok = AdjustTokenPrivileges(token, FALSE, &change, 0, NULL, NULL);
    printf("off %d error %lu\n", ok, GetLastError());
    ok = PrivilegeCheck(token, &set, &on);
    printf("check %d %d\n", ok, on);
    ok = AdjustTokenPrivileges(token, FALSE, &change, 4, &old, &size);
    printf("small %d error %lu %lu\n", ok, GetLastError(), size);
    change.Privileges[0].Luid.LowPart = 2; // making tokens, which nobody has
    change.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
    ok = AdjustTokenPrivileges(token, FALSE, &change, 0, NULL, NULL);
    printf("not held %d error %lu\n", ok, GetLastError());
    ok = AdjustTokenPrivileges(token, FALSE, NULL, 0, NULL, NULL);
    printf("nothing %d error %lu\n", ok, GetLastError());
    CloseHandle(token);
}

static void impersonation(void) {
    HANDLE primary = NULL, token = NULL, second = NULL;
    DWORD value = 9, size;
    PSID world = NULL;
    BOOL ok, member = 9;
    ConvertStringSidToSidA("WD", &world);
    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE, &primary);
    ok = DuplicateToken(primary, SecurityImpersonation, &token);
    GetTokenInformation(token, TokenType, &value, sizeof value, &size);
    printf("copy %d type %lu\n", ok, value);
    GetTokenInformation(token, TokenImpersonationLevel, &value, sizeof value, &size);
    printf("level %lu\n", value);
    ok = DuplicateToken(primary, (SECURITY_IMPERSONATION_LEVEL)9, &second);
    printf("level 9 %d error %lu\n", ok, GetLastError());
    ok = DuplicateTokenEx(primary, 0, NULL, SecurityAnonymous, (TOKEN_TYPE)9, &second);
    printf("type 9 %d error %lu\n", ok, GetLastError());
    ok = CheckTokenMembership(NULL, world, &member);
    printf("member %d %d\n", ok, member);
    ok = CheckTokenMembership(token, world, &member);
    printf("member of the copy %d %d\n", ok, member);
    ok = CheckTokenMembership(primary, world, &member);
    printf("member of the primary %d error %lu\n", ok, GetLastError());
    ok = SetThreadToken(NULL, primary);
    printf("primary for a thread %d error %lu\n", ok, GetLastError());
    ok = SetThreadToken(NULL, token);
    printf("copy for a thread %d\n", ok);
    ok = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &second);
    printf("open it %d\n", ok);
    CloseHandle(second);
    ok = RevertToSelf();
    printf("revert %d\n", ok);
    ok = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &second);
    printf("open it %d error %lu\n", ok, GetLastError());
    ok = ImpersonateSelf(SecurityImpersonation);
    printf("self %d\n", ok);
    ok = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, TRUE, &second);
    printf("open it %d\n", ok);
    CloseHandle(second);
    RevertToSelf();
    CloseHandle(token);
    CloseHandle(primary);
    LocalFree(world);
}

static void objects(void) {
    static char name[] = "advtoken.tmp", none[] = "advtoken.none";
    HANDLE file = CreateFileA(name, GENERIC_ALL, 7, NULL, CREATE_ALWAYS, FILE_FLAG_DELETE_ON_CLOSE, NULL);
    SECURITY_DESCRIPTOR open;
    PSECURITY_DESCRIPTOR sd = NULL;
    PSID owner = NULL, group = NULL;
    PACL dacl = NULL;
    DWORD size = 0, error;
    BOOL ok = GetFileSecurityA(name, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, NULL, 0, &size);
    printf("file, no room %d error %lu asks for some %d\n", ok, GetLastError(), size > 20);
    ok = GetFileSecurityA(name, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, room.b, sizeof room, &size);
    printf("file %d valid %d\n", ok, IsValidSecurityDescriptor(room.b));
    ok = GetFileSecurityA(none, OWNER_SECURITY_INFORMATION, room.b, sizeof room, &size);
    printf("no file %d error %lu\n", ok, GetLastError());
    error = GetNamedSecurityInfoA(name, SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION, &owner, &group, &dacl, NULL, &sd);
    printf("named %lu owner %d group %d dacl %d\n", error, IsValidSid(owner), IsValidSid(group), IsValidAcl(dacl));
    LocalFree(sd);
    error = GetNamedSecurityInfoA(none, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, NULL, NULL, &dacl, NULL, &sd);
    printf("no such name %lu\n", error);
    error = GetNamedSecurityInfoA((char *)"CURRENT_USER\\Software", SE_REGISTRY_KEY, DACL_SECURITY_INFORMATION, NULL, NULL, &dacl, NULL, &sd);
    printf("key %lu valid %d\n", error, IsValidAcl(dacl));
    LocalFree(sd);
    error = GetNamedSecurityInfoA((char *)"CURRENT_USER\\no such key", SE_REGISTRY_KEY, DACL_SECURITY_INFORMATION, NULL, NULL, &dacl, NULL, &sd);
    printf("no such key %lu\n", error);
    error = GetNamedSecurityInfoA((char *)"HKCU\\Software", SE_REGISTRY_KEY, DACL_SECURITY_INFORMATION, NULL, NULL, &dacl, NULL, &sd);
    printf("no such root %lu\n", error);
    error = GetSecurityInfo(file, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, NULL, NULL, &dacl, NULL, &sd);
    printf("handle %lu valid %d\n", error, IsValidAcl(dacl));
    LocalFree(sd);
    error = GetSecurityInfo(NULL, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, NULL, NULL, &dacl, NULL, &sd);
    printf("no handle %lu\n", error);
    ok = GetKernelObjectSecurity(GetCurrentProcess(), DACL_SECURITY_INFORMATION, room.b, sizeof room, &size);
    printf("process %d valid %d\n", ok, IsValidSecurityDescriptor(room.b));

    // For everyone: the one thing that is the same with and without rights.
    InitializeSecurityDescriptor(&open, SECURITY_DESCRIPTOR_REVISION);
    SetSecurityDescriptorDacl(&open, TRUE, NULL, FALSE);
    ok = SetFileSecurityA(name, DACL_SECURITY_INFORMATION, &open);
    printf("open to all %d\n", ok);
    ok = SetFileSecurityA(none, DACL_SECURITY_INFORMATION, &open);
    printf("no file %d error %lu\n", ok, GetLastError());
    ok = SetFileSecurityA(name, OWNER_SECURITY_INFORMATION, &open);
    printf("no owner %d error %lu\n", ok, GetLastError());
    error = SetNamedSecurityInfoA(name, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, NULL, NULL, NULL, NULL);
    printf("named %lu\n", error);
    CloseHandle(file);
}

int main(void) {
    opening();
    information();
    privileges();
    impersonation();
    objects();
    return 0;
}
