/* The process list and what a program learns about other processes:
   NtQuerySystemInformation's SystemProcessInformation (the entries'
   layout, the idle and System processes, this process with its threads
   and their states, a child), K32EnumProcesses (also through psapi.dll),
   OpenProcess and the rights its handles grant (query, terminate,
   synchronize), TerminateProcess on another process, image names
   (QueryFullProcessImageName, GetProcessImageFileName), memory counters
   (GetProcessMemoryInfo's three sizes, GetPerformanceInfo,
   GlobalMemoryStatusEx), the length rules of the process, thread and
   system information classes, and the performance and per-processor
   classes. Ids, times and sizes differ between the systems: only their
   shape and the relations between them are printed. */
// libs: psapi
#include <windows.h>
#include <psapi.h>
#include <stdio.h>
#include <string.h>
#include <wchar.h>

typedef LONG(NTAPI *QSI)(ULONG, PVOID, ULONG, PULONG);
typedef LONG(NTAPI *QIP)(HANDLE, ULONG, PVOID, ULONG, PULONG);

#define MISMATCH ((LONG)0xC0000004)
#define ENTRY 0x100
#define THREAD 0x50
#define EXTENSION 0x170

static QSI qsi;
static QIP qip, qit;
static unsigned char *list;
static ULONG list_len;
static WCHAR my_name[MAX_PATH];
static WCHAR my_path[MAX_PATH];

static ULONG u32(const unsigned char *p, int at) { return *(const ULONG *)(p + at); }
static ULONGLONG u64(const unsigned char *p, int at) { return *(const ULONGLONG *)(p + at); }

static LONG snapshot(void)
{
    ULONG need = 0;
    LONG s = qsi(5, list, 4 << 20, &need);
    list_len = need;
    return s;
}

static unsigned char *entry_of(ULONG_PTR pid)
{
    unsigned char *e = list;
    for (;;) {
        if (u64(e, 0x50) == pid)
            return e;
        if (!u32(e, 0))
            return NULL;
        e += u32(e, 0);
    }
}

/* The thread entry of thread `tid` in process entry `e`. */
static unsigned char *thread_of(unsigned char *e, ULONG_PTR tid)
{
    for (ULONG i = 0; i < u32(e, 4); i++) {
        unsigned char *t = e + ENTRY + i * THREAD;
        if (u64(t, 0x30) == tid)
            return t;
    }
    return NULL;
}

static const WCHAR *base_name(const WCHAR *p)
{
    const WCHAR *b = wcsrchr(p, L'\\');
    return b ? b + 1 : p;
}

static HANDLE worker_go;

static DWORD WINAPI worker(LPVOID arg)
{
    (void)arg;
    WaitForSingleObject(worker_go, INFINITE);
    return 0;
}

static void check_layout(void)
{
    int bad_next = 0, bad_name = 0, bad_ids = 0, entries = 0, last_ok = 0;
    unsigned char *e = list;
    for (;;) {
        entries++;
        ULONG next = u32(e, 0), n = u32(e, 4);
        ULONG min = ENTRY + n * THREAD + EXTENSION;
        USHORT len = *(USHORT *)(e + 0x38), max = *(USHORT *)(e + 0x3A);
        WCHAR *name = *(WCHAR **)(e + 0x40);
        if (next && (next % 8 || next < min))
            bad_next++;
        if (name) {
            unsigned char *nb = (unsigned char *)name;
            /* MaximumLength is the name and its NUL rounded up to 8. */
            if (nb != e + min || max != ((len + 2 + 7) & ~7) || name[len / 2] != 0)
                bad_name++;
            if (next && nb + max > e + next)
                bad_name++;
        } else if (len || max) {
            bad_name++;
        }
        ULONG_PTR pid = (ULONG_PTR)u64(e, 0x50);
        if (pid % 4)
            bad_ids++;
        for (ULONG i = 0; i < n; i++) {
            unsigned char *t = e + ENTRY + i * THREAD;
            if (u64(t, 0x28) != pid || u64(t, 0x30) % 4)
                bad_ids++;
        }
        if (!next) {
            last_ok = (unsigned)(e - list) + min <= list_len;
            break;
        }
        e += next;
    }
    printf("layout: entries %s, bad offsets %d, bad names %d, bad ids %d, the last ends in the data %d\n", entries > 3 ? "several" : "few", bad_next, bad_name, bad_ids, last_ok);
    unsigned char *idle = list, *system = list + u32(list, 0);
    printf("first: id %llu, name length %u, buffer %s, threads %s\n", u64(idle, 0x50), *(USHORT *)(idle + 0x38), *(void **)(idle + 0x40) ? "set" : "NULL", u32(idle, 4) ? "some" : "none");
    WCHAR *sn = *(WCHAR **)(system + 0x40);
    printf("second: id %llu, name %ls, threads %s\n", u64(system, 0x50), sn ? sn : L"(none)", u32(system, 4) ? "some" : "none");
}

