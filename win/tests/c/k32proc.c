/* CreateProcess: which program a command line starts (blanks in the name,
   .exe added, folders passed over), an application name taken as it is, a
   folder to start in that is missing, and which error comes first. Then
   SearchPath, which looks for files the same way. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static char here[MAX_PATH];

/* A path below the current directory without that part. */
static const char *below(const char *path)
{
    size_t n = strlen(here);
    return _strnicmp(path, here, n) == 0 && path[n] == '\\' ? path + n + 1 : path;
}

static const char *shown(const char *s)
{
    return s ? s : "NULL";
}

static void start_named(const char *label, const char *app, const char *command, const char *folder)
{
    char line[2 * MAX_PATH], image[MAX_PATH] = "";
    STARTUPINFOA si;
    PROCESS_INFORMATION pi;
    DWORD e, n = MAX_PATH;
    BOOL ok;
    memset(&si, 0, sizeof si);
    memset(&pi, 0, sizeof pi);
    si.cb = sizeof si;
    if (command)
        snprintf(line, sizeof line, "%s", command);
    SetLastError(0x1234);
    ok = CreateProcessA(app, command ? line : NULL, NULL, NULL, FALSE, CREATE_SUSPENDED, NULL, folder, &si, &pi);
    e = GetLastError();
    if (!ok) {
        printf("%s, folder [%s]: error %lu\n", label, shown(folder), e);
        return;
    }
    QueryFullProcessImageNameA(pi.hProcess, 0, image, &n);
    printf("%s, folder [%s]: started %s\n", label, shown(folder), below(image));
    TerminateProcess(pi.hProcess, 0);
    WaitForSingleObject(pi.hProcess, INFINITE);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
}

static void start(const char *app, const char *command, const char *folder)
{
    char label[2 * MAX_PATH];
    snprintf(label, sizeof label, "app [%s], command [%s]", shown(app), shown(command));
    start_named(label, app, command, folder);
}

/* A command line with a full path: `format` has the current directory. */
static void start_full(const char *format)
{
    char line[2 * MAX_PATH], label[2 * MAX_PATH];
    snprintf(line, sizeof line, format, here);
    snprintf(label, sizeof label, format, "<here>");
    start_named(label, NULL, line, NULL);
}

static void search(const char *path, const char *name, const char *extension)
{
    char found[MAX_PATH] = "", *part = NULL;
    DWORD n, e;
    SetLastError(0x1234);
    n = SearchPathA(path, name, extension, MAX_PATH, found, &part);
    e = GetLastError();
    printf("search [%s] for [%s] [%s]: ", shown(path), name, shown(extension));
    if (n)
        printf("%s, part %s, length %s, error %lx\n", below(found), part ? part : "none", n == strlen(found) ? "right" : "wrong", e);
    else
        printf("error %lu\n", e);
}

static void searches(void)
{
    WCHAR wide[4];
    DWORD n, e;
    search(NULL, "data.dat", NULL);
    search(NULL, "data", ".dat");
    search(NULL, "data.dat", ".exe");
    search(NULL, "plain", NULL);
    search(NULL, "plain", ".exe");
    search(NULL, "plain.", ".exe");
    search(NULL, "a", NULL);
    search(NULL, "a\\text.txt", NULL);
    search(NULL, "a\\text", ".txt");
    search("a", "text.txt", NULL);
    search("a\\", "text.txt", NULL);
    search("a/", "text.txt", NULL);
    search("a;.", "data.dat", NULL);
    search(".;a", "text", ".txt");
    search("none", "text.txt", NULL);
    search("", "data.dat", NULL);
    search("a", "a\\text.txt", NULL);
    search("a", ".\\data.dat", NULL);
    search("a", "none", NULL);
    search(NULL, "", NULL);
    search(NULL, " ", NULL);
    search(NULL, "nul", NULL);
    SetLastError(0x1234);
    n = SearchPathW(L"a", L"text.txt", NULL, 4, wide, NULL);
    e = GetLastError();
    printf("a short buffer: %s, error %lx\n", n == strlen(here) + 11 + 1 ? "the length and the NUL" : "another length", e);
    e = SearchPathW(L"a", L"text.txt", NULL, 0, NULL, NULL);
    printf("no buffer: %s\n", e == n ? "the same" : "different");
}

