/* userenv: the profiles' folders, a user's environment, group policy, the
   SIDs of app containers. */
// libs: userenv advapi32
#include <windows.h>
#include <sddl.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

/* MinGW's userenv.h has not all of them. */
BOOL WINAPI GetUserProfileDirectoryW(HANDLE, LPWSTR, LPDWORD);
BOOL WINAPI GetUserProfileDirectoryA(HANDLE, LPSTR, LPDWORD);
BOOL WINAPI GetProfilesDirectoryW(LPWSTR, LPDWORD);
BOOL WINAPI GetDefaultUserProfileDirectoryW(LPWSTR, LPDWORD);
BOOL WINAPI GetAllUsersProfileDirectoryW(LPWSTR, LPDWORD);
BOOL WINAPI GetProfileType(DWORD *);
BOOL WINAPI CreateEnvironmentBlock(LPVOID *, HANDLE, BOOL);
BOOL WINAPI DestroyEnvironmentBlock(LPVOID);
BOOL WINAPI ExpandEnvironmentStringsForUserW(HANDLE, LPCWSTR, LPWSTR, DWORD);
BOOL WINAPI RegisterGPNotification(HANDLE, BOOL);
BOOL WINAPI UnregisterGPNotification(HANDLE);
HANDLE WINAPI EnterCriticalPolicySection(BOOL);
BOOL WINAPI LeaveCriticalPolicySection(HANDLE);

/* Prints whether a call worked, and its last error if not. */
#define SAY(what, call)                                       \
    do {                                                      \
        BOOL done;                                            \
        SetLastError(77);                                     \
        done = (call) != 0;                                   \
        printf("%s: %d %lu", what, done, done ? 0 : GetLastError()); \
    } while (0)

static void folders(HANDLE token)
{
    wchar_t path[MAX_PATH] = L"kept", again[MAX_PATH];
    char narrow[MAX_PATH];
    DWORD n = MAX_PATH, m, flags = 9;
    SAY("the user's", GetUserProfileDirectoryW(token, path, &n));
    printf(", size right %d, in Users %d\n", n == wcslen(path) + 1, _wcsnicmp(path + 1, L":\\Users\\", 8) == 0);
    m = n - 1;
    lstrcpyW(again, L"kept");
    SAY("one too small", GetUserProfileDirectoryW(token, again, &m));
    printf(" %d", m == n);
    SAY(", enough", GetUserProfileDirectoryW(token, again, &m));
    printf(" %d", lstrcmpW(path, again));
    m = 0;
    SAY(", none", GetUserProfileDirectoryW(token, NULL, &m));
    printf(" %d", m == n);
    m = 100;
    SAY(", null", GetUserProfileDirectoryW(token, NULL, &m));
    SAY(", no size", GetUserProfileDirectoryW(token, path, NULL));
    printf("\n");
    m = MAX_PATH;
    SAY("no token", GetUserProfileDirectoryW(NULL, again, &m));
    SAY(", a bad one", GetUserProfileDirectoryW((HANDLE)(ULONG_PTR)0x1234, again, &m));
    m = MAX_PATH;
    SAY(", ANSI", GetUserProfileDirectoryA(token, narrow, &m));
    printf(" %d\n", m == strlen(narrow) + 1);
    m = MAX_PATH;
    SAY("all profiles", GetProfilesDirectoryW(again, &m));
    printf(" [%ls] %lu", again + 1, m);
    m = 2;
    SAY(", small", GetProfilesDirectoryW(again, &m));
    printf(" %lu", m);
    SAY(", nothing", GetProfilesDirectoryW(NULL, NULL));
    printf("\n");
    m = MAX_PATH;
    SAY("the default", GetDefaultUserProfileDirectoryW(again, &m));
    printf(" [%ls] %lu", again + 1, m);
    m = MAX_PATH;
    SAY(", everybody's", GetAllUsersProfileDirectoryW(again, &m));
    printf(" [%ls] %lu\n", again + 1, m);
    SAY("type", GetProfileType(&flags));
    printf(" %lu", flags);
    SAY(", nothing", GetProfileType(NULL));
    printf("\n");
}