static void check_self(HANDLE *workers)
{
    DWORD me = GetCurrentProcessId();
    unsigned char *e = entry_of(me);
    printf("this process listed: %d\n", e != NULL);
    if (!e)
        return;
    WCHAR *name = *(WCHAR **)(e + 0x40);
    printf("  name is the program's: %d\n", name && _wcsicmp(name, my_name) == 0);
    /* Windows' loader may have threads of its own in the process, how
       many depending on the build: this one and the two workers at least. */
    printf("  threads at least 3: %d, high watermark at least that: %d\n", u32(e, 4) >= 3, u32(e, 0x14) >= u32(e, 4));
    ULONG_PTR parent = (ULONG_PTR)u64(e, 0x58);
    printf("  parent listed: %d\n", parent != 0 && entry_of(parent) != NULL);
    printf("  session set: %d, handles: %d, base priority %lu\n", u32(e, 0x64) != 0, u32(e, 0x60) > 0, u32(e, 0x48));
    FILETIME c, x, k, u;
    GetProcessTimes(GetCurrentProcess(), &c, &x, &k, &u);
    ULONGLONG created = ((ULONGLONG)c.dwHighDateTime << 32) | c.dwLowDateTime;
    printf("  creation time as GetProcessTimes: %d\n", u64(e, 0x20) == created);
    printf("  working set %d, at most its peak %d, page file %d, at most its peak %d, private pages = page file %d\n", u64(e, 0x90) > 0, u64(e, 0x90) <= u64(e, 0x88), u64(e, 0xB8) > 0,
           u64(e, 0xB8) <= u64(e, 0xC0), u64(e, 0xC8) == u64(e, 0xB8));
    printf("  virtual size at most its peak: %d, page faults: %d\n", u64(e, 0x78) <= u64(e, 0x70), u32(e, 0x80) > 0);
    unsigned char *t = thread_of(e, GetCurrentThreadId());
    /* The current priority only as at least the base: Windows boosts it
       for a while after a wait or console output. */
    printf("  this thread: listed %d, state %lu, priority at least the base %d, base %lu\n", t != NULL, t ? u32(t, 0x44) : 99, t ? u32(t, 0x38) >= u32(t, 0x3C) : 0, t ? u32(t, 0x3C) : 99);
    for (int i = 0; i < 2; i++) {
        unsigned char *w = thread_of(e, GetThreadId(workers[i]));
        printf("  worker %d: listed %d, state %lu, wait reason %lu\n", i, w != NULL, w ? u32(w, 0x44) : 99, w ? u32(w, 0x48) : 99);
    }
}

static void check_open(void)
{
    struct {
        const char *what;
        DWORD access, pid;
    } cases[] = {
        {"id 0", PROCESS_QUERY_LIMITED_INFORMATION, 0},
        {"id 4", PROCESS_QUERY_LIMITED_INFORMATION, 4},
        {"no such id", PROCESS_QUERY_LIMITED_INFORMATION, 0x7FFFFFF0},
        {"an odd id", PROCESS_QUERY_LIMITED_INFORMATION, 3},
        {"a thread's id", PROCESS_QUERY_LIMITED_INFORMATION, GetCurrentThreadId()},
        {"no access", 0, GetCurrentProcessId()},
        {"this process", PROCESS_QUERY_LIMITED_INFORMATION, GetCurrentProcessId()},
        {"generic all", GENERIC_ALL, GetCurrentProcessId()},
        {"maximum allowed", MAXIMUM_ALLOWED, GetCurrentProcessId()},
    };
    for (int i = 0; i < (int)(sizeof cases / sizeof cases[0]); i++) {
        SetLastError(0);
        HANDLE h = OpenProcess(cases[i].access, FALSE, cases[i].pid);
        DWORD e = GetLastError();
        printf("OpenProcess(%s): %s, error %lu\n", cases[i].what, h ? "a handle" : "NULL", h ? 0 : e);
        if (h)
            CloseHandle(h);
    }
}

