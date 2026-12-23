/* GetTempFileNameW and GetTempFileNameA: how a name is made from the
   folder, the prefix and the number, which folders and prefixes fail and
   with what, what a failure leaves in the buffer, and that a number of 0
   makes a new empty file; then temporary files in the folder TEMP names,
   made, written, read and deleted. The numbers the system picks are not
   printed, only whether the name is made of the number returned. */
#include <windows.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

/* A name with the number the system picked shown as <n>. */
static void show(const char *name, UINT number)
{
    char hex[16], *at;
    sprintf(hex, "%X.tmp", number);
    at = number ? strstr(name, hex) : NULL;
    if (at && strlen(at) == strlen(hex))
        printf("'%.*s<n>.tmp'", (int)(at - name), name);
    else
        printf("'%s'", name);
}

static void ansi(const char *what, const char *dir, const char *prefix, UINT unique)
{
    char out[MAX_PATH] = "untouched";
    SetLastError(1234);
    UINT r = GetTempFileNameA(dir, prefix, unique, out);
    DWORD e = GetLastError();
    BOOL picked = (unique & 0xFFFF) == 0;
    printf("A %s, %#x: ", what, unique);
    if (picked)
        printf("%s", r ? "a number" : "0");
    else
        printf("%#x", r);
    printf(", error %lu, ", e);
    show(out, picked ? r : 0);
    if (r) {
        WIN32_FILE_ATTRIBUTE_DATA d;
        if (GetFileAttributesExA(out, GetFileExInfoStandard, &d))
            printf(", a file of %lu bytes, attributes %#lx, deleted %d", d.nFileSizeLow, d.dwFileAttributes, DeleteFileA(out));
        else
            printf(", no file");
    }
    printf("\n");
}

/* The whole buffer: 0 for a NUL, up to the last unit written. */
static void wide(const char *what, const WCHAR *dir, const WCHAR *prefix, UINT unique)
{
    WCHAR out[MAX_PATH + 8];
    int n = MAX_PATH + 8;
    wmemset(out, L'#', MAX_PATH + 8);
    SetLastError(1234);
    UINT r = GetTempFileNameW(dir, prefix, unique, out);
    DWORD e = GetLastError();
    BOOL picked = (unique & 0xFFFF) == 0;
    printf("W %s, %#x: ", what, unique);
    if (picked)
        printf("%s", r ? "a number" : "0");
    else
        printf("%#x", r);
    printf(", error %lu, ", e);
    while (n && out[n - 1] == L'#')
        n--;
    if (picked && n > 5 && !wcscmp(out + n - 5, L".tmp")) {
        /* Without the number: up to the prefix, all three letters here. */
        printf("a name: ");
        n = (int)(wcsrchr(out, L'\\') - out) + 4;
    } else
        printf("%d units: ", n);
    for (int i = 0; i < n; i++) {
        if (i == 30 && n > 60) {
            printf("...");
            i = n - 20;
        }
        if (out[i] == 0)
            putchar('0');
        else if (out[i] < 127)
            putchar((int)out[i]);
        else
            printf("<%04x>", out[i]);
    }
    printf("\n");
    if (r && picked)
        DeleteFileW(out);
}

