/* The mmio functions' buffer: what reads, writes, seeks, mmioFlush,
   mmioSetBuffer, mmioAdvance and mmioSetInfo leave in MMIOINFO, on a
   file and on memory files (a program's buffer, one that winmm allocates
   and lets grow), wrong arguments and wrong handles. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>

static char mine[256], text[1024];
static HMMIO h;

/* The file's state, its buffer's pointers as offsets. */
static void show(const char *what, const MMIOINFO *i)
{
    const char *b = i->pchBuffer;
    printf("  %s: flags %#lx, %s buffer of %ld, next %d, read to %d, write to %d, at %ld, disk %ld\n", what, i->dwFlags,
        b == NULL ? "no" : b == mine ? "my" : "its", i->cchBuffer, (int)(i->pchNext - b), (int)(i->pchEndRead - b),
        (int)(i->pchEndWrite - b), i->lBufOffset, i->lDiskOffset);
}

static void info(void)
{
    MMIOINFO i;
    memset(&i, 0xCC, sizeof i);
    MMRESULT r = mmioGetInfo(h, &i, 0);
    if (r != 0)
        printf("  mmioGetInfo: %u\n", r);
    else
        show("now", &i);
}

#define DO(call) do { long r_ = (long)(call); printf("%s: %ld\n", #call, r_); info(); } while (0)
#define SAY(call) do { long r_ = (long)(call); printf("%s: %ld\n", #call, r_); } while (0)

static void open_memory(char *buffer, LONG size, DWORD grow, DWORD flags)
{
    MMIOINFO i;
    memset(&i, 0, sizeof i);
    i.fccIOProc = FOURCC_MEM;
    i.pchBuffer = buffer;
    i.cchBuffer = size;
    i.adwInfo[0] = grow;
    i.wErrorRet = 99;
    h = mmioOpenA(NULL, &i, flags);
    printf("== memory: %s buffer of %ld, growing by %ld, flags %#lx: %d, error %u\n", buffer ? "my" : "its", size, (long)grow, flags, h != NULL, i.wErrorRet);
    if (h != NULL)
        info();
}