static void check_child(HANDLE *workers)
{
    (void)workers;
    WCHAR cmd[MAX_PATH + 16];
    swprintf(cmd, MAX_PATH + 16, L"\"%ls\" child", my_path);
    STARTUPINFOW si = {sizeof si};
    PROCESS_INFORMATION pi;
    if (!CreateProcessW(NULL, cmd, NULL, NULL, FALSE, CREATE_SUSPENDED, NULL, NULL, &si, &pi)) {
        printf("CreateProcess failed: %lu\n", GetLastError());
        return;
    }
    snapshot();
    unsigned char *e = entry_of(pi.dwProcessId);
    printf("child listed while suspended: %d\n", e != NULL);
    if (e) {
        WCHAR *name = *(WCHAR **)(e + 0x40);
        printf("  threads %lu, parent is this process %d, same name %d, its thread listed %d\n", u32(e, 4), u64(e, 0x58) == GetCurrentProcessId(), name && _wcsicmp(name, my_name) == 0,
               thread_of(e, pi.dwThreadId) != NULL);
    }
    DWORD ids[1024], need = 0;
    K32EnumProcesses(ids, sizeof ids, &need);
    int found = 0, me = 0;
    for (DWORD i = 0; i < need / 4; i++) {
        found |= ids[i] == pi.dwProcessId;
        me |= ids[i] == GetCurrentProcessId();
    }
    printf("K32EnumProcesses: first ids %lu %lu, this process %d, the child %d\n", ids[0], ids[1], me, found);
    ResumeThread(pi.hThread);

    HANDLE lim = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pi.dwProcessId);
    printf("limited handle: %s\n", lim ? "yes" : "no");
    SetLastError(0);
    BOOL r = TerminateProcess(lim, 9);
    DWORD err = GetLastError();
    printf("  TerminateProcess: %d, error %lu\n", r, r ? 0 : err);
    DWORD code = 0;
    r = GetExitCodeProcess(lim, &code);
    printf("  GetExitCodeProcess: %d, code %lu\n", r, code);
    SetLastError(0);
    DWORD w = WaitForSingleObject(lim, 0);
    err = GetLastError();
    printf("  WaitForSingleObject: %s, error %lu\n", w == WAIT_FAILED ? "WAIT_FAILED" : "other", w == WAIT_FAILED ? err : 0);
    FILETIME c, x, k, u;
    r = GetProcessTimes(lim, &c, &x, &k, &u);
    printf("  GetProcessTimes: %d, exit time %s\n", r, (x.dwLowDateTime | x.dwHighDateTime) ? "set" : "0");
    PROCESS_MEMORY_COUNTERS_EX pmc;
    memset(&pmc, 0, sizeof pmc);
    r = K32GetProcessMemoryInfo(lim, (PROCESS_MEMORY_COUNTERS *)&pmc, sizeof pmc);
    printf("  K32GetProcessMemoryInfo: %d, cb %lu\n", r, pmc.cb);

    /* Image names, through the limited handle. */
    WCHAR buf[MAX_PATH];
    DWORD n = MAX_PATH;
    r = QueryFullProcessImageNameW(lim, 0, buf, &n);
    DWORD len = (DWORD)wcslen(my_path);
    printf("  QueryFullProcessImageNameW: %d, the program's path %d, size its length %d\n", r, r && _wcsicmp(buf, my_path) == 0, n == len);
    DWORD sizes[] = {5, len, len + 1};
    for (int i = 0; i < 3; i++) {
        n = sizes[i];
        SetLastError(0);
        r = QueryFullProcessImageNameW(lim, 0, buf, &n);
        err = GetLastError();
        printf("    room for %s: %d, error %lu, size %s\n", i == 0 ? "5" : i == 1 ? "the name" : "the name and NUL", r, r ? 0 : err, n == sizes[i] ? "kept" : n == len ? "the length" : "other");
    }
    n = MAX_PATH;
    r = QueryFullProcessImageNameW(lim, PROCESS_NAME_NATIVE, buf, &n);
    printf("    native: %d, a device path %d, the program's name at the end %d\n", r, wcsncmp(buf, L"\\Device\\", 8) == 0, _wcsicmp(base_name(buf), my_name) == 0);
    n = MAX_PATH;
    SetLastError(0);
    r = QueryFullProcessImageNameW(lim, 2, buf, &n);
    err = GetLastError();
    printf("    flags 2: %d, error %lu\n", r, err);
    char abuf[MAX_PATH], apath[MAX_PATH];
    GetModuleFileNameA(NULL, apath, MAX_PATH);
    n = MAX_PATH;
    r = QueryFullProcessImageNameA(lim, 0, abuf, &n);
    printf("  QueryFullProcessImageNameA: %d, the program's path %d\n", r, _stricmp(abuf, apath) == 0);
    DWORD g = K32GetProcessImageFileNameW(lim, buf, MAX_PATH);
    printf("  K32GetProcessImageFileNameW: length %s, a device path %d, the program's name %d\n", g == wcslen(buf) ? "right" : "wrong", wcsncmp(buf, L"\\Device\\", 8) == 0,
           _wcsicmp(base_name(buf), my_name) == 0);
    {
        /* Too small a buffer: nothing written, ERROR_INSUFFICIENT_BUFFER
           (GetModuleFileName cuts instead). */
        DWORD len = g;
        DWORD sizes[] = {0, 1, 5, len, len + 1};
        static const char *names[] = {"0", "1", "5", "the length", "the length + 1"};
        for (int i = 0; i < 5; i++) {
            WCHAR w[MAX_PATH + 2];
            char a[MAX_PATH + 2];
            for (int k = 0; k < MAX_PATH + 2; k++) {
                w[k] = 0xEEEE;
                a[k] = (char)0xEE;
            }
            SetLastError(1234);
            DWORD rw = K32GetProcessImageFileNameW(lim, w, sizes[i]);
            DWORD ew = GetLastError();
            SetLastError(1234);
            DWORD ra = K32GetProcessImageFileNameA(lim, a, sizes[i]);
            DWORD ea = GetLastError();
            int tw = 0, ta = 0;
            for (int k = 0; k < MAX_PATH + 2; k++) {
                if (w[k] != 0xEEEE) tw = k + 1;
                if ((unsigned char)a[k] != 0xEE) ta = k + 1;
            }
            printf("  K32GetProcessImageFileName, size %s: W %s error %lu, %s written; A %s error %lu, %s written\n", names[i], rw == len ? "the length" : rw ? "other" : "0", ew,
                   tw == 0 ? "nothing" : tw == (int)len + 1 ? "the name and NUL" : "other", ra == len ? "the length" : ra ? "other" : "0", ea,
                   ta == 0 ? "nothing" : ta == (int)len + 1 ? "the name and NUL" : "other");
        }
    }
    g = K32GetModuleFileNameExW(lim, NULL, buf, MAX_PATH);
    printf("  K32GetModuleFileNameExW(NULL): the program's path %d\n", g && _wcsicmp(buf, my_path) == 0);

    /* A handle that may only terminate. */
    HANDLE term = OpenProcess(PROCESS_TERMINATE, FALSE, pi.dwProcessId);
    SetLastError(0);
    r = GetExitCodeProcess(term, &code);
    err = GetLastError();
    printf("terminate-only handle: GetExitCodeProcess %d, error %lu\n", r, r ? 0 : err);
    SetLastError(0);
    w = WaitForSingleObject(term, 0);
    err = GetLastError();
    printf("  WaitForSingleObject: %s, error %lu\n", w == WAIT_FAILED ? "WAIT_FAILED" : "other", w == WAIT_FAILED ? err : 0);
    r = TerminateProcess(term, 9);
    printf("  TerminateProcess: %d\n", r);
    w = WaitForSingleObject(pi.hProcess, 10000);
    GetExitCodeProcess(pi.hProcess, &code);
    printf("  the child ended: %d, exit code %lu\n", w == WAIT_OBJECT_0, code);
    SetLastError(0);
    r = TerminateProcess(term, 10);
    err = GetLastError();
    GetExitCodeProcess(pi.hProcess, &code);
    printf("  TerminateProcess again: %d, error %lu, exit code %lu\n", r, r ? 0 : err, code);
    r = GetProcessTimes(lim, &c, &x, &k, &u);
    ULONGLONG cr = ((ULONGLONG)c.dwHighDateTime << 32) | c.dwLowDateTime, ex = ((ULONGLONG)x.dwHighDateTime << 32) | x.dwLowDateTime;
    printf("  GetProcessTimes: %d, exit time set %d, after the creation time %d\n", r, ex != 0, ex >= cr);
    snapshot();
    printf("  listed after it ended: %d\n", entry_of(pi.dwProcessId) != NULL);
    HANDLE again = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pi.dwProcessId);
    printf("  OpenProcess while handles remain: %s\n", again ? "a handle" : "NULL");
    if (again)
        CloseHandle(again);
    CloseHandle(term);
    CloseHandle(lim);
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
}

