/* FindFirstFile/FindNextFile: the WIN32_FIND_DATA layout (A and W, with
   guard bytes after the structure) and DOS wildcards ("*.*" also matches
   names without a dot, "*." only those, "x.*" also "x"). */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define DIR "opos_find"

static int by_name(const void *a, const void *b)
{
    return strcmp(*(char *const *)a, *(char *const *)b);
}

static int intact(const unsigned char *g, size_t n)
{
    for (size_t i = 0; i < n; i++)
        if (g[i] != 0xAB)
            return 0;
    return 1;
}

static void put(char **names, int *n, const char *name, DWORD attributes, DWORD size, const FILETIME *t)
{
    char line[MAX_PATH * 2 + 64];
    int dir = (attributes & FILE_ATTRIBUTE_DIRECTORY) != 0;
    snprintf(line, sizeof line, "%s%s size %lu time %s", name, dir ? "\\" : "", dir ? 0ul : size, t->dwHighDateTime ? "set" : "zero");
    names[(*n)++] = _strdup(line);
}

static void print(const char *pattern, char **names, int n, DWORD end, int guard)
{
    qsort(names, n, sizeof *names, by_name);
    printf("%s (%d):", pattern, n);
    for (int i = 0; i < n; i++) {
        printf(" [%s]", names[i]);
        free(names[i]);
    }
    printf(" then error %lu, guard %s\n", end, guard ? "intact" : "overwritten");
}

static void list_a(const char *pattern)
{
    struct {
        WIN32_FIND_DATAA d;
        unsigned char guard[32];
    } g;
    memset(&g, 0xAB, sizeof g);
    char *names[64];
    int n = 0;
    HANDLE h = FindFirstFileA(pattern, &g.d);
    if (h == INVALID_HANDLE_VALUE) {
        printf("%s: error %lu\n", pattern, GetLastError());
        return;
    }
    do
        put(names, &n, g.d.cFileName, g.d.dwFileAttributes, g.d.nFileSizeLow, &g.d.ftLastWriteTime);
    while (n < 64 && FindNextFileA(h, &g.d));
    DWORD e = GetLastError();
    FindClose(h);
    print(pattern, names, n, e, intact(g.guard, sizeof g.guard));
}

static void list_w(const char *pattern)
{
    struct {
        WIN32_FIND_DATAW d;
        unsigned char guard[32];
    } g;
    memset(&g, 0xAB, sizeof g);
    wchar_t wp[MAX_PATH];
    MultiByteToWideChar(CP_ACP, 0, pattern, -1, wp, MAX_PATH);
    char *names[64];
    int n = 0;
    HANDLE h = FindFirstFileW(wp, &g.d);
    if (h == INVALID_HANDLE_VALUE) {
        printf("W %s: error %lu\n", pattern, GetLastError());
        return;
    }
    do {
        char name[MAX_PATH * 2];
        WideCharToMultiByte(CP_ACP, 0, g.d.cFileName, -1, name, sizeof name, NULL, NULL);
        put(names, &n, name, g.d.dwFileAttributes, g.d.nFileSizeLow, &g.d.ftCreationTime);
    } while (n < 64 && FindNextFileW(h, &g.d));
    DWORD e = GetLastError();
    FindClose(h);
    char label[MAX_PATH + 2];
    snprintf(label, sizeof label, "W %s", pattern);
    print(label, names, n, e, intact(g.guard, sizeof g.guard));
}

static void make(const char *name, int size)
{
    FILE *f = fopen(name, "wb");
    for (int i = 0; i < size; i++)
        fputc('x', f);
    fclose(f);
}

int main(void)
{
    printf("sizes: A %u, W %u\n", (unsigned)sizeof(WIN32_FIND_DATAA), (unsigned)sizeof(WIN32_FIND_DATAW));
    CreateDirectoryA(DIR, NULL);
    CreateDirectoryA(DIR "\\sub", NULL);
    make(DIR "\\a.txt", 3);
    make(DIR "\\b.c", 5);
    make(DIR "\\noext", 7);
    make(DIR "\\two.dots.txt", 11);

    list_a(DIR "\\*");
    list_w(DIR "\\*");
    list_a(DIR "\\*.*");
    list_w(DIR "\\*.*");
    list_a(DIR "\\*.txt");
    list_a(DIR "\\*.");
    list_a(DIR "\\noext.*");
    list_a(DIR "\\?.txt");
    list_a(DIR "\\a.???");
    list_a(DIR "\\missing*");

    DeleteFileA(DIR "\\a.txt");
    DeleteFileA(DIR "\\b.c");
    DeleteFileA(DIR "\\noext");
    DeleteFileA(DIR "\\two.dots.txt");
    RemoveDirectoryA(DIR "\\sub");
    printf("cleaned up: %d\n", RemoveDirectoryA(DIR));
    return 0;
}
