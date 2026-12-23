/* mmioCreateChunk, mmioAscend and mmioDescend: a file of nested chunks
   written and read back, with and without a buffer and in memory; odd
   sizes and their pad byte; sizes that mmioAscend corrects; searches by
   id and type, in a parent and without; chunks cut by the end of the
   file (on a disk they get shorter), longer than their parent or the
   file, and sizes that wrap around. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

#define FCC(a, b, c, d) mmioFOURCC(a, b, c, d)

static HMMIO h;

static const char *fcc(FOURCC f)
{
    static char s[4][12];
    static int k;
    char *to = s[k++ % 4];
    memcpy(to, &f, 4);
    to[4] = 0;
    for (int c = 0; c < 4; c++)
        if (to[c] < ' ' || to[c] > '~') {
            sprintf(to, "%#lx", f);
            break;
        }
    return to;
}

static void show(const char *what, MMRESULT r, const MMCKINFO *c)
{
    LONG at = mmioSeek(h, 0, SEEK_CUR);
    printf("%s: %u, at %ld; %s, %lu bytes, type %s, data at %lu, flags %#lx\n", what, r, at, fcc(c->ckid), c->cksize, fcc(c->fccType), c->dwDataOffset, c->dwFlags);
}

static MMRESULT down(const char *what, MMCKINFO *c, const MMCKINFO *parent, UINT flags)
{
    MMRESULT r = mmioDescend(h, c, parent, flags);
    show(what, r, c);
    return r;
}

static void up(const char *what, MMCKINFO *c, UINT flags)
{
    MMRESULT r = mmioAscend(h, c, flags);
    show(what, r, c);
}

static void create(const char *what, MMCKINFO *c, UINT flags)
{
    MMRESULT r = mmioCreateChunk(h, c, flags);
    show(what, r, c);
}

static MMCKINFO chunk(FOURCC id, DWORD size, FOURCC type)
{
    MMCKINFO c;
    memset(&c, 0x11, sizeof c);
    c.ckid = id;
    c.cksize = size;
    c.fccType = type;
    return c;
}

/* A memory file of these bytes; `size` of them. */
static char image[512];

static void on_image(LONG size)
{
    MMIOINFO i;
    memset(&i, 0, sizeof i);
    i.fccIOProc = FOURCC_MEM;
    i.pchBuffer = image;
    i.cchBuffer = size;
    h = mmioOpenA(NULL, &i, MMIO_READWRITE);
}

static LONG put(LONG at, const char *id, DWORD size, const char *type)
{
    memcpy(image + at, id, 4);
    memcpy(image + at + 4, &size, 4);
    if (type != NULL)
        memcpy(image + at + 8, type, 4);
    return at + (type != NULL ? 12 : 8);
}

static void write_file(void)
{
    MMCKINFO riff = chunk(1, 0, FCC('W', 'A', 'V', 'E'));
    create("riff", &riff, MMIO_CREATERIFF);
    MMCKINFO c = chunk(FCC('f', 'm', 't', ' '), 16, 0);
    create("fmt, 16 bytes announced", &c, 0);
    mmioWrite(h, "0123456", 7);
    up("7 written", &c, 0);
    MMCKINFO list = chunk(1, 99, FCC('I', 'N', 'F', 'O'));
    create("list", &list, MMIO_CREATELIST);
    c = chunk(FCC('I', 'N', 'A', 'M'), 4, 0);
    create("the right size", &c, 0);
    mmioWrite(h, "name", 4);
    up("4 written", &c, 0);
    c = chunk(FCC('I', 'A', 'R', 'T'), 0, 0);
    create("empty", &c, 0);
    up("empty", &c, 0);
    up("list", &list, 0);
    c = chunk(FCC('d', 'a', 't', 'a'), 3, 0);
    create("data", &c, 0);
    mmioWrite(h, "abc", 3);
    up("the right odd size", &c, 0);
    up("riff", &riff, 0);
    up("riff again", &riff, 0);
}

