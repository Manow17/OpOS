/* Files mapped into memory: what a view of a file holds, its VirtualQuery
   answers, coherence with ReadFile and WriteFile in both directions and
   between mappings, FlushViewOfFile, the file growing to the mapping's
   size, writes reaching the file after the view is unmapped and the
   handles closed, copy-on-write views, views at an offset, the file's
   size rules while mapped, the access the file handle must have, the
   errors of creating a mapping from something else, and the file staying
   open in the mapping (deleting it, its share access), opens that would
   truncate a mapped file, the protection each view access gives, a
   read-only view made copy-on-write, and flushes of impossible sizes. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

static const char *name = "filemap.bin";

static void query(const char *what, void *base, void *at)
{
    MEMORY_BASIC_INFORMATION m;
    SIZE_T n = VirtualQuery(at, &m, sizeof m);
    DWORD e = GetLastError();
    if (!n) {
        printf("  query %s: failed, error %lu\n", what, e);
        return;
    }
    if (m.State == MEM_FREE) {
        printf("  query %s: free\n", what);
        return;
    }
    printf("  query %s: base %+lld allocation base %+lld allocation protect %#lx size %#llx state %#lx protect %#lx type %#lx\n", what,
           (long long)((char *)m.BaseAddress - (char *)base), (long long)((char *)m.AllocationBase - (char *)base), m.AllocationProtect,
           (unsigned long long)m.RegionSize, m.State, m.Protect, m.Type);
}

static HANDLE create(HANDLE f, DWORD protect, DWORD low)
{
    SetLastError(1234);
    HANDLE h = CreateFileMappingA(f, NULL, protect, 0, low, NULL);
    DWORD e = GetLastError();
    printf("CreateFileMapping(protect %#lx, size %#lx): %s, error %lu\n", protect, low, h ? "handle" : "NULL", e);
    return h;
}

static char *map(HANDLE h, DWORD access, DWORD offset, SIZE_T size)
{
    char *p = MapViewOfFile(h, access, 0, offset, size);
    DWORD e = GetLastError();
    if (p)
        printf("MapViewOfFile(access %#lx, offset %#lx, size %#llx): view\n", access, offset, (unsigned long long)size);
    else
        printf("MapViewOfFile(access %#lx, offset %#lx, size %#llx): NULL, error %lu\n", access, offset, (unsigned long long)size, e);
    return p;
}

static HANDLE open_file(DWORD access, DWORD share, DWORD disposition)
{
    HANDLE f = CreateFileA(name, access, share, NULL, disposition, 0, NULL);
    DWORD e = GetLastError();
    if (f == INVALID_HANDLE_VALUE)
        printf("CreateFile(%#lx, share %#lx): error %lu\n", access, share, e);
    return f;
}

#define SHARE_ALL (FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)

static void read_at(HANDLE f, DWORD at, DWORD n, char *out)
{
    SetFilePointer(f, at, NULL, FILE_BEGIN);
    DWORD got = 0;
    BOOL ok = ReadFile(f, out, n, &got, NULL);
    DWORD e = GetLastError();
    if (!ok || got != n)
        printf("ReadFile(%lu at %lu): %s, error %lu, read %lu\n", n, at, ok ? "ok" : "failed", ok ? 0 : e, got);
}

static void write_at(HANDLE f, DWORD at, const void *data, DWORD n)
{
    SetFilePointer(f, at, NULL, FILE_BEGIN);
    DWORD put = 0;
    BOOL ok = WriteFile(f, data, n, &put, NULL);
    DWORD e = GetLastError();
    if (!ok || put != n)
        printf("WriteFile(%lu at %lu): %s, error %lu, written %lu\n", n, at, ok ? "ok" : "failed", ok ? 0 : e, put);
}

static void set_end(const char *what, HANDLE f, DWORD at)
{
    SetFilePointer(f, at, NULL, FILE_BEGIN);
    BOOL ok = SetEndOfFile(f);
    DWORD e = GetLastError();
    printf("SetEndOfFile(%s, %lu): %s, error %lu, size %lu\n", what, at, ok ? "ok" : "failed", ok ? 0 : e, GetFileSize(f, NULL));
}

static void open_truncating(DWORD disposition, const char *what)
{
    HANDLE g = CreateFileA(name, GENERIC_READ | GENERIC_WRITE, SHARE_ALL, NULL, disposition, 0, NULL);
    DWORD e = GetLastError();
    printf("CreateFile(%s, %s): %s, error %lu\n", disposition == CREATE_ALWAYS ? "CREATE_ALWAYS" : "TRUNCATE_EXISTING", what,
           g == INVALID_HANDLE_VALUE ? "failed" : "ok", g == INVALID_HANDLE_VALUE ? e : 0);
    if (g != INVALID_HANDLE_VALUE)
        CloseHandle(g);
}

static void result(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    if (ok)
        printf("%s: ok\n", what);
    else
        printf("%s: failed, error %lu\n", what, e);
}

static char data[0x30000], buf[0x30000];

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    for (int i = 0; i < (int)sizeof data; i++)
        data[i] = (char)(i * 7 + 1);
    DeleteFileA(name);

    /* An empty file. */
    printf("-- sizes\n");
    HANDLE f = open_file(GENERIC_READ | GENERIC_WRITE, SHARE_ALL, CREATE_ALWAYS);
    create(f, PAGE_READWRITE, 0);
    create(f, PAGE_READONLY, 0);
    create(f, PAGE_READONLY, 0x1000);
    create(f, PAGE_WRITECOPY, 0x1000);
    printf("size %lu\n", GetFileSize(f, NULL));
    HANDLE m = create(f, PAGE_READWRITE, 0x3000);
    printf("size after a read-write mapping of 0x3000: %#lx\n", GetFileSize(f, NULL));
    CloseHandle(m);
    printf("size after closing it: %#lx\n", GetFileSize(f, NULL));
    read_at(f, 0, 0x3000, buf);
    printf("the new bytes are zeros: %d\n", buf[0] == 0 && buf[0x1800] == 0 && buf[0x2fff] == 0);

    /* A view of a 10000-byte file. */
    printf("-- contents\n");
    set_end("empty", f, 0);
    write_at(f, 0, data, 10000);
    m = create(f, PAGE_READONLY, 0);
    char *v = map(m, FILE_MAP_READ, 0, 0);
    query("v", v, v);
    query("v+0x2000", v, v + 0x2000);
    query("v+0x3000", v, v + 0x3000);
    printf("the view holds the file: %d, past its end: %d %d\n", memcmp(v, data, 10000) == 0, v[10000], v[0x2fff]);
    map(m, FILE_MAP_WRITE, 0, 0);
    map(m, FILE_MAP_READ, 0, 0x3000);
    map(m, FILE_MAP_READ, 0, 10001);
    char *exact = map(m, FILE_MAP_READ, 0, 10000);
    query("exact", exact, exact);
    char *c = map(m, FILE_MAP_COPY, 0, 0);
    c[5] = 'Z';
    printf("copy-on-write: c[5] %c v[5] %d\n", c[5], v[5]);
    query("c", c, c);
    UnmapViewOfFile(c);
    UnmapViewOfFile(exact);
    UnmapViewOfFile(v);
    CloseHandle(m);
    read_at(f, 5, 1, buf);
    printf("the file after the copy was written: %d\n", buf[0]);

    /* Coherence. */
    printf("-- coherence\n");
    m = create(f, PAGE_READWRITE, 0);
    char *w = map(m, FILE_MAP_WRITE, 0, 0);
    char *w2 = map(m, FILE_MAP_READ, 0, 0);
    HANDLE m2 = create(f, PAGE_READWRITE, 0);
    char *w3 = map(m2, FILE_MAP_WRITE, 0, 0);
    query("w", w, w);
    memcpy(w + 100, "through the view", 16);
    read_at(f, 100, 16, buf);
    printf("ReadFile after a write through the view: [%.16s]\n", buf);
    printf("the other view: [%.16s], the other mapping: [%.16s]\n", w2 + 100, w3 + 100);
    write_at(f, 200, "through WriteFile", 17);
    printf("the views after WriteFile: [%.17s] [%.17s]\n", w + 200, w3 + 200);
    memcpy(w3 + 9990, "tail", 4);
    w[10010] = 'X';
    w[0x2fff] = 'Y';
    read_at(f, 9990, 10, buf);
    printf("ReadFile at the end: [%.4s] %d\n", buf, buf[9]);
    result("FlushViewOfFile(w)", FlushViewOfFile(w, 0));
    printf("size %lu\n", GetFileSize(f, NULL));
    result("FlushViewOfFile(w+0x2000, past the end)", FlushViewOfFile(w + 0x2000, 0x2000));
    result("FlushViewOfFile(w+0x3000, after the end)", FlushViewOfFile(w + 0x3000, 0x100));
    result("FlushViewOfFile(w2, read-only view)", FlushViewOfFile(w2, 0x1000));

    /* The size of a mapped file. */
    printf("-- sizes while mapped\n");
    set_end("shrink", f, 5000);
    set_end("grow", f, 20000);
    printf("the view after growing: %d %d\n", w[10010], w[0x2fff]);
    read_at(f, 10010, 1, buf);
    printf("the file at 10010 after growing: %d\n", buf[0]);
    read_at(f, 0x2fff, 1, buf);
    printf("the file at 0x2fff after growing: %d\n", buf[0]);
    set_end("back to 10000", f, 10000);
    UnmapViewOfFile(w);
    UnmapViewOfFile(w2);
    UnmapViewOfFile(w3);
    CloseHandle(m);
    CloseHandle(m2);
    CloseHandle(f);
    f = open_file(GENERIC_READ, SHARE_ALL, OPEN_EXISTING);
    read_at(f, 0, 10000, buf);
    printf("opened again: [%.16s] [%.17s] [%.4s]\n", buf + 100, buf + 200, buf + 9990);
    CloseHandle(f);

    /* Written through a view, then the handles closed and the view
       unmapped: a new handle sees the bytes all along. */
    printf("-- after closing\n");
    f = open_file(GENERIC_READ | GENERIC_WRITE, SHARE_ALL, OPEN_EXISTING);
    m = create(f, PAGE_READWRITE, 0);
    w = map(m, FILE_MAP_WRITE, 0, 0);
    CloseHandle(m);
    CloseHandle(f);
    memcpy(w + 300, "written with no handle open", 27);
    f = open_file(GENERIC_READ, SHARE_ALL, OPEN_EXISTING);
    read_at(f, 300, 27, buf);
    printf("before unmapping: [%.27s]\n", buf);
    CloseHandle(f);
    result("UnmapViewOfFile", UnmapViewOfFile(w));
    f = open_file(GENERIC_READ, SHARE_ALL, OPEN_EXISTING);
    read_at(f, 300, 27, buf);
    printf("after unmapping: [%.27s]\n", buf);

    /* A read-only handle. */
    printf("-- handle access\n");
    create(f, PAGE_READWRITE, 0);
    m = create(f, PAGE_WRITECOPY, 0);
    c = map(m, FILE_MAP_COPY, 0, 0);
    query("c", c, c);
    c[0] = 'C';
    query("c after a write", c, c);
    query("c+0x1000", c, c + 0x1000);
    map(m, FILE_MAP_WRITE, 0, 0);
    char *r = map(m, FILE_MAP_READ, 0, 0);
    printf("copy-on-write: c[0] %c r[0] %d\n", c[0], r[0]);
    result("FlushViewOfFile(c)", FlushViewOfFile(c, 0));
    UnmapViewOfFile(c);
    UnmapViewOfFile(r);
    CloseHandle(m);
    read_at(f, 0, 1, buf);
    printf("the file after the copy: %d\n", buf[0]);
    create(f, PAGE_READONLY, 0x10000);
    create(f, PAGE_WRITECOPY, 0x10000);
    create(f, PAGE_EXECUTE_READ, 0);
    CloseHandle(f);
    f = open_file(GENERIC_WRITE, SHARE_ALL, OPEN_EXISTING);
    create(f, PAGE_READONLY, 0);
    create(f, PAGE_READWRITE, 0);
    CloseHandle(f);
    f = open_file(GENERIC_READ | GENERIC_EXECUTE, SHARE_ALL, OPEN_EXISTING);
    m = create(f, PAGE_EXECUTE_READ, 0);
    char *x = map(m, FILE_MAP_READ | FILE_MAP_EXECUTE, 0, 0);
    if (x)
        query("x", x, x);
    map(m, FILE_MAP_WRITE, 0, 0);
    UnmapViewOfFile(x);
    CloseHandle(m);
    CloseHandle(f);

    /* Not a file. */
    printf("-- not a file\n");
    HANDLE ev = CreateEventA(NULL, FALSE, FALSE, NULL);
    create(ev, PAGE_READONLY, 0);
    CloseHandle(ev);
    HANDLE dir = CreateFileA(".", GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    create(dir, PAGE_READONLY, 0);
    create(dir, PAGE_READONLY, 0x1000);
    CloseHandle(dir);
    m = create(NULL, PAGE_READWRITE, 0x1000);
    if (m) {
        v = map(m, FILE_MAP_WRITE, 0, 0);
        query("memory", v, v);
        UnmapViewOfFile(v);
        CloseHandle(m);
    }

    /* Views at an offset into a larger file. */
    printf("-- offsets\n");
    f = open_file(GENERIC_READ | GENERIC_WRITE, SHARE_ALL, CREATE_ALWAYS);
    write_at(f, 0, data, 0x28000);
    m = create(f, PAGE_READWRITE, 0);
    map(m, FILE_MAP_READ, 0x1000, 0);
    map(m, FILE_MAP_READ, 0x30000, 0);
    map(m, FILE_MAP_READ, 0x20000, 0x9000);
    v = map(m, FILE_MAP_WRITE, 0x10000, 0);
    query("v", v, v);
    printf("the view holds the file from 0x10000: %d\n", memcmp(v, data + 0x10000, 0x18000) == 0);
    char *v2 = map(m, FILE_MAP_WRITE, 0x20000, 0x1000);
    query("v2", v2, v2);
    memcpy(v2 + 16, "second view", 11);
    printf("the first view sees the second: [%.11s]\n", v + 0x10010);
    read_at(f, 0x20010, 11, buf);
    printf("and so does ReadFile: [%.11s]\n", buf);
    /* ReadFile into a view of the same file, WriteFile from one, both on
       pages no view has touched yet. */
    char *v0 = map(m, FILE_MAP_WRITE, 0, 0x10000);
    read_at(f, 0x20000, 0x2000, v0 + 0x4000);
    printf("ReadFile into the view: [%.11s]\n", v0 + 0x4010);
    read_at(f, 0x4000, 0x2000, buf);
    printf("and the file has it: %d\n", memcmp(buf, v0 + 0x4000, 0x2000) == 0 && memcmp(buf + 0x10, "second view", 11) == 0);
    write_at(f, 0x100, v0 + 0x8010, 11);
    read_at(f, 0x100, 11, buf);
    printf("WriteFile from the view: %d\n", memcmp(buf, data + 0x8010, 11) == 0);
    UnmapViewOfFile(v0);
    write_at(f, 0x27ffe, "abcd", 4);
    printf("WriteFile past the end of the mapping: size %#lx, the view sees [%.2s] %d\n", GetFileSize(f, NULL), v + 0x17ffe, v[0x18000 - 1]);
    UnmapViewOfFile(v);
    UnmapViewOfFile(v2);
    CloseHandle(m);
    CloseHandle(f);

    /* The file stays open in the mapping. */
    printf("-- the mapping keeps the file\n");
    f = open_file(GENERIC_READ | GENERIC_WRITE, SHARE_ALL, OPEN_EXISTING);
    m = create(f, PAGE_READWRITE, 0);
    CloseHandle(f);
    result("DeleteFile(mapped)", DeleteFileA(name));
    v = map(m, FILE_MAP_WRITE, 0, 0);
    printf("a view after DeleteFile: %s\n", v ? "view" : "NULL");
    if (v)
        printf("v[0x20010] %c\n", v[0x20010]);
    UnmapViewOfFile(v);
    CloseHandle(m);
    f = CreateFileA(name, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    DWORD e = GetLastError();
    printf("after closing everything: %s, error %lu\n", f == INVALID_HANDLE_VALUE ? "gone" : "there", f == INVALID_HANDLE_VALUE ? e : 0);
    if (f != INVALID_HANDLE_VALUE)
        CloseHandle(f);

    f = open_file(GENERIC_READ | GENERIC_WRITE, SHARE_ALL, CREATE_ALWAYS);
    write_at(f, 0, data, 5000);
    m = create(f, PAGE_READWRITE, 0);
    CloseHandle(f);
    HANDLE g = CreateFileA(name, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    e = GetLastError();
    printf("opened sharing reads only while mapped: %s, error %lu\n", g == INVALID_HANDLE_VALUE ? "failed" : "ok", g == INVALID_HANDLE_VALUE ? e : 0);
    if (g != INVALID_HANDLE_VALUE)
        CloseHandle(g);
    CloseHandle(m);
    g = CreateFileA(name, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    e = GetLastError();
    printf("opened sharing reads only after closing the mapping: %s, error %lu\n", g == INVALID_HANDLE_VALUE ? "failed" : "ok", g == INVALID_HANDLE_VALUE ? e : 0);
    if (g != INVALID_HANDLE_VALUE)
        CloseHandle(g);

    /* A mapped file cannot be truncated by an open either: while a view
       or only the mapping exists, and with only a view left. */
    printf("-- truncating opens while mapped\n");
    f = open_file(GENERIC_READ | GENERIC_WRITE, SHARE_ALL, CREATE_ALWAYS);
    write_at(f, 0, data, 0x3000);
    m = create(f, PAGE_READWRITE, 0);
    v = map(m, FILE_MAP_WRITE, 0, 0);
    v[0x100] = 'Q';
    open_truncating(TRUNCATE_EXISTING, "a view");
    open_truncating(CREATE_ALWAYS, "a view");
    UnmapViewOfFile(v);
    open_truncating(CREATE_ALWAYS, "the mapping only");
    v = map(m, FILE_MAP_WRITE, 0, 0);
    CloseHandle(m);
    open_truncating(TRUNCATE_EXISTING, "a view only, the mapping closed");
    read_at(f, 0x100, 1, buf);
    printf("size %#lx, byte 0x100 %c\n", GetFileSize(f, NULL), buf[0]);
    UnmapViewOfFile(v);
    CloseHandle(f);

    /* The protection each access value gives a view; a read-only view
       made copy-on-write; flushes of sizes past the user address space. */
    printf("-- view access values\n");
    m = CreateFileMappingA(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 0x10000, NULL);
    v = map(m, 0, 0, 0);
    if (v) {
        query("access 0", v, v);
        UnmapViewOfFile(v);
    }
    v = map(m, FILE_MAP_READ | FILE_MAP_COPY, 0, 0);
    if (v) {
        query("read | copy", v, v);
        UnmapViewOfFile(v);
    }
    w = map(m, FILE_MAP_WRITE, 0, 0);
    r = map(m, FILE_MAP_READ, 0, 0);
    w[0] = 3;
    DWORD old = 0;
    BOOL ok = VirtualProtect(r, 0x1000, PAGE_READWRITE, &old);
    e = GetLastError();
    printf("VirtualProtect(read view, PAGE_READWRITE): %s, error %lu\n", ok ? "ok" : "failed", ok ? 0 : e);
    ok = VirtualProtect(r, 0x1000, PAGE_WRITECOPY, &old);
    e = GetLastError();
    printf("VirtualProtect(read view, PAGE_WRITECOPY): %s, error %lu, old %#lx\n", ok ? "ok" : "failed", ok ? 0 : e, old);
    query("read view made copy-on-write", r, r);
    r[0] = 5;
    printf("after a write to it: the copy %d, the section %d\n", r[0], w[0]);
    query("after the write", r, r);
    ok = FlushViewOfFile(w, (SIZE_T)-1 - (SIZE_T)w);
    e = GetLastError();
    printf("FlushViewOfFile(to the top of the address space): %s, error %lu\n", ok ? "ok" : "failed", ok ? 0 : e);
    ok = FlushViewOfFile(w, (SIZE_T)-1 - (SIZE_T)w - 0x2000);
    e = GetLastError();
    printf("FlushViewOfFile(8 KiB below the top): %s, error %lu\n", ok ? "ok" : "failed", ok ? 0 : e);
    UnmapViewOfFile(r);
    UnmapViewOfFile(w);
    CloseHandle(m);
    DeleteFileA(name);
    return 0;
}
