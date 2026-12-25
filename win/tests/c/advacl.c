// Access control lists and security descriptors: built, read, changed for
// trustees, as text (SDDL), and what they grant.
// libs: advapi32

#define _CRT_SECURE_NO_WARNINGS
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <sddl.h>
#include <aclapi.h>
#include <stdio.h>
#include <string.h>

static PSID sid(const char *text) {
    PSID s = NULL;
    ConvertStringSidToSidA(text, &s);
    return s; // small, and the program is short
}

#define ALL (OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | SACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION)

static void show(const char *what, PSECURITY_DESCRIPTOR sd) {
    char *text = NULL;
    BOOL ok = ConvertSecurityDescriptorToStringSecurityDescriptorA(sd, SDDL_REVISION_1, ALL, &text, NULL);
    if (ok)
        printf("%s: \"%s\"\n", what, text);
    else
        printf("%s: error %lu\n", what, GetLastError());
    LocalFree(text);
}

static void show_acl(const char *what, PACL acl) {
    SECURITY_DESCRIPTOR sd;
    InitializeSecurityDescriptor(&sd, SECURITY_DESCRIPTOR_REVISION);
    SetSecurityDescriptorDacl(&sd, TRUE, acl, FALSE);
    show(what, &sd);
}

static void lists(void) {
    union { ACL acl; DWORD room[32]; } u;
    PACL acl = &u.acl;
    ACL_SIZE_INFORMATION size;
    ACCESS_ALLOWED_ACE *ace = NULL;
    PSID world = sid("WD"), admins = sid("BA");
    BOOL ok;
    ok = InitializeAcl(acl, 7, ACL_REVISION);
    printf("seven bytes %d error %lu\n", ok, GetLastError());
    ok = InitializeAcl(acl, 64, 5);
    printf("revision 5 %d error %lu\n", ok, GetLastError());
    ok = InitializeAcl(acl, 62, ACL_REVISION);
    printf("made %d size %u valid %d\n", ok, acl->AclSize, IsValidAcl(acl));
    ok = AddAccessAllowedAce(acl, ACL_REVISION, GENERIC_READ, world);
    printf("allowed %d\n", ok);
    ok = AddAccessDeniedAceEx(acl, ACL_REVISION, CONTAINER_INHERIT_ACE, GENERIC_WRITE, admins);
    printf("denied %d\n", ok);
    ok = AddAccessAllowedAce(acl, ACL_REVISION, GENERIC_READ, world);
    printf("no room %d error %lu\n", ok, GetLastError());
    ok = AddAccessAllowedAceEx(acl, ACL_REVISION, 0x100, 1, world);
    printf("unknown flag %d error %lu\n", ok, GetLastError());
    ok = AddAccessAllowedAce(acl, 5, 1, world);
    printf("revision 5 %d error %lu\n", ok, GetLastError());
    GetAclInformation(acl, &size, sizeof size, AclSizeInformation);
    printf("entries %lu used %lu free %lu\n", size.AceCount, size.AclBytesInUse, size.AclBytesFree);
    show_acl("list", acl);
    ok = GetAce(acl, 1, (void **)&ace);
    printf("second %d type %d flags %d size %d mask %lx admins %d\n", ok, ace->Header.AceType, ace->Header.AceFlags, ace->Header.AceSize, ace->Mask, EqualSid(&ace->SidStart, admins));
    ok = GetAce(acl, 2, (void **)&ace);
    printf("third %d error %lu\n", ok, GetLastError());
    ok = DeleteAce(acl, 0);
    show_acl("without the first", acl);
    ok = AddAccessAllowedAce(acl, ACL_REVISION, 3, world);
    show_acl("one more", acl);
    ok = InitializeAcl(acl, 64, ACL_REVISION) && AddMandatoryAce(acl, ACL_REVISION, 0, SYSTEM_MANDATORY_LABEL_NO_WRITE_UP, sid("LW"));
    printf("label %d count %u\n", ok, acl->AceCount);
    ok = AddMandatoryAce(acl, ACL_REVISION, 0, SYSTEM_MANDATORY_LABEL_NO_WRITE_UP, world);
    printf("label for everyone %d error %lu\n", ok, GetLastError());
}

