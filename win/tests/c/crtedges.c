/* C runtime edge cases found in the Phase 4 review, compared with
   Windows: text-mode reads from a pipe, %ls with a precision, ftell after
   ungetc, a trailing Ctrl+Z in a file opened for update, strtof rounding,
   errno of _read/_write on the wrong kind of descriptor, _snprintf_s,
   wide characters to a narrow stream, and streams opened by several
   threads at once. */
#include <windows.h>
#include <errno.h>
#include <fcntl.h>
#include <io.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void show(const char *what, const char *b, int n)
{
    printf("%s: %d [", what, n);
    for (int i = 0; i < n; i++) {
        if (b[i] == '\r')
            printf("\\r");
        else if (b[i] == '\n')
            printf("\\n");
        else
            putchar(b[i]);
    }
    printf("]\n");
}

/* A CR at the end of one read and something other than LF after it: the
   byte after the CR belongs to the next read. */
static void pipe_cr(void)
{
    HANDLE r, w;
    CreatePipe(&r, &w, NULL, 0);
    DWORD n;
    WriteFile(w, "50%\r60%\r\n", 9, &n, NULL);
    CloseHandle(w);
    int fd = _open_osfhandle((intptr_t)r, _O_RDONLY | _O_TEXT);
    char b[64];
    show("pipe, text, read 4", b, _read(fd, b, 4));
    show("then read 64", b, _read(fd, b, 64));
    show("then read 64", b, _read(fd, b, 64));
    _close(fd);
}

static void wide_precision(void)
{
    char b[32];
    memset(b, 'X', sizeof b);
    int n = snprintf(b, sizeof b, "%.3ls", L"abc\x3b1");
    printf("%%.3ls of abc+alpha: %d [%s]\n", n, n >= 0 ? b : "");
    n = snprintf(b, sizeof b, "[%-5.2ls]", L"xy\x3b1z");
    printf("%%-5.2ls: %d [%s]\n", n, n >= 0 ? b : "");
}

static void tell_after_ungetc(void)
{
    FILE *f = fopen("opos_crtedges.bin", "wb");
    for (int i = 0; i < 5000; i++)
        fputc('a' + i % 26, f);
    fclose(f);
    f = fopen("opos_crtedges.bin", "rb");
    fgetc(f);
    fseek(f, 10, SEEK_SET);
    int u = ungetc('x', f);
    long at = ftell(f);
    int c = fgetc(f);
    printf("ungetc after fseek: %d, ftell %ld, then [%c] ftell %ld\n", u, at, c, ftell(f));
    fseek(f, 0, SEEK_END);
    int end = fgetc(f);
    u = ungetc('y', f);
    at = ftell(f);
    c = fgetc(f);
    printf("at the end: %d, ungetc %d, ftell %ld, then [%c] ftell %ld\n", end, u, at, c, ftell(f));
    fclose(f);
    remove("opos_crtedges.bin");
}

static void dump(const char *what, const char *name)
{
    FILE *f = fopen(name, "rb");
    char b[64];
    int n = f ? (int)fread(b, 1, sizeof b, f) : -1;
    if (f)
        fclose(f);
    printf("%s:", what);
    for (int i = 0; i < n; i++)
        printf(" %02X", (unsigned char)b[i]);
    printf("\n");
}

/* A text file opened for reading and writing loses a final Ctrl+Z. */
static void ctrl_z(void)
{
    const char *name = "opos_crtedges.txt";
    FILE *f = fopen(name, "wb");
    fputs("abc\x1A", f);
    fclose(f);
    f = fopen(name, "a+");
    fputs("def\n", f);
    fclose(f);
    dump("after a+ and a write", name);
    f = fopen(name, "wb");
    fputs("xyz\x1A", f);
    fclose(f);
    f = fopen(name, "r+");
    fclose(f);
    dump("after r+ alone", name);
    f = fopen(name, "wb");
    fputs("xyz\x1A", f);
    fclose(f);
    f = fopen(name, "r");
    fclose(f);
    dump("after r alone", name);
    remove(name);
}

static void float_bits(const char *s)
{
    errno = 0;
    float v = strtof(s, NULL);
    unsigned u;
    memcpy(&u, &v, 4);
    printf("strtof(%s) = %08X errno %d\n", s, u, errno);
}

static void wrong_direction(void)
{
    const char *name = "opos_crtedges.dat";
    FILE *f = fopen(name, "wb");
    fputs("data", f);
    fclose(f);
    int fd = _open(name, _O_RDONLY | _O_BINARY);
    errno = 0;
    int n = _write(fd, "a", 1);
    printf("_write on a read-only descriptor: %d errno %d doserrno %lu\n", n, errno, _doserrno);
    _close(fd);
    fd = _open(name, _O_WRONLY | _O_BINARY);
    char b[8];
    errno = 0;
    n = _read(fd, b, 4);
    printf("_read on a write-only descriptor: %d errno %d doserrno %lu\n", n, errno, _doserrno);
    _close(fd);
    remove(name);
}

