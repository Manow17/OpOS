/* Dots and spaces in paths: one dot at the end of a name inside a path is
   dropped, more are part of the name; at the end of the whole path all dots
   and spaces go; a path of only spaces is an empty one. What
   GetFullPathNameA and W make of them, every short path of a letter, dots,
   spaces and separators, and what the file functions do with such names. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

/* The current directory, with a backslash at the end. */
static char here[MAX_PATH];

/* A full path, with the current directory shown as <here>. */
static void show(const char *full)
{
    size_t n = strlen(here);
    if (!strncmp(full, here, n))
        printf("'<here>\\%s'", full + n);
    else if (!strncmp(full, here, n - 1) && !full[n - 1])
        printf("'<here>'");
    else
        printf("'%s'", full);
}

static void full(const char *path)
{
    char out[MAX_PATH] = "untouched", *part = out;
    WCHAR wide[MAX_PATH], wout[MAX_PATH] = L"", *wpart = wout;
    SetLastError(1234);
    DWORD r = GetFullPathNameA(path, MAX_PATH, out, &part);
    DWORD e = GetLastError();
    MultiByteToWideChar(CP_ACP, 0, path, -1, wide, MAX_PATH);
    DWORD wr = GetFullPathNameW(wide, MAX_PATH, wout, &wpart);
    printf("'%s': ", path);
    if (!r) {
        printf("0, error %lu, W %lu\n", e, wr);
        return;
    }
    show(out);
    printf(", name %s%s%s", part ? "'" : "", part ? part : "none", part ? "'" : "");
    BOOL same = r == wr && (part ? wpart && part - out == wpart - wout : !wpart);
    for (DWORD i = 0; same && i <= r; i++)
        same = (WCHAR)(unsigned char)out[i] == wout[i];
    printf(", W the same: %d, length %s\n", same, r == strlen(out) ? "right" : "wrong");
}

static void inside(void)
{
    static const char *const names[] = {"a.", "a..", "a...", "a", "a ", "a. ", "a .", "a. .", "a .. ", ".a.", " a.", "a.b.", "a.b..", "...", "....", ". ", ".. ", " .", " ..", " ", "  "};
    static const char *const forms[] = {"C:\\%s", "C:\\%s\\", "C:\\%s\\b", "C:\\x\\%s\\b.", "%s\\b", "%s/b/", "C:%s\\b", "\\%s\\b", "C:\\%s\\.", "C:\\x\\%s\\b\\..", "C:\\x\\%s\\..", "x\\%s"};
    for (int f = 0; f < (int)(sizeof forms / sizeof *forms); f++) {
        printf("== %s\n", forms[f]);
        for (int i = 0; i < (int)(sizeof names / sizeof *names); i++) {
            char path[MAX_PATH];
            sprintf(path, forms[f], names[i]);
            full(path);
        }
    }
}

static void blank(void)
{
    static const char *const paths[] = {"", " ", "  ", "          ", ".", ". ", " .", "...", ". .", ".. ", "\\", "\\ ", " \\", "/ ", "C:", "C: ", "C:.", "C:\\", "C:\\ ", "C:\\ .", "C:\\. ", " C:\\a", "\t", "\t "};
    printf("== blank and nearly\n");
    for (int i = 0; i < (int)(sizeof paths / sizeof *paths); i++)
        full(paths[i]);
}

/* A sum over every path of up to 6 characters below `start`. */
static void all(const char *start)
{
    static const char set[] = "a. \\";
    char path[32], out[MAX_PATH];
    printf("== every path after '%s'\n", start);
    size_t n = strlen(start);
    for (int len = 1; len <= 6; len++) {
        unsigned sum = 2166136261u, failed = 0;
        for (int k = 0; k < 1 << 2 * len; k++) {
            strcpy(path, start);
            for (int i = 0; i < len; i++)
                path[n + i] = set[k >> 2 * i & 3];
            path[n + len] = 0;
            if (!GetFullPathNameA(path, MAX_PATH, out, NULL)) {
                failed++;
                strcpy(out, "?");
            }
            /* Where the current directory is does not count. */
            const char *p = out;
            if (!strncmp(out, here, strlen(here) - 1)) {
                p = out + strlen(here) - 1;
                sum = (sum ^ '<') * 16777619u;
            }
            do
                sum = (sum ^ (unsigned char)*p) * 16777619u;
            while (*p++);
        }
        printf("%d characters: %08x, %u failed\n", len, sum, failed);
    }
}

/* What a call gave, and its error if it failed. */
#define SAY(what, name, call)                          \
    do {                                               \
        SetLastError(1234);                            \
        BOOL ok = (call);                              \
        DWORD e = GetLastError();                      \
        printf("%s '%s': %d", what, name, ok);         \
        if (!ok)                                       \
            printf(", error %lu", e);                  \
        printf("\n");                                  \
    } while (0)

