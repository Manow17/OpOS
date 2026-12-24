/* Cache kinds of a program's memory: PAGE_NOCACHE and PAGE_WRITECOMBINE with
   VirtualAlloc, VirtualProtect and views, SEC_NOCACHE and SEC_WRITECOMBINE
   with sections of memory and of files. Which are refused and with what,
   what VirtualQuery says, what stays after another protection, a commit or a
   copy on write, and that the memory holds what is written to it. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

typedef LONG NTSTATUS;
typedef NTSTATUS(NTAPI *Allocate)(HANDLE, void **, ULONG_PTR, SIZE_T *, ULONG, ULONG);
typedef NTSTATUS(NTAPI *Protect)(HANDLE, void **, SIZE_T *, ULONG, ULONG *);
typedef NTSTATUS(NTAPI *CreateSection)(HANDLE *, DWORD, void *, LARGE_INTEGER *, ULONG, ULONG, HANDLE);
typedef NTSTATUS(NTAPI *MapView)(HANDLE, HANDLE, void **, ULONG_PTR, SIZE_T, LARGE_INTEGER *, SIZE_T *, DWORD, ULONG, ULONG);

static Allocate nt_allocate;
static Protect nt_protect;
static CreateSection nt_create_section;
static MapView nt_map_view;

#define ME GetCurrentProcess()
#define COUNT(a) (sizeof(a) / sizeof *(a))
#define PAGE 0x1000

/* SEC_COMMIT is 0x08000000, SEC_RESERVE 0x04000000. */
#define NOCACHE SEC_NOCACHE
#define COMBINE SEC_WRITECOMBINE

static void query(const void *p)
{
    MEMORY_BASIC_INFORMATION m;
    if (!VirtualQuery(p, &m, sizeof m)) {
        printf(" query failed\n");
        return;
    }
    printf(" -> %#lx of %#lx, state %#lx, size %#llx\n", m.Protect, m.AllocationProtect, m.State, (unsigned long long)m.RegionSize);
}

static void commit(char *p, ULONG protect)
{
    void *base = p;
    SIZE_T size = PAGE;
    NTSTATUS s = nt_allocate(ME, &base, 0, &size, MEM_COMMIT, protect);
    printf("    commit %#lx: %#lx", protect, s);
    query(p);
}

static void protect(char *p, ULONG protect)
{
    void *base = p;
    SIZE_T size = PAGE;
    ULONG old = 0;
    NTSTATUS s = nt_protect(ME, &base, &size, protect, &old);
    printf("    protect %#lx: %#lx", protect, s);
    if (s >= 0)
        printf(", was %#lx", old);
    query(p);
}

static HANDLE section(ULONG protect, ULONG attributes, HANDLE file)
{
    HANDLE h = NULL;
    LARGE_INTEGER size;
    size.QuadPart = 3 * PAGE;
    NTSTATUS s = nt_create_section(&h, SECTION_ALL_ACCESS | SECTION_MAP_EXECUTE_EXPLICIT, NULL, &size, protect, attributes, file);
    printf("section %#lx, attributes %#lx: %#lx\n", protect, attributes, s);
    return s >= 0 ? h : NULL;
}

static char *view(HANDLE h, ULONG protect)
{
    void *p = NULL;
    SIZE_T size = 0;
    NTSTATUS s = nt_map_view(h, ME, &p, 0, 0, NULL, &size, 1, 0, protect);
    printf("  view %#lx: %#lx", protect, s);
    if (s < 0) {
        printf("\n");
        return NULL;
    }
    query(p);
    return p;
}