static void truncating(void)
{
    char b[8];
    errno = 33;
    int n = _snprintf_s(b, sizeof b, _TRUNCATE, "%s", "hello world");
    printf("_snprintf_s _TRUNCATE: %d errno %d [%s]\n", n, errno, b);
    errno = 33;
    n = _snprintf_s(b, sizeof b, _TRUNCATE, "%s", "hi");
    printf("_snprintf_s fits: %d errno %d [%s]\n", n, errno, b);
    errno = 33;
    n = _snprintf_s(b, sizeof b, 3, "%d-%d", 12, 34);
    printf("_snprintf_s count 3: %d errno %d [%s]\n", n, errno, b);
    errno = 33;
    n = _snprintf_s(b, sizeof b, 5, "%s %c %d", "a", 'b', 7);
    printf("_snprintf_s count 5, fits: %d errno %d [%s]\n", n, errno, b);
}

/* Wide characters to narrow standard output, in the C locale. */
static void wide_out(void)
{
    printf("wide output: [");
    errno = 0;
    wint_t r1 = fputwc(L'A', stdout);
    wint_t r2 = putwc(L'b', stdout);
    wint_t r3 = putwchar(L'c');
    int r4 = fputws(L"de", stdout);
    wint_t r5 = fputwc(0xE9, stdout);
    int e5 = errno;
    errno = 0;
    wint_t r6 = fputwc(0x20AC, stdout);
    int e6 = errno;
    printf("] fputwc %#x putwc %#x putwchar %#x fputws %d, U+00E9 %#x errno %d, U+20AC %#x errno %d\n", r1, r2, r3, r4, r5, e5, r6, e6);
}

/* Threads opening and closing streams at once never share one. */
#define THREADS 4
#define ROUNDS 300
static CRITICAL_SECTION live_lock;
static FILE *live[THREADS];
static volatile LONG shared, failed;

static DWORD WINAPI opener(void *arg)
{
    int me = (int)(INT_PTR)arg;
    char name[32];
    snprintf(name, sizeof name, "opos_crtedges_%d.txt", me);
    for (int i = 0; i < ROUNDS; i++) {
        FILE *f = fopen(name, "w");
        if (!f) {
            InterlockedIncrement(&failed);
            continue;
        }
        EnterCriticalSection(&live_lock);
        for (int k = 0; k < THREADS; k++)
            if (live[k] == f)
                InterlockedIncrement(&shared);
        live[me] = f;
        LeaveCriticalSection(&live_lock);
        if (fprintf(f, "%d %d\n", me, i) < 0)
            InterlockedIncrement(&failed);
        EnterCriticalSection(&live_lock);
        live[me] = NULL;
        LeaveCriticalSection(&live_lock);
        if (fclose(f) != 0)
            InterlockedIncrement(&failed);
    }
    return 0;
}

static void threads_open(void)
{
    InitializeCriticalSection(&live_lock);
    HANDLE t[THREADS];
    for (int i = 0; i < THREADS; i++)
        t[i] = CreateThread(NULL, 0, opener, (void *)(INT_PTR)i, 0, NULL);
    WaitForMultipleObjects(THREADS, t, TRUE, INFINITE);
    int right = 0;
    for (int i = 0; i < THREADS; i++) {
        CloseHandle(t[i]);
        char name[32], line[32], want[32];
        snprintf(name, sizeof name, "opos_crtedges_%d.txt", i);
        snprintf(want, sizeof want, "%d %d\n", i, ROUNDS - 1);
        FILE *f = fopen(name, "r");
        if (f && fgets(line, sizeof line, f) && strcmp(line, want) == 0)
            right++;
        if (f)
            fclose(f);
        remove(name);
    }
    printf("%d threads x %d fopen/fclose: shared streams %ld, failures %ld, files right %d\n", THREADS, ROUNDS, shared, failed, right);
}

int main(void)
{
    setvbuf(stdout, NULL, _IONBF, 0);
    pipe_cr();
    wide_precision();
    tell_after_ungetc();
    ctrl_z();
    float_bits("1.0000000596046447753906250001");
    float_bits("1.00000005960464477539062500");
    float_bits("1e-50");
    float_bits("1e-46");
    float_bits("3.5e38");
    wrong_direction();
    truncating();
    wide_out();
    threads_open();
    return 0;
}
