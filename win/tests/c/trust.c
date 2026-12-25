/* wintrust: files without a signature, files that are none, and handles
   nobody has. Nothing signed is checked here: whether that is good is
   Windows's to say, and OpOS never says it. */
// libs: wintrust
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <softpub.h>
#include <wintrust.h>
#include <mscat.h>

static GUID action = WINTRUST_ACTION_GENERIC_VERIFY_V2;

static WINTRUST_DATA about(WINTRUST_FILE_INFO *file)
{
    WINTRUST_DATA d;
    memset(&d, 0, sizeof d);
    d.cbStruct = sizeof d;
    d.dwUIChoice = WTD_UI_NONE;
    d.fdwRevocationChecks = WTD_REVOKE_NONE;
    d.dwUnionChoice = WTD_CHOICE_FILE;
    d.pFile = file;
    d.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;
    return d;
}

static void check(const char *what, const WCHAR *path, HANDLE handle)
{
    WINTRUST_FILE_INFO file = {sizeof file, path, handle, NULL};
    WINTRUST_DATA d = about(&file);
    LONG r = WinVerifyTrust((HWND)INVALID_HANDLE_VALUE, &action, &d);
    DWORD e = GetLastError();
    printf("%s: %08lx, the last error %s\n", what, r, (DWORD)r == e ? "too" : "differs");
}

static void bytes(const char *what, const WCHAR *path, const void *data, DWORD size)
{
    DWORD n;
    HANDLE f = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(f, data, size, &n, NULL);
    CloseHandle(f);
    check(what, path, NULL);
}

static void files(void)
{
    static BYTE start[4096];
    WCHAR own[MAX_PATH], path[MAX_PATH + 16];
    DWORD n;
    HANDLE f;
    GetModuleFileNameW(NULL, own, MAX_PATH);
    GetTempPathW(MAX_PATH, path);
    wcscat(path, L"trust-test.dat");
    check("this program", own, NULL);
    f = CreateFileW(own, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    ReadFile(f, start, sizeof start, &n, NULL);
    check("by its handle", own, f);
    CloseHandle(f);
    bytes("a text", path, "hello", 5);
    bytes("nothing", path, "", 0);
    bytes("two letters", path, "MZ", 2);
    bytes("a program's start", path, start, n);
    DeleteFileW(path);
    check("gone", path, NULL);
    check("a folder", L"C:\\", NULL);
}

static void wrong(void)
{
    WCHAR own[MAX_PATH];
    GUID other = {1, 2, 3, {4}};
    WINTRUST_FILE_INFO file = {sizeof file, own, NULL, NULL};
    WINTRUST_DATA d = about(&file);
    LONG r;
    GetModuleFileNameW(NULL, own, MAX_PATH);
    r = WinVerifyTrust(NULL, &other, &d);
    printf("no such action: %08lx\n", r);
    d.dwUnionChoice = 9;
    r = WinVerifyTrust(NULL, &action, &d);
    printf("no such choice: %08lx\n", r);
    d.dwUnionChoice = WTD_CHOICE_FILE;
    d.cbStruct = 0;
    r = WinVerifyTrust(NULL, &action, &d);
    printf("no size: %08lx\n", r);
    printf("helpers: %d %d %d\n", WTHelperProvDataFromStateData(NULL) == NULL, WTHelperGetProvSignerFromChain(NULL, 0, FALSE, 0) == NULL,
           WTHelperGetProvCertFromChain(NULL, 0) == NULL);
}

static void shown(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    printf("%s: %d %lu\n", what, ok, e);
}

static void catalogues(void)
{
    DWORD n = 0;
    shown("acquire to null", CryptCATAdminAcquireContext(NULL, NULL, 0));
    shown("release", CryptCATAdminReleaseContext(NULL, 0));
    shown("release a catalogue", CryptCATAdminReleaseCatalogContext(NULL, NULL, 0));
    shown("info", CryptCATCatalogInfoFromContext(NULL, NULL, 0));
    shown("hash of null", CryptCATAdminCalcHashFromFileHandle(NULL, &n, NULL, 0));
    shown("hash of no handle", CryptCATAdminCalcHashFromFileHandle(INVALID_HANDLE_VALUE, &n, NULL, 0));
    shown("find", CryptCATAdminEnumCatalogFromHash(NULL, NULL, 0, 0, NULL) != NULL);
    shown("open null", CryptCATOpen(NULL, (DWORD)0, 0, 0, 0) != INVALID_HANDLE_VALUE);
    shown("attributes", CryptCATEnumerateCatAttr(NULL, NULL) != NULL);
    shown("close", CryptCATClose(NULL));
}

int main(void)
{
    files();
    wrong();
    catalogues();
    return 0;
}