static void attributes(const char *name)
{
    DWORD a = 0;
    SAY("attributes", name, (a = GetFileAttributesA(name)) != INVALID_FILE_ATTRIBUTES);
    if (a != INVALID_FILE_ATTRIBUTES)
        printf("  a folder: %d\n", (a & FILE_ATTRIBUTE_DIRECTORY) != 0);
}

static void find(const char *name)
{
    WIN32_FIND_DATAA d;
    HANDLE f;
    SAY("find", name, (f = FindFirstFileA(name, &d)) != INVALID_HANDLE_VALUE);
    if (f != INVALID_HANDLE_VALUE)
        FindClose(f);
}

static void create(const char *name)
{
    HANDLE f;
    SAY("create", name, (f = CreateFileA(name, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL)) != INVALID_HANDLE_VALUE);
    if (f != INVALID_HANDLE_VALUE)
        CloseHandle(f);
}

/* Opens nothing: a wrong way to create is told before a wrong name. */
static void open_as(const char *name, DWORD creation)
{
    char what[32];
    HANDLE f;
    sprintf(what, "open, creation %lu", creation);
    SAY(what, name, (f = CreateFileA(name, GENERIC_READ, 0, NULL, creation, 0, NULL)) != INVALID_HANDLE_VALUE);
    if (f != INVALID_HANDLE_VALUE)
        CloseHandle(f);
}

/* This program with `dir` as its current directory: never run, only made. */
static void start(const char *what, const char *program, DWORD flags, const char *dir)
{
    char me[MAX_PATH];
    STARTUPINFOA si = {sizeof si};
    PROCESS_INFORMATION pi;
    BOOL started;
    GetModuleFileNameA(NULL, me, MAX_PATH);
    SAY(what, dir ? dir : "(NULL)", started = CreateProcessA(program ? program : me, NULL, NULL, NULL, FALSE, flags | CREATE_SUSPENDED, NULL, dir, &si, &pi));
    if (started) {
        TerminateProcess(pi.hProcess, 0);
        WaitForSingleObject(pi.hProcess, INFINITE);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
}

/* Everything that takes a name, given a blank one. */
static void taken(const char *name)
{
    attributes(name);
    create(name);
    SAY("make folder", name, CreateDirectoryA(name, NULL));
    SAY("remove folder", name, RemoveDirectoryA(name));
    SAY("delete", name, DeleteFileA(name));
    SAY("go to", name, SetCurrentDirectoryA(name));
    SAY("move to", name, MoveFileA("plain", name));
    SAY("move from", name, MoveFileA(name, "other"));
    SAY("copy to", name, CopyFileA("plain", name, FALSE));
    SAY("copy from", name, CopyFileA(name, "other", FALSE));
    find(name);
    open_as(name, OPEN_EXISTING);
    open_as(name, 0);
    open_as(name, 99);
    start("start in", NULL, 0, name);
    start("start no program in", "nowhere.exe", 0, name);
    start("start with wrong flags in", NULL, CREATE_NEW_CONSOLE | DETACHED_PROCESS, name);
}

static void files(void)
{
    printf("== files\n");
    SAY("make folder", "a.", CreateDirectoryA("a.", NULL));
    create("a.\\b.");
    attributes("a");
    attributes("a.");
    attributes("a.\\");
    attributes("a\\b");
    attributes("a.\\b");
    attributes("a.\\b. .");
    attributes("a..\\b");
    attributes("a.\\.\\b");
    attributes("a.\\..\\a.\\b");
    attributes("...");
    attributes("a\\.. ");
    find("a.\\b");
    find("a..\\b");
    find("nowhere\\b");
    find("nowhere\\*");
    find("nowhere\\x\\b");
    find("a\\nothing");
    find("a\\b\\c");
    start("start in", NULL, 0, NULL);
    start("start in", NULL, 0, "a.");
    start("start in", NULL, 0, ". ");
    start("start in", NULL, 0, "nowhere");
    start("start in", NULL, 0, "a\\b");
    SAY("delete", "a.\\b", DeleteFileA("a.\\b"));
    SAY("remove folder", "a.", RemoveDirectoryA("a."));
    printf("== blank names\n");
    create("plain");
    taken("");
    taken(" ");
    taken("   ");
    SAY("delete", "plain", DeleteFileA("plain"));
}

int main(void)
{
    char *stem, exe[MAX_PATH];
    setvbuf(stdout, NULL, _IONBF, 0);
    GetModuleFileNameA(NULL, exe, MAX_PATH);
    stem = strrchr(exe, '\\') ? strrchr(exe, '\\') + 1 : exe;
    strcat(stem, ".dir");
    CreateDirectoryA(stem, NULL);
    if (!SetCurrentDirectoryA(stem) || !GetCurrentDirectoryA(MAX_PATH - 1, here)) {
        printf("no directory to work in\n");
        return 1;
    }
    strcat(here, "\\");
    inside();
    blank();
    all("C:\\");
    all("\\x\\");
    all("x\\y\\z\\w\\");
    files();
    SetCurrentDirectoryA("..");
    printf("left empty: %d\n", RemoveDirectoryA(stem));
    return 0;
}