static void read_file(void)
{
    MMCKINFO riff = chunk(1, 2, 3), list, c;
    mmioSeek(h, 0, SEEK_SET);
    down("riff", &riff, NULL, 0);
    c = chunk(1, 2, 3);
    down("fmt", &c, &riff, 0);
    up("fmt", &c, 0);
    list = chunk(1, 2, 3);
    down("list", &list, &riff, 0);
    down("in the list", &c, &list, 0);
    up("in the list", &c, 0);
    down("in the list", &c, &list, 0);
    up("in the list", &c, 0);
    down("the list's end", &c, &list, 0);
    up("list", &list, 0);
    down("data", &c, &riff, 0);
    up("data", &c, 0);
    down("the end", &c, &riff, 0);
    up("riff", &riff, 0);
    down("the end", &c, NULL, 0);

    mmioSeek(h, 0, SEEK_SET);
    riff = chunk(0, 0, FCC('W', 'A', 'V', 'E'));
    down("find WAVE", &riff, NULL, MMIO_FINDRIFF);
    c = chunk(FCC('d', 'a', 't', 'a'), 0, 0);
    down("find data", &c, &riff, MMIO_FINDCHUNK);
    mmioSeek(h, 12, SEEK_SET);
    c = chunk(0, 0, FCC('I', 'N', 'F', 'O'));
    down("find INFO", &c, &riff, MMIO_FINDLIST);
    mmioSeek(h, 12, SEEK_SET);
    c = chunk(0, 0, FCC('N', 'O', 'N', 'E'));
    down("find another list", &c, &riff, MMIO_FINDLIST);
    mmioSeek(h, 12, SEEK_SET);
    c = chunk(FCC('I', 'N', 'A', 'M'), 0, 0);
    down("find what is in the list", &c, &riff, MMIO_FINDCHUNK);
    mmioSeek(h, 0, SEEK_SET);
    c = chunk(0, 0, FCC('A', 'V', 'I', ' '));
    down("find AVI", &c, NULL, MMIO_FINDRIFF);
}

static void searches(void)
{
    printf("== types and combined flags\n");
    memset(image, 0, sizeof image);
    put(0, "RIFF", 4, "WAVE");
    put(12, "RIFF", 4, "AVI ");
    put(24, "LIST", 4, "AVI ");
    put(36, "abcd", 4, NULL);
    on_image(60);
    static const struct {
        const char *what;
        FOURCC id, type;
        UINT flags;
    } cases[] = {
        {"a RIFF of any type", 0, 0, MMIO_FINDRIFF},
        {"a LIST of any type", 0, 0, MMIO_FINDLIST},
        {"the second RIFF", 0, FCC('A', 'V', 'I', ' '), MMIO_FINDRIFF},
        {"RIFF by its id: the type is ignored", FOURCC_RIFF, FCC('A', 'V', 'I', ' '), MMIO_FINDCHUNK},
        {"LIST by its id", FOURCC_LIST, 1, MMIO_FINDCHUNK},
        {"a chunk with a type asked for", FCC('a', 'b', 'c', 'd'), 1, MMIO_FINDCHUNK},
        {"id 0", 0, 1, MMIO_FINDCHUNK},
        {"chunk and RIFF", FCC('a', 'b', 'c', 'd'), 0, MMIO_FINDCHUNK | MMIO_FINDRIFF},
        {"chunk and LIST", FCC('a', 'b', 'c', 'd'), 0, MMIO_FINDCHUNK | MMIO_FINDLIST},
        {"RIFF and LIST", 0, FCC('A', 'V', 'I', ' '), MMIO_FINDRIFF | MMIO_FINDLIST},
        {"flag 1", 5, 6, 1},
        {"flag 0x80", 5, 6, 0x80},
    };
    for (size_t k = 0; k < sizeof cases / sizeof *cases; k++) {
        MMCKINFO c = chunk(cases[k].id, 7, cases[k].type);
        mmioSeek(h, 0, SEEK_SET);
        down(cases[k].what, &c, NULL, cases[k].flags);
    }
    mmioClose(h, 0);
}

