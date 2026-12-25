/* _locking: ranges locked by one descriptor and refused to another of the
   same file, for locks, reads and writes; unlocking; bad arguments; and
   _LK_LOCK, which gives up after nine seconds with EDEADLOCK. */
#include <errno.h>
#include <fcntl.h>
#include <io.h>
#include <stdio.h>
#include <sys/locking.h>
#include <windows.h>

#if defined(_MSC_VER) || defined(_UCRT)
static void __cdecl ignore(const wchar_t *a, const wchar_t *b, const wchar_t *c, unsigned d, uintptr_t e)
{
    (void)a, (void)b, (void)c, (void)d, (void)e;
}
#endif

static void lock(const char *what, int fd, int mode, long n)
{
    int r;
    errno = 0;
    r = _locking(fd, mode, n);
    printf("%s: %d errno %d\n", what, r, errno);
}

int main(void)
{
    static const char name[] = "crtlock.tmp";
    char text[8] = {0};
    int a, b, r;
    DWORD start;
    FILE *f = fopen(name, "wb");
#if defined(_MSC_VER) || defined(_UCRT)
    _set_invalid_parameter_handler(ignore);
#endif
    fputs("0123456789", f);
    fclose(f);
    a = _open(name, _O_RDWR | _O_BINARY);
    b = _open(name, _O_RDWR | _O_BINARY);
    lock("lock 0-3", a, _LK_NBLCK, 4);
    lock("the same by another", b, _LK_NBLCK, 4);
    lock("a part of it again", a, _LK_NBRLCK, 2);
    errno = 0;
    r = _read(b, text, 2);
    printf("read by another: %d errno %d\n", r, errno);
    errno = 0;
    r = _write(b, "x", 1);
    printf("write by another: %d errno %d\n", r, errno);
    r = _read(a, text, 2);
    printf("read by its owner: %d [%s]\n", r, text);
    _lseek(b, 4, SEEK_SET);
    r = _read(b, text, 2);
    printf("read behind it: %d [%s]\n", r, text);
    _lseek(b, 3, SEEK_SET);
    lock("its last byte", b, _LK_NBLCK, 1);
    _lseek(b, 4, SEEK_SET);
    lock("the byte behind it", b, _LK_NBLCK, 1);
    lock("unlock that", b, _LK_UNLCK, 1);
    lock("unlock at another place", a, _LK_UNLCK, 4);
    _lseek(a, 0, SEEK_SET);
    lock("unlock another length", a, _LK_UNLCK, 3);
    _lseek(b, 0, SEEK_SET);
    start = GetTickCount();
    lock("wait for it", b, _LK_LOCK, 4);
    start = GetTickCount() - start;
    printf("waited: %d\n", start > 8000);
    lock("unlock", a, _LK_UNLCK, 4);
    lock("unlock again", a, _LK_UNLCK, 4);
    lock("wait for nobody", b, _LK_LOCK, 4);
    printf("position: %ld\n", _tell(b));
    lock("closed descriptor", 77, _LK_NBLCK, 1);
    _close(b);
    lock("closed with its lock", a, _LK_NBLCK, 4);
    _close(a);
    printf("removed: %d\n", remove(name));
    return 0;
}
