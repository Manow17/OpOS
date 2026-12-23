/* I/O procedures of a program: what mmioOpen and the other functions
   send them, in which order and with which parameters, how their errors
   and short transfers are answered, how one is chosen (by pIOProc, by
   fccIOProc, by the extension of "file.ext+element"), mmioInstallIOProc
   and which thread may remove what, the names they get from the W
   functions, mmioRename and mmioStringToFOURCC. */
// libs: winmm user32
#include <windows.h>
#include <mmsystem.h>
#include <stdio.h>
#include <string.h>

#define FCC(a, b, c, d) mmioFOURCC(a, b, c, d)

static char disk[1000], text[1000];
static LONG length;
/* How the procedure misbehaves: at most this much in a transfer, and
   messages that fail. */
static LONG at_most;
static UINT failing;
static LRESULT open_answer;
static BOOL quiet, meddling;
static HMMIO h;

static const char *fcc(FOURCC f)
{
    static char s[4][8];
    static int k;
    char *to = s[k++ % 4];
    if (f == 0)
        return "0";
    memcpy(to, &f, 4);
    to[4] = 0;
    return to;
}

/* A name; UTF-16 has a zero as its second byte, so none is shorter than
   two characters. */
static void name(LPARAM p)
{
    const unsigned char *s = (const unsigned char *)p;
    if (s == NULL) {
        printf(" no name");
        return;
    }
    printf(s[0] != 0 && s[1] == 0 ? " wide '" : " '");
    for (; *s != 0; s++)
        printf(*s < 128 ? "%c" : "<%x>", *s);
    printf("'");
}

static LRESULT memory(const char *who, MMIOINFO *i, UINT message, LPARAM a, LPARAM b)
{
    LONG n = (LONG)b;
    BOOL say = !quiet || message == MMIOM_OPEN || message == MMIOM_RENAME;
    if (say)
        printf("    %s:", who);
    switch (message) {
    case MMIOM_OPEN:
        printf(" open");
        name(a);
        printf(" %ld, flags %#lx, %s, error %u, buffer of %ld (%s), at %ld, disk %ld, info %lu %lu %lu, handle %s\n", (long)b, i->dwFlags, fcc(i->fccIOProc),
            i->wErrorRet, i->cchBuffer, i->pchBuffer ? "there" : "none", i->lBufOffset, i->lDiskOffset, i->adwInfo[0], i->adwInfo[1], i->adwInfo[2],
            (void *)i->hmmio == (void *)i ? "is the MMIOINFO" : "is something else");
        if (meddling) {
            i->adwInfo[1] = 12;
            i->lDiskOffset = 30;
            i->wErrorRet = 44;
            i->fccIOProc = FCC('M', 'I', 'N', 'E');
        }
        return open_answer;
    case MMIOM_CLOSE:
        if (say)
            printf(" close %ld %ld\n", (long)a, (long)b);
        return failing & 1u << MMIOM_CLOSE ? 55 : 0;
    case MMIOM_RENAME:
        printf(" rename");
        name(a);
        name(b);
        printf(", flags %#lx, %s, error %u, info %lu, handle %d\n", i->dwFlags, fcc(i->fccIOProc), i->wErrorRet, i->adwInfo[0], i->hmmio != NULL);
        return 66;
    case MMIOM_READ:
    case MMIOM_WRITE:
    case MMIOM_WRITEFLUSH: {
        LONG room = (message == MMIOM_READ ? length : (LONG)sizeof disk) - i->lDiskOffset;
        LONG done = n < room ? n : room;
        if (done > at_most)
            done = at_most;
        if (done < 0)
            done = 0;
        if (failing & 1u << message)
            done = -1;
        if (say)
            printf(" %s %ld at %ld: %ld\n", message == MMIOM_READ ? "read" : message == MMIOM_WRITE ? "write" : "write and flush", n, i->lDiskOffset, done);
        if (done <= 0)
            return done;
        if (message == MMIOM_READ)
            memcpy((void *)a, disk + i->lDiskOffset, done);
        else
            memcpy(disk + i->lDiskOffset, (void *)a, done);
        i->lDiskOffset += done;
        if (message != MMIOM_READ && length < i->lDiskOffset)
            length = i->lDiskOffset;
        return done;
    }
    case MMIOM_SEEK: {
        LONG to = (LONG)a + (b == SEEK_SET ? 0 : b == SEEK_CUR ? i->lDiskOffset : length);
        if (failing & 1u << MMIOM_SEEK || to < 0)
            to = -1;
        else
            i->lDiskOffset = to;
        if (say)
            printf(" seek %ld %ld: %ld\n", (long)a, (long)b, to);
        return to;
    }
    default:
        if (say)
            printf(" message %#x %ld %ld\n", message, (long)a, (long)b);
        return 77;
    }
}

