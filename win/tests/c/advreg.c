/* The registry's functions for one value of a subkey (RegSetKeyValue,
   RegDeleteKeyValue), the unnamed values of the 16-bit functions
   (RegQueryValue, RegSetValue), RegCopyTree, RegConnectRegistry, what
   RegGetValue gives with an error, and functions that fail for everyone
   who may not back up files. */
// libs: advapi32
#include <windows.h>
#include <stdio.h>
#include <string.h>

#ifndef RRF_RT_REG_QWORD
#define RRF_RT_REG_QWORD 0x40
#endif

#define ROOT L"Software\\OpOS advreg test"

/* A null pointer the compiler does not know to be one. */
static void *volatile nothing;

#define RUN(call) printf("%-78s %ld\n", #call, (long)(call))

static HKEY root;

static void values(void)
{
    HKEY k;
    WCHAR text[50];
    DWORD type, size = sizeof text;
    RUN(RegSetKeyValueW(root, L"sub\\deep", L"v", REG_SZ, L"text", 10));
    RUN(RegOpenKeyExW(root, L"sub\\deep", 0, KEY_READ, &k));
    RUN(RegQueryValueExW(k, L"v", NULL, &type, (BYTE *)text, &size));
    printf("type %lu size %lu %ls\n", type, size, text);
    RegCloseKey(k);
    RUN(RegSetKeyValueW(root, NULL, L"top", REG_DWORD, "abcd", 4));
    RUN(RegSetKeyValueW(root, L"", L"top2", REG_DWORD, "abcd", 4));
    RUN(RegSetKeyValueW(NULL, L"sub", L"v", REG_DWORD, "abcd", 4));
    RUN(RegSetKeyValueA(root, "ansi", "v", REG_SZ, "text", 5));
    RUN(RegSetKeyValueW(root, L"sub", L"empty", REG_SZ, NULL, 0));
    RUN(RegDeleteKeyValueW(root, L"sub", L"empty"));
    RUN(RegDeleteKeyValueW(root, L"sub", L"empty"));
    RUN(RegDeleteKeyValueW(root, L"nope", L"v"));
    RUN(RegDeleteKeyValueW(root, NULL, L"top"));
    RUN(RegDeleteKeyValueA(root, "ansi", "v"));
    RUN(RegDeleteKeyValueW(NULL, L"sub", L"v"));
}

static void query(const WCHAR *key, LONG room)
{
    WCHAR text[50] = L"####";
    char ansi[50] = "####", name[20];
    LONG size = room, r = RegQueryValueW(root, key, room ? text : NULL, &size);
    printf("%ls, room %ld: %ld, size %ld, %ls", key, room, r, size, text);
    sprintf(name, "%ls", key);
    size = room;
    r = RegQueryValueA(root, name, room ? ansi : NULL, &size);
    printf("; ANSI %ld, size %ld, %s\n", r, size, ansi);
}

static void unnamed(void)
{
    static const WCHAR *const keys[] = {L"text", L"none", L"open", L"path", L"number", L"nope"};
    int i;
    RUN(RegSetValueW(root, L"text", REG_SZ, L"hello", 0));
    RUN(RegSetValueA(root, "ansi\\below", REG_SZ, "hello", 99));
    RUN(RegSetValueW(root, L"text", REG_DWORD, L"hello", 0));
    RUN(RegSetValueW(root, L"text", REG_SZ, nothing, 0));
    RegSetKeyValueW(root, L"none", L"named", REG_SZ, L"x", 4);
    RegSetKeyValueW(root, L"open", NULL, REG_SZ, L"abcd", 8);
    RegSetKeyValueW(root, L"path", NULL, REG_EXPAND_SZ, L"<%OS%>", 14);
    RegSetKeyValueW(root, L"number", NULL, REG_DWORD, "abcd", 4);
    for (i = 0; i < 6; i++) {
        query(keys[i], 80);
        query(keys[i], 3);
        query(keys[i], 0);
    }
    RUN(RegQueryValueW(root, L"text", (WCHAR *)&i, NULL));
}

/* RegGetValue hands over what it found even if it is not what was asked for. */
static void get(const WCHAR *name, DWORD flags, DWORD room)
{
    BYTE data[50];
    DWORD type = 99, size = room;
    LONG r;
    memset(data, '#', sizeof data);
    r = RegGetValueW(root, L"get", name, flags, &type, room ? data : NULL, &size);
    printf("get %ls %#lx, room %lu: %ld, type %lu, size %lu, %02x\n", name, flags, room, r, type, size, data[0]);
}

