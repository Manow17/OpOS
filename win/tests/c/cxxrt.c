/* What the C++ runtimes of statically linked programs take from the C
   runtime besides the exception functions: the multibyte conversions
   (libstdc++'s locale code), `rand_s`, and `_beginthreadex` with
   `_endthreadex` (winpthreads, which libstdc++'s thread support sits on).
   All of it in the "C" locale, compared with Windows. */
#define _CRT_RAND_S
#include <windows.h>
#include <errno.h>
#include <process.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

static void conversions(void)
{
    mbstate_t st;
    wchar_t wc;
    char buf[8];
    size_t n;

    printf("mbrtowc:\n");
    memset(&st, 0, sizeof st);
    n = mbrtowc(&wc, "A", 1, &st);
    printf("  'A': %d, wc %04x\n", (int)n, (unsigned)wc);
    n = mbrtowc(&wc, "", 1, &st);
    printf("  NUL: %d, wc %04x\n", (int)n, (unsigned)wc);
    n = mbrtowc(&wc, "\x80", 1, &st);
    printf("  0x80: %d, wc %04x, errno %d\n", (int)n, (unsigned)wc, errno);
    n = mbrtowc(&wc, "\xff", 1, &st);
    printf("  0xff: %d, wc %04x\n", (int)n, (unsigned)wc);
    n = mbrtowc(&wc, "abc", 3, &st);
    printf("  \"abc\", 3: %d, wc %04x\n", (int)n, (unsigned)wc);
    n = mbrtowc(NULL, "abc", 3, &st);
    printf("  to NULL: %d\n", (int)n);
    n = mbrtowc(&wc, "abc", 0, &st);
    printf("  0 bytes: %d\n", (int)n);

    printf("wcrtomb:\n");
    memset(&st, 0, sizeof st);
    memset(buf, '.', sizeof buf);
    n = wcrtomb(buf, L'Z', &st);
    printf("  'Z': %d, %c%c\n", (int)n, buf[0], buf[1]);
    memset(buf, '.', sizeof buf);
    n = wcrtomb(buf, 0, &st);
    printf("  NUL: %d, byte %02x\n", (int)n, (unsigned char)buf[0]);
    memset(buf, '.', sizeof buf);
    errno = 0;
    n = wcrtomb(buf, 0x00e9, &st);
    printf("  U+00E9: %d, errno %d, byte %02x\n", (int)n, errno, (unsigned char)buf[0]);
    errno = 0;
    n = wcrtomb(buf, 0x0100, &st);
    printf("  U+0100: %d, errno %d\n", (int)n, errno);
    n = wcrtomb(NULL, L'Q', &st);
    printf("  to NULL: %d\n", (int)n);

    printf("mbsrtowcs:\n");
    {
        const char *s = "hello";
        wchar_t out[16];
        memset(&st, 0, sizeof st);
        n = mbsrtowcs(NULL, &s, 0, &st);
        printf("  length of \"hello\": %d, source untouched: %s\n", (int)n, s[0] == 'h' ? "yes" : "no");
        n = mbsrtowcs(out, &s, 16, &st);
        printf("  all: %d, %ls, source now %s\n", (int)n, out, s ? "set" : "NULL");
    }
    {
        const char *start = "abcdef";
        const char *s = start;
        wchar_t out[16];
        memset(&st, 0, sizeof st);
        memset(out, 0, sizeof out);
        n = mbsrtowcs(out, &s, 3, &st);
        printf("  3 of 6: %d, %ls, source advanced by %d\n", (int)n, out, (int)(s - start));
        printf("  rest: %s\n", s);
    }
    {
        const char *s = "a\xe9z";
        wchar_t out[16];
        memset(&st, 0, sizeof st);
        errno = 0;
        n = mbsrtowcs(out, &s, 16, &st);
        printf("  with a byte above 0x7f: %d, errno %d, %04x\n", (int)n, errno, (unsigned)out[1]);
    }
}

static void random_numbers(void)
{
    unsigned a = 0, b = 0, same = 0;
    int ra, rb, i;
    printf("rand_s:\n");
    ra = (int)rand_s(&a);
    rb = (int)rand_s(&b);
    printf("  returns %d and %d\n", ra, rb);
    for (i = 0; i < 100; i++) {
        unsigned x = 0, y = 0;
        rand_s(&x);
        rand_s(&y);
        same += x == y;
    }
    printf("  100 pairs, at most 2 equal: %s\n", same <= 2 ? "yes" : "no");
}

static int shared;

static unsigned __stdcall plain(void *arg)
{
    shared += (int)(INT_PTR)arg;
    return 7;
}

static unsigned __stdcall explicit_end(void *arg)
{
    shared += (int)(INT_PTR)arg * 10;
    _endthreadex(9);
    shared = -1000;
    return 0;
}

static unsigned __stdcall slow(void *arg)
{
    Sleep(20);
    shared += (int)(INT_PTR)arg * 100;
    return 11;
}

static unsigned main_id;

static unsigned __stdcall same_thread_id(void *arg)
{
    (void)arg;
    return GetCurrentThreadId() == main_id ? 1 : 2;
}

static void threads(void)
{
    unsigned id = 0;
    uintptr_t h;
    DWORD code = 0;

    printf("_beginthreadex:\n");
    h = _beginthreadex(NULL, 0, plain, (void *)1, 0, &id);
    printf("  handle %s, id %s\n", h ? "ok" : "0", id ? "set" : "0");
    WaitForSingleObject((HANDLE)h, INFINITE);
    GetExitCodeThread((HANDLE)h, &code);
    printf("  plain: exit %lu, shared %d, id matches GetThreadId: %s\n", code, shared, GetThreadId((HANDLE)h) == id ? "yes" : "no");
    CloseHandle((HANDLE)h);

    h = _beginthreadex(NULL, 0, explicit_end, (void *)2, 0, NULL);
    WaitForSingleObject((HANDLE)h, INFINITE);
    GetExitCodeThread((HANDLE)h, &code);
    printf("  _endthreadex(9): exit %lu, shared %d\n", code, shared);
    CloseHandle((HANDLE)h);

    /* Created suspended: it does not run until resumed. */
    shared = 0;
    h = _beginthreadex(NULL, 64 * 1024, slow, (void *)3, CREATE_SUSPENDED, &id);
    Sleep(50);
    printf("  suspended: shared %d\n", shared);
    printf("  ResumeThread: previous count %lu\n", (unsigned long)ResumeThread((HANDLE)h));
    WaitForSingleObject((HANDLE)h, INFINITE);
    GetExitCodeThread((HANDLE)h, &code);
    printf("  after resume: exit %lu, shared %d\n", code, shared);
    CloseHandle((HANDLE)h);

    main_id = GetCurrentThreadId();
    h = _beginthreadex(NULL, 0, same_thread_id, NULL, 0, NULL);
    WaitForSingleObject((HANDLE)h, INFINITE);
    GetExitCodeThread((HANDLE)h, &code);
    printf("  the thread has its own id: %s\n", code == 2 ? "yes" : "no");
    CloseHandle((HANDLE)h);
}

int main(void)
{
    conversions();
    random_numbers();
    threads();
    printf("done\n");
    return 0;
}