static LRESULT CALLBACK first(LPSTR i, UINT message, LPARAM a, LPARAM b)
{
    return memory("first", (MMIOINFO *)i, message, a, b);
}

static LRESULT CALLBACK second(LPSTR i, UINT message, LPARAM a, LPARAM b)
{
    return memory("second", (MMIOINFO *)i, message, a, b);
}

static void info(void)
{
    MMIOINFO i;
    MMRESULT r = mmioGetInfo(h, &i, 0);
    if (r != 0) {
        printf("  no file: %u\n", r);
        return;
    }
    const char *b = i.pchBuffer;
    printf("  now: flags %#lx, next %d, read to %d, at %ld, disk %ld\n", i.dwFlags, (int)(i.pchNext - b), (int)(i.pchEndRead - b), i.lBufOffset, i.lDiskOffset);
}

#define DO(call) do { long r_ = (long)(call); printf("%s: %ld\n", #call, r_); info(); } while (0)
#define SAY(call) do { long r_ = (long)(call); printf("%s: %ld\n", #call, r_); } while (0)

static void open_with(LONG buffer, DWORD flags)
{
    MMIOINFO i;
    memset(&i, 0, sizeof i);
    i.pIOProc = first;
    i.cchBuffer = buffer;
    i.wErrorRet = 99;
    h = mmioOpenA("some name", &i, flags);
    printf("open: %d, error %u\n", h != NULL, i.wErrorRet);
}