static void on_a_file(char *name)
{
    HANDLE f = CreateFileA(name, GENERIC_WRITE, 0, NULL, CREATE_ALWAYS, 0, NULL);
    DWORD n;
    for (int k = 0; k < 200; k++)
        text[k] = (char)('0' + k % 10);
    WriteFile(f, text, 200, &n, NULL);
    CloseHandle(f);

    printf("== without a buffer\n");
    h = mmioOpenA(name, NULL, MMIO_READWRITE);
    info();
    DO(mmioRead(h, text, 10));
    printf("  '%.10s'\n", text);
    DO(mmioRead(h, text, 0));
    DO(mmioRead(h, text, -1));
    DO(mmioRead(h, text, 500));
    DO(mmioRead(h, text, 5));
    DO(mmioSeek(h, 5, SEEK_SET));
    DO(mmioSeek(h, 5, SEEK_CUR));
    DO(mmioSeek(h, 5, SEEK_END));
    DO(mmioSeek(h, -5, SEEK_END));
    DO(mmioSeek(h, -500, SEEK_SET));
    DO(mmioSeek(h, 3, 3));
    DO(mmioSeek(h, -300, SEEK_CUR));
    DO(mmioWrite(h, "abc", 3));
    DO(mmioWrite(h, "abc", 3));
    DO(mmioWrite(h, "abc", 0));
    DO(mmioWrite(h, "abc", -1));
    DO(mmioFlush(h, 0));
    DO(mmioFlush(h, MMIO_EMPTYBUF));
    DO(mmioAdvance(h, NULL, MMIO_READ));
    SAY(mmioClose(h, 0));
    SAY(mmioClose(h, 0));

    printf("== with a buffer of 16\n");
    MMIOINFO i;
    memset(&i, 0, sizeof i);
    i.cchBuffer = 16;
    h = mmioOpenA(name, &i, MMIO_READWRITE);
    info();
    DO(mmioRead(h, text, 4));
    DO(mmioRead(h, text, 20));
    DO(mmioRead(h, text, 40));
    DO(mmioRead(h, text, 16));
    DO(mmioRead(h, text, 17));
    DO(mmioSeek(h, -20, SEEK_CUR));
    DO(mmioRead(h, text, 3));
    DO(mmioSeek(h, 12, SEEK_CUR));
    DO(mmioSeek(h, 2, SEEK_CUR));
    DO(mmioSeek(h, 190, SEEK_SET));
    DO(mmioRead(h, text, 3));
    DO(mmioSeek(h, 200, SEEK_SET));
    DO(mmioRead(h, text, 3));
    DO(mmioSeek(h, 0, SEEK_SET));
    DO(mmioWrite(h, "abcde", 5));
    DO(mmioRead(h, text, 3));
    DO(mmioWrite(h, "xy", 2));
    DO(mmioSeek(h, 3, SEEK_SET));
    DO(mmioWrite(h, "0123456789abcdefghijklmnopqrstuvwxyz", 36));
    DO(mmioWrite(h, "0123456789abcdef", 16));
    DO(mmioWrite(h, "q", 1));
    DO(mmioFlush(h, 0));
    DO(mmioWrite(h, "rs", 2));
    DO(mmioFlush(h, MMIO_EMPTYBUF));
    DO(mmioWrite(h, "end", 3));
    DO(mmioSeek(h, 0, SEEK_END));
    DO(mmioWrite(h, "longer", 6));
    DO(mmioSeek(h, 0, SEEK_END));
    DO(mmioSeek(h, -4, SEEK_CUR));
    DO(mmioSeek(h, 1, SEEK_END));
    DO(mmioSeek(h, -1, SEEK_END));
    DO(mmioSeek(h, 9, SEEK_END));
    DO(mmioSeek(h, 0x7FFFFFFF, SEEK_SET));
    DO(mmioSeek(h, 1, SEEK_CUR));
    DO(mmioRead(h, text, 1));
    DO(mmioRead(h, text, 30));

    printf("== other buffers\n");
    DO(mmioSeek(h, 20, SEEK_SET));
    DO(mmioRead(h, text, 10));
    DO(mmioWrite(h, "W", 1));
    DO(mmioSetBuffer(h, NULL, 32, 0));
    DO(mmioSetBuffer(h, NULL, 11, 0));
    DO(mmioSetBuffer(h, NULL, 5, 0));
    DO(mmioRead(h, text, 3));
    DO(mmioWrite(h, "X", 1));
    DO(mmioSetBuffer(h, mine, 60, 0));
    DO(mmioRead(h, text, 3));
    DO(mmioSetBuffer(h, mine, 60, 0));
    DO(mmioRead(h, text, 3));
    DO(mmioSetBuffer(h, NULL, 0, 0));
    DO(mmioRead(h, text, 3));
    DO(mmioSetBuffer(h, mine, 0, 0));
    DO(mmioRead(h, text, 3));
    DO(mmioSetBuffer(h, NULL, -1, 0));
    DO(mmioRead(h, text, 3));
    DO(mmioSetBuffer(h, NULL, 16, 7));

    printf("== the buffer used directly\n");
    DO(mmioSeek(h, 0, SEEK_SET));
    DO(mmioAdvance(h, NULL, MMIO_READ));
    DO(mmioRead(h, text, 3));
    mmioGetInfo(h, &i, 0);
    printf("  '%.13s'\n", i.pchNext);
    i.pchNext = i.pchBuffer + 7;
    DO(mmioAdvance(h, &i, MMIO_READ));
    show("mine", &i);
    i.pchNext = i.pchEndRead;
    DO(mmioAdvance(h, &i, MMIO_READ));
    memcpy(i.pchNext, "AB", 2);
    i.pchNext += 2;
    i.dwFlags |= MMIO_DIRTY;
    DO(mmioAdvance(h, &i, MMIO_WRITE));
    show("mine", &i);
    memcpy(i.pchNext, "CDE", 3);
    i.pchNext += 3;
    i.dwFlags |= MMIO_DIRTY;
    DO(mmioSetInfo(h, &i, 0));
    DO(mmioSeek(h, 1, SEEK_SET));
    DO(mmioSeek(h, 190, SEEK_SET));
    DO(mmioAdvance(h, NULL, MMIO_READ));
    DO(mmioSeek(h, 0, SEEK_END));
    DO(mmioAdvance(h, NULL, MMIO_READ));
    mmioGetInfo(h, &i, 0);
    i.pIOProc = NULL;
    SAY(mmioSetInfo(h, &i, 0));
    SAY(mmioClose(h, 0));

    f = CreateFileA(name, GENERIC_READ, 0, NULL, OPEN_EXISTING, 0, NULL);
    memset(text, 0, sizeof text);
    ReadFile(f, text, sizeof text - 1, &n, NULL);
    CloseHandle(f);
    printf("the file, %lu bytes: %s\n", n, text);

    printf("== MMIO_ALLOCBUF\n");
    h = mmioOpenA(name, NULL, MMIO_READ | MMIO_ALLOCBUF);
    info();
    DO(mmioRead(h, text, 3));
    DO(mmioWrite(h, "x", 1));
    DO(mmioFlush(h, 0)); /* the file is not open for writing */
    SAY(mmioClose(h, 0));
    info();
    mmioGetInfo(h, &i, 0);
    i.dwFlags &= ~MMIO_DIRTY;
    SAY(mmioSetInfo(h, &i, 0));
    SAY(mmioClose(h, 0));
    memset(&i, 0, sizeof i);
    i.cchBuffer = 32;
    i.pchBuffer = mine;
    h = mmioOpenA(name, &i, MMIO_READ | MMIO_ALLOCBUF);
    info();
    SAY(mmioClose(h, 0));
}

