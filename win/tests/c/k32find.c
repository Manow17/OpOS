/* FindFirstFile's errors: names that end in a separator (which error
   depends on how the path is written), folders found by their own name,
   folders on the way that are missing or are files, wildcards in them, and
   what FindFirstFileEx refuses. */
#include <windows.h>
#include <stdio.h>

static char here[MAX_PATH];

static void find(const char *name)
{
    WIN32_FIND_DATAA d;
    HANDLE h;
    DWORD e;
    SetLastError(0x1234);
    h = FindFirstFileA(name, &d);
    e = GetLastError();
    if (h == INVALID_HANDLE_VALUE) {
        printf("[%s]: error %lu\n", name, e);
        return;
    }
    printf("[%s]: %s, error %lx\n", name, d.cFileName, e);
    FindClose(h);
}

/* The same below the current directory, written in full. */
static void find_full(const char *prefix, const char *name)
{
    char path[2 * MAX_PATH];
    WIN32_FIND_DATAA d;
    HANDLE h;
    DWORD e;
    snprintf(path, sizeof path, "%s%s\\%s", prefix, here, name);
    SetLastError(0x1234);
    h = FindFirstFileA(path, &d);
    e = GetLastError();
    printf("%s<here>\\%s: %s, error %lx\n", prefix, name, h == INVALID_HANDLE_VALUE ? "nothing" : d.cFileName, e);
    if (h != INVALID_HANDLE_VALUE)
        FindClose(h);
}

static void find_ex(const char *name, int level, int op, DWORD flags)
{
    WIN32_FIND_DATAW d;
    WCHAR wide[MAX_PATH];
    HANDLE h;
    DWORD e;
    MultiByteToWideChar(CP_ACP, 0, name, -1, wide, MAX_PATH);
    SetLastError(0x1234);
    h = FindFirstFileExW(wide, (FINDEX_INFO_LEVELS)level, &d, (FINDEX_SEARCH_OPS)op, NULL, flags);
    e = GetLastError();
    printf("Ex(%s, level %d, op %d, flags %lx): %s, error %lx\n", name, level, op, flags, h == INVALID_HANDLE_VALUE ? "nothing" : "found", e);
    if (h != INVALID_HANDLE_VALUE)
        FindClose(h);
}

int main(void)
{
    static const char *const names[] = {
        "sub\\", "sub/", "sub\\\\", "sub\\file.txt\\", "sub\\inner\\", "sub\\none\\", "none\\", "none\\x\\", "sub\\*\\",
        "sub\\inner\\.\\", ".\\", "Q:\\", "Q:\\*", "Q:\\x", "sub\\ ", "sub\\. ",
        "sub", "sub\\.", "sub\\inner\\..", ".", "sub\\file.txt", "sub\\FILE.TXT", "sub\\file.txt.", "sub\\file.txt ", "sub\\f<txt",
        "sub\\\\\\file.txt", "sub\\inner\\..\\file.txt", "sub\\inner\\*.txt",
        "", " ", "none\\*", "sub\\none\\*", "sub\\none\\x.txt", "sub\\file.txt\\*", "sub\\file.txt\\x", "sub\\*\\x", "*\\file.txt", "sub|", "sub\\a|b", "sub\\f<", "sub\\?", "sub\\\">", "sub\\file\"txt", "sub\\file<<", "sub\\file.txt:x", "sub\\a\tb", "none\\a|b", "none",
    };
    int i;
    CreateDirectoryA("k32find", NULL);
    SetCurrentDirectoryA("k32find");
    CreateDirectoryA("sub", NULL);
    CreateDirectoryA("sub\\inner", NULL);
    CloseHandle(CreateFileA("sub\\file.txt", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));
    GetCurrentDirectoryA(MAX_PATH, here);

    for (i = 0; i < (int)(sizeof names / sizeof *names); i++)
        find(names[i]);
    find_full("", "");
    find_full("", "sub\\");
    find_full("", "none\\");
    find_full("", "none\\x\\");
    find_full("", "sub\\file.txt\\");
    find_full("", "sub");
    find_full("\\\\?\\", "sub");
    find_full("\\\\?\\", "sub\\");
    find_full("\\\\?\\", "sub\\*.txt");
    find_ex("sub\\*", 0, 0, 0);
    find_ex("sub\\*", 1, 0, 0);
    find_ex("sub\\*", 2, 0, 0);
    find_ex("sub\\*", 0, 1, 0);
    find_ex("sub\\*", 0, 2, 0);
    find_ex("sub\\*", 0, 3, 0);
    for (i = 1; i <= 16; i *= 2)
        find_ex("sub\\*", 1, 0, (DWORD)i);
    find_ex("none\\*", 2, 0, 0);

    DeleteFileA("sub\\file.txt");
    RemoveDirectoryA("sub\\inner");
    RemoveDirectoryA("sub");
    SetCurrentDirectoryA("..");
    RemoveDirectoryA("k32find");
    return 0;
}
