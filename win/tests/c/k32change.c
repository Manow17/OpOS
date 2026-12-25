/* FindFirstChangeNotification, FindNextChangeNotification and
   FindCloseChangeNotification: when the handle is signaled, what it is, and
   the errors. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>

static HANDLE handle;

static void make(const char *name)
{
    CloseHandle(CreateFileA(name, GENERIC_WRITE, 7, NULL, CREATE_ALWAYS, 0, NULL));
}

static void state(const char *what)
{
    printf("%s: %s\n", what, WaitForSingleObject(handle, 60) == WAIT_OBJECT_0 ? "signaled" : "waiting");
}

static void next(const char *what)
{
    printf("next %d, ", FindNextChangeNotification(handle));
    state(what);
}

static void first(const char *what, const char *path, DWORD filter)
{
    HANDLE h = FindFirstChangeNotificationA(path, FALSE, filter);
    DWORD error = GetLastError();
    printf("%s: ", what);
    if (h == INVALID_HANDLE_VALUE) {
        printf("error %lu\n", error);
    } else {
        printf("closed %d\n", FindCloseChangeNotification(h));
    }
}

int main(void)
{
    BOOL ok;
    DWORD error, flags = 9, i;
    char title[20];
    HANDLE event;
    CreateDirectoryA("k32c", NULL);
    CreateDirectoryA("k32c\\sub", NULL);

    handle = FindFirstChangeNotificationA("k32c", FALSE, FILE_NOTIFY_CHANGE_FILE_NAME);
    state("nothing done");
    make("k32c\\sub\\deep");
    state("made in a folder below");
    make("k32c\\a");
    state("made");
    state("still");
    next("nothing since");
    make("k32c\\b");
    make("k32c\\c");
    state("two made");
    make("k32c\\d");
    next("one before this");
    next("nothing since");
    next("asked again");
    DeleteFileA("k32c\\d");
    state("deleted");
    ok = GetHandleInformation(handle, &flags);
    printf("flags %d %lx, type %lu\n", ok, flags, GetFileType(handle));
    printf("closed %d\n", FindCloseChangeNotification(handle));

    handle = FindFirstChangeNotificationW(L"k32c", 7, FILE_NOTIFY_CHANGE_FILE_NAME);
    DeleteFileA("k32c\\sub\\deep");
    state("with the tree, deleted below");
    FindCloseChangeNotification(handle);

    ok = FindNextChangeNotification((HANDLE)(ULONG_PTR)0x12344);
    error = GetLastError();
    printf("next of no handle: %d %lu\n", ok, error);
    ok = FindCloseChangeNotification((HANDLE)(ULONG_PTR)0x12344);
    error = GetLastError();
    printf("close of no handle: %d %lu\n", ok, error);
    event = CreateEventA(NULL, FALSE, FALSE, NULL);
    ok = FindNextChangeNotification(event);
    error = GetLastError();
    printf("next of an event: %d %lu\n", ok, error);
    CloseHandle(event);

    for (i = 0; i < 14; i++) {
        sprintf(title, "filter %lx", 1ul << i);
        first(title, "k32c", 1ul << i);
    }
    first("no filter", "k32c", 0);
    first("all filters", "k32c", 0xFFF);
    first("missing", "k32none", 1);
    first("missing folder", "k32none\\x", 1);
    first("a file", "k32c\\a", 1);
    first("with a slash", "k32c\\", 1);
    first("empty", "", 1);
    first("a pattern", "k32c\\*", 1);
    first("the null device", "NUL", 1);
    handle = FindFirstChangeNotificationW(NULL, FALSE, 1);
    error = GetLastError();
    printf("no name: %d %lu\n", handle == INVALID_HANDLE_VALUE, error);

    DeleteFileA("k32c\\a");
    DeleteFileA("k32c\\b");
    DeleteFileA("k32c\\c");
    RemoveDirectoryA("k32c\\sub");
    printf("removed %d\n", RemoveDirectoryA("k32c"));
    return 0;
}