static void descriptors(void) {
    SECURITY_DESCRIPTOR sd, again;
    SECURITY_DESCRIPTOR_CONTROL control;
    union { BYTE b[256]; void *align; } relative, dacl, sacl, owner, group;
    DWORD revision, size, sizes[4] = {0, 0, 0, 0};
    PSID who = NULL;
    PACL acl = NULL;
    BOOL ok, there = 9, defaulted = 9;
    ok = InitializeSecurityDescriptor(&sd, 2);
    printf("revision 2 %d error %lu\n", ok, GetLastError());
    InitializeSecurityDescriptor(&sd, SECURITY_DESCRIPTOR_REVISION);
    ok = GetSecurityDescriptorDacl(&sd, &there, &acl, &defaulted);
    printf("empty %d dacl there %d\n", ok, there);
    SetSecurityDescriptorOwner(&sd, sid("BA"), FALSE);
    SetSecurityDescriptorGroup(&sd, sid("SY"), TRUE);
    SetSecurityDescriptorDacl(&sd, TRUE, NULL, FALSE);
    GetSecurityDescriptorControl(&sd, &control, &revision);
    printf("control %x revision %lu valid %d\n", control, revision, IsValidSecurityDescriptor(&sd));
    show("absolute", &sd);
    ok = SetSecurityDescriptorControl(&sd, SE_DACL_PROTECTED, SE_DACL_PROTECTED);
    printf("protected %d\n", ok);
    ok = SetSecurityDescriptorControl(&sd, SE_DACL_PRESENT, 0);
    printf("not present %d error %lu\n", ok, GetLastError());
    size = 0;
    ok = MakeSelfRelativeSD(&sd, NULL, &size);
    printf("size %d error %lu %lu\n", ok, GetLastError(), size);
    size = sizeof relative;
    ok = MakeSelfRelativeSD(&sd, relative.b, &size);
    GetSecurityDescriptorControl(relative.b, &control, &revision);
    printf("relative %d control %x length %lu\n", ok, control, GetSecurityDescriptorLength(relative.b));
    show("relative", relative.b);
    ok = SetSecurityDescriptorOwner(relative.b, NULL, FALSE);
    printf("change it %d error %lu\n", ok, GetLastError());
    ok = GetSecurityDescriptorOwner(relative.b, &who, &defaulted);
    printf("owner %d admins %d defaulted %d\n", ok, EqualSid(who, sid("BA")), defaulted);
    size = 0;
    ok = MakeAbsoluteSD(relative.b, NULL, &size, NULL, &sizes[0], NULL, &sizes[1], NULL, &sizes[2], NULL, &sizes[3]);
    printf("apart %d error %lu sizes %lu %lu %lu %lu %lu\n", ok, GetLastError(), size, sizes[0], sizes[1], sizes[2], sizes[3]);
    ok = MakeAbsoluteSD(relative.b, &again, &size, (PACL)dacl.b, &sizes[0], (PACL)sacl.b, &sizes[1], owner.b, &sizes[2], group.b, &sizes[3]);
    show("absolute again", &again);
    ok = IsValidSecurityDescriptor(NULL);
    printf("none valid %d error %lu\n", ok, GetLastError());
}

static void texts(void) {
    static const char *all[] = {"O:BAG:SYD:P(A;;FA;;;SY)(A;OICI;GRGX;;;BU)", "D:(A;;FRFW;;;WD)", "D:(A;;3;;;WD)", "S:(ML;;NW;;;LW)", "D:NO_ACCESS_CONTROL", "", "D:PAI(A;OICIIOID;FX;;;CO)",
        " D: (a;;ga;;;wd)", "D:(A;;KR;;;AU)", "S:(AU;SAFA;FA;;;WD)", "D:(OA;;GA;00000000-0000-0000-0000-000000000001;;WD)", "D:(A;;GA;;;WD", "X:", "D:(A;;ZZ;;;WD)", "D:(Q;;GA;;;WD)", "D:(A;;GA;;;ZZ)"};
    int i;
    BOOL ok;
    PSECURITY_DESCRIPTOR sd = NULL;
    for (i = 0; i < (int)(sizeof all / sizeof *all); i++) {
        ULONG size = 0;
        ok = ConvertStringSecurityDescriptorToSecurityDescriptorA(all[i], SDDL_REVISION_1, &sd, &size);
        if (ok) {
            show(all[i], sd);
            LocalFree(sd);
        } else {
            printf("%s: error %lu\n", all[i], GetLastError());
        }
    }
    ok = ConvertStringSecurityDescriptorToSecurityDescriptorA("D:", 2, &sd, NULL);
    printf("revision 2: %d error %lu\n", ok, GetLastError());
}