/* Memory of each kind: later commits and protections. */
static void own_memory(void)
{
    static const ULONG reserve[] = {PAGE_NOACCESS, PAGE_READWRITE, PAGE_EXECUTE_READWRITE, PAGE_READWRITE | PAGE_NOCACHE, PAGE_READWRITE | PAGE_WRITECOMBINE, PAGE_READONLY | PAGE_NOCACHE,
                                    PAGE_EXECUTE_READ | PAGE_NOCACHE};
    static const ULONG later[] = {0x404, 0x204, 0x40, 0x04, 0x402, 0x240, 0x440, 0x601, 0x604, 0x201, 0x401, 0x208, 0x408, 0x01, 0x02};
    for (int i = 0; i < COUNT(reserve); i++) {
        void *base = NULL;
        SIZE_T size = 0x10000;
        NTSTATUS s = nt_allocate(ME, &base, 0, &size, MEM_RESERVE, reserve[i]);
        char *p = base;
        printf("  reserve %#lx: %#lx", reserve[i], s);
        query(p);
        for (int k = 0; k < COUNT(later); k++)
            commit(p + k * PAGE, later[k]);
        static const ULONG then[] = {0x04, 0x01, 0x04, 0x204, 0x402, 0x20, 0x240, 0x440, 0x604, 0x201, 0x208, 0x02, 0x04};
        commit(p, PAGE_READWRITE);
        strcpy(p, "still here");
        for (int k = 0; k < COUNT(then); k++)
            protect(p, then[k]);
        printf("    holds \"%s\"\n", p);
        VirtualFree(p, PAGE, MEM_DECOMMIT);
        commit(p, PAGE_READWRITE);
        printf("    after a decommit: %d\n", p[0]);
        VirtualFree(p, 0, MEM_RELEASE);
    }
}

/* The same through VirtualAlloc: which protections it takes. */
static void virtual_alloc(void)
{
    static const DWORD accesses[] = {0x01, 0x02, 0x04, 0x10, 0x20, 0x40};
    static const DWORD kinds[] = {PAGE_NOCACHE, PAGE_WRITECOMBINE, PAGE_NOCACHE | PAGE_WRITECOMBINE};
    for (int i = 0; i < COUNT(accesses); i++)
        for (int k = 0; k < COUNT(kinds); k++) {
            SetLastError(1234);
            char *p = VirtualAlloc(NULL, 16 * PAGE, MEM_RESERVE | MEM_COMMIT, accesses[i] | kinds[k]);
            DWORD e = GetLastError();
            printf("  VirtualAlloc %#lx: ", accesses[i] | kinds[k]);
            if (!p) {
                printf("NULL, error %lu\n", e);
                continue;
            }
            query(p);
            VirtualFree(p, 0, MEM_RELEASE);
        }
}