static void names(void)
{
    printf("== names\n");
    ansi("a folder", "work", "abc", 1);
    ansi("a folder", "work", "abc", 0x1234);
    ansi("a folder", "work", "abc", 0xBEEF);
    ansi("a folder", "work", "abc", 0xFFFFFFFF);
    ansi("a folder", "work", "abc", 0x12340056);
    ansi("a folder", "work", "abc", 0);
    ansi("a folder", "work", "abc", 0x10000);
    ansi("a backslash", "work\\", "abc", 1);
    ansi("a backslash", "work\\", "abc", 0);
    ansi("two backslashes", "work\\\\", "abc", 1);
    ansi("a dot at the end", "work.", "abc", 0);
    ansi("a slash", "work/", "abc", 1);
    ansi("a slash", "work/", "abc", 0);
    ansi("this folder", ".", "abc", 0);
    ansi("the one above", "work\\..", "abc", 1);
    ansi("a drive", "C:", "abc", 1);
    ansi("a root", "C:\\", "abc", 1);
    ansi("a long prefix", "work", "abcdef", 1);
    ansi("a long prefix", "work", "abcdef", 0);
    ansi("a short prefix", "work", "a", 1);
    ansi("no prefix", "work", "", 1);
    ansi("no prefix", "work", "", 0);
    ansi("a NULL prefix", "work", NULL, 1);
    ansi("a NULL prefix", "work", NULL, 0);
    ansi("dots", "work", "...", 0);
    wide("other letters", L"work", L"\x4e00\x4e01\x4e02\x4e03", 1);
    wide("other letters", L"work", L"\x4e00\x4e01\x4e02\x4e03", 0);
    wide("a folder", L"work", L"abc", 0xBEEF);
    wide("a NULL prefix", L"work", NULL, 1);
}

static void errors(void)
{
    printf("== errors\n");
    CloseHandle(CreateFileA("plain", GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));
    ansi("a missing folder", "nowhere", "abc", 0);
    ansi("a missing folder", "nowhere", "abc", 1);
    ansi("a missing folder on the way", "nowhere\\deep", "abc", 0);
    ansi("a file", "plain", "abc", 0);
    ansi("a file", "plain", "abc", 1);
    ansi("a file, backslash", "plain\\", "abc", 0);
    ansi("below a file", "plain\\x", "abc", 0);
    ansi("a wrong folder", "wo?rk", "abc", 0);
    ansi("a wrong prefix", "work", "a?b", 1);
    ansi("a wrong prefix", "work", "a?b", 0);
    ansi("a wrong prefix", "work", "<b>", 0);
    ansi("a path as prefix", "work", "a\\b", 3);
    ansi("a path as prefix", "work", "a\\b", 0);
    ansi("no folder", "", "abc", 1);
    ansi("a space", " ", "abc", 1);
    ansi("a NULL folder", NULL, "abc", 1);
    ansi("a missing drive", "Q:\\", "abc", 1);
    wide("a missing folder", L"nowhere", L"abc", 0);
    wide("a missing folder, backslash", L"nowhere\\", L"abc", 0);
    wide("a missing folder, two", L"nowhere\\\\", L"abc", 0);
    wide("a missing folder on the way", L"nowhere\\deep", L"abc", 1);
    wide("a file", L"plain", L"abc", 0);
    wide("a wrong folder", L"wo*k", L"abc", 0);
    wide("a wrong prefix", L"work", L"a?b", 0);
    wide("a NULL folder", NULL, L"abc", 1);
    wide("a missing drive", L"Q:\\", L"abc", 0);
    DeleteFileA("plain");
}

/* The longest folder that leaves room for a name. */
static void lengths(void)
{
    printf("== lengths\n");
    for (int n = 245; n <= 250; n++) {
        WCHAR dir[300];
        char what[40];
        wmemset(dir, L'd', n);
        wmemcpy(dir, L"C:\\", 3);
        dir[n] = 0;
        sprintf(what, "%d", n);
        wide(what, dir, L"abc", 1);
        dir[n - 1] = L'\\';
        sprintf(what, "%d, backslash", n);
        wide(what, dir, L"abc", 0);
    }
}

