/* ShellExecute, ShellExecuteEx and FindExecutable for programs: how one is
   found, the command line, folder and window state it gets, and what is
   missing. The program started is this one; it writes what it sees into a
   file. The process's own identity (AppUserModelID) as well. */
// libs: shell32 ole32 user32
#include <windows.h>
#include <shellapi.h>
#include <shobjidl.h>
#include <stdio.h>
#include <string.h>

static wchar_t self[MAX_PATH], folder[MAX_PATH], report[MAX_PATH];
static const wchar_t *name;

/* The started program: its arguments, folder and window state. */
static int child(int argc, char **argv)
{
    wchar_t here[MAX_PATH], home[MAX_PATH], path[MAX_PATH];
    char text[400];
    STARTUPINFOW si;
    DWORD n;
    HANDLE h;
    int i, at = 0;
    GetStartupInfoW(&si);
    GetCurrentDirectoryW(MAX_PATH, here);
    GetEnvironmentVariableW(L"SHEXEC_HOME", home, MAX_PATH);
    GetEnvironmentVariableW(L"SHEXEC_REPORT", path, MAX_PATH);
    at += sprintf(text + at, "quoted: %d, arguments", GetCommandLineW()[0] == '"');
    for (i = 1; i < argc; i++)
        at += sprintf(text + at, " [%s]", argv[i]);
    at += sprintf(text + at, ", in its folder: %d, in the root: %d, show %d by flag: %d", _wcsicmp(here, home) == 0, wcslen(here) == 3, si.wShowWindow, (si.dwFlags & STARTF_USESHOWWINDOW) != 0);
    h = CreateFileW(path, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(h, text, at, &n, NULL);
    CloseHandle(h);
    return 5;
}

static void print_report(void)
{
    char text[400];
    DWORD n = 0;
    HANDLE h = CreateFileW(report, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    if (h == INVALID_HANDLE_VALUE)
        return;
    ReadFile(h, text, sizeof text - 1, &n, NULL);
    CloseHandle(h);
    text[n] = 0;
    printf("    %s\n", text);
    DeleteFileW(report);
}

static void run(const char *what, const wchar_t *verb, const wchar_t *file, const wchar_t *parameters, const wchar_t *directory, ULONG mask)
{
    SHELLEXECUTEINFOW info;
    BOOL ok;
    DWORD e, code = 0;
    memset(&info, 0, sizeof info);
    info.cbSize = sizeof info;
    info.fMask = mask | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NO_CONSOLE | SEE_MASK_NOASYNC;
    info.lpVerb = verb;
    info.lpFile = file;
    info.lpParameters = parameters;
    info.lpDirectory = directory;
    info.nShow = SW_HIDE;
    SetLastError(77);
    ok = ShellExecuteExW(&info);
    e = GetLastError();
    printf("%s: %d, error %lu, instance %d", what, ok, e, (int)(INT_PTR)info.hInstApp);
    if (info.hProcess) {
        WaitForSingleObject(info.hProcess, 20000);
        GetExitCodeProcess(info.hProcess, &code);
        CloseHandle(info.hProcess);
        printf(", exit code %lu", code);
    }
    printf("\n");
    print_report();
}

static const wchar_t *name_in(const wchar_t *path)
{
    const wchar_t *last = wcsrchr(path, '\\');
    return last ? last + 1 : path;
}

static void find(const char *what, const wchar_t *file)
{
    wchar_t found[MAX_PATH] = L"kept";
    int r = (int)(INT_PTR)FindExecutableW(file, folder, found);
    /* The folder can come back spelled another way. */
    printf("find %s: %d, self: %d, empty: %d\n", what, r, found[0] && _wcsicmp(name_in(found), name_in(self)) == 0, found[0] == 0);
}

static void identity(void)
{
    wchar_t *id = (wchar_t *)(ULONG_PTR)1, name128[200];
    HRESULT h = GetCurrentProcessExplicitAppUserModelID(&id);
    int i;
    printf("identity: %08lx, null: %d\n", h, id == NULL);
    printf("set none: %08lx\n", SetCurrentProcessExplicitAppUserModelID(NULL));
    for (i = 0; i < 128; i++)
        name128[i] = 'a';
    name128[128] = 0;
    printf("set 128 characters: %08lx\n", SetCurrentProcessExplicitAppUserModelID(name128));
    for (i = 0; i < 2; i++) {
        h = SetCurrentProcessExplicitAppUserModelID(i ? L"Other" : L"OpOS.Test");
        printf("set: %08lx", h);
        h = GetCurrentProcessExplicitAppUserModelID(&id);
        printf(", now %08lx %ls\n", h, h ? L"" : id);
        CoTaskMemFree(id);
    }
}

int main(int argc, char **argv)
{
    wchar_t text[MAX_PATH + 2];
    SHELLEXECUTEINFOW wrong;
    BOOL ok;
    DWORD e;
    int r;
    if (argc > 1)
        return child(argc, argv);
    setvbuf(stdout, NULL, _IONBF, 0);
    GetModuleFileNameW(NULL, self, MAX_PATH);
    lstrcpyW(folder, self);
    *wcsrchr(folder, '\\') = 0;
    if (folder[wcslen(folder) - 1] == ':')
        lstrcatW(folder, L"\\");
    name = wcsrchr(self, '\\') + 1;
    GetTempPathW(MAX_PATH - 40, report);
    lstrcatW(report, name);
    lstrcatW(report, L".txt");
    SetEnvironmentVariableW(L"SHEXEC_HOME", folder);
    SetEnvironmentVariableW(L"SHEXEC_REPORT", report);
    SetCurrentDirectoryW(folder);

    run("by path", NULL, self, L"x  y \"z w\"", folder, 0);
    run("open", L"open", self, L"x", NULL, 0);
    wsprintfW(text, L"\"%s\"", self);
    run("in quotes", L"", text, L"x", folder, 0);
    lstrcpyW(text, self);
    *wcsrchr(text, '.') = 0;
    run("without .exe", NULL, text, L"x", folder, 0);
    run("in the folder given", NULL, name, L"x", folder, 0);
    run("in the current folder", NULL, name, L"x", NULL, 0);
    run("a folder that is not there", NULL, self, L"x", L"C:\\no such folder", 0);
    wsprintfW(text, L"%s\\no such\\folder", folder);
    run("folders below one that is", NULL, self, L"x", text, 0);
    run("a relative folder that is not there", NULL, self, L"x", L"no such folder", 0);
    SetEnvironmentVariableW(L"SHEXEC_SELF", self);
    run("a variable", NULL, L"%SHEXEC_SELF%", L"%SHEXEC_SELF%x", folder, SEE_MASK_DOENVSUBST);
    run("a verb it has not", L"zork", self, L"x", folder, 0);
    run("a missing program", NULL, L"no such program.exe", NULL, folder, 0);
    run("a missing path", NULL, L"C:\\no such folder\\x.exe", NULL, NULL, 0);
    run("a missing document", NULL, L"no such file.txt", NULL, folder, 0);

    memset(&wrong, 0, sizeof wrong);
    wrong.cbSize = 20;
    SetLastError(77);
    ok = ShellExecuteExW(&wrong);
    e = GetLastError();
    printf("a wrong size: %d, error %lu, instance %d\n", ok, e, (int)(INT_PTR)wrong.hInstApp);

    r = (int)(INT_PTR)ShellExecuteW(NULL, NULL, L"C:\\no such folder\\x.exe", NULL, NULL, SW_HIDE);
    printf("ShellExecuteW, missing: %d\n", r);
    find("itself", self);
    find("a missing file", L"no such file.txt");
    identity();
    return 0;
}
