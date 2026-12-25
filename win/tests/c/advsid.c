// SIDs: made, compared, as text, the well-known ones, and the accounts they
// name. What a computer's own accounts are called is only compared with
// what other functions say.
// libs: advapi32

#define _CRT_SECURE_NO_WARNINGS
#include <windows.h>
#include <sddl.h>
#include <stdio.h>
#include <string.h>

static SID_IDENTIFIER_AUTHORITY nt = SECURITY_NT_AUTHORITY;

static const char *text(PSID sid) {
    static char buffer[256];
    char *s = NULL;
    if (!ConvertSidToStringSidA(sid, &s))
        return "(none)";
    strcpy(buffer, s);
    LocalFree(s);
    return buffer;
}

static void making(void) {
    PSID admins = NULL, copy = NULL;
    BYTE room[SECURITY_MAX_SID_SIZE], tight[8];
    BOOL ok = AllocateAndInitializeSid(&nt, 2, SECURITY_BUILTIN_DOMAIN_RID, DOMAIN_ALIAS_RID_ADMINS, 0, 0, 0, 0, 0, 0, &admins);
    printf("allocate %d %s length %lu\n", ok, text(admins), GetLengthSid(admins));
    printf("parts %d %lu %lu %d\n", *GetSidSubAuthorityCount(admins), *GetSidSubAuthority(admins, 0), *GetSidSubAuthority(admins, 1), GetSidIdentifierAuthority(admins)->Value[5]);
    SetLastError(0);
    ok = AllocateAndInitializeSid(&nt, 9, 0, 0, 0, 0, 0, 0, 0, 0, &copy);
    printf("nine parts %d error %lu\n", ok, GetLastError());
    ok = CopySid(sizeof room, room, admins);
    printf("copy %d equal %d\n", ok, EqualSid(room, admins));
    ok = CopySid(sizeof tight, tight, admins);
    printf("copy to a small one %d error %lu\n", ok, GetLastError());
    *GetSidSubAuthority(room, 1) = 545;
    printf("changed %s equal %d prefix %d\n", text(room), EqualSid(room, admins), EqualPrefixSid(room, admins));
    memset(room, 0, sizeof room);
    ok = InitializeSid(room, &nt, 3);
    printf("initialize %d %s required %lu\n", ok, text(room), GetSidLengthRequired(3));
    ok = InitializeSid(room, &nt, 16);
    printf("sixteen parts %d error %lu\n", ok, GetLastError());
    room[0] = 2;
    SetLastError(0);
    ok = IsValidSid(room);
    printf("revision 2 valid %d error %lu\n", ok, GetLastError());
    printf("free %d\n", FreeSid(admins) == NULL);
}

static void texts(void) {
    static const char *all[] = {"S-1-5-32-544", "s-1-1-0", "BA", "ba", "WD", "SY", "HI", "AC", "S-1-5-0x20", "S-1-5-99999999999", "S-1-0x5-7", "S-1-4294967296-1",
        "S-1-5", "S-1-5-32-", "", " S-1-1-0", "hello"};
    int i;
    for (i = 0; i < (int)(sizeof all / sizeof *all); i++) {
        PSID sid = NULL;
        BOOL ok = ConvertStringSidToSidA(all[i], &sid);
        DWORD error = GetLastError();
        printf("\"%s\": ", all[i]);
        if (ok)
            printf("%s\n", text(sid));
        else
            printf("error %lu\n", error);
        LocalFree(sid);
    }
}

static void well_known(void) {
    int kind;
    for (kind = 0; kind < 120; kind++) {
        BYTE sid[SECURITY_MAX_SID_SIZE];
        DWORD size = sizeof sid;
        BOOL ok = CreateWellKnownSid((WELL_KNOWN_SID_TYPE)kind, NULL, sid, &size);
        // Without a domain the accounts of one are an error.
        if (ok)
            printf("%d %s %lu %d\n", kind, text(sid), size, IsWellKnownSid(sid, (WELL_KNOWN_SID_TYPE)kind));
        else
            printf("%d error %lu\n", kind, GetLastError());
    }
}

static void names(void) {
    static const char *all[] = {"WD", "BA", "BU", "BG", "SY", "LS", "AU", "IU", "NU", "CO", "HI", "S-1-5-32", "S-1-0-0", "S-1-5-21-1-2-3-4", "S-1-5-32-9999"};
    static const char *back[] = {"Everyone", "administrators", "BUILTIN\\Users", "NT AUTHORITY\\SYSTEM", "SYSTEM", "Mandatory Label\\High Mandatory Level", "BUILTIN", "no such account", "BUILTIN\\nobody"};
    char name[256], domain[256], user[256];
    DWORD names, domains, size;
    BYTE sid[SECURITY_MAX_SID_SIZE];
    SID_NAME_USE use;
    BOOL ok;
    int i;
    for (i = 0; i < (int)(sizeof all / sizeof *all); i++) {
        PSID one = NULL;
        ConvertStringSidToSidA(all[i], &one);
        names = domains = 256;
        ok = LookupAccountSidA(NULL, one, name, &names, domain, &domains, &use);
        if (ok)
            printf("%s: [%s] [%s] %d %lu %lu\n", all[i], domain, name, use, names, domains);
        else
            printf("%s: error %lu\n", all[i], GetLastError());
        names = domains = 1;
        ok = LookupAccountSidA(NULL, one, name, &names, domain, &domains, &use);
        printf("  room for nothing: %d error %lu needs %lu %lu\n", ok, GetLastError(), names, domains);
        LocalFree(one);
    }
    for (i = 0; i < (int)(sizeof back / sizeof *back); i++) {
        size = sizeof sid;
        domains = 256;
        ok = LookupAccountNameA(NULL, back[i], sid, &size, domain, &domains, &use);
        if (ok)
            printf("%s: %s [%s] %d\n", back[i], text(sid), domain, use);
        else
            printf("%s: error %lu\n", back[i], GetLastError());
    }
    size = 4;
    domains = 256;
    ok = LookupAccountNameA(NULL, "SYSTEM", sid, &size, domain, &domains, &use);
    printf("small sid: %d error %lu needs %lu %lu\n", ok, GetLastError(), size, domains);

    // The user, there and back.
    size = sizeof user;
    GetUserNameA(user, &size);
    size = sizeof sid;
    domains = 256;
    ok = LookupAccountNameA(NULL, user, sid, &size, domain, &domains, &use);
    names = domains = 256;
    printf("user %d %d", ok, use);
    ok = LookupAccountSidA(NULL, sid, name, &names, domain, &domains, &use);
    printf(" back %d %d same name %d\n", ok, use, _stricmp(user, name) == 0);
}

int main(void) {
    making();
    texts();
    well_known();
    names();
    return 0;
}