static void mismatches(void)
{
    static const WCHAR *const names[] = {L"text", L"path", L"three", L"five", L"nine", L"number", L"nope"};
    static const DWORD flags[] = {RRF_RT_REG_SZ, RRF_RT_DWORD, RRF_RT_QWORD, RRF_RT_DWORD | RRF_ZEROONFAILURE, RRF_RT_DWORD | RRF_RT_QWORD};
    DWORD type = 99, size = 99;
    int i, j;
    RegSetKeyValueW(root, L"get", L"text", REG_SZ, L"four", 10);
    RegSetKeyValueW(root, L"get", L"path", REG_EXPAND_SZ, L"%OS%", 10);
    RegSetKeyValueW(root, L"get", L"three", REG_BINARY, "123456789", 3);
    RegSetKeyValueW(root, L"get", L"five", REG_BINARY, "123456789", 5);
    RegSetKeyValueW(root, L"get", L"nine", REG_BINARY, "123456789", 9);
    RegSetKeyValueW(root, L"get", L"number", REG_DWORD, "123456789", 5);
    for (i = 0; i < 7; i++)
        for (j = 0; j < 5; j++) {
            get(names[i], flags[j], 50);
            get(names[i], flags[j], 2);
            get(names[i], flags[j], 0);
        }
    RUN(RegGetValueW(root, L"nope", L"v", RRF_RT_ANY, &type, NULL, &size));
    printf("type %lu, size %lu\n", type, size);
}

static void trees(void)
{
    HKEY k;
    WCHAR text[50] = L"";
    DWORD size = sizeof text, keys = 0, count = 0;
    RegCreateKeyExW(root, L"copy", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &k, NULL);
    RUN(RegCopyTreeW(root, L"sub", k));
    RUN(RegGetValueW(k, L"deep", L"v", RRF_RT_REG_SZ, NULL, text, &size));
    printf("%ls\n", text);
    RUN(RegCopyTreeW(root, L"nope", k));
    RUN(RegCopyTreeW(root, L"sub", NULL));
    RUN(RegCopyTreeW(NULL, L"sub", k));
    RUN(RegCopyTreeW(root, L"get", k));
    RUN(RegQueryInfoKeyW(k, NULL, NULL, NULL, &keys, NULL, NULL, &count, NULL, NULL, NULL, NULL));
    printf("%lu keys, %lu values\n", keys, count);
    RegCloseKey(k);
}

/* Whether changes set the event (k32keychg.c has the rules). */
static void changes(void)
{
    HKEY k;
    HANDLE event = CreateEventW(NULL, FALSE, FALSE, NULL);
    RUN(RegCreateKeyExW(root, L"watched\\below", 0, NULL, 0, KEY_READ | KEY_WRITE, NULL, &k, NULL));
    RegCloseKey(k);
    RUN(RegOpenKeyExW(root, L"watched", 0, KEY_READ | KEY_WRITE, &k));
    RUN(RegNotifyChangeKeyValue(k, TRUE, REG_NOTIFY_CHANGE_LAST_SET, event, TRUE));
    RUN(WaitForSingleObject(event, 0));
    RUN(RegSetKeyValueW(k, L"below", L"v", REG_DWORD, "abcd", 4));
    RUN(WaitForSingleObject(event, 5000));
    RUN(RegNotifyChangeKeyValue(k, TRUE, REG_NOTIFY_CHANGE_LAST_SET, event, TRUE));
    RUN(WaitForSingleObject(event, 0));
    RUN(RegCloseKey(k));
    CloseHandle(event);
}

static void refusals(void)
{
    HKEY k;
    HANDLE event = CreateEventW(NULL, FALSE, FALSE, NULL);
    RUN(RegConnectRegistryW(NULL, HKEY_LOCAL_MACHINE, &k));
    printf("another handle: %d\n", k != HKEY_LOCAL_MACHINE);
    RUN(RegCloseKey(k));
    RUN(RegConnectRegistryW(NULL, root, &k));
    RUN(RegConnectRegistryW(L"", HKEY_CURRENT_USER, &k));
    RegCloseKey(k);
    RUN(RegNotifyChangeKeyValue(root, TRUE, REG_NOTIFY_CHANGE_LAST_SET, NULL, TRUE));
    RUN(RegNotifyChangeKeyValue(root, TRUE, 0x100, event, TRUE));
    RUN(RegNotifyChangeKeyValue(NULL, TRUE, REG_NOTIFY_CHANGE_LAST_SET, event, TRUE));
    RUN(RegCreateKeyTransactedW(root, L"tx", 0, NULL, 0, KEY_READ, NULL, &k, NULL, NULL, NULL));
    RUN(RegCreateKeyTransactedW(root, L"tx", 0, NULL, 0, KEY_READ, NULL, &k, NULL, event, NULL));
    RUN(RegOpenKeyTransactedW(root, L"sub", 0, KEY_READ, &k, event, NULL));
    RUN(RegDisablePredefinedCache());
    CloseHandle(event);
}

int main(void)
{
    RegDeleteTreeW(HKEY_CURRENT_USER, ROOT);
    RUN(RegCreateKeyExW(HKEY_CURRENT_USER, ROOT, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &root, NULL));
    values();
    unnamed();
    mismatches();
    trees();
    changes();
    refusals();
    RegCloseKey(root);
    RUN(RegDeleteTreeW(HKEY_CURRENT_USER, ROOT));
    return 0;
}
