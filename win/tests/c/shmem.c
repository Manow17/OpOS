/* Shared memory: file mappings without a file (CreateFileMapping with
   INVALID_HANDLE_VALUE). Views and their VirtualQuery answers, the errors
   of creating, opening and mapping, names (a name goes with the last
   handle, views or not), handle access, copy-on-write views, protections,
   SEC_RESERVE sections committed through a view, views at a requested
   address, duplicated handles, and memory shared with a child process
   (this program again, as "shmem child <handle>") by name and by an
   inherited handle. Only the parent prints; the child reports through its
   exit code and the shared memory. */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* VirtualQuery of `at`, with addresses relative to `base`. Free memory
   shows only its state (its size depends on what else is mapped). */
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

static HANDLE create(DWORD protect, DWORD high, DWORD low, const char *name)
{
    SetLastError(1234);
    HANDLE h = CreateFileMappingA(INVALID_HANDLE_VALUE, NULL, protect, high, low, name);
    DWORD e = GetLastError();
    printf("CreateFileMapping(protect %#lx, size %#lx:%#lx, %s): %s, error %lu\n", protect, high, low, name ? name : "no name", h ? "handle" : "NULL", e);
    return h;
}

static HANDLE open_mapping(DWORD access, const char *name)
{
    HANDLE h = OpenFileMappingA(access, FALSE, name);
    DWORD e = GetLastError();
    if (h)
        printf("OpenFileMapping(%#lx, %s): handle\n", access, name ? name : "NULL");
    else
        printf("OpenFileMapping(%#lx, %s): NULL, error %lu\n", access, name ? name : "NULL", e);
    return h;
}

static char *map(HANDLE h, DWORD access, DWORD offset, SIZE_T size, void *at)
{
    char *p = MapViewOfFileEx(h, access, 0, offset, size, at);
    DWORD e = GetLastError();
    if (p)
        printf("MapViewOfFile(access %#lx, offset %#lx, size %#llx%s): view\n", access, offset, (unsigned long long)size, at ? ", at an address" : "");
    else
        printf("MapViewOfFile(access %#lx, offset %#lx, size %#llx%s): NULL, error %lu\n", access, offset, (unsigned long long)size, at ? ", at an address" : "", e);
    return p;
}

static void result(const char *what, BOOL ok)
{
    DWORD e = GetLastError();
    if (ok)
        printf("%s: ok\n", what);
    else
        printf("%s: failed, error %lu\n", what, e);
}

static void protect(const char *what, void *p, SIZE_T n, DWORD prot)
{
    DWORD old = 0;
    BOOL ok = VirtualProtect(p, n, prot, &old);
    DWORD e = GetLastError();
    if (ok)
        printf("VirtualProtect(%s, %#lx): ok, old %#lx\n", what, prot, old);
    else
        printf("VirtualProtect(%s, %#lx): failed, error %lu\n", what, prot, e);
}

static int child(HANDLE inherited)
{
    HANDLE h = OpenFileMappingA(FILE_MAP_ALL_ACCESS, FALSE, "opos-shm-child");
    if (!h)
        return 10;
    char *named = MapViewOfFile(h, FILE_MAP_WRITE, 0, 0, 0);
    char *inh = MapViewOfFile(inherited, FILE_MAP_WRITE, 0, 0, 0);
    if (!named || !inh)
        return 11;
    char line[100];
    snprintf(line, sizeof line, "the child read [%s]", named);
    strcpy(named + 0x100, line);
    snprintf(line, sizeof line, "the child read [%s]", inh);
    strcpy(inh + 0x2000, line);
    /* A mapping of the child's own, which the parent opens by name while
       the child waits. */
    HANDLE mine = CreateFileMappingA(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, 0x1000, "opos-shm-from-child");
    char *m = mine ? MapViewOfFile(mine, FILE_MAP_WRITE, 0, 0, 0) : NULL;
    if (!m)
        return 12;
    strcpy(m, "made by the child");
    HANDLE ready = OpenEventA(EVENT_MODIFY_STATE, FALSE, "opos-shm-ready");
    HANDLE done = OpenEventA(SYNCHRONIZE, FALSE, "opos-shm-done");
    if (!ready || !done)
        return 13;
    SetEvent(ready);
    if (WaitForSingleObject(done, 30000) != WAIT_OBJECT_0)
        return 14;
    /* The parent wrote into the child's mapping. */
    return strcmp(m + 0x800, "answered by the parent") == 0 ? 0 : 15;
}