static void check_enum(void)
{
    DWORD ids[4], need = 99;
    BOOL r = K32EnumProcesses(ids, 0, &need);
    printf("K32EnumProcesses with 0 bytes: %d, needed %lu\n", r, need);
    need = 99;
    r = K32EnumProcesses(ids, 6, &need);
    printf("K32EnumProcesses with 6 bytes: %d, needed %lu, id %lu\n", r, need, ids[0]);
    need = 99;
    r = K32EnumProcesses(ids, 8, &need);
    printf("K32EnumProcesses with 8 bytes: %d, needed %lu, ids %lu %lu\n", r, need, ids[0], ids[1]);
    HMODULE psapi = LoadLibraryA("psapi.dll");
    typedef BOOL(WINAPI * Enum)(DWORD *, DWORD, DWORD *);
    Enum e = psapi ? (Enum)(void *)GetProcAddress(psapi, "EnumProcesses") : NULL;
    if (e) {
        DWORD all[1024];
        e(all, sizeof all, &need);
        int me = 0;
        for (DWORD i = 0; i < need / 4; i++)
            me |= all[i] == GetCurrentProcessId();
        printf("psapi.dll EnumProcesses: this process %d\n", me);
    } else {
        printf("psapi.dll EnumProcesses: not found\n");
    }
}

