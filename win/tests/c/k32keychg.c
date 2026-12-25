/* NtNotifyChangeKey: which changes of a key are told to whom, what is
 * remembered between requests, how requests end, and its errors. */
// libs: advapi32
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>

typedef struct { LONG_PTR status; ULONG_PTR information; } Block;
typedef LONG(NTAPI *Notify)(HANDLE key, HANDLE event, void *apc, void *context, Block *block, ULONG filter, BOOLEAN tree, void *buffer, ULONG length, BOOLEAN asynchronous);

static Notify notify;
static HANDLE event;
static char path[64];
static HKEY root, sub;
static DWORD number;

enum { NAME = REG_NOTIFY_CHANGE_NAME, VALUE = REG_NOTIFY_CHANGE_LAST_SET, SECURITY = REG_NOTIFY_CHANGE_SECURITY };

static HKEY again(void)
{
    HKEY k = NULL;
    RegOpenKeyExA(HKEY_CURRENT_USER, path, 0, KEY_ALL_ACCESS, &k);
    return k;
}

static void set(HKEY k)
{
    number++;
    RegSetValueExA(k, "a", 0, REG_DWORD, (const BYTE *)&number, sizeof number);
}

static void make(HKEY k)
{
    HKEY made = NULL;
    RegCreateKeyExA(k, "t", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &made, NULL);
    RegCloseKey(made);
}

/* What can be done to a key. */
static void act(int what)
{
    switch (what) {
    case 0: set(root); break;
    case 1: RegSetValueExA(root, "a", 0, REG_DWORD, (const BYTE *)&number, sizeof number); break;
    case 2: RegSetValueExA(root, "a", 0, REG_BINARY, (const BYTE *)&number, sizeof number); break;
    case 3: RegDeleteValueA(root, "a"); break;
    case 4: RegDeleteValueA(root, "a"); break;
    case 5: make(root); break;
    case 6: make(root); break;
    case 7: RegDeleteKeyA(root, "t"); break;
    case 8: set(sub); break;
    case 9: make(sub); break;
    case 10: RegDeleteKeyA(sub, "t"); break;
    }
}

static const char *const acts[] = {"set", "set the same", "set another type", "delete the value", "delete it again", "make a key", "open it", "delete it", "set below", "make a key below", "delete it"};

static int signaled(void)
{
    return WaitForSingleObject(event, 0) == WAIT_OBJECT_0;
}

static void table(const char *title, ULONG filter, BOOLEAN tree)
{
    int i;
    printf("%s\n", title);
    for (i = 0; i < (int)(sizeof acts / sizeof *acts); i++) {
        Block b = {7, 7};
        HKEY k = again();
        LONG s;
        ResetEvent(event);
        s = notify(k, event, NULL, NULL, &b, filter, tree, NULL, 0, TRUE);
        act(i);
        printf("  %s: %#lx, %s", acts[i], (unsigned long)s, signaled() ? "told" : "not told");
        if (signaled())
            printf(" %#lx %u", (unsigned long)b.status, (unsigned)b.information);
        printf("\n");
        RegCloseKey(k);
    }
}

static HKEY shared;
static Block in_thread;

static DWORD WINAPI asks_and_ends(void *filter)
{
    notify(shared, event, NULL, NULL, &in_thread, (ULONG)(ULONG_PTR)filter, FALSE, NULL, 0, TRUE);
    return 0;
}

static DWORD WINAPI waits(void *unused)
{
    Block b = {7, 7};
    LONG s = notify(shared, event, NULL, NULL, &b, VALUE, FALSE, NULL, 0, FALSE);
    (void)unused;
    return (DWORD)s == 0x10C && b.status == 0x10C;
}