static void on_memory(void)
{
    for (int k = 0; k < 100; k++)
        mine[k] = (char)('0' + k % 10);
    memset(text, 'T', sizeof text);
    open_memory(mine, 40, 0, MMIO_READ);
    DO(mmioRead(h, text, 10));
    DO(mmioRead(h, text, 50));
    DO(mmioRead(h, text, 1));
    DO(mmioRead(h, text, -1));
    DO(mmioSeek(h, 5, SEEK_END));
    DO(mmioSeek(h, -5, SEEK_END));
    DO(mmioSeek(h, 40, SEEK_SET));
    DO(mmioSeek(h, 41, SEEK_SET));
    DO(mmioSeek(h, -1, SEEK_SET));
    DO(mmioSeek(h, 0x7FFFFFFF, SEEK_CUR));
    DO(mmioSeek(h, 3, 3));
    DO(mmioWrite(h, "ab", 2)); /* MMIO_READ does not matter */
    DO(mmioFlush(h, 0));
    DO(mmioFlush(h, MMIO_EMPTYBUF));
    DO(mmioAdvance(h, NULL, MMIO_READ));
    DO(mmioAdvance(h, NULL, MMIO_WRITE));
    DO(mmioSeek(h, 38, SEEK_SET));
    DO(mmioWrite(h, "abcd", 4));
    DO(mmioSetBuffer(h, NULL, 0, 0));
    SAY(mmioClose(h, 0));

    open_memory(mine, 40, 0, MMIO_READWRITE | MMIO_CREATE);
    DO(mmioRead(h, text + 900, 3));
    DO(mmioWrite(h, text, 10));
    DO(mmioSeek(h, 0, SEEK_END));
    DO(mmioSeek(h, 5, SEEK_SET));
    DO(mmioSeek(h, 20, SEEK_SET));
    DO(mmioWrite(h, text, 10));
    DO(mmioWrite(h, text, 31));
    SAY(mmioClose(h, 0));
    printf("  '%.20s'\n", mine);

    open_memory(NULL, 40, 0, MMIO_READWRITE);
    DO(mmioWrite(h, text, 10));
    DO(mmioWrite(h, text, 31));
    SAY(mmioClose(h, 0));

    open_memory(NULL, 16, 16, MMIO_READWRITE | MMIO_CREATE);
    DO(mmioWrite(h, "0123456789abcdef", 16));
    DO(mmioWrite(h, "g", 1));
    DO(mmioWrite(h, text, 300));
    DO(mmioAdvance(h, NULL, MMIO_WRITE));
    DO(mmioAdvance(h, NULL, MMIO_WRITE));
    DO(mmioSeek(h, 10, SEEK_SET));
    DO(mmioAdvance(h, NULL, MMIO_WRITE));
    DO(mmioRead(h, text, 10));
    printf("  '%.10s'\n", text);
    DO(mmioSetBuffer(h, NULL, 100, 0));
    DO(mmioSetBuffer(h, NULL, 1000, 0));
    SAY(mmioSendMessage(h, MMIOM_READ, (LPARAM)text, 3));
    SAY(mmioSendMessage(h, MMIOM_WRITE, (LPARAM)text, 3));
    SAY(mmioSendMessage(h, MMIOM_SEEK, 0, 0));
    SAY(mmioSendMessage(h, MMIOM_USER, 0, 0));
    SAY(mmioClose(h, 0));

    open_memory(NULL, 16, 16, MMIO_READWRITE);
    MMIOINFO i;
    mmioGetInfo(h, &i, 0);
    memset(i.pchNext, 'k', 16);
    i.pchNext = i.pchEndWrite;
    i.dwFlags |= MMIO_DIRTY;
    DO(mmioAdvance(h, &i, MMIO_WRITE));
    show("mine", &i);
    i.pchNext[0] = 'q';
    i.pchNext++;
    DO(mmioSetInfo(h, &i, 0));
    SAY(mmioClose(h, 0));

    /* GlobalAlloc's memory may grow, and is the program's to free. */
    HGLOBAL global = GlobalAlloc(GMEM_FIXED, 40);
    open_memory((char *)global, 40, 16, MMIO_READWRITE);
    SAY(mmioWrite(h, text, 60));
    mmioGetInfo(h, &i, 0);
    printf("  size %ld\n", i.cchBuffer);
    SAY(mmioClose(h, 0));
    printf("  freed: %d\n", GlobalFree((HGLOBAL)i.pchBuffer) == NULL);

    open_memory(NULL, 0, 16, MMIO_READWRITE);
    DO(mmioWrite(h, text, 1));
    DO(mmioRead(h, text, 1));
    DO(mmioAdvance(h, NULL, MMIO_WRITE));
    SAY(mmioClose(h, 0));
    open_memory(NULL, 0, 0, MMIO_ALLOCBUF);
    SAY(mmioClose(h, 0));
    open_memory(NULL, -5, 16, MMIO_READWRITE);
    SAY(mmioClose(h, 0));
    open_memory(mine, -1, 0, MMIO_READ);
    DO(mmioRead(h, text, 1));
    SAY(mmioClose(h, 0));
    open_memory(mine, 40, 0, MMIO_EXIST);
    open_memory(mine, 40, 0, MMIO_PARSE);
    open_memory(mine, 40, 0, MMIO_DELETE);
    open_memory(mine, 40, 0, MMIO_GETTEMP);
}