int main(void)
{
    static const char *const copies[] = {"s p\\q r.exe", "s.exe", "plain", "data.dat", "a\\in.exe", "a\\raw", "a\\both", "a\\both.exe", "w.exe z.exe", "t.exe z.exe"};
    static const char *const commands[] = {
        "s p\\q r.exe x", "s p\\q r x", "\"s p\\q r\" x", "\"s p\\q r.exe", "\"s p\"\\q", "\"s p\\q r.exe \"", " s p\\q r.exe", "\ts", "", " ", "\"\"", "\"", "\" \"",
        "plain", "plain.", "data.dat", "data", "a", "a\\in", "a/in", "a\\in\tx", "a\\both", "a\\raw", "a\\", "dir", "dir.exe", "dir.exe x", "w.exe z.exe", "w.exe",
        "t.exe z.exe", "a\\text.txt", "a\\text.txt x", "none\\s x", "Q:\\none.exe", ".\\data.dat", "..\\k32proc.dir\\data.dat",
    };
    static const char *const apps[] = {"plain", "plain.", "data.dat", "data.dat ", "s p\\q r", "a\\in", "a\\in.exe", "a\\text.txt", "a", "a\\", "none.exe", "none\\x.exe", "a\\text.txt\\x.exe", "Q:\\x.exe", "", " ", "a|b.exe", "*"};
    static const char *const folders[] = {"none", "none\\x", "a\\text.txt", "a\\text.txt\\", "Q:\\", "a|b", "a\\*", "", " ", "a", "a\\"};
    char self[MAX_PATH];
    int i;
    /* With this one set Windows does not look in the current directory. */
    SetEnvironmentVariableA("NoDefaultCurrentDirectoryInExePath", NULL);
    GetModuleFileNameA(NULL, self, MAX_PATH);
    CreateDirectoryA("k32proc.dir", NULL);
    SetCurrentDirectoryA("k32proc.dir");
    GetCurrentDirectoryA(MAX_PATH, here);
    CreateDirectoryA("s p", NULL);
    CreateDirectoryA("a", NULL);
    CreateDirectoryA("dir.exe", NULL);
    CreateDirectoryA("w.exe", NULL);
    for (i = 0; i < (int)(sizeof copies / sizeof *copies); i++)
        CopyFileA(self, copies[i], FALSE);
    CloseHandle(CreateFileA("t.exe", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));
    CloseHandle(CreateFileA("a\\text.txt", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));

    start(NULL, "s p\\q r.exe", NULL);
    DeleteFileA("s.exe");
    for (i = 0; i < (int)(sizeof commands / sizeof *commands); i++)
        start(NULL, commands[i], NULL);
    start_full("%s\\a\\in");
    start_full("\"%s\\a\\raw\"");
    start_full("\"%s\\a\\both\"");
    start_full("\"%s\\a\"");
    start_full("\"%s\\a\\\"");
    start_full("\"%s\\none\"");
    for (i = 0; i < (int)(sizeof apps / sizeof *apps); i++)
        start(apps[i], NULL, NULL);
    start("plain", "another name", NULL);
    start("data.dat", "", NULL);
    for (i = 0; i < (int)(sizeof folders / sizeof *folders); i++)
        start("plain", NULL, folders[i]);
    /* Two things wrong: which is told. */
    start("none.exe", NULL, "none");
    start("a", NULL, "none");
    start(NULL, "a\\text.txt", "none");
    start(NULL, "none\\x.exe", "none");
    start(NULL, "w.exe", "none");
    start(NULL, "", "none");
    start(NULL, "none\\x.exe", "");
    searches();

    for (i = 0; i < (int)(sizeof copies / sizeof *copies); i++)
        DeleteFileA(copies[i]);
    DeleteFileA("t.exe");
    DeleteFileA("a\\text.txt");
    RemoveDirectoryA("s p");
    RemoveDirectoryA("a");
    RemoveDirectoryA("dir.exe");
    RemoveDirectoryA("w.exe");
    SetCurrentDirectoryA("..");
    RemoveDirectoryA("k32proc.dir");
    return 0;
}
