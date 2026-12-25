/* The shell's streams, over memory (SHCreateMemStream) and over a file
   (SHCreateStreamOnFile, ...Ex): reading, writing, places beyond the ends,
   sizes, clones, and what each opening mode does. */
// libs: shlwapi ole32 uuid
#define COBJMACROS
#include <windows.h>
#include <objbase.h>
#include <shlwapi.h>
#include <stdio.h>
#include <string.h>

static wchar_t file[MAX_PATH];

static void stat(IStream *s)
{
    STATSTG t;
    HRESULT h;
    memset(&t, 0, sizeof t);
    h = IStream_Stat(s, &t, STATFLAG_DEFAULT);
    printf("  stat %08lx: type %lu, size %lu, mode %lx, named: %d, times: %d\n", h, t.type, (unsigned long)t.cbSize.QuadPart, t.grfMode,
           t.pwcsName ? wcscmp(t.pwcsName, wcsrchr(file, '\\') + 1) == 0 : -1, t.mtime.dwHighDateTime != 0);
    CoTaskMemFree(t.pwcsName);
    memset(&t, 0, sizeof t);
    IStream_Stat(s, &t, STATFLAG_NONAME);
    printf("  without a name: %d\n", t.pwcsName == NULL);
}

static void read(IStream *s, ULONG n)
{
    char text[32] = "";
    ULONG got = 99;
    HRESULT h = s->lpVtbl->Read(s, text, n, &got);
    printf("  read %lu: %08lx %lu [%.*s]\n", n, h, got, (int)(got < 32 ? got : 0), text);
}

static void seek(IStream *s, int offset, DWORD origin)
{
    LARGE_INTEGER o;
    ULARGE_INTEGER at;
    HRESULT h;
    o.QuadPart = offset;
    at.QuadPart = 77;
    h = IStream_Seek(s, o, origin, &at);
    printf("  seek %d from %lu: %08lx", offset, origin, h);
    if (h == S_OK)
        printf(" %lu", (unsigned long)at.QuadPart);
    printf("\n");
}

static void work(IStream *s)
{
    static const IID *const ids[] = {&IID_IUnknown, &IID_ISequentialStream, &IID_IStream, &IID_IStorage};
    ULARGE_INTEGER n, got, put;
    IStream *other = NULL;
    IUnknown *face;
    ULONG wrote = 99;
    HRESULT h;
    int i;
    stat(s);
    read(s, 3);
    read(s, 20);
    read(s, 20);
    read(s, 0);
    seek(s, -2, STREAM_SEEK_END);
    seek(s, -1, STREAM_SEEK_SET);
    seek(s, 0, 7);
    seek(s, 100, STREAM_SEEK_SET);
    read(s, 3);
    seek(s, 12, STREAM_SEEK_SET);
    h = s->lpVtbl->Write(s, "XYZ", 3, &wrote);
    printf("  write: %08lx %lu\n", h, wrote);
    stat(s);
    n.QuadPart = 5;
    printf("  shorter: %08lx\n", IStream_SetSize(s, n));
    seek(s, 0, STREAM_SEEK_CUR);
    n.QuadPart = 9;
    printf("  longer: %08lx\n", IStream_SetSize(s, n));
    stat(s);
    seek(s, 3, STREAM_SEEK_SET);
    h = IStream_Clone(s, &other);
    printf("  clone: %08lx, null: %d\n", h, other == NULL);
    if (other) {
        seek(other, 0, STREAM_SEEK_CUR);
        other->lpVtbl->Write(other, "!", 1, NULL);
        read(s, 2);
        IStream_Release(other);
    }
    for (i = 0; i < 4; i++) {
        h = IStream_QueryInterface(s, ids[i], (void **)&face);
        printf("  interface %d: %08lx\n", i, h);
        if (h == S_OK)
            IUnknown_Release(face);
    }
    other = SHCreateMemStream((const BYTE *)"copied", 6);
    n.QuadPart = 100;
    got.QuadPart = put.QuadPart = 77;
    h = IStream_CopyTo(other, s, n, &got, &put);
    printf("  copy to it: %08lx %lu %lu\n", h, (unsigned long)got.QuadPart, (unsigned long)put.QuadPart);
    IStream_Release(other);
    printf("  commit %08lx, ", IStream_Commit(s, 0));
    printf("revert %08lx\n", IStream_Revert(s));
    printf("  released: %lu\n", IStream_Release(s));
}

static void open(const char *what, const wchar_t *name, DWORD mode, BOOL create)
{
    IStream *s = (IStream *)(ULONG_PTR)1;
    HRESULT h = SHCreateStreamOnFileEx(name, mode, FILE_ATTRIBUTE_NORMAL, create, NULL, &s);
    printf("%s, mode %lx, make: %d: %08lx, null: %d\n", what, mode, create, h, s == NULL);
    if (h == S_OK) {
        stat(s);
        IStream_Release(s);
    }
    s = (IStream *)(ULONG_PTR)1;
    h = SHCreateStreamOnFileW(name, mode, &s);
    printf("  the older way: %08lx, null: %d\n", h, s == NULL);
    if (h == S_OK)
        IStream_Release(s);
}

int main(void)
{
    char narrow[MAX_PATH];
    IStream *s;
    ULONG wrote = 99;
    HRESULT h;
    HANDLE f;
    DWORD n;
    wchar_t *dot;
    setvbuf(stdout, NULL, _IONBF, 0);
    GetModuleFileNameW(NULL, file, MAX_PATH);
    dot = wcsrchr(file, '.');
    lstrcpyW(dot ? dot : file + lstrlenW(file), L"-stream.txt");
    DeleteFileW(file);

    printf("== memory\n");
    work(SHCreateMemStream((const BYTE *)"0123456789", 10));
    s = SHCreateMemStream(NULL, 0);
    printf("empty: %d\n", s != NULL);
    stat(s);
    read(s, 1);
    IStream_Release(s);

    printf("== files\n");
    open("missing", file, STGM_READ, FALSE);
    open("missing, made", file, STGM_READWRITE, TRUE);
    open("there, to be made", file, STGM_READWRITE, TRUE);
    f = CreateFileW(file, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    WriteFile(f, "0123456789", 10, &n, NULL);
    CloseHandle(f);
    open("there", file, STGM_READ, FALSE);
    open("there", file, STGM_READWRITE | STGM_SHARE_DENY_WRITE, FALSE);
    open("no name", L"", STGM_READ, FALSE);
    h = SHCreateStreamOnFileW(file, 4, &s);
    printf("a mode that is none: %08lx\n", h);
    SHCreateStreamOnFileEx(file, STGM_READWRITE, 0, FALSE, NULL, &s);
    work(s);
    WideCharToMultiByte(CP_ACP, 0, file, -1, narrow, MAX_PATH, NULL, NULL);
    h = SHCreateStreamOnFileA(narrow, STGM_READ, &s);
    printf("ANSI: %08lx\n", h);
    h = s->lpVtbl->Write(s, "x", 1, &wrote);
    printf("write to one for reading: %08lx\n", h);
    IStream_Release(s);
    open("there, anew", file, STGM_CREATE | STGM_READWRITE, FALSE);
    DeleteFileW(file);
    return 0;
}