static void wrong_handle(const char *what)
{
    MMIOINFO i;
    MMCKINFO c;
    memset(&i, 0, sizeof i);
    memset(&c, 0, sizeof c);
    printf("== %s\n", what);
    SAY(mmioClose(h, 0));
    SAY(mmioRead(h, text, 1));
    SAY(mmioWrite(h, text, 1));
    SAY(mmioSeek(h, 0, SEEK_CUR));
    SAY(mmioGetInfo(h, &i, 0));
    SAY(mmioSetInfo(h, &i, 0));
    SAY(mmioSetBuffer(h, NULL, 0, 0));
    SAY(mmioFlush(h, 0));
    SAY(mmioAdvance(h, NULL, 0));
    SAY(mmioSendMessage(h, MMIOM_USER, 0, 0));
    SAY(mmioAscend(h, &c, 0));
    SAY(mmioCreateChunk(h, &c, 0));
    if (h == NULL)
        SAY(mmioDescend(h, &c, NULL, 0));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    /* A name of this build's own: mmio-<build>. */
    char name[MAX_PATH + 8];
    GetModuleFileNameA(NULL, name, MAX_PATH);
    if (strrchr(name, '.'))
        strcpy(strrchr(name, '.'), ".data");
    char *file = strrchr(name, '\\') ? strrchr(name, '\\') + 1 : name;

    printf("MMIOINFO %d: %d %d %d %d %d; MMCKINFO %d\n", (int)sizeof(MMIOINFO), (int)offsetof(MMIOINFO, pIOProc), (int)offsetof(MMIOINFO, htask),
        (int)offsetof(MMIOINFO, pchBuffer), (int)offsetof(MMIOINFO, lBufOffset), (int)offsetof(MMIOINFO, hmmio), (int)sizeof(MMCKINFO));
    on_a_file(file);
    on_memory();

    open_memory(mine, 40, 0, MMIO_READ);
    printf("== NULL\n");
    SAY(mmioRead(h, NULL, 5));
    SAY(mmioRead(h, NULL, 0));
    SAY(mmioWrite(h, NULL, 0));
    SAY(mmioGetInfo(h, NULL, 0));
    SAY(mmioSetInfo(h, NULL, 0));
    SAY(mmioDescend(h, NULL, NULL, 0));
    SAY(mmioAscend(h, NULL, 0));
    SAY(mmioCreateChunk(h, NULL, 0));
    SAY(mmioClose(h, 0));
    h = NULL;
    wrong_handle("no handle");
    h = (HMMIO)(LONG_PTR)0x1234;
    wrong_handle("0x1234");
    h = (HMMIO)mine;
    wrong_handle("something else's address");
    DeleteFileA(file);
    return 0;
}