static void damaged(void)
{
    printf("== cut files\n");
    for (LONG n = 0; n < 13; n++) {
        put(0, "RIFF", 50, "WAVE");
        on_image(n);
        MMCKINFO c = chunk(0x11111111, 0x11111111, 0x11111111);
        printf("%ld bytes, ", n);
        down("any", &c, NULL, 0);
        mmioClose(h, 0);
    }

    printf("== parents\n");
    memset(image, 0, sizeof image);
    put(0, "aaaa", 10, NULL);
    put(18, "bbbb", 0x1000, NULL);
    on_image(100);
    static const struct { DWORD data, size; } parents[] = {
        {0, 0}, {0, 17}, {0, 18}, {0, 19}, {0, 26}, {10, 8}, {10, 9}, {10, 0x7FFFFFFF}, {0, 0xFFFFFFF0}, {10, 0xFFFFFFFF}, {500, 100},
    };
    for (size_t k = 0; k < sizeof parents / sizeof *parents; k++) {
        MMCKINFO parent = chunk(1, parents[k].size, 1), c = chunk(1, 1, 1);
        parent.dwDataOffset = parents[k].data;
        mmioSeek(h, 18, SEEK_SET);
        printf("%#lx bytes at %lu, ", parent.cksize, parent.dwDataOffset);
        down("any", &c, &parent, 0);
    }
    MMCKINFO c = chunk(FCC('b', 'b', 'b', 'b'), 0, 0);
    mmioSeek(h, 0, SEEK_SET);
    down("longer than the file", &c, NULL, MMIO_FINDCHUNK);
    up("which is no way on in memory", &c, 0);
    mmioClose(h, 0);

    printf("== hostile sizes\n");
    static const DWORD sizes[] = {0xFFFFFFFF, 0xFFFFFFF8, 0xFFFFFFEC, 0xFFFFFFE0, 0x80000000, 0x7FFFFFFF, 0x7FFFFFEB, 0x7FFFFFEA, 1000};
    for (size_t k = 0; k < sizeof sizes / sizeof *sizes; k++) {
        memset(image, 0, sizeof image);
        put(0, "aaaa", 4, NULL);
        put(12, "bbbb", sizes[k], NULL);
        put(24, "cccc", 4, NULL);
        on_image(60);
        c = chunk(FCC('n', 'o', 'n', 'e'), 0, 0);
        printf("%#lx, ", sizes[k]);
        down("find", &c, NULL, MMIO_FINDCHUNK);
        c.dwDataOffset = 20;
        c.cksize = sizes[k];
        up("  ascend", &c, 0);
        mmioClose(h, 0);
    }
}