static void check_memory(void)
{
    int sizes[] = {0, 40, 71, 72, 79, 80, 88, 96, 200};
    for (int i = 0; i < 9; i++) {
        unsigned char b[256];
        memset(b, 0xCC, sizeof b);
        SetLastError(0);
        BOOL r = K32GetProcessMemoryInfo(GetCurrentProcess(), (PROCESS_MEMORY_COUNTERS *)b, sizes[i]);
        DWORD e = GetLastError();
        printf("K32GetProcessMemoryInfo(cb %d): %d, error %lu, cb %lu, byte 72 %s, byte 80 %s\n", sizes[i], r, r ? 0 : e, r ? *(DWORD *)b : 0, b[72] == 0xCC ? "kept" : "written",
               b[80] == 0xCC ? "kept" : "written");
    }
    PROCESS_MEMORY_COUNTERS_EX m;
    K32GetProcessMemoryInfo(GetCurrentProcess(), (PROCESS_MEMORY_COUNTERS *)&m, sizeof m);
    printf("  faults %d, working set %d at most its peak %d, page file = private %d, at most its peak %d\n", m.PageFaultCount > 0, m.WorkingSetSize > 0, m.WorkingSetSize <= m.PeakWorkingSetSize,
           m.PagefileUsage == m.PrivateUsage, m.PagefileUsage <= m.PeakPagefileUsage);
    PERFORMANCE_INFORMATION pi;
    memset(&pi, 0, sizeof pi);
    BOOL r = K32GetPerformanceInfo(&pi, sizeof pi);
    printf("K32GetPerformanceInfo: %d, cb %lu, page size %zu, commit at most the limit %d, at most the peak %d, physical available at most the total %d, processes %d, threads %d\n", r, pi.cb,
           pi.PageSize, pi.CommitTotal <= pi.CommitLimit, pi.CommitTotal <= pi.CommitPeak, pi.PhysicalAvailable <= pi.PhysicalTotal, pi.ProcessCount > 2, pi.ThreadCount >= pi.ProcessCount);
    DWORD perf_sizes[] = {0, 8, 103, 105, 200};
    for (int i = 0; i < 5; i++) {
        memset(&pi, 0, sizeof pi);
        SetLastError(0);
        r = K32GetPerformanceInfo(&pi, perf_sizes[i]);
        printf("  with %lu bytes: %d, error %lu, cb %lu\n", perf_sizes[i], r, GetLastError(), pi.cb);
    }
    MEMORYSTATUSEX ms;
    memset(&ms, 0, sizeof ms);
    ms.dwLength = sizeof ms - 1;
    SetLastError(0);
    r = GlobalMemoryStatusEx(&ms);
    DWORD e = GetLastError();
    printf("GlobalMemoryStatusEx with a short length: %d, error %lu\n", r, r ? 0 : e);
    ms.dwLength = sizeof ms;
    r = GlobalMemoryStatusEx(&ms);
    printf("GlobalMemoryStatusEx: %d, load at most 100 %d, available at most the total %d, page file at most its total %d, virtual %llx, available at most it %d\n", r, ms.dwMemoryLoad <= 100,
           ms.ullAvailPhys <= ms.ullTotalPhys, ms.ullAvailPageFile <= ms.ullTotalPageFile, ms.ullTotalVirtual, ms.ullAvailVirtual <= ms.ullTotalVirtual);
}