int main(int argc, char **argv)
{
    if (argc > 2 && strcmp(argv[1], "child") == 0)
        return child((HANDLE)(ULONG_PTR)strtoull(argv[2], NULL, 16));

    /* Views of one section. */
    printf("-- views\n");
    create(PAGE_READWRITE, 0, 0, NULL);
    HANDLE h = create(PAGE_READWRITE, 0, 0x5000, NULL);
    char *p = map(h, FILE_MAP_WRITE, 0, 0, NULL);
    query("p", p, p);
    query("p+0x4fff", p, p + 0x4fff);
    query("p+0x5000", p, p + 0x5000);
    for (int i = 0; i < 0x5000; i++)
        p[i] = (char)(i * 3);
    char *r = map(h, FILE_MAP_READ, 0, 0x1000, NULL);
    query("r", r, r);
    printf("r[5] %d r[0xfff] %d\n", r[5], r[0xfff]);
    map(h, FILE_MAP_READ, 0x1000, 0, NULL);
    map(h, FILE_MAP_READ, 0x10000, 0, NULL);
    map(h, FILE_MAP_READ, 0, 0x6000, NULL);
    map(h, FILE_MAP_READ, 0, 0x5001, NULL);
    char *all = map(h, FILE_MAP_ALL_ACCESS, 0, 0x5000, NULL);
    query("all", all, all);

    /* Copy-on-write. */
    printf("-- copy-on-write\n");
    char *c = map(h, FILE_MAP_COPY, 0, 0, NULL);
    query("c", c, c);
    c[0] = 'X';
    c[0x1000] = 'Y';
    printf("after writing the copy: p[0] %d c[0] %c p[0x1000] %d c[0x1000] %c\n", p[0], c[0], p[0x1000], c[0x1000]);
    query("c", c, c);
    query("c+0x2000", c, c + 0x2000);
    p[0x2000] = 77;
    p[0] = 55;
    printf("a page not copied follows the section: c[0x2000] %d; a copied one does not: c[0] %c\n", c[0x2000], c[0]);

    /* Protections of views. */
    printf("-- protections\n");
    protect("read-only view", r, 0x1000, PAGE_READWRITE);
    protect("p", p, 0x1000, PAGE_READONLY);
    query("p", p, p);
    protect("p", p, 0x1000, PAGE_WRITECOPY);
    query("p", p, p);
    protect("p", p, 0x1000, PAGE_EXECUTE_READWRITE);
    protect("p", p, 0x1000, PAGE_NOACCESS);
    query("p", p, p);
    protect("p", p, 0x1000, PAGE_READWRITE);
    query("p", p, p);
    printf("p[0] %d p[1] %d\n", p[0], p[1]);
    protect("p+0x4000, past the end", p + 0x4000, 0x2000, PAGE_READWRITE);
    protect("p+0x1000", p + 0x1000, 0x1000, PAGE_WRITECOPY);
    p[0x1000] = 'W';
    printf("written through a copy-on-write page: p[0x1000] %c r[0] %d all[0x1000] %d\n", p[0x1000], r[0], all[0x1000]);
    query("p+0x1000", p, p + 0x1000);
    result("VirtualFree(view, MEM_RELEASE)", VirtualFree(p, 0, MEM_RELEASE));
    result("VirtualFree(view, MEM_DECOMMIT)", VirtualFree(p, 0x1000, MEM_DECOMMIT));
    void *a = VirtualAlloc(p, 0x1000, MEM_COMMIT, PAGE_READWRITE);
    DWORD e = GetLastError();
    printf("VirtualAlloc(view, MEM_COMMIT): %s\n", a == p ? "the view" : a ? "elsewhere" : "NULL");
    if (!a)
        printf("  error %lu\n", e);

    /* Unmapping and flushing. */
    printf("-- unmapping\n");
    result("UnmapViewOfFile(inside the view)", UnmapViewOfFile(p + 0x1234));
    query("p", p, p);
    result("UnmapViewOfFile(again)", UnmapViewOfFile(p));
    result("UnmapViewOfFile(NULL)", UnmapViewOfFile(NULL));
    char *heap = malloc(100);
    result("UnmapViewOfFile(heap)", UnmapViewOfFile(heap));
    result("FlushViewOfFile(view)", FlushViewOfFile(r, 0));
    result("FlushViewOfFile(inside the view)", FlushViewOfFile(r + 0x800, 0x100));
    result("FlushViewOfFile(heap)", FlushViewOfFile(heap, 0));
    free(heap);

    /* Names. */
    printf("-- names\n");
    HANDLE a1 = create(PAGE_READWRITE, 0, 0x2000, "opos-shm-a");
    HANDLE a2 = create(PAGE_READWRITE, 0, 0x8000, "opos-shm-a");
    char *v1 = map(a1, FILE_MAP_WRITE, 0, 0, NULL);
    char *v2 = map(a2, FILE_MAP_WRITE, 0, 0, NULL);
    query("v2", v2, v2);
    v1[100] = 42;
    printf("v2[100] %d\n", v2[100]);
    map(a2, FILE_MAP_WRITE, 0, 0x8000, NULL);
    HANDLE ev = CreateEventA(NULL, TRUE, FALSE, "opos-shm-event");
    create(PAGE_READWRITE, 0, 0x1000, "opos-shm-event");
    open_mapping(FILE_MAP_READ, "opos-shm-event");
    open_mapping(FILE_MAP_READ, "opos-shm-missing");
    open_mapping(FILE_MAP_READ, NULL);
    open_mapping(FILE_MAP_READ, "");
    HANDLE ro = open_mapping(FILE_MAP_READ, "opos-shm-a");
    map(ro, FILE_MAP_WRITE, 0, 0, NULL);
    map(ro, FILE_MAP_COPY, 0, 0, NULL);
    char *v3 = map(ro, FILE_MAP_READ, 0, 0, NULL);
    printf("v3[100] %d\n", v3 ? v3[100] : -1);
    HANDLE lo = open_mapping(FILE_MAP_ALL_ACCESS, "Local\\opos-shm-a");
    open_mapping(FILE_MAP_ALL_ACCESS, "Global\\opos-shm-a");
    HANDLE cp = open_mapping(FILE_MAP_COPY, "opos-shm-a");
    map(cp, FILE_MAP_WRITE, 0, 0, NULL);
    map(cp, FILE_MAP_COPY, 0, 0, NULL);
    HANDLE wo = open_mapping(FILE_MAP_WRITE, "opos-shm-a");
    map(wo, FILE_MAP_READ, 0, 0, NULL);
    map(wo, FILE_MAP_WRITE, 0, 0, NULL);
    CloseHandle(a1);
    CloseHandle(a2);
    CloseHandle(ro);
    CloseHandle(lo);
    CloseHandle(cp);
    CloseHandle(wo);
    printf("all handles closed, views still mapped:\n");
    open_mapping(FILE_MAP_READ, "opos-shm-a");
    printf("the views still share: v2[100] %d\n", v2[100]);
    CloseHandle(ev);

    /* Protections of sections. */
    printf("-- section protections\n");
    HANDLE rs = create(PAGE_READONLY, 0, 0x1000, NULL);
    map(rs, FILE_MAP_WRITE, 0, 0, NULL);
    char *rv = map(rs, FILE_MAP_READ, 0, 0, NULL);
    query("rv", rv, rv);
    char *rc = map(rs, FILE_MAP_COPY, 0, 0, NULL);
    query("rc", rc, rc);
    rc[1] = 1;
    printf("rv[1] %d rc[1] %d\n", rv[1], rc[1]);
    HANDLE wcs = create(PAGE_WRITECOPY, 0, 0x1000, NULL);
    map(wcs, FILE_MAP_WRITE, 0, 0, NULL);
    HANDLE xs = create(PAGE_EXECUTE_READWRITE, 0, 0x1000, NULL);
    char *xv = map(xs, FILE_MAP_WRITE | FILE_MAP_EXECUTE, 0, 0, NULL);
    query("xv", xv, xv);
    HANDLE plain = create(PAGE_READWRITE, 0, 0x1000, NULL);
    map(plain, FILE_MAP_WRITE | FILE_MAP_EXECUTE, 0, 0, NULL);
    create(PAGE_EXECUTE_READ, 0, 0x1000, NULL);
    create(PAGE_EXECUTE, 0, 0x1000, NULL);
    create(PAGE_NOACCESS, 0, 0x1000, NULL);
    create(3, 0, 0x1000, NULL);
    create(PAGE_READWRITE | SEC_COMMIT | SEC_RESERVE, 0, 0x1000, NULL);
    create(PAGE_READWRITE | SEC_IMAGE, 0, 0x1000, NULL);
    create(PAGE_READWRITE | SEC_NOCACHE, 0, 0x1000, NULL);
    create(PAGE_READWRITE | SEC_WRITECOMBINE, 0, 0x1000, NULL);
    /* With SEC_COMMIT they work. */
    static const DWORD kinds[] = {SEC_NOCACHE, SEC_WRITECOMBINE};
    for (int i = 0; i < 2; i++) {
        HANDLE k = create(PAGE_READWRITE | SEC_COMMIT | kinds[i], 0, 0x1000, NULL);
        char *v = map(k, FILE_MAP_WRITE, 0, 0, NULL);
        strcpy(v, "written");
        query(v, v, v);
        UnmapViewOfFile(v);
        CloseHandle(k);
    }
    create(PAGE_READWRITE, 0x100, 0, NULL);
    create(PAGE_READWRITE, 0x7fffffff, 0, NULL);

    /* SEC_RESERVE: committed through a view, for every view. */
    printf("-- SEC_RESERVE\n");
    HANDLE sr = create(PAGE_READWRITE | SEC_RESERVE, 0, 0x4000, NULL);
    char *s1 = map(sr, FILE_MAP_WRITE, 0, 0, NULL);
    char *s2 = map(sr, FILE_MAP_READ, 0, 0, NULL);
    query("s1", s1, s1);
    a = VirtualAlloc(s1 + 0x1000, 0x1000, MEM_COMMIT, PAGE_READWRITE);
    e = GetLastError();
    printf("VirtualAlloc(s1+0x1000, MEM_COMMIT): %s\n", a == s1 + 0x1000 ? "ok" : "failed");
    if (!a)
        printf("  error %lu\n", e);
    query("s1", s1, s1);
    query("s1+0x1000", s1, s1 + 0x1000);
    query("s1+0x2000", s1, s1 + 0x2000);
    query("s2+0x1000", s2, s2 + 0x1000);
    s1[0x1000] = 9;
    printf("s2[0x1000] %d\n", s2[0x1000]);
    a = VirtualAlloc(s2 + 0x2000, 0x1000, MEM_COMMIT, PAGE_READONLY);
    e = GetLastError();
    printf("VirtualAlloc(read-only view, MEM_COMMIT, PAGE_READONLY): %s\n", a ? "ok" : "failed");
    if (!a)
        printf("  error %lu\n", e);
    query("s1+0x2000", s1, s1 + 0x2000);
    a = VirtualAlloc(s2 + 0x3000, 0x1000, MEM_COMMIT, PAGE_READWRITE);
    e = GetLastError();
    printf("VirtualAlloc(read-only view, MEM_COMMIT, PAGE_READWRITE): %s\n", a ? "ok" : "failed");
    if (!a)
        printf("  error %lu\n", e);
    result("VirtualFree(SEC_RESERVE view, MEM_DECOMMIT)", VirtualFree(s1 + 0x1000, 0x1000, MEM_DECOMMIT));
    a = VirtualAlloc(s1, 0x1000, MEM_RESERVE, PAGE_READWRITE);
    e = GetLastError();
    printf("VirtualAlloc(view, MEM_RESERVE): %s\n", a ? "ok" : "failed");
    if (!a)
        printf("  error %lu\n", e);

    /* Requested addresses. */
    printf("-- requested addresses\n");
    char *place = VirtualAlloc(NULL, 0x40000, MEM_RESERVE, PAGE_READWRITE);
    VirtualFree(place, 0, MEM_RELEASE);
    char *at = map(h, FILE_MAP_WRITE, 0, 0, place);
    printf("at the address asked for: %d\n", at == place);
    map(h, FILE_MAP_WRITE, 0, 0, place);
    char *next = map(h, FILE_MAP_WRITE, 0, 0, place + 0x10000);
    printf("at the address asked for: %d\n", next == place + 0x10000);
    map(h, FILE_MAP_WRITE, 0, 0, place + 0x31000);
    query("at", at, at);
    query("at+0x5000", at, at + 0x5000);

    /* Duplicated handles. */
    printf("-- duplicates\n");
    HANDLE d;
    result("DuplicateHandle(same access)", DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &d, 0, FALSE, DUPLICATE_SAME_ACCESS));
    char *dv = map(d, FILE_MAP_WRITE, 0, 0, NULL);
    printf("dv[0x2000] %d\n", dv ? dv[0x2000] : -1);
    result("DuplicateHandle(FILE_MAP_READ)", DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &d, FILE_MAP_READ, FALSE, 0));
    map(d, FILE_MAP_WRITE, 0, 0, NULL);
    map(d, FILE_MAP_READ, 0, 0, NULL);
    HANDLE event = CreateEventA(NULL, TRUE, FALSE, NULL);
    map(event, FILE_MAP_READ, 0, 0, NULL);
    map(NULL, FILE_MAP_READ, 0, 0, NULL);

    /* A child process: by name and by an inherited handle. */
    printf("-- child process\n");
    HANDLE named = create(PAGE_READWRITE, 0, 0x10000, "opos-shm-child");
    SECURITY_ATTRIBUTES sa = {sizeof sa, NULL, TRUE};
    HANDLE inh = CreateFileMappingA(INVALID_HANDLE_VALUE, &sa, PAGE_READWRITE, 0, 0x3000, NULL);
    char *pn = MapViewOfFile(named, FILE_MAP_WRITE, 0, 0, 0);
    char *pi_ = MapViewOfFile(inh, FILE_MAP_WRITE, 0, 0, 0);
    strcpy(pn, "written by the parent under a name");
    strcpy(pi_, "written by the parent, inherited");
    HANDLE ready = CreateEventA(NULL, TRUE, FALSE, "opos-shm-ready");
    HANDLE done = CreateEventA(NULL, TRUE, FALSE, "opos-shm-done");
    char path[MAX_PATH], cmd[MAX_PATH + 64];
    GetModuleFileNameA(NULL, path, MAX_PATH);
    snprintf(cmd, sizeof cmd, "\"%s\" child %llx", path, (unsigned long long)(ULONG_PTR)inh);
    STARTUPINFOA si;
    memset(&si, 0, sizeof si);
    si.cb = sizeof si;
    PROCESS_INFORMATION pi;
    fflush(stdout);
    if (!CreateProcessA(path, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        e = GetLastError();
        printf("CreateProcess: error %lu\n", e);
        return 1;
    }
    CloseHandle(pi.hThread);
    HANDLE both[2] = {ready, pi.hProcess};
    DWORD w = WaitForMultipleObjects(2, both, FALSE, 30000);
    printf("the child is ready: %d\n", w == WAIT_OBJECT_0);
    HANDLE theirs = open_mapping(FILE_MAP_ALL_ACCESS, "opos-shm-from-child");
    char *t = theirs ? MapViewOfFile(theirs, FILE_MAP_WRITE, 0, 0, 0) : NULL;
    printf("the child's mapping: [%s]\n", t ? t : "");
    if (t)
        strcpy(t + 0x800, "answered by the parent");
    SetEvent(done);
    WaitForSingleObject(pi.hProcess, 30000);
    DWORD code = 99;
    GetExitCodeProcess(pi.hProcess, &code);
    printf("the child exited with %lu\n", code);
    printf("named: [%s]\n", pn + 0x100);
    printf("inherited: [%s]\n", pi_ + 0x2000);
    printf("the child's mapping after it exited: [%s]\n", t ? t : "");
    if (theirs)
        CloseHandle(theirs);
    open_mapping(FILE_MAP_READ, "opos-shm-from-child");
    return 0;
}