static void messages(void)
{
    for (int k = 0; k < 200; k++)
        disk[k] = (char)('0' + k % 10);
    length = 200;
    at_most = sizeof disk;

    printf("== without a buffer\n");
    open_with(0, MMIO_READWRITE);
    DO(mmioRead(h, text, 10));
    DO(mmioSeek(h, 50, SEEK_SET));
    DO(mmioSeek(h, 5, SEEK_END));
    DO(mmioWrite(h, "abc", 3));
    DO(mmioSendMessage(h, MMIOM_USER + 5, 11, 22));
    DO(mmioSendMessage(h, 100, -1, 22));
    DO(mmioSendMessage(h, MMIOM_SEEK, 11, 0));
    SAY(mmioClose(h, MMIO_FHOPEN));

    printf("== with one of 16\n");
    open_with(16, MMIO_READWRITE);
    DO(mmioRead(h, text, 4));
    DO(mmioRead(h, text, 20));
    DO(mmioRead(h, text, 40));
    DO(mmioSeek(h, 50, SEEK_SET));
    DO(mmioWrite(h, "0123456789abcdefghijklmnopqrstuvwxyz", 36));
    DO(mmioWrite(h, "0123456789", 10));
    DO(mmioSeek(h, 0, SEEK_END));
    DO(mmioWrite(h, "0123456789", 10));
    DO(mmioRead(h, text, 1));
    DO(mmioSeek(h, 20, SEEK_SET));
    DO(mmioRead(h, text, 3));
    DO(mmioWrite(h, "Q", 1));
    SAY(mmioClose(h, 0));

    printf("== short transfers\n");
    length = 200;
    open_with(16, MMIO_READWRITE);
    at_most = 5;
    DO(mmioRead(h, text, 4));
    DO(mmioRead(h, text, 10));
    DO(mmioRead(h, text, 40));
    DO(mmioWrite(h, "abcdef", 6));
    DO(mmioFlush(h, 0));
    DO(mmioRead(h, text, 1));
    at_most = 16;
    DO(mmioWrite(h, text, 60));
    at_most = sizeof disk;

    printf("== failures\n");
    failing = 1u << MMIOM_READ;
    DO(mmioRead(h, text, 3));
    DO(mmioRead(h, text, 40));
    DO(mmioAdvance(h, NULL, MMIO_READ));
    failing = 1u << MMIOM_WRITEFLUSH | 1u << MMIOM_WRITE;
    DO(mmioWrite(h, "abc", 3));
    DO(mmioFlush(h, 0));
    DO(mmioRead(h, text, 3));
    DO(mmioSeek(h, 0, SEEK_SET));
    DO(mmioAdvance(h, NULL, MMIO_WRITE));
    DO(mmioSetBuffer(h, NULL, 32, 0));
    DO(mmioWrite(h, text, 30));
    SAY(mmioClose(h, 0));
    failing = 0;
    DO(mmioFlush(h, MMIO_EMPTYBUF));
    failing = 1u << MMIOM_SEEK;
    DO(mmioSeek(h, 50, SEEK_SET));
    DO(mmioRead(h, text, 3));
    DO(mmioSeek(h, 1, SEEK_END));
    DO(mmioWrite(h, "abc", 3));
    DO(mmioFlush(h, 0));
    failing = 1u << MMIOM_CLOSE;
    DO(mmioClose(h, 0));
    failing = 0;
    DO(mmioClose(h, 0));

    printf("== a procedure that changes the MMIOINFO, or refuses\n");
    MMIOINFO i;
    memset(&i, 0, sizeof i);
    i.dwFlags = 0x55;
    i.pIOProc = first;
    i.wErrorRet = 99;
    i.lDiskOffset = 3;
    i.lBufOffset = 4;
    i.adwInfo[0] = 7;
    meddling = TRUE;
    h = mmioOpenA(NULL, &i, MMIO_READ);
    printf("%d: flags %#lx, %s, error %u, disk %ld, info %lu, handle %d\n", h != NULL, i.dwFlags, fcc(i.fccIOProc), i.wErrorRet, i.lDiskOffset, i.adwInfo[1], i.hmmio != NULL);
    mmioGetInfo(h, &i, 0);
    printf("%s, error %u, at %ld, disk %ld, info %lu\n", fcc(i.fccIOProc), i.wErrorRet, i.lBufOffset, i.lDiskOffset, i.adwInfo[1]);
    SAY(mmioClose(h, 0));
    meddling = FALSE;
    static const DWORD flags[] = {MMIO_EXIST, MMIO_PARSE, MMIO_DELETE, MMIO_GETTEMP, MMIO_CREATE, 0x8000};
    static const LRESULT answers[] = {0, 257, 1, -1};
    for (int a = 0; a < 4; a++) {
        open_answer = answers[a];
        for (int k = 0; k < 6; k++) {
            memset(&i, 0, sizeof i);
            i.pIOProc = first;
            i.wErrorRet = 99;
            h = mmioOpenA("xx", &i, flags[k]);
            printf("answer %ld: %s, error %u\n", (long)open_answer, h == NULL ? "0" : h == (HMMIO)TRUE ? "TRUE" : "a file", i.wErrorRet);
            if (h != NULL && h != (HMMIO)TRUE)
                mmioClose(h, 0);
        }
    }
    open_answer = 0;
    memset(&i, 0, sizeof i);
    i.pIOProc = first;
    i.wErrorRet = 99;
    for (DWORD bit = 0x40000; bit != 0; bit <<= 1)
        if (mmioOpenA("xx", &i, bit) != NULL)
            printf("flag %#lx is taken\n", bit);
    printf("error %u\n", i.wErrorRet);

    printf("== memory files with a procedure of the program\n");
    i.fccIOProc = FOURCC_MEM;
    i.pchBuffer = disk;
    i.cchBuffer = 40;
    h = mmioOpenA(NULL, &i, MMIO_READWRITE);
    DO(mmioRead(h, text, 3));
    DO(mmioSeek(h, 50, SEEK_SET));
    DO(mmioWrite(h, "abc", 3));
    SAY(mmioClose(h, 0));
}

static const char *which(LPMMIOPROC p)
{
    return p == NULL ? "0" : p == first ? "first" : p == second ? "second" : "another";
}