int main(void)
{
    Block b = {7, 7}, c = {7, 7};
    HANDLE other = CreateEventA(NULL, TRUE, FALSE, NULL), thread, copy = NULL;
    HKEY k, weak = NULL, gone = NULL;
    DWORD code = 0;
    LONG s, t;

    notify = (Notify)(void (*)(void))GetProcAddress(GetModuleHandleA("ntdll"), "NtNotifyChangeKey");
    event = CreateEventA(NULL, TRUE, FALSE, NULL);
    snprintf(path, sizeof path, "Software\\k32keychg%lu", GetCurrentProcessId());
    RegCreateKeyExA(HKEY_CURRENT_USER, path, 0, NULL, 0, KEY_ALL_ACCESS, NULL, &root, NULL);
    RegCreateKeyExA(root, "s", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &sub, NULL);

    table("values", VALUE, FALSE);
    table("names", NAME, FALSE);
    table("values below", VALUE, TRUE);
    table("names below", NAME, TRUE);
    table("nothing", 0, TRUE);

    /* The first request says what is watched. */
    k = again();
    set(root);
    s = notify(k, event, NULL, NULL, &b, VALUE, FALSE, NULL, 0, TRUE);
    printf("before the first: %#lx %d\n", (unsigned long)s, signaled());
    set(root);
    printf("first: %d\n", signaled());
    set(root);
    b.status = 7;
    ResetEvent(event);
    s = notify(k, event, NULL, NULL, &b, VALUE, FALSE, NULL, 0, TRUE);
    printf("remembered: %#lx %d %#lx\n", (unsigned long)s, signaled(), (unsigned long)b.status);
    ResetEvent(event);
    s = notify(k, event, NULL, NULL, &b, NAME, TRUE, NULL, 0, TRUE);
    make(root);
    t = signaled();
    set(root);
    printf("another filter: %#lx, name %ld, value %d\n", (unsigned long)s, (long)t, signaled());
    RegDeleteKeyA(root, "t");

    /* Two requests end together. */
    ResetEvent(event);
    s = notify(k, event, NULL, NULL, &b, VALUE, FALSE, NULL, 0, TRUE);
    t = notify(k, other, NULL, NULL, &c, VALUE, FALSE, NULL, 0, TRUE);
    set(root);
    printf("two: %#lx %#lx %d %d\n", (unsigned long)s, (unsigned long)t, signaled(), WaitForSingleObject(other, 0) == WAIT_OBJECT_0);

    /* Closing: the last handle counts. */
    ResetEvent(event);
    notify(k, event, NULL, NULL, &b, VALUE, FALSE, NULL, 0, TRUE);
    DuplicateHandle(GetCurrentProcess(), (HANDLE)k, GetCurrentProcess(), &copy, 0, FALSE, DUPLICATE_SAME_ACCESS);
    RegCloseKey(k);
    printf("one of two handles closed: %d\n", signaled());
    CloseHandle(copy);
    printf("both closed: %d %#lx\n", signaled(), (unsigned long)b.status);

    /* The key goes. */
    RegCreateKeyExA(root, "d", 0, NULL, 0, KEY_ALL_ACCESS, NULL, &gone, NULL);
    ResetEvent(event);
    notify(gone, event, NULL, NULL, &b, SECURITY, FALSE, NULL, 0, TRUE);
    RegDeleteKeyA(root, "d");
    printf("deleted: %d %#lx", signaled(), (unsigned long)b.status);
    s = notify(gone, event, NULL, NULL, &b, VALUE, FALSE, NULL, 0, TRUE);
    printf(", then %#lx\n", (unsigned long)s);
    RegCloseKey(gone);

    /* The thread that asked ends. */
    shared = again();
    ResetEvent(event);
    thread = CreateThread(NULL, 0, asks_and_ends, (void *)(ULONG_PTR)VALUE, 0, NULL);
    WaitForSingleObject(thread, INFINITE);
    CloseHandle(thread);
    printf("thread ended: %d %#lx\n", WaitForSingleObject(event, 5000) == WAIT_OBJECT_0, (unsigned long)in_thread.status);
    RegCloseKey(shared);

    /* A request that waits. */
    shared = again();
    ResetEvent(event);
    thread = CreateThread(NULL, 0, waits, NULL, 0, NULL);
    printf("waits: %d", WaitForSingleObject(thread, 100) == WAIT_TIMEOUT);
    set(root);
    WaitForSingleObject(thread, INFINITE);
    GetExitCodeThread(thread, &code);
    printf(", told: %lu, event %d\n", code, signaled());
    CloseHandle(thread);
    RegCloseKey(shared);

    /* Errors. */
    k = again();
    RegOpenKeyExA(HKEY_CURRENT_USER, path, 0, KEY_QUERY_VALUE, &weak);
    s = notify(weak, event, NULL, NULL, &b, VALUE, FALSE, NULL, 0, TRUE);
    printf("without KEY_NOTIFY %#lx\n", (unsigned long)s);
    s = notify(k, event, NULL, NULL, &b, 0x40, FALSE, NULL, 0, TRUE);
    printf("unknown filter %#lx\n", (unsigned long)s);
    s = notify(k, event, NULL, NULL, NULL, VALUE, FALSE, NULL, 0, TRUE);
    printf("no status block %#lx\n", (unsigned long)s);
    s = notify((HKEY)event, event, NULL, NULL, &b, VALUE, FALSE, NULL, 0, TRUE);
    printf("not a key %#lx\n", (unsigned long)s);
    s = notify(k, k, NULL, NULL, &b, VALUE, FALSE, NULL, 0, TRUE);
    printf("not an event %#lx\n", (unsigned long)s);
    s = notify(k, NULL, NULL, NULL, &b, VALUE, FALSE, NULL, 0, TRUE);
    printf("no event %#lx\n", (unsigned long)s);

    RegCloseKey(weak);
    RegCloseKey(k);
    RegCloseKey(sub);
    RegCloseKey(root);
    printf("cleaned up %ld\n", RegDeleteTreeA(HKEY_CURRENT_USER, path));
    return 0;
}