/* Every byte of memory of each kind, written in words, bytes and copies. */
static void contents(void)
{
    static const DWORD protections[] = {PAGE_READWRITE, PAGE_READWRITE | PAGE_NOCACHE, PAGE_READWRITE | PAGE_WRITECOMBINE};
    enum { SIZE = 16 * PAGE };
    for (int i = 0; i < COUNT(protections); i++) {
        unsigned *p = VirtualAlloc(NULL, SIZE, MEM_RESERVE | MEM_COMMIT, protections[i]);
        unsigned *copy = VirtualAlloc(NULL, SIZE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
        int zero = 1, wrong = 0;
        for (int k = 0; k < SIZE / 4; k++)
            zero &= p[k] == 0;
        for (int k = 0; k < SIZE / 4; k++)
            p[k] = k * 2654435761u;
        for (int k = 0; k < SIZE; k += 97)
            ((unsigned char *)p)[k] = (unsigned char)k;
        memcpy(copy, p, SIZE);
        DWORD old;
        VirtualProtect(p, SIZE, PAGE_READONLY, &old);
        for (int k = 0; k < SIZE; k++) {
            unsigned word = (k / 4) * 2654435761u;
            unsigned char want = k % 97 ? (unsigned char)(word >> k % 4 * 8) : (unsigned char)k;
            wrong += ((unsigned char *)p)[k] != want || ((unsigned char *)copy)[k] != want;
        }
        printf("  %#lx: zero at first %d, wrong bytes %d, was %#lx\n", protections[i], zero, wrong, old);
        /* The kernel reads and writes it too: through a pipe, across the
           end of a page. */
        HANDLE from, to;
        DWORD n = 0;
        VirtualProtect(p, SIZE, PAGE_READWRITE, &old);
        CreatePipe(&from, &to, NULL, 0);
        strcpy((char *)p + PAGE - 7, "by the kernel");
        BOOL w = WriteFile(to, (char *)p + PAGE - 7, 14, &n, NULL);
        BOOL r = ReadFile(from, (char *)p + 3 * PAGE - 5, 14, &n, NULL);
        printf("  WriteFile %d, ReadFile %d: \"%s\"\n", w, r, (char *)p + 3 * PAGE - 5);
        CloseHandle(from);
        CloseHandle(to);
        VirtualFree(p, 0, MEM_RELEASE);
        VirtualFree(copy, 0, MEM_RELEASE);
    }
}

/* Views of a section: before the first touch, read or written at once, and
   what stays after a protection. A kind that only the view asks for is shown
   until a page is touched, and becomes that of a page copied at once. */
static void views(HANDLE h, const ULONG *protections, int count)
{
    for (int i = 0; i < count; i++) {
        char *p = view(h, protections[i]);
        if (!p)
            continue;
        ULONG access = protections[i] & 0xFF;
        if (access == PAGE_READWRITE || access == PAGE_WRITECOPY) {
            char before = p[0];
            printf("    held %d:", before);
            query(p);
            p[0] = 'a' + (char)i;
            printf("    written:");
            query(p);
            p[PAGE] = 'A' + (char)i;
            printf("    written at once:");
            query(p + PAGE);
            protect(p + PAGE, PAGE_READONLY);
            protect(p + PAGE, PAGE_NOACCESS);
            protect(p + PAGE, PAGE_READONLY);
        }
        if (access == PAGE_NOACCESS) {
            UnmapViewOfFile(p);
            continue;
        }
        protect(p, PAGE_READONLY);
        protect(p, PAGE_NOACCESS);
        protect(p, PAGE_READONLY);
        protect(p, PAGE_READONLY | PAGE_NOCACHE);
        protect(p, PAGE_READONLY | PAGE_WRITECOMBINE);
        protect(p, PAGE_READONLY | PAGE_NOCACHE | PAGE_WRITECOMBINE);
        printf("    holds %d, the last page:", p[0]);
        query(p + 2 * PAGE);
        commit(p, PAGE_READONLY | PAGE_NOCACHE);
        UnmapViewOfFile(p);
    }
}

/* The first view of a new section, written at once. */
static void fresh(void)
{
    static const ULONG attributes[] = {SEC_COMMIT, SEC_COMMIT | NOCACHE, SEC_COMMIT | COMBINE};
    static const ULONG protections[] = {0x08, 0x208, 0x408};
    for (int i = 0; i < COUNT(attributes) * COUNT(protections); i++) {
        HANDLE h = section(PAGE_READWRITE, attributes[i / COUNT(protections)], NULL);
        char *p = view(h, protections[i % COUNT(protections)]);
        p[0] = 1;
        printf("    copied:");
        query(p);
        static const ULONG then[] = {0x02, 0x04, 0x08, 0x01, 0x02};
        for (int k = 0; k < COUNT(then); k++)
            protect(p, then[k]);
        UnmapViewOfFile(p);
        CloseHandle(h);
    }
    /* Code, copied after it was read. */
    HANDLE h = section(PAGE_EXECUTE_READWRITE, SEC_COMMIT, NULL);
    char *p = view(h, 0x80);
    p[0] = (char)(p[0] + 1);
    printf("    copied:");
    query(p);
    static const ULONG code[] = {0x20, 0x80, 0x08, 0x10, 0x80};
    for (int k = 0; k < COUNT(code); k++)
        protect(p, code[k]);
    UnmapViewOfFile(p);
    CloseHandle(h);
}

static void sections(void)
{
    static const ULONG data[] = {0x02, 0x04, 0x08, 0x202, 0x204, 0x208, 0x402, 0x404, 0x408, 0x01, 0x201, 0x401, 0x604, 0x440};
    static const ULONG code[] = {0x20, 0x40, 0x220, 0x240, 0x420, 0x440};
    static const ULONG attributes[] = {SEC_COMMIT, SEC_COMMIT | NOCACHE, SEC_COMMIT | COMBINE, SEC_COMMIT | NOCACHE | COMBINE};
    for (int i = 0; i < COUNT(attributes); i++) {
        HANDLE h = section(PAGE_READWRITE, attributes[i], NULL);
        if (h) {
            views(h, data, COUNT(data));
            CloseHandle(h);
        }
        h = section(PAGE_EXECUTE_READWRITE, attributes[i], NULL);
        if (h) {
            views(h, code, COUNT(code));
            CloseHandle(h);
        }
    }
    /* The section's own protection takes no kind, and a kind needs
       SEC_COMMIT or SEC_RESERVE. */
    static const ULONG refused[][2] = {
        {0x204, SEC_COMMIT}, {0x404, SEC_COMMIT}, {0x202, SEC_COMMIT | NOCACHE}, {0x04, NOCACHE}, {0x04, COMBINE}, {0x04, NOCACHE | COMBINE}, {0x02, NOCACHE}, {0x20, SEC_COMMIT | COMBINE}, {0x40, SEC_RESERVE | COMBINE},
    };
    for (int i = 0; i < COUNT(refused); i++) {
        HANDLE h = section(refused[i][0], refused[i][1], NULL);
        if (h)
            CloseHandle(h);
    }
}

/* SEC_RESERVE: pages committed through a view. */
static void reserved(void)
{
    static const ULONG attributes[] = {SEC_RESERVE | NOCACHE, SEC_RESERVE | COMBINE};
    for (int i = 0; i < COUNT(attributes); i++) {
        HANDLE h = section(PAGE_READWRITE, attributes[i], NULL);
        if (!h)
            continue;
        char *p = view(h, PAGE_READWRITE);
        commit(p + PAGE, PAGE_READWRITE | PAGE_NOCACHE);
        commit(p + PAGE, PAGE_READWRITE);
        p[PAGE] = 7;
        printf("    the first page:");
        query(p);
        char *second = view(h, PAGE_READONLY);
        printf("    the other view holds %d:", second[PAGE]);
        query(second + PAGE);
        UnmapViewOfFile(second);
        UnmapViewOfFile(p);
        CloseHandle(h);
    }
}

/* A file that was written to: no kind means anything for its pages. */
static void files(void)
{
    static const ULONG data[] = {0x02, 0x04, 0x08, 0x202, 0x204, 0x208, 0x402, 0x404, 0x408, 0x601};
    static const ULONG attributes[] = {SEC_COMMIT, SEC_COMMIT | NOCACHE, SEC_COMMIT | COMBINE};
    char dir[MAX_PATH], path[MAX_PATH];
    GetTempPathA(MAX_PATH, dir);
    GetTempFileNameA(dir, "knd", 0, path);
    HANDLE f = CreateFileA(path, GENERIC_READ | GENERIC_WRITE | GENERIC_EXECUTE, 0, NULL, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    static char bytes[3 * PAGE];
    memset(bytes, 'F', sizeof bytes);
    DWORD n;
    WriteFile(f, bytes, sizeof bytes, &n, NULL);
    for (int i = 0; i < COUNT(attributes); i++) {
        HANDLE h = section(PAGE_READWRITE, attributes[i], f);
        if (!h)
            continue;
        views(h, data, COUNT(data));
        CloseHandle(h);
    }
    static const ULONG refused[][2] = {{0x20, SEC_COMMIT | COMBINE}, {0x04, NOCACHE}, {0x04, COMBINE}, {0x204, SEC_COMMIT}};
    for (int i = 0; i < COUNT(refused); i++) {
        HANDLE h = section(refused[i][0], refused[i][1], f);
        if (h)
            CloseHandle(h);
    }
    /* What a view writes is the file's, whatever its kind. */
    HANDLE h = section(PAGE_READWRITE, SEC_COMMIT, f);
    char *p = view(h, PAGE_READWRITE | PAGE_WRITECOMBINE);
    strcpy(p + PAGE, "through the view");
    FlushViewOfFile(p, 0);
    UnmapViewOfFile(p);
    CloseHandle(h);
    char read[17] = "";
    SetFilePointer(f, PAGE, NULL, FILE_BEGIN);
    ReadFile(f, read, 16, &n, NULL);
    printf("  the file holds \"%s\"\n", read);
    CloseHandle(f);
    DeleteFileA(path);
}

/* Images take no kind. */
static void image(void)
{
    static char data[4 * PAGE] = {1};
    char *p = (char *)(((ULONG_PTR)data + PAGE - 1) & ~(ULONG_PTR)(PAGE - 1));
    static const ULONG protections[] = {0x02, 0x202, 0x204, 0x404, 0x604, 0x208, 0x440, 0x04};
    p[0] = 1;
    for (int i = 0; i < COUNT(protections); i++) {
        void *base = p;
        SIZE_T size = PAGE;
        ULONG old;
        NTSTATUS s = nt_protect(ME, &base, &size, protections[i], &old);
        MEMORY_BASIC_INFORMATION m;
        VirtualQuery(p, &m, sizeof m);
        printf("  protect %#lx: %#lx -> %#lx\n", protections[i], s, m.Protect);
    }
}

/* CreateFileMapping and MapViewOfFile over the same. */
static void mappings(void)
{
    static const DWORD protections[] = {
        PAGE_READWRITE | SEC_COMMIT | NOCACHE,
        PAGE_READWRITE | SEC_COMMIT | COMBINE,
        PAGE_READWRITE | SEC_RESERVE | COMBINE,
        PAGE_READWRITE | NOCACHE,
        PAGE_READWRITE | COMBINE,
        PAGE_EXECUTE_READWRITE | SEC_COMMIT | COMBINE,
        PAGE_EXECUTE_READWRITE | SEC_COMMIT | NOCACHE,
        PAGE_READWRITE | PAGE_NOCACHE,
        PAGE_READWRITE | PAGE_WRITECOMBINE,
    };
    static const DWORD accesses[] = {FILE_MAP_WRITE, FILE_MAP_READ, FILE_MAP_COPY};
    for (int i = 0; i < COUNT(protections); i++) {
        SetLastError(1234);
        HANDLE h = CreateFileMappingA(INVALID_HANDLE_VALUE, NULL, protections[i], 0, 3 * PAGE, NULL);
        printf("  CreateFileMapping %#lx: %s, error %lu\n", protections[i], h ? "handle" : "NULL", GetLastError());
        for (int k = 0; h && k < COUNT(accesses); k++) {
            char *p = MapViewOfFile(h, accesses[k], 0, 0, 0);
            printf("  MapViewOfFile %#lx: %s", accesses[k], p ? "view" : "NULL");
            query(p);
            UnmapViewOfFile(p);
        }
        if (h)
            CloseHandle(h);
    }
}

int main(void)
{
    HMODULE nt = GetModuleHandleA("ntdll.dll");
    nt_allocate = (Allocate)GetProcAddress(nt, "NtAllocateVirtualMemory");
    nt_protect = (Protect)GetProcAddress(nt, "NtProtectVirtualMemory");
    nt_create_section = (CreateSection)GetProcAddress(nt, "NtCreateSection");
    nt_map_view = (MapView)GetProcAddress(nt, "NtMapViewOfSection");
    printf("a program's own memory\n");
    own_memory();
    printf("VirtualAlloc\n");
    virtual_alloc();
    printf("contents\n");
    contents();
    printf("sections of memory\n");
    sections();
    printf("copies\n");
    fresh();
    printf("reserved sections\n");
    reserved();
    printf("sections of a file\n");
    files();
    printf("an image\n");
    image();
    printf("file mappings\n");
    mappings();
    return 0;
}
