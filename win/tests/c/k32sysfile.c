/* The system's DLLs as files: there, readable, not to be changed, and with a
 * version. */
// libs: kernel32 version
#include <windows.h>
#include <stdio.h>
#include <string.h>

static char path[MAX_PATH];

static void named(const char *name)
{
    GetSystemDirectoryA(path, MAX_PATH);
    strcat(path, "\\");
    strcat(path, name);
}

static void open_for(const char *what, DWORD access, DWORD how)
{
    HANDLE h;
    DWORD e;
    SetLastError(77);
    h = CreateFileA(path, access, FILE_SHARE_READ | FILE_SHARE_DELETE, NULL, how, 0, NULL);
    e = GetLastError();
    printf("%s: %d, %lu\n", what, h != INVALID_HANDLE_VALUE, e);
    if (h != INVALID_HANDLE_VALUE)
        CloseHandle(h);
}

static void there(const char *name)
{
    DWORD a, e;
    named(name);
    SetLastError(77);
    a = GetFileAttributesA(path);
    e = GetLastError();
    printf("%s: %s, %lu\n", name, a == INVALID_FILE_ATTRIBUTES ? "none" : a & FILE_ATTRIBUTE_DIRECTORY ? "folder" : "file", e);
}

/* Whether the version of `name` has a text for `key`. */
static int has(const BYTE *block, const char *key)
{
    char where[100], *text;
    WORD *language;
    UINT n;
    if (!VerQueryValueA(block, "\\VarFileInfo\\Translation", (void **)&language, &n) || n < 4)
        return 0;
    sprintf(where, "\\StringFileInfo\\%04x%04x\\%s", language[0], language[1], key);
    return VerQueryValueA(block, where, (void **)&text, &n) && n > 1 && text[0];
}

static void version(const char *name)
{
    static const char *const keys[] = {"CompanyName", "FileDescription", "FileVersion", "ProductName", "ProductVersion", "OriginalFilename", "Nothing"};
    static BYTE block[16384];
    VS_FIXEDFILEINFO *fixed;
    DWORD handle = 9, size, e, i;
    UINT n;
    SetLastError(77);
    size = GetFileVersionInfoSizeA(name, &handle);
    e = GetLastError();
    printf("version of %s: %d, handle %lu, %lu\n", strrchr(name, '\\') ? strrchr(name, '\\') + 1 : name, size != 0, handle, e);
    if (!size || size > sizeof block || !GetFileVersionInfoA(name, 0, size, block))
        return;
    if (VerQueryValueA(block, "\\", (void **)&fixed, &n))
        printf("  %u bytes, signature %lx, file %lu.%lu, product %lu, type %lu\n", n, fixed->dwSignature, fixed->dwFileVersionMS >> 16, fixed->dwFileVersionMS & 0xFFFF,
               fixed->dwProductVersionMS >> 16, fixed->dwFileType);
    printf(" ");
    for (i = 0; i < 7; i++)
        printf(" %s %d", keys[i], has(block, keys[i]));
    printf("\n");
}

int main(void)
{
    static const char *const names[] = {"kernel32.dll", "KERNEL32.DLL", "user32.dll", "ucrtbase.dll", "xinput1_4.dll", "dsound.dll", "opengl32.dll", "opnone.dll", "opnone\\kernel32.dll",
                                        "kernel32.dll\\x"};
    char buffer[MAX_PATH], *part;
    BYTE head[4096], *view;
    LARGE_INTEGER size;
    HANDLE h, m;
    DWORD n = 0, e, r;
    int i;

    for (i = 0; i < 10; i++)
        there(names[i]);

    named("kernel32.dll");
    open_for("to read", GENERIC_READ, OPEN_EXISTING);
    open_for("for its attributes", 0, OPEN_EXISTING);
    open_for("to write", GENERIC_WRITE, OPEN_EXISTING);
    open_for("to delete", DELETE, OPEN_EXISTING);
    open_for("as a new one", GENERIC_READ, CREATE_NEW);
    SetLastError(77);
    r = DeleteFileA(path);
    e = GetLastError();
    printf("deleted: %lu, %lu\n", r, e);

    h = CreateFileA(path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    r = GetFileSizeEx(h, &size) && size.QuadPart > 4096;
    printf("a size: %lu\n", r);
    r = ReadFile(h, head, sizeof head, &n, NULL);
    printf("read: %lu, %lu bytes, %c%c\n", r, n, head[0], head[1]);
    SetFilePointerEx(h, size, NULL, FILE_BEGIN);
    r = ReadFile(h, head, sizeof head, &n, NULL);
    printf("at the end: %lu, %lu bytes\n", r, n);
    m = CreateFileMappingA(h, NULL, PAGE_READONLY, 0, 0, NULL);
    view = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0);
    printf("mapped: %d, %d\n", m != NULL, view && !memcmp(view, "MZ", 2));
    if (view) {
        IMAGE_NT_HEADERS64 *nt = (IMAGE_NT_HEADERS64 *)(view + ((IMAGE_DOS_HEADER *)view)->e_lfanew);
        printf("a DLL: %d, %x\n", nt->FileHeader.Characteristics & IMAGE_FILE_DLL ? 1 : 0, nt->FileHeader.Machine);
        UnmapViewOfFile(view);
    }
    CloseHandle(m);
    CloseHandle(h);

    r = SearchPathA(NULL, "kernel32", ".dll", MAX_PATH, buffer, &part);
    printf("found: %d, %s\n", r != 0, r ? part : "");
    version(path);
    version("user32.dll");
    named("opnone.dll");
    version(path);
    return 0;
}