static void check_lengths(void)
{
    unsigned char b[512];
    ULONG lens[] = {0, 8, 32, 33, 88, 96, 104, 112, 120};
    ULONG classes[] = {3, 4};
    for (int c = 0; c < 2; c++) {
        printf("process class %lu:", classes[c]);
        for (int i = 0; i < 9; i++) {
            ULONG out = 0xAAAA;
            LONG s = qip(GetCurrentProcess(), classes[c], b, lens[i], &out);
            printf(" %lu:%s", lens[i], s == 0 ? (out == lens[i] ? "ok" : "ok?") : s == MISMATCH ? (out == 0xAAAA ? "mismatch" : "mismatch*") : "other");
        }
        printf("\n");
    }
    printf("thread class 1:");
    for (int i = 0; i < 9; i++) {
        ULONG out = 0xAAAA;
        LONG s = qit(GetCurrentThread(), 1, b, lens[i], &out);
        printf(" %lu:%s", lens[i], s == 0 ? (out == lens[i] ? "ok" : "ok?") : s == MISMATCH ? (out == 0xAAAA ? "mismatch" : "mismatch*") : "other");
    }
    printf("\n");
    ULONG name_need = 16 + 2 * ((ULONG)wcslen(my_path) + 1);
    for (int c = 27; c <= 43; c += 16) {
        ULONG out = 0;
        LONG s = qip(GetCurrentProcess(), c, b, 16, &out);
        int needed = c == 43 ? out == name_need : out > 16;
        ULONG out2 = 0;
        LONG s2 = qip(GetCurrentProcess(), c, b, out, &out2);
        /* A UNICODE_STRING: Length, MaximumLength, then the buffer at 8. */
        USHORT us_len = *(USHORT *)b, us_max = *(USHORT *)(b + 2);
        unsigned char *us_buf = *(unsigned char **)(b + 8);
        printf("process class %d: short %s, needed %s; with that: %s, length %s, buffer after the string %d, maximum length+2 %d\n", c, s == MISMATCH ? "mismatch" : "other", needed ? "right" : "wrong",
               s2 == 0 ? "ok" : "fails", out2 == out ? "the same" : "other", us_buf == b + 16, us_max == us_len + 2);
    }
}