static PACL change(const char *what, PACL old, ACCESS_MODE mode, DWORD mask, DWORD inheritance, const char *who) {
    EXPLICIT_ACCESSW e;
    PACL acl = NULL;
    DWORD error;
    memset(&e, 0, sizeof e);
    e.grfAccessPermissions = mask;
    e.grfAccessMode = mode;
    e.grfInheritance = inheritance;
    BuildTrusteeWithSidW(&e.Trustee, sid(who));
    error = SetEntriesInAclW(1, &e, old, &acl);
    printf("%lu ", error);
    show_acl(what, acl);
    return acl;
}

static void trustees(void) {
    static WCHAR everyone[] = L"Everyone", nobody[] = L"no such account";
    EXPLICIT_ACCESSW e;
    TRUSTEEW trustee;
    ACCESS_MASK mask;
    DWORD error;
    PACL acl = change("set", NULL, SET_ACCESS, GENERIC_ALL, 0, "WD"), named = NULL;
    acl = change("deny", acl, DENY_ACCESS, 1, SUB_CONTAINERS_AND_OBJECTS_INHERIT, "BA");
    acl = change("grant", acl, GRANT_ACCESS, 2, 0, "WD");
    acl = change("grant another", acl, GRANT_ACCESS, 4, 0, "BA");
    acl = change("revoke", acl, REVOKE_ACCESS, 0, 0, "WD");
    BuildExplicitAccessWithNameW(&e, everyone, GENERIC_READ, SET_ACCESS, NO_INHERITANCE);
    error = SetEntriesInAclW(1, &e, NULL, &named);
    printf("by name %lu ", error);
    show_acl("", named);
    BuildExplicitAccessWithNameW(&e, nobody, GENERIC_READ, SET_ACCESS, NO_INHERITANCE);
    error = SetEntriesInAclW(1, &e, NULL, &named);
    printf("no such name %lu\n", error);
    named = acl;
    error = SetEntriesInAclW(0, NULL, NULL, &named);
    printf("nothing at all %lu %d\n", error, named == NULL);
    BuildTrusteeWithSidW(&trustee, sid("BA"));
    error = GetEffectiveRightsFromAclW(acl, &trustee, &mask);
    printf("effective %lu %lx\n", error, mask);
}

static void checks(void) {
    static const char *all[] = {"O:SYG:SYD:(A;;FR;;;WD)", "O:SYG:SYD:", "O:SYG:SYD:NO_ACCESS_CONTROL", "O:SYG:SYD:(D;;FR;;;WD)(A;;FA;;;WD)", "O:BUG:SYD:", "O:SYD:(A;;FA;;;WD)"};
    static const DWORD asked[] = {FILE_GENERIC_READ, 1, 2, MAXIMUM_ALLOWED, GENERIC_READ, READ_CONTROL, 0};
    GENERIC_MAPPING mapping = {FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_GENERIC_EXECUTE, FILE_ALL_ACCESS};
    DWORD mask = GENERIC_READ | GENERIC_EXECUTE | 0x40;
    HANDLE primary = NULL, token = NULL;
    int i, j;
    MapGenericMask(&mask, &mapping);
    printf("mapped %lx all %d any %d\n", mask, AreAllAccessesGranted(3, 5), AreAnyAccessesGranted(3, 5));
    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &primary);
    DuplicateToken(primary, SecurityImpersonation, &token);
    for (i = 0; i < (int)(sizeof all / sizeof *all); i++) {
        PSECURITY_DESCRIPTOR sd = NULL;
        ConvertStringSecurityDescriptorToSecurityDescriptorA(all[i], SDDL_REVISION_1, &sd, NULL);
        printf("%s:", all[i]);
        for (j = 0; j < (int)(sizeof asked / sizeof *asked); j++) {
            PRIVILEGE_SET set;
            DWORD size = sizeof set, granted = 0;
            BOOL status = 9, ok;
            SetLastError(0);
            ok = AccessCheck(sd, token, asked[j], &mapping, &set, &size, &granted, &status);
            printf(" %d/%lu %d %lx", ok, GetLastError(), status, granted);
        }
        printf("\n");
        LocalFree(sd);
    }
    CloseHandle(token);
    CloseHandle(primary);
}