#define INSTALL(form, id, proc, flags) do { LPMMIOPROC p_ = mmioInstallIOProc##form(id, proc, flags); \
        printf("%s(%s, %s, %s): %s\n", #form, #id, #proc, #flags, which(p_)); } while (0)

#define XYZ FCC('X', 'Y', 'Z', ' ')

static DWORD WINAPI other_thread(void *unused)
{
    (void)unused;
    INSTALL(A, XYZ, NULL, MMIO_FINDPROC);
    INSTALL(A, XYZ, NULL, MMIO_REMOVEPROC);
    INSTALL(A, XYZ, NULL, MMIO_REMOVEPROC | MMIO_GLOBALPROC);
    h = mmioOpenA("file.xyz+element", NULL, 0);
    mmioClose(h, 0);
    INSTALL(A, XYZ, first, MMIO_INSTALLPROC);
    INSTALL(A, XYZ, NULL, MMIO_FINDPROC);
    return 0;
}

static void installing(void)
{
    printf("== installing\n");
    INSTALL(A, FOURCC_DOS, NULL, MMIO_FINDPROC);
    INSTALL(W, FOURCC_MEM, NULL, MMIO_FINDPROC);
    INSTALL(A, XYZ, NULL, MMIO_FINDPROC);
    INSTALL(A, XYZ, NULL, MMIO_REMOVEPROC);
    INSTALL(A, XYZ, NULL, MMIO_INSTALLPROC);
    INSTALL(A, XYZ, first, 0);
    INSTALL(A, 0, first, MMIO_INSTALLPROC);
    INSTALL(A, XYZ, first, MMIO_INSTALLPROC | 1);
    INSTALL(W, XYZ, first, MMIO_INSTALLPROC | MMIO_UNICODEPROC);
    INSTALL(A, XYZ, first, MMIO_INSTALLPROC | MMIO_FINDPROC);
    INSTALL(A, XYZ, second, MMIO_INSTALLPROC);
    INSTALL(W, XYZ, NULL, MMIO_FINDPROC);
    INSTALL(A, XYZ, NULL, MMIO_FINDPROC | MMIO_GLOBALPROC);
    INSTALL(A, XYZ, NULL, MMIO_FINDPROC | 1);
    INSTALL(A, XYZ, second, MMIO_FINDPROC);
    INSTALL(A, XYZ, second, MMIO_REMOVEPROC);
    INSTALL(A, XYZ, NULL, MMIO_REMOVEPROC | MMIO_FINDPROC);
    INSTALL(A, XYZ, NULL, MMIO_REMOVEPROC | MMIO_GLOBALPROC);
    INSTALL(A, XYZ, NULL, MMIO_REMOVEPROC);
    INSTALL(A, FOURCC_DOS, second, MMIO_INSTALLPROC);
    INSTALL(A, FOURCC_DOS, NULL, MMIO_FINDPROC);
    INSTALL(A, FOURCC_DOS, NULL, MMIO_REMOVEPROC);
    INSTALL(A, FOURCC_DOS, NULL, MMIO_REMOVEPROC);
    INSTALL(A, FOURCC_DOS, NULL, MMIO_FINDPROC);

    printf("== in another thread\n");
    INSTALL(A, XYZ, first, MMIO_INSTALLPROC | MMIO_GLOBALPROC);
    INSTALL(A, XYZ, second, MMIO_INSTALLPROC);
    HANDLE t = CreateThread(NULL, 0, other_thread, NULL, 0, NULL);
    WaitForSingleObject(t, INFINITE);
    CloseHandle(t);
    INSTALL(A, XYZ, NULL, MMIO_FINDPROC);
    INSTALL(A, XYZ, NULL, MMIO_REMOVEPROC);
    INSTALL(A, XYZ, NULL, MMIO_REMOVEPROC);
    INSTALL(A, XYZ, NULL, MMIO_REMOVEPROC);
    INSTALL(A, XYZ, NULL, MMIO_FINDPROC);
}

static void try_name(const char *file, FOURCC id)
{
    MMIOINFO i;
    memset(&i, 0, sizeof i);
    i.fccIOProc = id;
    printf("%s, %s\n", file, fcc(id));
    h = mmioOpenA((LPSTR)file, &i, MMIO_READ);
    printf("  %d, error %u\n", h != NULL, i.wErrorRet);
    if (h != NULL)
        mmioClose(h, 0);
}

static void names(void)
{
    printf("== chosen by name\n");
    quiet = TRUE;
    mmioInstallIOProcA(XYZ, first, MMIO_INSTALLPROC);
    mmioInstallIOProcA(FCC('A', 'B', 'C', 'D'), second, MMIO_INSTALLPROC);
    mmioInstallIOProcA(FCC('x', 'y', 'q', ' '), second, MMIO_INSTALLPROC);
    mmioInstallIOProcA(FCC(' ', ' ', ' ', ' '), second, MMIO_INSTALLPROC);
    static const char *const list[] = {"none.xyz", "none.xyz+element", "none.XyZ+", "dir.xyz\\none+element", "dir.xyz/none+element", "none.abcde+e", "none.+e",
        "none+e", "none.xyq+e", "a+b.xyz+c", "a.xyz+b.abc", "a.xyz+b+c", "a.xyz++c", "a.abcd+b.xyz+c", "a.abcd+b.q+c", "a.xyz+b\\c", "a.xyz+b/c+d", "a.xyz:b+c",
        "a.xyz +c", "a.xy+b", ".xyz+", "++", ""};
    for (size_t k = 0; k < sizeof list / sizeof *list; k++)
        try_name(list[k], 0);
    try_name("none.abcd+e", XYZ);
    try_name("none.abcd+e", FCC('n', 'o', 'n', 'e'));
    try_name("none.xyz", XYZ);
    MMIOINFO i;
    memset(&i, 0, sizeof i);
    i.pIOProc = second;
    i.fccIOProc = XYZ;
    h = mmioOpenA("both", &i, 0);
    mmioClose(h, 0);

    printf("== names from the W functions\n");
    WCHAR wide[128] = L"none.xyz+\xE9\x4E00";
    h = mmioOpenW(wide, NULL, 0);
    mmioClose(h, 0);
    h = mmioOpenW(wide, NULL, MMIO_PARSE);
    printf("%d, unchanged %d\n", h == (HMMIO)TRUE, wcscmp(wide, L"none.xyz+\xE9\x4E00") == 0);
    mmioInstallIOProcW(FCC('W', 'I', 'D', 'E'), second, MMIO_INSTALLPROC);
    h = mmioOpenW((LPWSTR)L"none.wide+element", NULL, 0);
    mmioClose(h, 0);
    h = mmioOpenA((LPSTR)"none.wide+element", NULL, 0);
    mmioClose(h, 0);
    h = mmioOpenW(NULL, &i, 0);
    mmioClose(h, 0);

    printf("== renaming\n");
    SAY(mmioRenameA("none.xyz+a", "bb", NULL, 0));
    SAY(mmioRenameW(L"none.xyz+\xE9", L"\x4E00\x4E00", NULL, 7));
    SAY(mmioRenameA("none.xyz", "bb", NULL, 0));
    i.dwFlags = 3;
    i.wErrorRet = 9;
    i.adwInfo[0] = 5;
    SAY(mmioRenameA("aa", "bb", &i, 0));
    i.pIOProc = NULL;
    SAY(mmioRenameW(L"aa", L"bb", &i, 0));
    i.fccIOProc = FOURCC_MEM;
    SAY(mmioRenameA("aa", "bb", &i, 0));
    i.fccIOProc = FCC('n', 'o', 'n', 'e');
    SAY(mmioRenameA("none", "bb", &i, 0));
    printf("%s, error %u\n", fcc(i.fccIOProc), i.wErrorRet);
}

static void fourccs(void)
{
    printf("== mmioStringToFOURCC\n");
    static const char *const a[] = {"", "a", "ab", "abc", "abcd", "abcde", "a b", "  a", "ab  c", "a\tb", "a\xE9", "\xFF\x9A"};
    for (int k = 0; k < 12; k++) {
        FOURCC plain = mmioStringToFOURCCA(a[k], 0), up = mmioStringToFOURCCA(a[k], MMIO_TOUPPER);
        printf("%d: %#lx %#lx\n", k, plain, up);
    }
    static const WCHAR *const w[] = {L"", L"ab", L"abcdef", L"\xE9\xFF\x161", L"\x4E00\x4E01z"};
    for (int k = 0; k < 5; k++) {
        FOURCC plain = mmioStringToFOURCCW(w[k], 0), up = mmioStringToFOURCCW(w[k], MMIO_TOUPPER);
        printf("%d: %#lx %#lx\n", k, plain, up);
    }
    printf("NULL: %#lx\n", mmioStringToFOURCCA(NULL, 0));
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    messages();
    installing();
    names();
    fourccs();
    return 0;
}