static void check_system_classes(void)
{
    unsigned char b[8192];
    ULONG lens[] = {0, 64, 311, 312, 376, 4096};
    printf("performance class:");
    for (int i = 0; i < 6; i++) {
        ULONG out = 0;
        LONG s = qsi(2, b, lens[i], &out);
        printf(" %lu:%s/%s", lens[i], s == 0 ? "ok" : s == MISMATCH ? "mismatch" : "other", out == 376 ? "376" : out == lens[i] ? "len" : "other");
    }
    printf("\n");
    qsi(2, b, 376, NULL);
    ULONG avail = u32(b, 0x2C), committed = u32(b, 0x30), limit = u32(b, 0x34), peak = u32(b, 0x38);
    printf("  available pages %d, committed at most the limit %d, at most the peak %d, context switches %d, system calls %d\n", avail > 0, committed <= limit, committed <= peak, u32(b, 0x128) > 0,
           u32(b, 0x134) > 0);
    SYSTEM_INFO si;
    GetSystemInfo(&si);
    ULONG all = 48 * si.dwNumberOfProcessors;
    ULONG plens[] = {0, 47, 48, 49, 96, all - 48, all, all + 48, all + 1};
    const char *pnames[] = {"0", "47", "48", "49", "96", "n*48-48", "n*48", "n*48+48", "n*48+1"};
    printf("processor performance class:");
    for (int i = 0; i < 9; i++) {
        ULONG out = 0;
        LONG s = qsi(8, b, plens[i], &out);
        printf(" %s:%s/%s", pnames[i], s == 0 ? "ok" : s == MISMATCH ? "mismatch" : "other", out == all ? "all" : out == plens[i] ? "len" : "other");
    }
    printf("\n");
    qsi(8, b, all, NULL);
    int kernel_ge_idle = 1;
    for (ULONG i = 0; i < si.dwNumberOfProcessors; i++)
        kernel_ge_idle &= u64(b + 48 * i, 8) >= u64(b + 48 * i, 0);
    printf("  every processor's kernel time includes its idle time: %d\n", kernel_ge_idle);
    ULONG out = 0;
    LONG s = qsi(5, b + 1, sizeof b - 8, &out);
    printf("process list into a misaligned buffer: %lx\n", (unsigned long)s);
    out = 0;
    s = qsi(5, b, 16, &out);
    printf("process list into 16 bytes: %s, needed more %d\n", s == MISMATCH ? "mismatch" : "other", out > 16);
    s = qsi(5, b, 16, NULL);
    printf("process list into 16 bytes, no length: %s\n", s == MISMATCH ? "mismatch" : "other");
}

int main(int argc, char **argv)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    if (argc > 1 && strcmp(argv[1], "child") == 0) {
        Sleep(60000);
        return 3;
    }
    HMODULE nt = GetModuleHandleA("ntdll.dll");
    qsi = (QSI)(void *)GetProcAddress(nt, "NtQuerySystemInformation");
    qip = (QIP)(void *)GetProcAddress(nt, "NtQueryInformationProcess");
    qit = (QIP)(void *)GetProcAddress(nt, "NtQueryInformationThread");
    list = (unsigned char *)VirtualAlloc(NULL, 4 << 20, MEM_COMMIT, PAGE_READWRITE);
    GetModuleFileNameW(NULL, my_path, MAX_PATH);
    wcscpy(my_name, base_name(my_path));

    worker_go = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE workers[2];
    for (int i = 0; i < 2; i++)
        workers[i] = CreateThread(NULL, 0, worker, NULL, 0, NULL);
    /* Until both workers wait (at most 5 s). */
    LONG s = 0;
    for (int tries = 0; tries < 500; tries++) {
        s = snapshot();
        unsigned char *e = entry_of(GetCurrentProcessId());
        int waiting = 0;
        for (int i = 0; e && i < 2; i++) {
            unsigned char *t = thread_of(e, GetThreadId(workers[i]));
            waiting += t && u32(t, 0x44) == 5;
        }
        if (waiting == 2)
            break;
        Sleep(10);
    }
    printf("process list: status %lx\n", (unsigned long)s);
    check_layout();
    check_self(workers);
    SetEvent(worker_go);
    WaitForMultipleObjects(2, workers, TRUE, INFINITE);
    check_open();
    check_child(workers);
    check_enum();
    check_memory();
    check_lengths();
    check_system_classes();
    return 0;
}
