/* When a file is marked for archiving: at once when its size is set; when the
 * handle that wrote is flushed or closed; never for its pages, and not if the
 * attributes were set in between. */
#define _CRT_SECURE_NO_WARNINGS
#include <stdio.h>
#include <string.h>
#include <windows.h>

static const char NAME[] = "k32arc.tmp";
static HANDLE file;

/* A closed file of eight bytes without the mark, opened again. */
static void fresh(void)
{
    DWORD n;
    file = CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 7, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(file, "abcdefgh", 8, &n, NULL);
    CloseHandle(file);
    SetFileAttributesA(NAME, FILE_ATTRIBUTE_NORMAL);
    file = CreateFileA(NAME, GENERIC_READ | GENERIC_WRITE, 7, NULL, OPEN_EXISTING, 0, NULL);
}

/* The attributes now, by name and by handle, and once the handle is closed. */
static void show(const char *what)
{
    BY_HANDLE_FILE_INFORMATION i;
    DWORD path = GetFileAttributesA(NAME);
    memset(&i, 0, sizeof i);
    GetFileInformationByHandle(file, &i);
    CloseHandle(file);
    printf("%s: %lx, %lx, closed %lx\n", what, path, i.dwFileAttributes, GetFileAttributesA(NAME));
}

static void writes(DWORD at)
{
    DWORD n;
    SetFilePointer(file, at, NULL, FILE_BEGIN);
    WriteFile(file, "abc", 3, &n, NULL);
}

static void size(DWORD bytes)
{
    SetFilePointer(file, bytes, NULL, FILE_BEGIN);
    SetEndOfFile(file);
}

static void normal(void)
{
    FILE_BASIC_INFO b;
    memset(&b, 0, sizeof b);
    b.FileAttributes = FILE_ATTRIBUTE_NORMAL;
    SetFileInformationByHandle(file, FileBasicInfo, &b, sizeof b);
}

int main(void)
{
    static const DWORD sizes[] = {4, 40, 8};
    FILE_BASIC_INFO time;
    HANDLE map;
    char *view, what[16];
    int i;

    fresh();
    show("nothing");
    fresh();
    writes(0);
    show("write inside");
    fresh();
    writes(8);
    show("write behind");
    fresh();
    writes(0);
    FlushFileBuffers(file);
    show("write, flush");
    fresh();
    writes(0);
    normal();
    show("write, normal");
    for (i = 0; i < 3; i++) {
        fresh();
        size(sizes[i]);
        sprintf(what, "size %lu", sizes[i]);
        show(what);
    }
    fresh();
    size(4);
    normal();
    show("size, normal");
    fresh();
    map = CreateFileMappingA(file, NULL, PAGE_READWRITE, 0, 0, NULL);
    view = MapViewOfFile(map, FILE_MAP_WRITE, 0, 0, 0);
    view[0] = 'x';
    FlushViewOfFile(view, 0);
    UnmapViewOfFile(view);
    CloseHandle(map);
    show("mapped");
    fresh();
    memset(&time, 0, sizeof time);
    time.LastWriteTime.QuadPart = 0x01D0000000000000;
    SetFileInformationByHandle(file, FileBasicInfo, &time, sizeof time);
    show("time");
    DeleteFileA(NAME);
    return 0;
}