/* Names that are taken, by files and by folders, are passed over. */
static void taken(void)
{
    enum { MANY = 200 };
    char name[MAX_PATH], got[MAX_PATH];
    printf("== taken names\n");
    for (int folders = 0; folders < 2; folders++) {
        DWORD from = GetTickCount();
        for (int i = 0; i < MANY; i++) {
            sprintf(name, "work\\has%X.tmp", (unsigned)(from + i) & 0xFFFF);
            if (folders)
                CreateDirectoryA(name, NULL);
            else
                CloseHandle(CreateFileA(name, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL));
        }
        for (int k = 0; k < 3; k++) {
            UINT r = GetTempFileNameA("work", "has", 0, got);
            DWORD e = GetLastError();
            printf("%s: %d, error %lu, not one of them: %d\n", folders ? "folders" : "files", r != 0, e, ((r - from) & 0xFFFF) >= MANY);
            DeleteFileA(got);
        }
        for (int i = 0; i < MANY; i++) {
            sprintf(name, "work\\has%X.tmp", (unsigned)(from + i) & 0xFFFF);
            if (folders)
                RemoveDirectoryA(name);
            else
                DeleteFileA(name);
        }
    }
}

/* Files in the folder for temporary files: each new, empty, its own. */
#define THREADS 4
#define EACH 25
static char made[THREADS][EACH][MAX_PATH];
static char temp[MAX_PATH];

static DWORD WINAPI maker(void *arg)
{
    int t = (int)(INT_PTR)arg, good = 0;
    for (int i = 0; i < EACH; i++) {
        DWORD n = 0;
        if (!GetTempFileNameA(temp, "opt", 0, made[t][i]))
            continue;
        HANDLE f = CreateFileA(made[t][i], GENERIC_WRITE, 0, NULL, OPEN_EXISTING, 0, NULL);
        good += f != INVALID_HANDLE_VALUE && GetFileSize(f, NULL) == 0 && WriteFile(f, made[t][i], (DWORD)strlen(made[t][i]), &n, NULL) && n == strlen(made[t][i]);
        CloseHandle(f);
    }
    return good;
}

static void temporary(void)
{
    HANDLE thread[THREADS];
    int good = 0, whole = 0, deleted = 0, gone = 0;
    printf("== the folder for temporary files\n");
    DWORD n = GetTempPathA(sizeof temp, temp);
    DWORD a = GetFileAttributesA(temp);
    printf("there: %d, a folder: %d\n", n != 0, a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY) != 0);
    for (int t = 0; t < THREADS; t++)
        thread[t] = CreateThread(NULL, 0, maker, (void *)(INT_PTR)t, 0, NULL);
    for (int t = 0; t < THREADS; t++) {
        DWORD code = 0;
        WaitForSingleObject(thread[t], INFINITE);
        GetExitCodeThread(thread[t], &code);
        CloseHandle(thread[t]);
        good += code;
    }
    for (int t = 0; t < THREADS; t++)
        for (int i = 0; i < EACH; i++) {
            char text[MAX_PATH] = "";
            DWORD got = 0;
            HANDLE f = CreateFileA(made[t][i], GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
            ReadFile(f, text, sizeof text - 1, &got, NULL);
            CloseHandle(f);
            whole += got != 0 && !strcmp(text, made[t][i]) && !strncmp(text, temp, n) && !strncmp(text + n, "opt", 3);
            deleted += DeleteFileA(made[t][i]);
            gone += GetFileAttributesA(made[t][i]) == INVALID_FILE_ATTRIBUTES;
        }
    printf("made and written %d, read back %d, deleted %d, gone %d of %d\n", good, whole, deleted, gone, THREADS * EACH);
}

int main(void)
{
    char here[MAX_PATH], *stem;
    setvbuf(stdout, NULL, _IONBF, 0);
    GetModuleFileNameA(NULL, here, MAX_PATH);
    stem = strrchr(here, '\\') ? strrchr(here, '\\') + 1 : here;
    strcat(stem, ".dir");
    CreateDirectoryA(stem, NULL);
    if (!SetCurrentDirectoryA(stem) || !CreateDirectoryA("work", NULL)) {
        printf("no directory to work in\n");
        return 1;
    }
    names();
    errors();
    lengths();
    taken();
    temporary();
    printf("left empty: %d", RemoveDirectoryA("work"));
    SetCurrentDirectoryA("..");
    printf(" %d\n", RemoveDirectoryA(stem));
    return 0;
}