/* An entry of each kind for Everyone alone, and before one that allows. The
   kinds for objects are for one kind of object or for all. */
static void kinds(void) {
    static const BYTE all[] = {0, 1, 4, 5, 6, 9, 10, 11, 12}, world[12] = {1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0};
    GENERIC_MAPPING mapping = {1, 2, 4, 7};
    HANDLE primary, token;
    int k, one, more;
    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &primary);
    DuplicateToken(primary, SecurityImpersonation, &token);
    for (k = 0; k < (int)sizeof all; k++)
        for (one = 0; one < 2; one++)
            for (more = 0; more < 2; more++) {
                DWORD list[40] = {4}, granted = 0, most = 0, error;
                BYTE *acl = (BYTE *)list, *ace = acl + 8;
                BOOL objects = all[k] == 5 || all[k] == 6 || all[k] == 11 || all[k] == 12, status = 9, ok;
                int body = !objects ? 8 : one ? 28 : 12, end = 8 + body + 12;
                PRIVILEGE_SET set;
                DWORD size = sizeof set;
                SECURITY_DESCRIPTOR sd;
                ACCESS_MASK rights = 0;
                TRUSTEEA who;
                if (one && !objects)
                    continue;
                ace[0] = all[k];
                ace[2] = (BYTE)(body + 12);
                ace[4] = 1;
                if (objects)
                    ace[8] = (BYTE)one;
                if (one)
                    memset(ace + 12, 7, 16);
                memcpy(ace + body, world, 12);
                if (more) {
                    acl[end + 2] = 20;
                    acl[end + 4] = 3;
                    memcpy(acl + end + 8, world, 12);
                    end += 20;
                }
                acl[2] = (BYTE)end;
                acl[4] = (BYTE)(1 + more);
                InitializeSecurityDescriptor(&sd, SECURITY_DESCRIPTOR_REVISION);
                SetSecurityDescriptorOwner(&sd, (PSID)world, FALSE);
                SetSecurityDescriptorGroup(&sd, (PSID)world, FALSE);
                SetSecurityDescriptorDacl(&sd, TRUE, (ACL *)acl, FALSE);
                printf("kind %d, for %s%s: valid %d", all[k], one ? "one" : "all", more ? ", then all may" : "", IsValidAcl((ACL *)acl));
                SetLastError(0);
                ok = AccessCheck(&sd, token, 1, &mapping, &set, &size, &granted, &status);
                error = GetLastError();
                size = sizeof set;
                AccessCheck(&sd, token, MAXIMUM_ALLOWED, &mapping, &set, &size, &most, &status);
                printf(", check %d/%lu %lx, most %lx", ok, error, granted, most);
                BuildTrusteeWithSidA(&who, (PSID)world);
                error = GetEffectiveRightsFromAclA((ACL *)acl, &who, &rights);
                /* (Alone, one for one kind of object is some other error on Windows.) */
                if (!one || more)
                    printf(", effective %lu %lx", error, rights);
                printf("\n");
            }
    CloseHandle(token);
    CloseHandle(primary);
}

/* As many entries as a list can hold, and one more. */
static void longest(void) {
    static EXPLICIT_ACCESSA entries[1821];
    static struct {
        BYTE start[8];
        DWORD parts[5];
    } sids[1821];
    int i, count;
    for (i = 0; i < 1821; i++) {
        memcpy(sids[i].start, "\1\5\0\0\0\0\0\5", 8);
        sids[i].parts[0] = 21;
        sids[i].parts[4] = 1000 + i;
        entries[i].grfAccessPermissions = 1;
        entries[i].grfAccessMode = GRANT_ACCESS;
        BuildTrusteeWithSidA(&entries[i].Trustee, &sids[i]);
    }
    for (count = 1820; count <= 1821; count++) {
        ACL *acl = NULL;
        DWORD error = SetEntriesInAclA(count, entries, NULL, &acl);
        printf("%d entries: %lu, %d bytes\n", count, error, acl ? acl->AclSize : 0);
        LocalFree(acl);
    }
}

int main(void) {
    lists();
    descriptors();
    texts();
    trustees();
    checks();
    kinds();
    longest();
    return 0;
}