/* Whether a block has a variable. */
static const wchar_t *value(const wchar_t *block, const wchar_t *name)
{
    size_t n = wcslen(name);
    for (; block && *block; block += wcslen(block) + 1)
        if (_wcsnicmp(block, name, n) == 0 && block[n] == L'=')
            return block + n + 1;
    return NULL;
}

static void one(const char *what, HANDLE token, BOOL inherit)
{
    static const wchar_t *const NAMES[] = {L"SystemRoot", L"PATH", L"PATHEXT", L"ProgramData", L"PUBLIC", L"TEMP", L"USERPROFILE", L"APPDATA", L"LOCALAPPDATA", L"SHPROFILE"};
    void *block = (void *)(ULONG_PTR)5;
    const wchar_t *last = NULL, *p;
    int i, sorted = 1;
    SAY(what, CreateEnvironmentBlock(&block, token, inherit));
    printf(" %d,", block != NULL);
    if (block) {
        for (i = token ? 0 : 7; i < 10; i++)
            printf(" %d", value((const wchar_t *)block, NAMES[i]) != NULL);
        for (p = (const wchar_t *)block; *p; p += wcslen(p) + 1) {
            if (last && _wcsnicmp(last, p, 1) > 0)
                sorted = 0;
            last = p;
        }
        if (!inherit)
            printf(", sorted %d", sorted);
        SAY(", freed", DestroyEnvironmentBlock(block));
    }
    printf("\n");
}

static void environment(HANDLE token)
{
    wchar_t text[300], path[MAX_PATH];
    DWORD n = MAX_PATH;
    SetEnvironmentVariableW(L"SHPROFILE", L"1");
    one("the user's", token, FALSE);
    one("with this process's", token, TRUE);
    one("the system's", NULL, FALSE);
    one("a bad token's", (HANDLE)(ULONG_PTR)0x1234, FALSE);
    SAY("freed nothing", DestroyEnvironmentBlock(NULL));
    GetUserProfileDirectoryW(token, path, &n);
    SAY("\nexpanded", ExpandEnvironmentStringsForUserW(token, L"%userprofile%", text, 300));
    printf(" %d", lstrcmpiW(text, path));
    SAY(", unknown", ExpandEnvironmentStringsForUserW(token, L"100% of %SHPROFILE% and %NoSuch%, %", text, 300));
    printf(" [%ls]", text);
    SAY(", no room", ExpandEnvironmentStringsForUserW(token, L"abc", text, 3));
    printf("\n");
}

static void policy(void)
{
    HANDLE event = CreateEventW(NULL, FALSE, FALSE, NULL), section;
    SAY("told", RegisterGPNotification(event, FALSE));
    printf(" (nothing yet: %d)", WaitForSingleObject(event, 0) == WAIT_TIMEOUT);
    SAY(", no more", UnregisterGPNotification(event));
    SAY(", again", UnregisterGPNotification(event));
    SAY(", without an event", RegisterGPNotification(NULL, FALSE));
    section = EnterCriticalPolicySection(FALSE);
    printf("\nsection: %d", section != NULL);
    SAY(", left", LeaveCriticalPolicySection(section));
    SAY(", nothing", LeaveCriticalPolicySection(NULL));
    printf("\n");
}

static void containers(void)
{
    typedef HRESULT(WINAPI * derive)(PCWSTR, PSID *);
    static const wchar_t *const NAMES[] = {L"opos.test", L"OPOS.Test", L"a", L"has space", L"", L"0123456789012345678901234567890123456789012345678901234567890123", L"01234567890123456789012345678901234567890123456789012345678901234"};
    derive f = (derive)(void *)GetProcAddress(GetModuleHandleW(L"userenv"), "DeriveAppContainerSidFromAppContainerName");
    PSID sid;
    int i;
    for (i = 0; f && i < 7; i++) {
        LPWSTR text = NULL;
        HRESULT h = f(NAMES[i], &sid);
        if (h == S_OK) {
            ConvertSidToStringSidW(sid, &text);
            FreeSid(sid);
        }
        printf("[%ls]: %lx %ls\n", NAMES[i], h, text ? text : L"-");
        LocalFree(text);
    }
    if (f)
        printf("nothing: %lx %lx\n", f(NULL, &sid), f(L"a", NULL));
}

int main(void)
{
    HANDLE token = NULL;
    OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &token);
    folders(token);
    environment(token);
    policy();
    containers();
    return 0;
}