/* mmioDescend asks the disk how long the file is. */
static void on_disk(const char *file)
{
    static const LONG lengths[] = {0, 7, 8, 11, 12, 13, 17, 20, 25, 31, 32, 33, 40};
    static const DWORD sizes[] = {13, 0x7FFFFFFF, 0xFFFFFFF7, 0xFFFFFFF8};
    printf("== cut files on disk\n");
    for (size_t k = 0; k < sizeof lengths / sizeof *lengths; k++)
        for (int s = 0; s < 4; s++) {
            DWORD n;
            memset(image, 0, sizeof image);
            put(0, "RIFF", sizes[s], "WAVE");
            put(12, "abcd", sizes[s], NULL);
            HANDLE f = CreateFileA(file, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
            WriteFile(f, image, lengths[k], &n, NULL);
            CloseHandle(f);
            h = mmioOpenA((LPSTR)file, NULL, MMIO_READ | (s == 1 ? MMIO_ALLOCBUF : 0));
            MMCKINFO riff = chunk(1, 2, 3), c = chunk(FCC('n', 'o', 'n', 'e'), 2, 3);
            printf("%#lx in %ld bytes, ", sizes[s], lengths[k]);
            if (down("RIFF", &riff, NULL, 0) == 0) {
                down("  inside", &c, &riff, 0);
                up("  inside", &c, 0);
                mmioSeek(h, 12, SEEK_SET);
                c = chunk(FCC('n', 'o', 'n', 'e'), 2, 3);
                down("  find", &c, &riff, MMIO_FINDCHUNK);
            }
            mmioClose(h, 0);
        }
}

static void ascending(void)
{
    printf("== ascending by hand\n");
    memset(image, '.', sizeof image);
    on_image(100);
    MMCKINFO c = chunk(FCC('q', 'q', 'q', 'q'), 5, 0);
    c.dwDataOffset = 3;
    c.dwFlags = 0xFF;
    up("other flags of a chunk", &c, 0);
    up("flags", &c, 1);
    c = chunk(FCC('q', 'q', 'q', 'q'), 5, 0);
    mmioSeek(h, 0, SEEK_SET);
    create("create", &c, 0);
    mmioWrite(h, "abcde", 5);
    c.dwFlags = 0;
    up("not marked as new", &c, 0);
    printf("  %.4s%d %.8s\n", image, image[4], image + 8);
    mmioSeek(h, 11, SEEK_SET);
    c.dwFlags = MMIO_DIRTY | 3;
    up("shorter, from the middle", &c, 0);
    printf("  %.4s%d %.3s%d%.4s\n", image, image[4], image + 8, image[11], image + 12);
    mmioSeek(h, 4, SEEK_SET);
    up("before its start", &c, 0);
    mmioSeek(h, 9, SEEK_SET);
    c.dwDataOffset = 3;
    up("whose size has no place", &c, 0);
    mmioSeek(h, 99, SEEK_SET);
    c.dwDataOffset = 50;
    up("up to the end", &c, 0);
    c.dwDataOffset = 51;
    up("no room to grow", &c, 0);
    c.dwDataOffset = 99;
    up("no room for the pad byte", &c, 0);

    printf("== creating\n");
    static const UINT flags[] = {MMIO_CREATERIFF | MMIO_CREATELIST, 1, 0x10, 0x80};
    for (int k = 0; k < 4; k++) {
        c = chunk(5, 6, 7);
        mmioSeek(h, 20, SEEK_SET);
        printf("%#x, ", flags[k]);
        create("create", &c, flags[k]);
    }
    c = chunk(FOURCC_RIFF, 6, 7);
    create("RIFF by its id", &c, 0);
    c = chunk(5, 6, 7);
    mmioSeek(h, 95, SEEK_SET);
    create("no room", &c, 0);
    create("no room", &c, MMIO_CREATELIST);
    mmioClose(h, 0);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    char name[MAX_PATH + 8], bytes[256];
    GetModuleFileNameA(NULL, name, MAX_PATH);
    if (strrchr(name, '.'))
        strcpy(strrchr(name, '.'), ".data");
    char *file = strrchr(name, '\\') ? strrchr(name, '\\') + 1 : name;

    /* On the disk without a buffer and with two sizes, and in memory. */
    for (int k = 0; k < 4; k++) {
        MMIOINFO i;
        memset(&i, 0, sizeof i);
        i.cchBuffer = k == 1 ? 16 : k == 2 ? 100 : k == 3 ? 32 : 0;
        if (k == 3) {
            i.fccIOProc = FOURCC_MEM;
            i.adwInfo[0] = 32;
        }
        printf("== %s, a buffer of %ld\n", k == 3 ? "in memory" : "on disk", i.cchBuffer);
        h = mmioOpenA(k == 3 ? NULL : file, &i, MMIO_CREATE | MMIO_READWRITE);
        write_file();
        LONG n = mmioSeek(h, 0, SEEK_CUR);
        mmioSeek(h, 0, SEEK_SET);
        LONG got = mmioRead(h, bytes, n);
        printf("%ld of %ld bytes:", got, n);
        for (LONG b = 0; b < got; b++)
            printf(bytes[b] >= ' ' && bytes[b] <= '~' ? "%c" : "<%d>", bytes[b]);
        printf("\n");
        read_file();
        printf("closed: %u\n", mmioClose(h, 0));
    }
    searches();
    damaged();
    on_disk(file);
    DeleteFileA(file);
    ascending();
    return 0;
}
