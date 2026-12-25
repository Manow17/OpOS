// msvcrt.dll's table of file descriptors, which MinGW's older runtimes read
// and change through __pioinfo and __badioinfo.
// toolchains: md
#include <stdio.h>
#include <string.h>
#include <windows.h>

typedef struct {
    intptr_t handle;
    unsigned char flags, ahead[3];
    unsigned state;
    CRITICAL_SECTION lock;
} Entry;

static Entry **table;
static int(__cdecl *open_)(const char *, int, int);
static int(__cdecl *close_)(int);
static int(__cdecl *setmode_)(int, int);
static int(__cdecl *read_)(int, void *, unsigned);
static int(__cdecl *write_)(int, const void *, unsigned);
static int(__cdecl *adopt)(intptr_t, int);
static intptr_t(__cdecl *handle_of)(int);
static size_t(__cdecl *msize)(void *);

static void show(const char *what, const Entry *e) {
    printf("%s: handle %s, flags %02x, ahead %02x %02x %02x, lock %s\n", what, e->handle == -1 ? "none" : "set", e->flags, e->ahead[0],
           e->ahead[1], e->ahead[2], e->state & 4 ? "made" : "not made");
}

static Entry *entry(int fd) { return &table[fd / 32][fd % 32]; }

int main(void) {
    const char *name = "crtfdtable.tmp";
    HMODULE m = LoadLibraryA("msvcrt.dll");
    table = (Entry **)GetProcAddress(m, "__pioinfo");
    Entry *bad = (Entry *)GetProcAddress(m, "__badioinfo");
    open_ = (void *)GetProcAddress(m, "_open");
    close_ = (void *)GetProcAddress(m, "_close");
    setmode_ = (void *)GetProcAddress(m, "_setmode");
    read_ = (void *)GetProcAddress(m, "_read");
    write_ = (void *)GetProcAddress(m, "_write");
    adopt = (void *)GetProcAddress(m, "_open_osfhandle");
    handle_of = (void *)GetProcAddress(m, "_get_osfhandle");
    msize = (void *)GetProcAddress(m, "_msize");
    if (!table || !bad) return printf("no table\n"), 1;

    printf("entry of %d bytes, first block of %d\n", (int)sizeof(Entry), (int)msize(table[0]));
    show("bad", bad);
    show("never used", entry(31));

    int binary = open_(name, 0x8000 | 0x100 | 2, 0600), text = open_(name, 0x4000 | 8 | 2, 0);
    int device = open_("NUL", 0x4000 | 2, 0), kept = open_(name, 0x8080, 0);
    printf("descriptors %d %d %d %d\n", binary, text, device, kept);
    show("binary", entry(binary));
    show("text, append", entry(text));
    show("device", entry(device));
    show("not inherited", entry(kept));
    printf("handle as _get_osfhandle: %d\n", entry(binary)->handle == handle_of(binary));

    // A mode set in the table is the mode, both ways.
    char back[8] = {0};
    entry(binary)->flags |= 0x80;
    printf("text by the table: _setmode %x", setmode_(binary, 0x8000));
    printf(", then flags %02x\n", entry(binary)->flags);
    entry(binary)->flags |= 0x80;
    write_(binary, "a\nb", 3);
    int got = read_(kept, back, 8);
    printf("written %d:", got);
    for (int i = 0; i < got; i++) printf(" %02x", back[i]);
    printf("\n");
    got = read_(kept, back, 8);
    printf("read %d at the end\n", got);
    show("at the end", entry(kept));

    // The byte after a CR from a pipe waits in the table.
    HANDLE from, to;
    DWORD n;
    CreatePipe(&from, &to, NULL, 0);
    int pipe = adopt((intptr_t)from, 0x4000);
    WriteFile(to, "\rx", 2, &n, NULL);
    show("pipe", entry(pipe));
    got = read_(pipe, back, 1);
    printf("read %d: %02x\n", got, back[0]);
    show("pipe, one ahead", entry(pipe));
    CloseHandle(to);  // the next read asks the pipe too, and would wait
    got = read_(pipe, back, 1);
    printf("read %d: %02x\n", got, back[0]);
    show("pipe, none ahead", entry(pipe));
    close_(pipe);

    close_(binary);
    show("closed", entry(binary));
    close_(text);
    close_(device);
    close_(kept);

    int many[40];
    printf("second block before: %d", table[1] != NULL);
    for (int i = 0; i < 40; i++) many[i] = open_("NUL", 0x8002, 0);
    printf(", after %d descriptors: %d\n", many[39] + 1, table[1] != NULL);
    show("first of the second", entry(32));
    for (int i = 0; i < 40; i++) close_(many[i]);
    printf("still there: %d, third: %d\n", table[1] != NULL, table[2] != NULL);
    DeleteFileA(name);
    return 0;
}
