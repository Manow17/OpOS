/* Global atoms: names and numbers, counting, cut names. */
// libs: user32
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stdio.h>
#include <string.h>

static void add(const char *name)
{
    DWORD e;
    ATOM a;
    SetLastError(0);
    a = GlobalAddAtomA(name);
    e = GetLastError();
    if ((ULONG_PTR)name >> 16)
        printf("[%.20s]: ", name);
    else
        printf("%lx: ", (DWORD)(ULONG_PTR)name);
    if (a >= 0xC000) {
        printf("a name's, error %lu\n", e);
        GlobalDeleteAtom(a);
    } else {
        printf("%x, error %lu\n", a, e);
    }
}

static void delete(ATOM a)
{
    ATOM left;
    DWORD e;
    SetLastError(0);
    left = GlobalDeleteAtom(a);
    e = GetLastError();
    printf("deleted %d, error %lu\n", left == 0, e);
}

static void find(const char *name)
{
    ATOM a;
    DWORD e;
    SetLastError(0);
    a = GlobalFindAtomA(name);
    e = GetLastError();
    printf("found %d, error %lu\n", a != 0, e);
}

static void name_of(const char *what, ATOM a, int size)
{
    char name[40];
    DWORD e;
    UINT n;
    memset(name, '#', sizeof name);
    SetLastError(0);
    n = GlobalGetAtomNameA(a, name, size);
    e = GetLastError();
    printf("%s: %u, error %lu, [%.*s]\n", what, n, e, (int)n, name);
}

int main(void)
{
    static char longest[300];
    char name[60];
    WCHAR wide[60];
    ATOM a;
    /* Global atoms are user32's: a program without it has none. */
    GetDesktopWindow();
    snprintf(name, sizeof name, "k32atom %lu", GetCurrentProcessId());
    a = GlobalAddAtomA(name);
    printf("a name's %d\n", a >= 0xC000);
    printf("found %d\n", GlobalFindAtomA(name) == a);
    CharUpperA(name);
    printf("in capitals %d\n", GlobalAddAtomA(name) == a);
    MultiByteToWideChar(1252, 0, name, -1, wide, 60);
    printf("wide %d\n", GlobalFindAtomW(wide) == a);
    GlobalGetAtomNameW(a, wide, 60);
    printf("as first written %d\n", wide[0] == 'k');
    /* It was added twice. */
    delete(a);
    find(name);
    delete(a);
    find(name);
    delete(a);
    add("#123");
    add("#0");
    add("#49151");
    add("#49152");
    add("#");
    add("#-1");
    add("#12x");
    add("");
    add(MAKEINTRESOURCEA(55));
    add(MAKEINTRESOURCEA(0xC000));
    memset(longest, 'x', 256);
    add(longest);
    longest[255] = 0;
    add(longest);
    a = GlobalAddAtomA("k32atom");
    name_of("whole", a, 40);
    name_of("just enough", a, 8);
    name_of("cut", a, 5);
    name_of("no room", a, 0);
    name_of("a number", 55, 40);
    name_of("no atom", 0, 40);
    delete(a);
    delete(55);
    return 0;
}
